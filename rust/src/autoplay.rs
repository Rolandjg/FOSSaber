//! Desktop test bot (`-- --demo` without a headset): swings each saber through its notes in the
//! arrow's direction, right on the beat. It drives the hands *before* the sabers record their
//! history, so the real cut detection and swing rating judge its swings exactly like a player's.
//!
//! Each swing turns the blade like a wrist and arm would: wound up behind the swing, through
//! straight ahead at the hit, and on into a follow-through, while the part of the blade that
//! meets the note moves in a straight line across it.
//!
//! Between swings it holds still rather than move its blade into a bomb's way.
//! It also moves a stand-in head (the desktop camera watches from behind, so it can't be the
//! head): it leans or ducks out of the way of the walls coming up and stands up again after.
//! A chain is one swing through the head that carries on past its last link.

use godot::classes::{INode, Node};
use godot::prelude::*;

use crate::maps::model::Hand;
use crate::note_field::{NoteField, SwingTarget};

/// Swing length on each side of the note (m).
const AMPLITUDE: f32 = 0.5;
/// Longest time spent on one swing, each side of the hit (s).
const MAX_HALF_SWING: f64 = 0.14;
const MIN_HALF_SWING: f64 = 0.04;
/// How quickly the hand moves to the start of its next swing (1/s).
const APPROACH_RATE: f32 = 22.0;
/// The hand sits this far behind the hit plane, so the middle of the blade meets the note.
const HAND_BEHIND_HIT: f32 = 0.45;
const REST: [Vector3; 2] = [Vector3::new(-0.35, 1.1, -0.2), Vector3::new(0.35, 1.1, -0.2)];
/// Blade rotation before and after the hit (the full-score angles are 100° and 60°).
const WIND_UP_DEG: f32 = 115.0;
const FOLLOW_DEG: f32 = 70.0;
/// Where the stand-in head is when nothing is in the way (field space).
pub const HEAD_STAND: Vector3 = Vector3::new(0.0, 1.7, 0.0);
/// Ways out of a wall's path, nearest first: lean left/right, duck, duck and lean, lean far.
const DODGES: [Vector2; 8] = [
    Vector2::new(0.0, 0.0),
    Vector2::new(-0.5, 0.0),
    Vector2::new(0.5, 0.0),
    Vector2::new(0.0, -0.65),
    Vector2::new(-0.5, -0.65),
    Vector2::new(0.5, -0.65),
    Vector2::new(-0.95, 0.0),
    Vector2::new(0.95, 0.0),
];
/// The head gets out of the way of walls due within this many seconds.
const DODGE_AHEAD: f64 = 0.35;
const HEAD_RATE: f32 = 10.0;
/// The blade runs from this far to this far in front of the hand (the `Saber` defaults).
const BLADE: (f32, f32) = (0.07, 1.07);
/// Look this far ahead (s) and keep this much room (m) when steering clear of bombs.
const BOMB_AHEAD: f64 = 0.12;
const BOMB_MARGIN: f32 = 0.08;

#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct AutoPlayer {
    field: Option<Gd<NoteField>>,
    current: [Option<SwingTarget>; 2],
    position: [Vector3; 2],
    orientation: [Quaternion; 2],
    head: Option<Gd<Node3D>>,
    head_goal: Vector3,
    head_pos: Vector3,
    /// Stand still: the head doesn't dodge walls (to check that wall hits count).
    no_dodge: bool,
    base: Base<Node>,
}

#[godot_api]
impl INode for AutoPlayer {
    /// Starts at rest pose, ahead of the sabers in process order.
    fn ready(&mut self) {
        // Before the sabers (priority 0) sample their blades.
        self.base_mut().set_process_priority(-10);
        self.position = REST;
        self.orientation = [Quaternion::IDENTITY; 2];
        self.head_goal = HEAD_STAND;
        self.head_pos = HEAD_STAND;
    }

    /// Moves the sabers toward the upcoming notes and the head out of walls (unless `no_dodge`).
    fn process(&mut self, delta: f64) {
        let Some(field) = self.field.clone() else { return };
        let to_world = field.get_global_transform();
        let field = field.bind();
        let t = field.song_time();
        let running = field.is_running();
        if running && !self.no_dodge {
            self.dodge(&field, t, delta as f32);
        }
        if let Some(head) = self.head.as_mut() {
            head.set_global_position(to_world * self.head_pos);
        }
        for (side, hand) in [Hand::Left, Hand::Right].into_iter().enumerate() {
            let Some(mut node) = field.hand_node(hand) else { continue };
            if !running {
                continue;
            }
            let half_swing = |s: &SwingTarget| (s.next_gap * 0.45).clamp(MIN_HALF_SWING, MAX_HALF_SWING);
            // Finish the swing in progress before picking the next note.
            if self.current[side].is_some_and(|s| t > s.hit_time + half_swing(&s)) {
                self.current[side] = None;
            }
            if self.current[side].is_none() {
                self.current[side] = field.autoplay_target(hand, t, MAX_HALF_SWING);
            }

            let target = match self.current[side] {
                Some(s) => {
                    let w = half_swing(&s);
                    let u = ((t - s.hit_time) / w) as f32;
                    if u >= -1.0 {
                        // Mid-swing: follow the arc exactly so the speed is right.
                        (self.position[side], self.orientation[side]) = swing_pose(&s, u.min(1.0));
                        None
                    } else {
                        Some(swing_pose(&s, -1.0))
                    }
                }
                None => Some((REST[side], Quaternion::IDENTITY)),
            };
            if let Some((goal, rot)) = target {
                let k = 1.0 - (-APPROACH_RATE * delta as f32).exp();
                let next = (self.position[side].lerp(goal, k), self.orientation[side].slerp(rot, k).normalized());
                let in_danger = |(p, q): (Vector3, Quaternion)| {
                    let dir = q * Vector3::FORWARD;
                    field.bomb_near(p + dir * BLADE.0, p + dir * BLADE.1, t, t + BOMB_AHEAD, BOMB_MARGIN)
                };
                // Wait for the bomb to pass, unless standing still doesn't help either.
                if !in_danger(next) || in_danger((self.position[side], self.orientation[side])) {
                    (self.position[side], self.orientation[side]) = next;
                }
            }
            let basis = Basis::from_quaternion(self.orientation[side]);
            node.set_global_transform(to_world * Transform3D::new(basis, self.position[side]));
        }
    }
}

/// Hand pose `u` of the way through a swing (-1 = wound up, 0 = hit, 1 = follow-through end).
/// The blade points straight ahead (-Z) at the hit and turns toward the swing direction.
fn swing_pose(s: &SwingTarget, u: f32) -> (Vector3, Quaternion) {
    let dir = Vector3::new(s.direction.x, s.direction.y, 0.0);
    let deg = if u < 0.0 { u * WIND_UP_DEG } else { u * FOLLOW_DEG };
    let axis = Vector3::FORWARD.cross(dir).try_normalized().unwrap_or(Vector3::RIGHT);
    let rot = Quaternion::from_axis_angle(axis, deg.to_radians());
    let blade = rot * Vector3::FORWARD;
    // The blade point that meets the note moves straight across it.
    let contact = s.position + dir * ((AMPLITUDE + s.spread) * u);
    (contact - blade * HAND_BEHIND_HIT, rot)
}

impl AutoPlayer {
    /// The note field to play.
    pub fn set_field(&mut self, field: Gd<NoteField>) {
        self.field = Some(field);
    }

    /// Stand still instead of dodging walls.
    pub fn set_no_dodge(&mut self, on: bool) {
        self.no_dodge = on;
    }

    /// The node to move as the player's head.
    pub fn set_head(&mut self, head: Gd<Node3D>) {
        self.head = Some(head);
    }

    /// Keep the current spot while it stays clear; otherwise take the nearest clear one.
    fn dodge(&mut self, field: &NoteField, t: f64, delta: f32) {
        let clear = |p: Vector3| !field.wall_covers(p, t, t + DODGE_AHEAD);
        let spots = DODGES.iter().map(|d| HEAD_STAND + Vector3::new(d.x, d.y, 0.0));
        let goal = spots.clone().next().filter(|&p| clear(p)).or_else(|| {
            Some(self.head_goal).filter(|&p| clear(p)).or_else(|| spots.clone().find(|&p| clear(p)))
        });
        if let Some(goal) = goal {
            self.head_goal = goal;
        }
        let k = 1.0 - (-HEAD_RATE * delta).exp();
        self.head_pos = self.head_pos.lerp(self.head_goal, k);
    }
}
