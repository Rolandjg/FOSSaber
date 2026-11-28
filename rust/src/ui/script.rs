//! `--ui-script="Solo;Play;wait 3;pause;Resume"`: drive the menus from the command line for
//! desktop and headless checks. Each step clicks a visible, enabled button by its text (`text#n`
//! for the n-th match, counting from 0; `text*` matches the start, ignoring a leading `▸ `)
//! through the same panel input path the pointers use, waits
//! (`wait <s>`), pauses the song (`pause`), saves a screenshot (`shot <name>` →
//! `user://screens/<name>.png`), or drags a button or label by its text down by some pixels
//! (`drag <text> <dy>`, negative to go up). Steps run half a second apart.

use godot::classes::{Button, Label};
use godot::prelude::*;

use super::panel::VrPanel;

const STEP_GAP: f64 = 0.5;

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Click(String, usize),
    Wait(f64),
    Pause,
    Shot(String),
    Drag(String, f32),
}

/// Frames a scripted drag takes to get where it's going.
const DRAG_FRAMES: u32 = 8;

/// What the menu has to do for a step.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Pause,
    Shot(String),
}

/// Parse a `;`-separated UI test script into steps.
pub fn parse(script: &str) -> Vec<Step> {
    script
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            if let Some(t) = s.strip_prefix("wait ") {
                Step::Wait(t.trim().parse().unwrap_or(1.0))
            } else if s == "pause" {
                Step::Pause
            } else if let Some(name) = s.strip_prefix("shot ") {
                Step::Shot(name.trim().to_string())
            } else if let Some((text, dy)) = s.strip_prefix("drag ").and_then(|r| r.trim().rsplit_once(' ')).and_then(|(t, d)| Some((t, d.parse::<f32>().ok()?))) {
                Step::Drag(text.trim().to_string(), dy)
            } else {
                match s.rsplit_once('#') {
                    Some((text, n)) if n.parse::<usize>().is_ok() => Step::Click(text.to_string(), n.parse().unwrap()),
                    _ => Step::Click(s.to_string(), 0),
                }
            }
        })
        .collect()
}

pub struct UiScript {
    steps: Vec<Step>,
    next: usize,
    timer: f64,
    /// A press waiting for its release next frame: (panel, pixel).
    held: Option<(usize, Vector2)>,
    /// A drag under way: (panel, start, distance, frames done).
    dragging: Option<(usize, Vector2, f32, u32)>,
}

impl UiScript {
    /// Run `steps`, starting after a 1 s settle delay.
    pub fn new(steps: Vec<Step>) -> Self {
        Self { steps, next: 0, timer: 1.0, held: None, dragging: None }
    }

    /// Advance; returns what the menu has to do this frame, if anything.
    pub fn step(&mut self, delta: f64, panels: &mut [VrPanel]) -> Option<Event> {
        if let Some((i, px)) = self.held.take() {
            panels[i].release(px);
            return None;
        }
        if let Some((i, start, dy, done)) = self.dragging.take() {
            let done = done + 1;
            let at = start + Vector2::new(0.0, dy * done as f32 / DRAG_FRAMES as f32);
            if done >= DRAG_FRAMES {
                panels[i].release(at);
            } else {
                panels[i].hover(at);
                self.dragging = Some((i, start, dy, done));
            }
            return None;
        }
        self.timer -= delta;
        if self.timer > 0.0 || self.next >= self.steps.len() {
            return None;
        }
        let step = self.steps[self.next].clone();
        self.next += 1;
        self.timer = STEP_GAP;
        match step {
            Step::Wait(s) => {
                self.timer = s;
                godot_print!("[UiScript] wait {s} s");
            }
            Step::Pause => {
                godot_print!("[UiScript] pause");
                return Some(Event::Pause);
            }
            Step::Shot(name) => return Some(Event::Shot(name)),
            Step::Drag(text, dy) => match find(panels, &text, 0).or_else(|| find_label(panels, &text)) {
                Some((i, px)) => {
                    godot_print!("[UiScript] drag '{text}' {dy}");
                    panels[i].press(px);
                    self.dragging = Some((i, px, dy, 0));
                }
                None => godot_warn!("[UiScript] nothing visible called '{text}' to drag"),
            },
            Step::Click(text, n) => match find(panels, &text, n) {
                Some((i, px)) => {
                    godot_print!("[UiScript] click '{text}' #{n}");
                    panels[i].press(px);
                    self.held = Some((i, px));
                }
                None => godot_warn!("[UiScript] no visible button '{text}' #{n}"),
            },
        }
        None
    }
}

/// The `n`-th visible, enabled button whose text matches `text`: (panel index, centre px).
fn find(panels: &[VrPanel], text: &str, n: usize) -> Option<(usize, Vector2)> {
    let mut seen = 0;
    for (i, p) in panels.iter().enumerate().filter(|(_, p)| p.is_visible()) {
        let nodes = p.content.find_children_ex("*").type_("Button").owned(false).done();
        for node in nodes.iter_shared() {
            let Ok(b) = node.try_cast::<Button>() else { continue };
            if !b.is_visible_in_tree() || b.is_disabled() || !matches_text(&b.get_text().to_string(), text) {
                continue;
            }
            if seen == n {
                return Some((i, b.get_global_rect().center()));
            }
            seen += 1;
        }
    }
    None
}

/// A visible label with this text (for rows whose button carries labels, not text).
fn find_label(panels: &[VrPanel], text: &str) -> Option<(usize, Vector2)> {
    for (i, p) in panels.iter().enumerate().filter(|(_, p)| p.is_visible()) {
        let nodes = p.content.find_children_ex("*").type_("Label").owned(false).done();
        for node in nodes.iter_shared() {
            let Ok(l) = node.try_cast::<Label>() else { continue };
            if l.is_visible_in_tree() && matches_text(&l.get_text().to_string(), text) {
                return Some((i, l.get_global_rect().center()));
            }
        }
    }
    None
}

/// Exact (trimmed), or a prefix with `text*`.
fn matches_text(label: &str, text: &str) -> bool {
    let label = label.trim();
    match text.strip_suffix('*') {
        Some(prefix) => label.trim_start_matches("▸ ").starts_with(prefix),
        None => label == text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_buttons() {
        assert!(matches_text(" Play ", "Play"));
        assert!(!matches_text("Play now", "Play"));
        assert!(matches_text("▸ Technologic — Daft Punk\nAwfulnaut", "Technologic*"));
        assert!(matches_text("anything", "*"));
    }

    #[test]
    fn parses_steps() {
        assert_eq!(
            parse("Solo; wait 2.5;›#3;pause;; Play ;shot solo;drag Voxel Farm -72"),
            vec![
                Step::Click("Solo".into(), 0),
                Step::Wait(2.5),
                Step::Click("›".into(), 3),
                Step::Pause,
                Step::Click("Play".into(), 0),
                Step::Shot("solo".into()),
                Step::Drag("Voxel Farm".into(), -72.0),
            ]
        );
    }
}
