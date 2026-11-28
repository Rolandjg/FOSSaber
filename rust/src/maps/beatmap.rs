//! Difficulty `.dat` files: v2 (`_notes`), v3 (`colorNotes`, short keys) and v4 (index arrays into
//! shared `...Data` arrays), plus the v4 audio-data (BPMInfo) file.

use std::collections::BTreeMap;

use super::json::{self, Obj};
use super::model::*;
use super::MapError;
use crate::game::bpm_map::{AudioRegion, BpmChange, BpmMap};

/// Collects "skipped N things because ..." counts and turns them into warnings at the end.
#[derive(Default)]
struct Skipped(BTreeMap<&'static str, usize>);

impl Skipped {
    /// Count one skipped object under `reason`.
    fn add(&mut self, reason: &'static str) {
        *self.0.entry(reason).or_default() += 1;
    }

    /// One "skipped N reason" line per reason, sorted by reason.
    fn into_warnings(self) -> Vec<String> {
        self.0.into_iter().map(|(reason, n)| format!("skipped {n} {reason}")).collect()
    }
}

/// Inside the vanilla 4x3 note grid.
fn on_grid(lane: i64, layer: i64) -> bool {
    (0..LANES as i64).contains(&lane) && (0..LAYERS as i64).contains(&layer)
}

/// Cut direction, or `Any` (with a warning) for out-of-range values such as Mapping Extensions angles.
fn direction(d: i64, skipped: &mut Skipped) -> CutDirection {
    CutDirection::from_index(d).unwrap_or_else(|| {
        skipped.add("unknown cut directions (treated as dots)");
        CutDirection::Any
    })
}

/// Parse a difficulty file of any schema; the version comes from the `version` field or, failing
/// that, from which keys are present.
pub fn parse_beatmap(bytes: &[u8], file: &str, info_bpm: f64) -> Result<Beatmap, MapError> {
    let value = json::parse(bytes, file)?;
    let o = json::root(&value, file)?;
    let version = json::string_opt(o, "version").or_else(|| json::string_opt(o, "_version")).unwrap_or_default();

    let schema = if version.starts_with('4') {
        Schema::V4
    } else if version.starts_with('3') {
        Schema::V3
    } else if version.starts_with('2') || o.contains_key("_notes") {
        Schema::V2
    } else if o.contains_key("colorNotesData") {
        Schema::V4
    } else if o.contains_key("colorNotes") {
        Schema::V3
    } else {
        return Err(MapError::Format { file: file.to_string(), message: format!("unknown beatmap version {version:?}") });
    };

    let mut map = Beatmap::empty(schema, version, info_bpm);
    let mut skipped = Skipped::default();
    match schema {
        Schema::V2 => parse_v2(o, &mut map, &mut skipped),
        Schema::V3 => parse_v3(o, &mut map, &mut skipped),
        Schema::V4 => parse_v4(o, &mut map, &mut skipped),
    }
    map.sort();
    map.timing = BpmMap::from_changes(info_bpm, &map.bpm_changes);
    map.warnings.extend(skipped.into_warnings());
    Ok(map)
}

// ---------------------------------------------------------------- v2

/// v2: `_notes` (type 3 = bomb), `_obstacles`, `_sliders`, `_events`, BPM events.
fn parse_v2(o: &Obj, map: &mut Beatmap, skipped: &mut Skipped) {
    for n in json::objects(o, "_notes") {
        let (beat, lane, layer) = (json::num(n, "_time"), json::int(n, "_lineIndex"), json::int(n, "_lineLayer"));
        if !on_grid(lane, layer) {
            skipped.add("notes outside the 4x3 grid");
            continue;
        }
        let (lane, layer) = (lane as i32, layer as i32);
        match json::int(n, "_type") {
            3 => map.bombs.push(Bomb { beat, lane, layer }),
            t => match Hand::from_index(t) {
                Some(hand) => map.notes.push(Note {
                    beat,
                    lane,
                    layer,
                    hand,
                    direction: direction(json::int(n, "_cutDirection"), skipped),
                    angle_offset: 0.0,
                }),
                None => skipped.add("notes of unknown type"),
            },
        }
    }

    for w in json::objects(o, "_obstacles") {
        let kind = json::int(w, "_type");
        // v2.6 walls carry their own layer and height; older ones are full (0) or crouch (1) walls.
        let (layer, height) = match (kind, json::int_opt(w, "_height")) {
            (_, Some(h)) if (0..=2).contains(&kind) => (json::int(w, "_lineLayer"), h),
            (0, None) => (0, 5),
            (1, None) => (2, 3),
            _ => {
                skipped.add("walls of unknown type");
                continue;
            }
        };
        push_wall(map, skipped, json::num(w, "_time"), json::num(w, "_duration"), json::int(w, "_lineIndex"), layer, json::int(w, "_width"), height);
    }

    for s in json::objects(o, "_sliders") {
        let Some(hand) = Hand::from_index(json::int(s, "_colorType")) else {
            skipped.add("arcs of unknown color");
            continue;
        };
        let head = ArcPoint {
            beat: json::num(s, "_headTime"),
            lane: json::int(s, "_headLineIndex") as i32,
            layer: json::int(s, "_headLineLayer") as i32,
            direction: direction(json::int(s, "_headCutDirection"), skipped),
            multiplier: json::num(s, "_headControlPointLengthMultiplier") as f32,
        };
        let tail = ArcPoint {
            beat: json::num(s, "_tailTime"),
            lane: json::int(s, "_tailLineIndex") as i32,
            layer: json::int(s, "_tailLineLayer") as i32,
            direction: direction(json::int(s, "_tailCutDirection"), skipped),
            multiplier: json::num(s, "_tailControlPointLengthMultiplier") as f32,
        };
        push_arc(map, skipped, hand, head, tail, json::int(s, "_sliderMidAnchorMode") as i32);
    }

    // Lighting, and official v2 BPM changes (events of type 100).
    for e in json::objects(o, "_events") {
        let (beat, kind) = (json::num(e, "_time"), json::int(e, "_type"));
        if kind == 100 {
            map.bpm_changes.push(BpmChange { beat, bpm: json::num(e, "_floatValue") });
        } else if let Some(effect) = LightEffect::from_basic(kind, json::int(e, "_value"), json::num_opt(e, "_floatValue")) {
            map.lights.push(LightEvent { beat, effect });
        }
    }
}

// ---------------------------------------------------------------- v3

/// v3: separate arrays per object kind with short keys (`b`, `x`, `y`, `c`, `d`).
fn parse_v3(o: &Obj, map: &mut Beatmap, skipped: &mut Skipped) {
    for n in json::objects(o, "colorNotes") {
        let Some(hand) = Hand::from_index(json::int(n, "c")) else {
            skipped.add("notes of unknown color");
            continue;
        };
        push_note(map, skipped, json::num(n, "b"), json::int(n, "x"), json::int(n, "y"), hand, json::int(n, "d"), json::num(n, "a"));
    }
    for n in json::objects(o, "bombNotes") {
        push_bomb(map, skipped, json::num(n, "b"), json::int(n, "x"), json::int(n, "y"));
    }
    for w in json::objects(o, "obstacles") {
        push_wall(map, skipped, json::num(w, "b"), json::num(w, "d"), json::int(w, "x"), json::int(w, "y"), json::int(w, "w"), json::int(w, "h"));
    }
    for s in json::objects(o, "sliders") {
        let Some(hand) = Hand::from_index(json::int(s, "c")) else {
            skipped.add("arcs of unknown color");
            continue;
        };
        let head = ArcPoint {
            beat: json::num(s, "b"),
            lane: json::int(s, "x") as i32,
            layer: json::int(s, "y") as i32,
            direction: direction(json::int(s, "d"), skipped),
            multiplier: json::num(s, "mu") as f32,
        };
        let tail = ArcPoint {
            beat: json::num(s, "tb"),
            lane: json::int(s, "tx") as i32,
            layer: json::int(s, "ty") as i32,
            direction: direction(json::int(s, "tc"), skipped),
            multiplier: json::num(s, "tmu") as f32,
        };
        push_arc(map, skipped, hand, head, tail, json::int(s, "m") as i32);
    }
    for c in json::objects(o, "burstSliders") {
        let Some(hand) = Hand::from_index(json::int(c, "c")) else {
            skipped.add("chains of unknown color");
            continue;
        };
        let chain = Chain {
            hand,
            beat: json::num(c, "b"),
            lane: json::int(c, "x") as i32,
            layer: json::int(c, "y") as i32,
            direction: direction(json::int(c, "d"), skipped),
            tail_beat: json::num(c, "tb"),
            tail_lane: json::int(c, "tx") as i32,
            tail_layer: json::int(c, "ty") as i32,
            slices: json::int(c, "sc") as i32,
            squish: json::num_opt(c, "s").unwrap_or(1.0) as f32,
        };
        push_chain(map, skipped, chain);
    }
    for e in json::objects(o, "bpmEvents") {
        map.bpm_changes.push(BpmChange { beat: json::num(e, "b"), bpm: json::num(e, "m") });
    }
    for e in json::objects(o, "basicBeatmapEvents") {
        if let Some(effect) = LightEffect::from_basic(json::int(e, "et"), json::int(e, "i"), json::num_opt(e, "f")) {
            map.lights.push(LightEvent { beat: json::num(e, "b"), effect });
        }
    }
    for e in json::objects(o, "colorBoostBeatmapEvents") {
        map.lights.push(LightEvent { beat: json::num(e, "b"), effect: LightEffect::Boost(json::int(e, "o") == 1) });
    }
}

// ---------------------------------------------------------------- v4

/// v4 stores each object as `{b, i, ...}` where `i` indexes a shared data array, and omits zeros.
fn parse_v4(o: &Obj, map: &mut Beatmap, skipped: &mut Skipped) {
    let data = |key: &str| -> Vec<&Obj> { json::objects(o, key).collect() };
    let note_data = data("colorNotesData");
    let bomb_data = data("bombNotesData");
    let wall_data = data("obstaclesData");
    let arc_data = data("arcsData");
    let chain_data = data("chainsData");

    /// Data entry `i` of a v4 `...Data` array, counting a bad index as skipped.
    fn get<'a>(v: &[&'a Obj], i: i64, skipped: &mut Skipped) -> Option<&'a Obj> {
        let d = usize::try_from(i).ok().and_then(|i| v.get(i)).copied();
        if d.is_none() {
            skipped.add("objects with a missing data index");
        }
        d
    }

    for n in json::objects(o, "colorNotes") {
        let Some(d) = get(&note_data, json::int(n, "i"), skipped) else { continue };
        let Some(hand) = Hand::from_index(json::int(d, "c")) else {
            skipped.add("notes of unknown color");
            continue;
        };
        push_note(map, skipped, json::num(n, "b"), json::int(d, "x"), json::int(d, "y"), hand, json::int(d, "d"), json::num(d, "a"));
    }
    for n in json::objects(o, "bombNotes") {
        let Some(d) = get(&bomb_data, json::int(n, "i"), skipped) else { continue };
        push_bomb(map, skipped, json::num(n, "b"), json::int(d, "x"), json::int(d, "y"));
    }
    for w in json::objects(o, "obstacles") {
        let Some(d) = get(&wall_data, json::int(w, "i"), skipped) else { continue };
        push_wall(map, skipped, json::num(w, "b"), json::num(d, "d"), json::int(d, "x"), json::int(d, "y"), json::int(d, "w"), json::int(d, "h"));
    }
    for a in json::objects(o, "arcs") {
        // `ai`/`ti`: head/tail note data; `i`: arc data (multipliers, anchor mode).
        let (Some(h), Some(t), Some(d)) = (
            get(&note_data, json::int(a, "ai"), skipped),
            get(&note_data, json::int(a, "ti"), skipped),
            get(&arc_data, json::int(a, "i"), skipped),
        ) else {
            continue;
        };
        let Some(hand) = Hand::from_index(json::int(h, "c")) else {
            skipped.add("arcs of unknown color");
            continue;
        };
        let point = |beat: f64, n: &Obj, mult: &str, skipped: &mut Skipped| ArcPoint {
            beat,
            lane: json::int(n, "x") as i32,
            layer: json::int(n, "y") as i32,
            direction: direction(json::int(n, "d"), skipped),
            multiplier: json::num(d, mult) as f32,
        };
        let head = point(json::num(a, "hb"), h, "m", skipped);
        let tail = point(json::num(a, "tb"), t, "tm", skipped);
        push_arc(map, skipped, hand, head, tail, json::int(d, "a") as i32);
    }
    for c in json::objects(o, "chains") {
        // `i`: head note data; `ci`: chain data (tail position, slice count, squish).
        let (Some(h), Some(d)) =
            (get(&note_data, json::int(c, "i"), skipped), get(&chain_data, json::int(c, "ci"), skipped))
        else {
            continue;
        };
        let Some(hand) = Hand::from_index(json::int(h, "c")) else {
            skipped.add("chains of unknown color");
            continue;
        };
        let chain = Chain {
            hand,
            beat: json::num(c, "hb"),
            lane: json::int(h, "x") as i32,
            layer: json::int(h, "y") as i32,
            direction: direction(json::int(h, "d"), skipped),
            tail_beat: json::num(c, "tb"),
            tail_lane: json::int(d, "tx") as i32,
            tail_layer: json::int(d, "ty") as i32,
            slices: json::int(d, "c") as i32,
            squish: json::num_opt(d, "s").unwrap_or(1.0) as f32,
        };
        push_chain(map, skipped, chain);
    }
    // v4.1 note jump speed changes: `{b, i}` indexing `njsEventData` `{p, e, d}`.
    let njs_data = data("njsEventData");
    for e in json::objects(o, "njsEvents") {
        let Some(d) = get(&njs_data, json::int(e, "i"), skipped) else { continue };
        map.njs_events.push(NjsEvent {
            beat: json::num(e, "b"),
            extend: json::int(d, "p") == 1,
            easing: json::int(d, "e") as i32,
            delta: json::num(d, "d"),
        });
    }
    // v4 tempo lives in the audio-data file (`parse_audio_data`), lighting in the lightshow
    // file (`parse_lightshow`).
}

/// A v4 lightshow file: basic events (`{b, i}` indexing `basicEventsData` `{t, i, f}`) and colour
/// boosts (`{b, i}` indexing `colorBoostEventsData` `{b}`). Defaults are omitted, as in v4
/// beatmaps, except the brightness, which reads as full when it's missing.
pub fn parse_lightshow(bytes: &[u8], file: &str) -> Result<Vec<LightEvent>, MapError> {
    let value = json::parse(bytes, file)?;
    let o = json::root(&value, file)?;
    let basic: Vec<&Obj> = json::objects(o, "basicEventsData").collect();
    let boosts: Vec<&Obj> = json::objects(o, "colorBoostEventsData").collect();
    let mut lights = Vec::new();
    for e in json::objects(o, "basicEvents") {
        let Some(d) = usize::try_from(json::int(e, "i")).ok().and_then(|i| basic.get(i)) else { continue };
        if let Some(effect) = LightEffect::from_basic(json::int(d, "t"), json::int(d, "i"), json::num_opt(d, "f")) {
            lights.push(LightEvent { beat: json::num(e, "b"), effect });
        }
    }
    for e in json::objects(o, "colorBoostEvents") {
        let Some(d) = usize::try_from(json::int(e, "i")).ok().and_then(|i| boosts.get(i)) else { continue };
        lights.push(LightEvent { beat: json::num(e, "b"), effect: LightEffect::Boost(json::int(d, "b") == 1) });
    }
    lights.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    Ok(lights)
}

/// v4 audio data (`BPMInfo.dat` / `AudioData.dat`): sample rate + BPM regions.
/// Also reads the legacy v2 `BPMInfo.dat` layout (`_regions`).
pub fn parse_audio_data(bytes: &[u8], file: &str) -> Result<(f64, Vec<AudioRegion>), MapError> {
    let value = json::parse(bytes, file)?;
    let o = json::root(&value, file)?;
    if o.contains_key("_regions") {
        let regions = json::objects(o, "_regions")
            .map(|r| AudioRegion {
                start_sample: json::num(r, "_startSampleIndex"),
                end_sample: json::num(r, "_endSampleIndex"),
                start_beat: json::num(r, "_startBeat"),
                end_beat: json::num(r, "_endBeat"),
            })
            .collect();
        return Ok((json::num(o, "_songFrequency"), regions));
    }
    let regions = json::objects(o, "bpmData")
        .map(|r| AudioRegion {
            start_sample: json::num(r, "si"),
            end_sample: json::num(r, "ei"),
            start_beat: json::num(r, "sb"),
            end_beat: json::num(r, "eb"),
        })
        .collect();
    Ok((json::num(o, "songFrequency"), regions))
}

// ---------------------------------------------------------------- shared validation

/// Add a note if it is on the grid; unknown directions become dots.
#[allow(clippy::too_many_arguments)]
fn push_note(map: &mut Beatmap, skipped: &mut Skipped, beat: f64, lane: i64, layer: i64, hand: Hand, dir: i64, angle: f64) {
    if !on_grid(lane, layer) {
        skipped.add("notes outside the 4x3 grid");
        return;
    }
    map.notes.push(Note {
        beat,
        lane: lane as i32,
        layer: layer as i32,
        hand,
        direction: direction(dir, skipped),
        angle_offset: angle as f32,
    });
}

/// Add a bomb if it is on the grid.
fn push_bomb(map: &mut Beatmap, skipped: &mut Skipped, beat: f64, lane: i64, layer: i64) {
    if !on_grid(lane, layer) {
        skipped.add("bombs outside the 4x3 grid");
        return;
    }
    map.bombs.push(Bomb { beat, lane: lane as i32, layer: layer as i32 });
}

/// Add a wall unless it is a fake/effect or Mapping Extensions wall.
#[allow(clippy::too_many_arguments)]
fn push_wall(map: &mut Beatmap, skipped: &mut Skipped, beat: f64, duration: f64, lane: i64, layer: i64, width: i64, height: i64) {
    // Zero/negative sizes are "fake" walls some mappers use for effects; huge values are
    // Mapping Extensions precision walls. Neither is vanilla gameplay. Walls a few lanes off to
    // the sides are kept: vanilla draws them as scenery and they never reach the player.
    const SIDE_LANES: i64 = 12;
    let sane = duration > 0.0
        && width > 0
        && height > 0
        && (-SIDE_LANES..LANES as i64 + SIDE_LANES).contains(&lane)
        && (0..=LAYERS as i64 + 2).contains(&layer)
        && width <= LANES as i64 + 2 * SIDE_LANES
        && height <= 5;
    if !sane {
        skipped.add("walls with an unsupported size or position");
        return;
    }
    map.walls.push(Wall { beat, duration, lane: lane as i32, layer: layer as i32, width: width as i32, height: height as i32 });
}

/// Add an arc if both ends are on the grid and it runs forwards in time.
fn push_arc(map: &mut Beatmap, skipped: &mut Skipped, hand: Hand, head: ArcPoint, tail: ArcPoint, mid_anchor: i32) {
    if !on_grid(head.lane as i64, head.layer as i64) || !on_grid(tail.lane as i64, tail.layer as i64) {
        skipped.add("arcs outside the 4x3 grid");
        return;
    }
    if tail.beat < head.beat {
        skipped.add("arcs that end before they start");
        return;
    }
    map.arcs.push(Arc { hand, head, tail, mid_anchor });
}

/// Add a chain if both ends are on the grid, it has 2+ slices and runs forwards.
fn push_chain(map: &mut Beatmap, skipped: &mut Skipped, chain: Chain) {
    let ok = on_grid(chain.lane as i64, chain.layer as i64)
        && on_grid(chain.tail_lane as i64, chain.tail_layer as i64)
        && chain.slices >= 2
        && chain.tail_beat >= chain.beat;
    if !ok {
        skipped.add("malformed chains");
        return;
    }
    map.chains.push(chain);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Float equality within 1e-9.
    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn v2_beatmap() {
        let m = parse_beatmap(include_bytes!("../../fixtures/v2/ExpertStandard.dat"), "x", 120.0).unwrap();
        assert_eq!(m.schema, Schema::V2);
        assert_eq!(m.version, "2.6.0");
        // Notes come out sorted even though the file isn't.
        let beats: Vec<f64> = m.notes.iter().map(|n| n.beat).collect();
        assert_eq!(beats, vec![2.0, 3.0, 4.0, 5.0]);
        let n = m.notes[0];
        assert_eq!((n.lane, n.layer, n.hand, n.direction), (1, 0, Hand::Left, CutDirection::Down));
        assert_eq!(m.notes[1].hand, Hand::Right);
        assert_eq!(m.notes[1].direction, CutDirection::Any);
        // Mapping Extensions direction → treated as a dot.
        assert_eq!(m.notes[3].direction, CutDirection::Any);

        assert_eq!(m.bombs, vec![Bomb { beat: 6.0, lane: 2, layer: 1 }]);

        assert_eq!(m.walls.len(), 3);
        assert_eq!((m.walls[0].layer, m.walls[0].height, m.walls[0].width), (0, 5, 1));
        assert_eq!((m.walls[1].layer, m.walls[1].height, m.walls[1].width), (2, 3, 4));
        assert_eq!((m.walls[2].layer, m.walls[2].height), (1, 2)); // v2.6 custom height

        assert_eq!(m.arcs.len(), 1);
        assert_eq!(m.arcs[0].hand, Hand::Right);
        assert_eq!(m.arcs[0].tail.beat, 10.0);
        assert_eq!(m.arcs[0].mid_anchor, 1);

        // BPM change event at beat 8: 120 → 60.
        assert_eq!(m.bpm_changes, vec![BpmChange { beat: 8.0, bpm: 60.0 }]);
        assert!(close(m.timing.beat_to_seconds(10.0), 4.0 + 2.0));

        // Off-grid note, negative wall, and ME direction were reported.
        let w = m.warnings.join("; ");
        assert!(w.contains("1 notes outside the 4x3 grid"), "{w}");
        assert!(w.contains("1 walls with an unsupported"), "{w}");
        assert!(w.contains("1 unknown cut directions"), "{w}");
    }

    #[test]
    fn v3_beatmap() {
        let m = parse_beatmap(include_bytes!("../../fixtures/v3/ExpertPlusStandard.dat"), "x", 100.0).unwrap();
        assert_eq!(m.schema, Schema::V3);
        assert_eq!(m.notes.len(), 3);
        let n = m.notes[1];
        assert_eq!((n.beat, n.lane, n.layer, n.hand, n.direction, n.angle_offset), (2.5, 3, 2, Hand::Right, CutDirection::UpRight, 15.0));
        // Float-typed ints and missing keys are accepted.
        assert_eq!((m.notes[2].lane, m.notes[2].layer, m.notes[2].direction), (2, 0, CutDirection::Up));

        assert_eq!(m.bombs.len(), 1);
        assert_eq!(m.walls, vec![Wall { beat: 4.0, duration: 2.0, lane: 0, layer: 0, width: 2, height: 5 }]);

        assert_eq!(m.arcs.len(), 1);
        let a = m.arcs[0];
        assert_eq!((a.hand, a.head.beat, a.head.multiplier, a.tail.beat, a.tail.lane, a.tail.direction), (Hand::Left, 1.0, 1.0, 2.0, 2, CutDirection::Down));

        assert_eq!(m.chains.len(), 1);
        let c = m.chains[0];
        assert_eq!((c.hand, c.beat, c.tail_beat, c.tail_lane, c.tail_layer, c.slices, c.squish), (Hand::Right, 6.0, 6.25, 3, 0, 5, 0.8));

        // bpmEvents: b=0 overrides Info's 100 → 120, then 240 from beat 4.
        assert!(close(m.timing.beat_to_seconds(4.0), 2.0));
        assert!(close(m.timing.beat_to_seconds(8.0), 3.0));
        assert!(m.warnings.is_empty(), "{:?}", m.warnings);
    }

    #[test]
    fn v4_beatmap_and_audio_data() {
        let mut m = parse_beatmap(include_bytes!("../../fixtures/v4/ExpertPlusStandard.dat"), "x", 100.0).unwrap();
        assert_eq!(m.schema, Schema::V4);
        assert_eq!(m.notes.len(), 3);
        // `{}` data entry = all defaults: lane 0, layer 0, red, up.
        assert_eq!((m.notes[0].lane, m.notes[0].layer, m.notes[0].hand, m.notes[0].direction), (0, 0, Hand::Left, CutDirection::Up));
        assert_eq!((m.notes[1].lane, m.notes[1].layer, m.notes[1].hand, m.notes[1].direction), (3, 1, Hand::Right, CutDirection::DownRight));
        // Notes may share a data entry.
        assert_eq!(m.notes[2].beat, 3.0);
        assert_eq!(m.notes[2].lane, 3);

        assert_eq!(m.bombs, vec![Bomb { beat: 4.0, lane: 1, layer: 2 }]);
        assert_eq!(m.walls, vec![Wall { beat: 5.0, duration: 1.5, lane: 1, layer: 2, width: 2, height: 3 }]);

        let a = m.arcs[0];
        assert_eq!((a.hand, a.head.beat, a.tail.beat, a.head.lane, a.tail.lane, a.head.multiplier, a.tail.multiplier, a.mid_anchor), (Hand::Right, 2.0, 3.0, 3, 3, 1.0, 0.5, 2));

        let c = m.chains[0];
        assert_eq!((c.hand, c.beat, c.lane, c.direction, c.tail_beat, c.tail_lane, c.tail_layer, c.slices, c.squish), (Hand::Left, 1.0, 0, CutDirection::Up, 1.5, 0, 2, 4, 1.0));

        // Bad index → warning, not a crash.
        assert!(m.warnings.iter().any(|w| w.contains("missing data index")), "{:?}", m.warnings);

        let (freq, regions) = parse_audio_data(include_bytes!("../../fixtures/v4/BPMInfo.dat"), "BPMInfo.dat").unwrap();
        assert_eq!(freq, 44_100.0);
        assert_eq!(regions.len(), 2);
        m.timing = BpmMap::from_regions(100.0, freq, &regions);
        // Region 1: 0..441000 samples = 10 s for 20 beats (120 BPM).
        assert!(close(m.timing.beat_to_seconds(4.0), 2.0));
        assert!(close(m.timing.bpm_at(25.0), 60.0));
    }

    /// Shorthand for a `LightEffect::Light`.
    fn light(group: LightGroup, action: LightAction, color: LightColor, brightness: f32) -> LightEffect {
        LightEffect::Light { group, action, color, brightness }
    }

    #[test]
    fn v2_lighting() {
        let m = parse_beatmap(
            br#"{"_version":"2.2.0","_notes":[],"_events":[
                {"_time":4,"_type":1,"_value":5},
                {"_time":1,"_type":0,"_value":2,"_floatValue":0.5},
                {"_time":2,"_type":4,"_value":0},
                {"_time":3,"_type":3,"_value":12},
                {"_time":5,"_type":5,"_value":1},
                {"_time":6,"_type":8,"_value":0},
                {"_time":7,"_type":9,"_value":0},
                {"_time":8,"_type":12,"_value":3},
                {"_time":9,"_type":100,"_value":0,"_floatValue":140},
                {"_time":10,"_type":14,"_value":3},
                {"_time":11,"_type":2,"_value":42}]}"#,
            "x",
            120.0,
        )
        .unwrap();
        use LightAction::*;
        use LightColor::*;
        use LightGroup::*;
        let got: Vec<(f64, LightEffect)> = m.lights.iter().map(|e| (e.beat, e.effect)).collect();
        assert_eq!(
            got,
            vec![
                (1.0, light(BackLasers, Flash, Right, 0.5)),
                (2.0, light(CenterLights, Off, Right, 1.0)),
                (3.0, light(RightLasers, Transition, White, 1.0)),
                (4.0, light(RingLights, On, Left, 1.0)), // old maps: no float value = full
                (5.0, LightEffect::Boost(true)),
                (6.0, LightEffect::RingSpin),
                (7.0, LightEffect::RingZoom),
                (8.0, LightEffect::LaserSpeed { hand: Hand::Left, speed: 3.0 }),
            ]
        );
        // The BPM change still works; rotations and unknown values are left out.
        assert_eq!(m.bpm_changes, vec![BpmChange { beat: 9.0, bpm: 140.0 }]);
    }

    #[test]
    fn v3_lighting() {
        let m = parse_beatmap(
            br#"{"version":"3.3.0","colorNotes":[],
                "basicBeatmapEvents":[{"b":2,"et":2,"i":7,"f":0.8},{"b":1,"et":13,"i":5,"f":1}],
                "colorBoostBeatmapEvents":[{"b":3,"o":true},{"b":4,"o":false}]}"#,
            "x",
            120.0,
        )
        .unwrap();
        use LightAction::*;
        let got: Vec<(f64, LightEffect)> = m.lights.iter().map(|e| (e.beat, e.effect)).collect();
        assert_eq!(
            got,
            vec![
                (1.0, LightEffect::LaserSpeed { hand: Hand::Right, speed: 5.0 }),
                (2.0, light(LightGroup::LeftLasers, Fade, LightColor::Left, 0.8)),
                (3.0, LightEffect::Boost(true)),
                (4.0, LightEffect::Boost(false)),
            ]
        );
    }

    #[test]
    fn v4_lightshow() {
        let lights = parse_lightshow(include_bytes!("../../fixtures/v4/Lightshow.dat"), "Lightshow.dat").unwrap();
        let got: Vec<(f64, LightEffect)> = lights.iter().map(|e| (e.beat, e.effect)).collect();
        assert_eq!(
            got,
            vec![
                (1.0, light(LightGroup::LeftLasers, LightAction::Flash, LightColor::Left, 0.5)),
                // `{"i": 1}`: type 0 omitted, brightness missing = full.
                (2.0, light(LightGroup::BackLasers, LightAction::On, LightColor::Right, 1.0)),
                (2.5, LightEffect::Boost(true)),
                (3.0, LightEffect::LaserSpeed { hand: Hand::Left, speed: 4.0 }),
                // b=4 points at a missing data entry: skipped.
            ]
        );
    }

    #[test]
    fn extra_light_types() {
        let m = parse_beatmap(
            br#"{"_version":"2.2.0","_notes":[],"_events":[
                {"_time":1,"_type":6,"_value":1},{"_time":2,"_type":7,"_value":6},
                {"_time":3,"_type":10,"_value":2},{"_time":4,"_type":11,"_value":0},
                {"_time":5,"_type":16,"_value":1}]}"#,
            "x",
            120.0,
        )
        .unwrap();
        use LightGroup::*;
        let groups: Vec<(f64, LightGroup)> = m
            .lights
            .iter()
            .filter_map(|e| match e.effect {
                LightEffect::Light { group, .. } => Some((e.beat, group)),
                _ => None,
            })
            .collect();
        // 6/10 are the left extra lights, 7/11 the right; 16 (environment-specific) is left out.
        assert_eq!(groups, vec![(1.0, LeftExtra), (2.0, RightExtra), (3.0, LeftExtra), (4.0, RightExtra)]);
    }

    #[test]
    fn v4_njs_events() {
        let m = parse_beatmap(
            br#"{"version":"4.1.0","colorNotes":[],"colorNotesData":[],
                "njsEvents":[{"b":8,"i":1},{"b":2,"i":0},{"b":9,"i":5}],
                "njsEventData":[{"d":2.5},{"p":1,"e":3,"d":-1}]}"#,
            "x",
            120.0,
        )
        .unwrap();
        // Sorted by beat; omitted values are 0 (no extend, linear); a bad index is skipped.
        assert_eq!(
            m.njs_events,
            vec![
                NjsEvent { beat: 2.0, extend: false, easing: 0, delta: 2.5 },
                NjsEvent { beat: 8.0, extend: true, easing: 3, delta: -1.0 },
            ]
        );
        assert!(m.warnings.iter().any(|w| w.contains("missing data index")), "{:?}", m.warnings);
    }

    #[test]
    fn legacy_bpm_info() {
        let bytes = br#"{"_version":"2.0.0","_songSampleCount":882000,"_songFrequency":44100,
            "_regions":[{"_startSampleIndex":0,"_endSampleIndex":882000,"_startBeat":0,"_endBeat":40}]}"#;
        let (f, r) = parse_audio_data(bytes, "BPMInfo.dat").unwrap();
        assert_eq!(f, 44_100.0);
        assert_eq!(r[0].end_beat, 40.0);
    }

    #[test]
    fn version_detection_without_version_field() {
        let m = parse_beatmap(br#"{"_notes":[{"_time":1,"_lineIndex":0,"_lineLayer":0,"_type":1,"_cutDirection":1}]}"#, "x", 60.0).unwrap();
        assert_eq!(m.schema, Schema::V2);
        let m = parse_beatmap(br#"{"colorNotes":[{"b":1}]}"#, "x", 60.0).unwrap();
        assert_eq!(m.schema, Schema::V3);
        let m = parse_beatmap(br#"{"colorNotes":[{"b":1}],"colorNotesData":[{}]}"#, "x", 60.0).unwrap();
        assert_eq!(m.schema, Schema::V4);
        assert_eq!(m.notes.len(), 1);
        assert!(parse_beatmap(br#"{"foo":1}"#, "x", 60.0).is_err());
    }
}
