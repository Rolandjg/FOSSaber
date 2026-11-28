//! Left-handed mode (M6): mirror a chart left to right and hand every object to the other saber,
//! so the left hand does what the right hand did. Colours are swapped separately (settings).

use super::model::{Arc, ArcPoint, Beatmap, Chain, CutDirection, Hand, LightColor, LightEffect, LightGroup, LANES};

/// Mirror a lane index across the grid.
fn lane(l: i32) -> i32 {
    LANES - 1 - l
}

/// The other hand.
fn hand(h: Hand) -> Hand {
    match h {
        Hand::Left => Hand::Right,
        Hand::Right => Hand::Left,
    }
}

/// Mirror a cut direction left to right; up, down and dots stay.
pub fn direction(d: CutDirection) -> CutDirection {
    use CutDirection::*;
    match d {
        Left => Right,
        Right => Left,
        UpLeft => UpRight,
        UpRight => UpLeft,
        DownLeft => DownRight,
        DownRight => DownLeft,
        other => other,
    }
}

/// Mirror an arc end point.
fn point(p: ArcPoint) -> ArcPoint {
    ArcPoint { lane: lane(p.lane), direction: direction(p.direction), ..p }
}

impl Beatmap {
    /// The same chart, mirrored left to right with the hands swapped.
    pub fn mirrored(&self) -> Beatmap {
        let mut m = self.clone();
        for n in &mut m.notes {
            n.lane = lane(n.lane);
            n.hand = hand(n.hand);
            n.direction = direction(n.direction);
            n.angle_offset = -n.angle_offset;
        }
        for b in &mut m.bombs {
            b.lane = lane(b.lane);
        }
        for w in &mut m.walls {
            // The wall's left edge moves to where its right edge was.
            w.lane = LANES - w.lane - w.width;
        }
        for a in &mut m.arcs {
            *a = Arc {
                hand: hand(a.hand),
                head: point(a.head),
                tail: point(a.tail),
                // Clockwise turns counter-clockwise in a mirror.
                mid_anchor: match a.mid_anchor {
                    1 => 2,
                    2 => 1,
                    x => x,
                },
            };
        }
        for c in &mut m.chains {
            *c = Chain {
                hand: hand(c.hand),
                lane: lane(c.lane),
                tail_lane: lane(c.tail_lane),
                direction: direction(c.direction),
                ..*c
            };
        }
        // The lights swap sides and colours along with the notes (whose colours swap back in
        // the settings), so the show looks the same, mirrored.
        for e in &mut m.lights {
            e.effect = match e.effect {
                LightEffect::Light { group, action, color, brightness } => LightEffect::Light {
                    group: match group {
                        LightGroup::LeftLasers => LightGroup::RightLasers,
                        LightGroup::RightLasers => LightGroup::LeftLasers,
                        LightGroup::LeftExtra => LightGroup::RightExtra,
                        LightGroup::RightExtra => LightGroup::LeftExtra,
                        g => g,
                    },
                    action,
                    color: match color {
                        LightColor::Left => LightColor::Right,
                        LightColor::Right => LightColor::Left,
                        c => c,
                    },
                    brightness,
                },
                LightEffect::LaserSpeed { hand: h, speed } => LightEffect::LaserSpeed { hand: hand(h), speed },
                other => other,
            };
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::model::{Bomb, LightAction, LightEvent, Note, Schema, Wall};

    /// Test chart with one of every object kind.
    fn map() -> Beatmap {
        let mut m = Beatmap::empty(Schema::V3, "3.3.0".into(), 120.0);
        m.notes.push(Note { beat: 1.0, lane: 0, layer: 1, hand: Hand::Left, direction: CutDirection::UpLeft, angle_offset: 15.0 });
        m.bombs.push(Bomb { beat: 2.0, lane: 1, layer: 0 });
        m.walls.push(Wall { beat: 3.0, duration: 1.0, lane: 0, layer: 0, width: 1, height: 5 });
        m.walls.push(Wall { beat: 4.0, duration: 1.0, lane: 1, layer: 2, width: 2, height: 3 });
        m.arcs.push(Arc {
            hand: Hand::Right,
            head: ArcPoint { beat: 5.0, lane: 3, layer: 0, direction: CutDirection::Down, multiplier: 1.0 },
            tail: ArcPoint { beat: 6.0, lane: 2, layer: 2, direction: CutDirection::Right, multiplier: 1.0 },
            mid_anchor: 1,
        });
        m.lights.push(LightEvent {
            beat: 1.0,
            effect: LightEffect::Light { group: LightGroup::LeftLasers, action: LightAction::Flash, color: LightColor::Left, brightness: 1.0 },
        });
        m.lights.push(LightEvent { beat: 2.0, effect: LightEffect::LaserSpeed { hand: Hand::Right, speed: 3.0 } });
        m.chains.push(Chain {
            hand: Hand::Left,
            beat: 7.0,
            lane: 1,
            layer: 0,
            direction: CutDirection::DownLeft,
            tail_beat: 7.25,
            tail_lane: 0,
            tail_layer: 1,
            slices: 4,
            squish: 1.0,
        });
        m
    }

    #[test]
    fn mirrors_every_object() {
        let m = map().mirrored();
        let n = m.notes[0];
        assert_eq!((n.lane, n.hand, n.direction, n.angle_offset), (3, Hand::Right, CutDirection::UpRight, -15.0));
        assert_eq!(m.bombs[0].lane, 2);
        assert_eq!((m.walls[0].lane, m.walls[0].width), (3, 1));
        assert_eq!((m.walls[1].lane, m.walls[1].width), (1, 2), "a centred wall stays put");
        let a = m.arcs[0];
        assert_eq!((a.hand, a.head.lane, a.tail.lane, a.tail.direction, a.mid_anchor), (Hand::Left, 0, 1, CutDirection::Left, 2));
        let c = m.chains[0];
        assert_eq!((c.hand, c.lane, c.tail_lane, c.direction), (Hand::Right, 2, 3, CutDirection::DownRight));
        assert_eq!(
            m.lights[0].effect,
            LightEffect::Light { group: LightGroup::RightLasers, action: LightAction::Flash, color: LightColor::Right, brightness: 1.0 }
        );
        assert_eq!(m.lights[1].effect, LightEffect::LaserSpeed { hand: Hand::Left, speed: 3.0 });
    }

    #[test]
    fn mirroring_twice_is_the_identity() {
        assert_eq!(map().mirrored().mirrored(), map());
    }
}
