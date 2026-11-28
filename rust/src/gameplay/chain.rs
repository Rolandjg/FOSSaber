//! Chains ("burst sliders"): a head note followed by links that are cut in the same swing.
//!
//! The links sit on a quadratic Bézier from the head to the tail whose control point is half the
//! head-to-tail distance out along the head's cut direction, so the chain leaves the head the way
//! the arrow points and bends toward the tail. Link `i` of `slices - 1` sits at
//! `t = i / (slices - 1) · squish` along the curve, and its beat is interpolated the same way.
//! Each link turns to face along the curve.
//!
//! In v3 maps the head is also an ordinary colour note at the same beat and cell; [`match_heads`]
//! finds it so it scores as a chain head (no follow-through) instead of as a second note.

use godot::builtin::Vector2;

use super::grid::{lane_x, layer_y, note_roll};
use crate::maps::model::{Chain, Note};

/// One link of a chain, in field space on the hit plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinkSpec {
    pub beat: f64,
    pub x: f32,
    pub y: f32,
    /// Rotation about +Z that points the link's local +Y along the chain.
    pub roll: f32,
}

/// Head, control point and tail of the chain's curve (x right, y up, metres).
fn control_points(c: &Chain) -> (Vector2, Vector2, Vector2) {
    let p0 = Vector2::new(lane_x(c.lane), layer_y(c.layer));
    let p2 = Vector2::new(lane_x(c.tail_lane), layer_y(c.tail_layer));
    let reach = (p2 - p0).length() * 0.5;
    let p1 = match c.direction.vector() {
        Some((x, y)) => p0 + Vector2::new(x, y) * reach,
        None => p0.lerp(p2, 0.5),
    };
    (p0, p1, p2)
}

/// The links after the head, in order.
pub fn chain_links(c: &Chain) -> Vec<LinkSpec> {
    let (p0, p1, p2) = control_points(c);
    let head_roll = note_roll(c.direction, 0.0);
    let n = c.slices.max(2) - 1;
    (1..=n)
        .map(|i| {
            let t = i as f32 / n as f32 * c.squish.clamp(0.0, 1.0);
            let s = 1.0 - t;
            // Quadratic Bézier point and its derivative.
            let p = p0 * (s * s) + p1 * (2.0 * s * t) + p2 * (t * t);
            let tangent = (p1 - p0) * (2.0 * s) + (p2 - p1) * (2.0 * t);
            // Roll that turns local +Y onto the tangent; fall back to the head's on a degenerate curve.
            let roll = if tangent.length_squared() > 1e-8 { (-tangent.x).atan2(tangent.y) } else { head_roll };
            let beat = c.beat + (c.tail_beat - c.beat) * t as f64;
            LinkSpec { beat, x: p.x, y: p.y, roll }
        })
        .collect()
}

/// Furthest any link lies from the head (m): how far past the head a swing has to carry.
pub fn chain_reach(c: &Chain) -> f32 {
    let head = Vector2::new(lane_x(c.lane), layer_y(c.layer));
    let distances = chain_links(c).into_iter().map(|l| (Vector2::new(l.x, l.y) - head).length());
    distances.fold(0.0, f32::max)
}

/// For each chain, the index of the colour note that is its head (same beat, cell and colour),
/// if the map has one. `notes` must be sorted by beat. A note heads at most one chain.
pub fn match_heads(notes: &[Note], chains: &[Chain]) -> Vec<Option<usize>> {
    const EPS: f64 = 1e-3;
    let mut used = vec![false; notes.len()];
    let mut heads = Vec::with_capacity(chains.len());
    for c in chains {
        // Scan only the notes within EPS of the chain's beat.
        let start = notes.partition_point(|n| n.beat < c.beat - EPS);
        let mut found = None;
        for (i, n) in notes.iter().enumerate().skip(start) {
            if n.beat > c.beat + EPS {
                break;
            }
            let same_cell = n.lane == c.lane && n.layer == c.layer && n.hand == c.hand;
            if !used[i] && same_cell {
                found = Some(i);
                break;
            }
        }
        if let Some(i) = found {
            used[i] = true;
        }
        heads.push(found);
    }
    heads
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::model::{CutDirection, Hand};

    /// Left-hand chain at beat 10 to 10.5 with five slices.
    fn chain(direction: CutDirection, lane: i32, layer: i32, tail_lane: i32, tail_layer: i32) -> Chain {
        Chain {
            hand: Hand::Left,
            beat: 10.0,
            lane,
            layer,
            direction,
            tail_beat: 10.5,
            tail_lane,
            tail_layer,
            slices: 5,
            squish: 1.0,
        }
    }

    #[test]
    fn straight_chain_runs_head_to_tail() {
        let c = chain(CutDirection::Down, 1, 2, 1, 0);
        let links = chain_links(&c);
        assert_eq!(links.len(), 4);
        let last = links.last().unwrap();
        assert!((last.x - lane_x(1)).abs() < 1e-5 && (last.y - layer_y(0)).abs() < 1e-5);
        assert!((last.beat - 10.5).abs() < 1e-9);
        for (a, b) in links.iter().zip(&links[1..]) {
            assert!(b.y < a.y && b.beat > a.beat, "links go down and later");
        }
        // All along the chain the links face down, like the head.
        for l in &links {
            assert!((l.roll - note_roll(CutDirection::Down, 0.0)).abs() < 1e-4, "{l:?}");
        }
        assert!((chain_reach(&c) - (layer_y(2) - layer_y(0))).abs() < 1e-5);
    }

    #[test]
    fn curved_chain_leaves_along_the_arrow() {
        // Head points right, tail is straight down: the first link is pulled right of the
        // head-tail line, and the links turn from right toward down.
        let c = chain(CutDirection::Right, 0, 2, 0, 0);
        let links = chain_links(&c);
        assert!(links[0].x > lane_x(0) + 0.05, "{:?}", links[0]);
        let (x0, y0) = crate::gameplay::grid::roll_to_direction(links[0].roll);
        let (x3, y3) = crate::gameplay::grid::roll_to_direction(links[3].roll);
        assert!(x0 > 0.0 && y3 < y0 && x3 < x0, "{links:?}");
    }

    #[test]
    fn squish_shortens_the_chain() {
        let mut c = chain(CutDirection::Down, 1, 2, 1, 0);
        c.squish = 0.5;
        let last = *chain_links(&c).last().unwrap();
        assert!((last.beat - 10.25).abs() < 1e-9);
        assert!(last.y > layer_y(0) + 0.2);
    }

    #[test]
    fn heads_match_their_notes_once() {
        let note = |beat, lane, layer, hand| Note { beat, lane, layer, hand, direction: CutDirection::Down, angle_offset: 0.0 };
        let notes = [note(9.0, 1, 2, Hand::Left), note(10.0, 2, 2, Hand::Right), note(10.0, 1, 2, Hand::Left)];
        let mut other = chain(CutDirection::Down, 3, 0, 3, 1);
        other.beat = 10.0;
        let chains = [chain(CutDirection::Down, 1, 2, 1, 0), chain(CutDirection::Down, 1, 2, 1, 0), other];
        assert_eq!(match_heads(&notes, &chains), [Some(2), None, None]);
    }
}
