//! Info.dat: v2 (`_songName`, `_difficultyBeatmapSets`, ...) and v4 (`song`, `audio`, `difficultyBeatmaps`).

use super::json::{self, Obj};
use super::model::{Difficulty, DifficultyInfo, MapColors, MapInfo, MapRgb};
use super::MapError;

/// Parse Info.dat (v2 or v4); v3 maps still use the v2 Info.dat layout.
pub fn parse_info(bytes: &[u8], file: &str) -> Result<MapInfo, MapError> {
    let value = json::parse(bytes, file)?;
    let o = json::root(&value, file)?;
    let info = if let Some(v) = json::string_opt(o, "version").filter(|v| v.starts_with('4')) {
        parse_v4(o, v)
    } else if o.contains_key("_songName") || o.contains_key("_difficultyBeatmapSets") {
        parse_v2(o)
    } else if o.contains_key("difficultyBeatmaps") {
        parse_v4(o, json::string(o, "version"))
    } else {
        return Err(MapError::Format { file: file.to_string(), message: "unrecognised Info.dat layout".into() });
    };
    if info.song_file.is_empty() {
        return Err(MapError::Format { file: file.to_string(), message: "no song file listed".into() });
    }
    Ok(info)
}

/// Requirements live in the difficulty's custom data: `_requirements` (v2) or `requirements` (v4 tools).
fn requirements(custom: Option<&Obj>) -> Vec<String> {
    let Some(c) = custom else { return Vec::new() };
    let mut r = json::strings(c, "_requirements");
    r.extend(json::strings(c, "requirements"));
    r.dedup();
    r
}

/// Custom difficulty label from `_customData` (v2 or v4 key).
fn label(custom: Option<&Obj>) -> Option<String> {
    let c = custom?;
    json::string_opt(c, "_difficultyLabel").or_else(|| json::string_opt(c, "difficultyLabel"))
}

/// A colour written as `{r, g, b}` (0..1, v2 and SongCore).
fn rgb_object(o: Option<&Obj>) -> Option<MapRgb> {
    let o = o?;
    let c = [json::num_opt(o, "r")?, json::num_opt(o, "g")?, json::num_opt(o, "b")?];
    Some(c.map(|v| v.clamp(0.0, 1.0) as f32))
}

/// A colour written as hex `RRGGBB` or `RRGGBBAA` (v4), with or without a leading `#`.
fn rgb_hex(s: Option<String>) -> Option<MapRgb> {
    let s = s?;
    let s = s.trim().trim_start_matches('#');
    if s.len() < 6 || !s.is_char_boundary(6) {
        return None;
    }
    let channel = |k: usize| u8::from_str_radix(&s[k..k + 2], 16).ok().map(|v| v as f32 / 255.0);
    Some([channel(0)?, channel(2)?, channel(4)?])
}

/// One Info.dat colour scheme (saber, light and boost colours), as far as it overrides them:
/// `useOverride` covers both; v4 can also switch notes (`overrideNotes`) and lights
/// (`overrideLights`) on their own. `scheme` holds the colour keys; `color` reads one of them in
/// the file's notation.
fn color_scheme(entry: &Obj, scheme: &Obj, color: impl Fn(&Obj, &str) -> Option<MapRgb>) -> Option<MapColors> {
    let all = json::bool_opt(entry, "useOverride").unwrap_or(false);
    let notes = json::bool_opt(entry, "overrideNotes").unwrap_or(all);
    let lights = json::bool_opt(entry, "overrideLights").unwrap_or(all);
    if !notes && !lights {
        return None;
    }
    // Both colours of a pair, or neither if this part isn't overridden.
    let pair = |on: bool, a: &str, b: &str| if on { [color(scheme, a), color(scheme, b)] } else { [None, None] };
    Some(MapColors {
        sabers: pair(notes, "saberAColor", "saberBColor"),
        lights: pair(lights, "environmentColor0", "environmentColor1"),
        lights_boost: pair(lights, "environmentColor0Boost", "environmentColor1Boost"),
    })
}

/// SongCore's per-difficulty custom colours (`_colorLeft`, `_envColorLeft`, ...; the v4 tools
/// write the same names without the underscore).
fn custom_colors(custom: Option<&Obj>) -> MapColors {
    let Some(c) = custom else { return MapColors::default() };
    let get = |name: &str| rgb_object(json::object(c, &format!("_{name}"))).or_else(|| rgb_object(json::object(c, name)));
    MapColors {
        sabers: [get("colorLeft"), get("colorRight")],
        lights: [get("envColorLeft"), get("envColorRight")],
        lights_boost: [get("envColorLeftBoost"), get("envColorRightBoost")],
    }
}

/// The scheme a difficulty points at (`idx`, -1 or missing = none), then its custom colours on top.
fn difficulty_colors(schemes: &[Option<MapColors>], idx: Option<i64>, custom: Option<&Obj>) -> MapColors {
    let scheme = idx.and_then(|i| usize::try_from(i).ok()).and_then(|i| schemes.get(i).copied().flatten());
    scheme.unwrap_or_default().overlay(custom_colors(custom))
}

/// v2/v3 Info.dat: one mapper, difficulties grouped by characteristic.
fn parse_v2(o: &Obj) -> MapInfo {
    let mapper = json::string(o, "_levelAuthorName");
    let schemes: Vec<Option<MapColors>> = json::objects(o, "_colorSchemes")
        .map(|e| color_scheme(e, json::object(e, "colorScheme")?, |s, k| rgb_object(json::object(s, k))))
        .collect();
    let mut difficulties = Vec::new();
    for set in json::objects(o, "_difficultyBeatmapSets") {
        let characteristic = json::string(set, "_beatmapCharacteristicName");
        for d in json::objects(set, "_difficultyBeatmaps") {
            let difficulty = Difficulty::parse(&json::string(d, "_difficulty"))
                .or_else(|| Difficulty::from_rank(json::int(d, "_difficultyRank")));
            let (Some(difficulty), Some(file)) = (difficulty, json::string_opt(d, "_beatmapFilename")) else {
                continue;
            };
            let custom = json::object(d, "_customData");
            difficulties.push(DifficultyInfo {
                characteristic: characteristic.clone(),
                difficulty,
                beatmap_file: file,
                lightshow_file: None,
                njs: json::num(d, "_noteJumpMovementSpeed"),
                offset: json::num(d, "_noteJumpStartBeatOffset"),
                label: label(custom),
                requirements: requirements(custom),
                mappers: vec![mapper.clone()],
                colors: difficulty_colors(&schemes, json::int_opt(d, "_beatmapColorSchemeIdx"), custom),
            });
        }
    }
    MapInfo {
        version: json::string(o, "_version"),
        song_name: json::string(o, "_songName"),
        song_sub_name: json::string(o, "_songSubName"),
        song_author: json::string(o, "_songAuthorName"),
        mapper,
        bpm: json::num(o, "_beatsPerMinute"),
        song_file: json::string(o, "_songFilename"),
        cover_file: json::string_opt(o, "_coverImageFilename").filter(|s| !s.is_empty()),
        audio_data_file: None,
        preview_start: json::num(o, "_previewStartTime"),
        preview_duration: json::num(o, "_previewDuration"),
        environment: json::string(o, "_environmentName"),
        song_time_offset: json::num(o, "_songTimeOffset"),
        lufs: None,
        difficulties,
    }
}

/// v4 Info.dat: `song`/`audio` objects, per-difficulty mappers and lightshow files.
fn parse_v4(o: &Obj, version: String) -> MapInfo {
    let empty = Obj::new();
    let song = json::object(o, "song").unwrap_or(&empty);
    let audio = json::object(o, "audio").unwrap_or(&empty);
    let environments = json::strings(o, "environmentNames");
    let schemes: Vec<Option<MapColors>> =
        json::objects(o, "colorSchemes").map(|e| color_scheme(e, e, |s, k| rgb_hex(json::string_opt(s, k)))).collect();

    let mut difficulties = Vec::new();
    let mut all_mappers: Vec<String> = Vec::new();
    for d in json::objects(o, "difficultyBeatmaps") {
        let (Some(difficulty), Some(file)) =
            (Difficulty::parse(&json::string(d, "difficulty")), json::string_opt(d, "beatmapDataFilename"))
        else {
            continue;
        };
        let mappers = json::object(d, "beatmapAuthors").map(|a| json::strings(a, "mappers")).unwrap_or_default();
        for m in &mappers {
            if !all_mappers.contains(m) {
                all_mappers.push(m.clone());
            }
        }
        let custom = json::object(d, "customData");
        difficulties.push(DifficultyInfo {
            characteristic: json::string(d, "characteristic"),
            difficulty,
            beatmap_file: file,
            lightshow_file: json::string_opt(d, "lightshowDataFilename").filter(|s| !s.is_empty()),
            njs: json::num(d, "noteJumpMovementSpeed"),
            offset: json::num(d, "noteJumpStartBeatOffset"),
            label: label(custom),
            requirements: requirements(custom),
            mappers,
            colors: difficulty_colors(&schemes, json::int_opt(d, "beatmapColorSchemeIdx"), custom),
        });
    }
    MapInfo {
        version,
        song_name: json::string(song, "title"),
        song_sub_name: json::string(song, "subTitle"),
        song_author: json::string(song, "author"),
        mapper: all_mappers.join(", "),
        bpm: json::num(audio, "bpm"),
        song_file: json::string(audio, "songFilename"),
        cover_file: json::string_opt(o, "coverImageFilename").filter(|s| !s.is_empty()),
        audio_data_file: json::string_opt(audio, "audioDataFilename").filter(|s| !s.is_empty()),
        preview_start: json::num(audio, "previewStartTime"),
        preview_duration: json::num(audio, "previewDuration"),
        environment: environments.into_iter().next().unwrap_or_default(),
        song_time_offset: 0.0,
        lufs: json::num_opt(audio, "lufs").filter(|l| l.is_finite() && *l < 0.0),
        difficulties,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v2_info() {
        let info = parse_info(include_bytes!("../../fixtures/v2/Info.dat"), "Info.dat").unwrap();
        assert_eq!(info.version, "2.1.0");
        assert_eq!(info.song_name, "Fixture Song");
        assert_eq!(info.title(), "Fixture Song (Test Mix)");
        assert_eq!(info.song_author, "Nobody");
        assert_eq!(info.mapper, "Tester");
        assert_eq!(info.bpm, 120.0);
        assert_eq!(info.song_file, "song.egg");
        assert_eq!(info.cover_file.as_deref(), Some("cover.png"));
        assert_eq!(info.difficulties.len(), 4);

        let easy = &info.difficulties[0];
        assert_eq!(easy.difficulty, Difficulty::Easy);
        assert_eq!(easy.beatmap_file, "EasyStandard.dat");
        assert_eq!(easy.njs, 10.0);
        assert_eq!(easy.label.as_deref(), Some("Chill"));
        assert!(easy.is_playable());

        // Difficulty name missing → falls back to the rank.
        assert_eq!(info.difficulties[1].difficulty, Difficulty::Expert);
        // Needs a mod we don't support.
        let modded = &info.difficulties[2];
        assert_eq!(modded.requirements, vec!["Noodle Extensions".to_string()]);
        assert!(!modded.is_playable());
        // 360° isn't playable yet.
        assert!(!info.difficulties[3].is_playable());

        assert_eq!(info.default_difficulty().unwrap().difficulty, Difficulty::Expert);
    }

    #[test]
    fn v4_info() {
        let info = parse_info(include_bytes!("../../fixtures/v4/Info.dat"), "Info.dat").unwrap();
        assert_eq!(info.version, "4.0.1");
        assert_eq!(info.song_name, "Fixture Four");
        assert_eq!(info.song_author, "Nobody");
        assert_eq!(info.mapper, "Alice, Bob");
        assert_eq!(info.bpm, 100.0);
        assert_eq!(info.song_file, "song.ogg");
        assert_eq!(info.audio_data_file.as_deref(), Some("BPMInfo.dat"));
        assert_eq!(info.cover_file.as_deref(), Some("cover.jpg"));
        assert_eq!(info.environment, "WeaveEnvironment");
        assert_eq!(info.difficulties.len(), 2);
        assert_eq!(info.difficulties[1].difficulty, Difficulty::ExpertPlus);
        assert_eq!(info.difficulties[1].njs, 18.0);
        assert_eq!(info.difficulties[1].offset, -0.5);
        assert_eq!(info.default_difficulty().unwrap().difficulty, Difficulty::ExpertPlus);
    }

    #[test]
    fn v2_colour_schemes_custom_colours_and_offset() {
        let info = parse_info(
            br#"{"_version":"2.1.0","_songName":"C","_songFilename":"c.egg","_beatsPerMinute":120,"_songTimeOffset":0.25,
              "_colorSchemes":[
                {"useOverride":false,"colorScheme":{"saberAColor":{"r":0,"g":0,"b":0}}},
                {"useOverride":true,"colorScheme":{
                  "saberAColor":{"r":1,"g":0,"b":0,"a":1},"saberBColor":{"r":0,"g":0,"b":1,"a":1},
                  "environmentColor0":{"r":0.5,"g":0,"b":0},"environmentColor1":{"r":0,"g":0,"b":0.5},
                  "environmentColor0Boost":{"r":1,"g":1,"b":0},"environmentColor1Boost":{"r":0,"g":1,"b":1}}}],
              "_difficultyBeatmapSets":[{"_beatmapCharacteristicName":"Standard","_difficultyBeatmaps":[
                {"_difficulty":"Easy","_beatmapFilename":"E.dat","_beatmapColorSchemeIdx":1},
                {"_difficulty":"Hard","_beatmapFilename":"H.dat","_beatmapColorSchemeIdx":0},
                {"_difficulty":"Expert","_beatmapFilename":"X.dat","_beatmapColorSchemeIdx":1,
                 "_customData":{"_colorLeft":{"r":0,"g":1,"b":0},"_envColorRightBoost":{"r":2,"g":0.2,"b":0.2}}}]}]}"#,
            "Info.dat",
        )
        .unwrap();
        assert_eq!(info.audio_offset(), 0.25);
        assert_eq!(info.loudness_gain_db(), 0.0);
        let [easy, hard, expert] = [&info.difficulties[0], &info.difficulties[1], &info.difficulties[2]];
        assert_eq!(easy.colors.sabers, [Some([1.0, 0.0, 0.0]), Some([0.0, 0.0, 1.0])]);
        assert_eq!(easy.colors.lights, [Some([0.5, 0.0, 0.0]), Some([0.0, 0.0, 0.5])]);
        assert_eq!(easy.colors.lights_boost[0], Some([1.0, 1.0, 0.0]));
        // A scheme without useOverride counts for nothing.
        assert!(hard.colors.is_empty());
        // SongCore custom colours go on top of the scheme (and are clamped to 0..1).
        assert_eq!(expert.colors.sabers, [Some([0.0, 1.0, 0.0]), Some([0.0, 0.0, 1.0])]);
        assert_eq!(expert.colors.lights_boost[1], Some([1.0, 0.2, 0.2]));
        // Left-handed play swaps the sides.
        assert_eq!(expert.colors.swapped().sabers, [Some([0.0, 0.0, 1.0]), Some([0.0, 1.0, 0.0])]);
    }

    #[test]
    fn v4_colour_schemes_and_loudness() {
        let info = parse_info(
            br##"{"version":"4.0.1","song":{"title":"F"},"audio":{"songFilename":"s.ogg","bpm":100,"lufs":-6.0},
              "colorSchemes":[{"useOverride":true,"colorSchemeName":"Weave","saberAColor":"C81414FF","saberBColor":"#288ED2",
                "environmentColor0":"D91616FF","environmentColor1":"30ACFFFF","environmentColor0Boost":"zz","environmentColor1Boost":"00FFA5FF"},
                {"overrideNotes":false,"overrideLights":true,"saberAColor":"FFFFFFFF","environmentColor0":"FF0000FF"}],
              "difficultyBeatmaps":[
                {"characteristic":"Standard","difficulty":"Expert","beatmapDataFilename":"X.dat","beatmapColorSchemeIdx":0},
                {"characteristic":"Standard","difficulty":"Hard","beatmapDataFilename":"H.dat","beatmapColorSchemeIdx":1},
                {"characteristic":"Standard","difficulty":"Easy","beatmapDataFilename":"E.dat","beatmapColorSchemeIdx":-1}]}"##,
            "Info.dat",
        )
        .unwrap();
        // -6 LUFS is 4 dB louder than the reference: turned down 4 dB.
        assert!((info.loudness_gain_db() + 4.0).abs() < 1e-6);
        let c = info.difficulties[0].colors;
        let near = |a: Option<MapRgb>, b: [f32; 3]| a.is_some_and(|a| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3));
        assert!(near(c.sabers[0], [200.0 / 255.0, 20.0 / 255.0, 20.0 / 255.0]));
        assert!(near(c.sabers[1], [0x28 as f32 / 255.0, 0x8E as f32 / 255.0, 0xD2 as f32 / 255.0]));
        assert_eq!(c.lights_boost[0], None); // unreadable hex
        // Lights only: the saber colours stay the player's.
        let c = info.difficulties[1].colors;
        assert_eq!(c.sabers, [None, None]);
        assert_eq!(c.lights[0], Some([1.0, 0.0, 0.0]));
        assert!(info.difficulties[2].colors.is_empty());
    }

    #[test]
    fn bom_and_garbage() {
        let mut bytes = b"\xEF\xBB\xBF".to_vec();
        bytes.extend_from_slice(br#"{"_version":"2.0.0","_songName":"A","_songFilename":"a.egg","_beatsPerMinute":"95"}"#);
        let info = parse_info(&bytes, "Info.dat").unwrap();
        assert_eq!(info.bpm, 95.0);
        assert!(info.difficulties.is_empty());

        assert!(matches!(parse_info(b"not json", "Info.dat"), Err(MapError::Json { .. })));
        assert!(matches!(parse_info(b"[1,2]", "Info.dat"), Err(MapError::Format { .. })));
        assert!(matches!(parse_info(br#"{"_songName":"x"}"#, "Info.dat"), Err(MapError::Format { .. })));
    }
}
