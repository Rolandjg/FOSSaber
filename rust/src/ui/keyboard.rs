//! An on-screen keyboard for the search boxes (M7): big keys you can point at or poke with
//! the blade. On the desktop the real keyboard types into it too.

use godot::classes::control::SizeFlags;
use godot::classes::{Button, Label, VBoxContainer};
use godot::prelude::*;

use super::widgets::{self as w, add, ACCENT, TEXT};

pub const MAX_LEN: usize = 60;

/// `/`, `_` and `@` are there for typing a mod's GitHub `owner/repo@branch`.
const ROWS: [&str; 4] = ["1234567890@", "qwertyuiop_", "asdfghjkl'&", "zxcvbnm-./"];
const KEY_W: f32 = 94.0;
const KEY_H: f32 = 80.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Backspace,
    Clear,
    Done,
    Cancel,
}

/// Apply a key to `text`. Returns `true` if the text changed.
pub fn apply(text: &mut String, key: Key) -> bool {
    match key {
        Key::Char(c) if !c.is_control() && text.chars().count() < MAX_LEN => {
            // No leading or double spaces: they'd only confuse the search.
            if c == ' ' && (text.is_empty() || text.ends_with(' ')) {
                return false;
            }
            text.push(c);
            true
        }
        Key::Backspace => text.pop().is_some(),
        Key::Clear if !text.is_empty() => {
            text.clear();
            true
        }
        _ => false,
    }
}

pub struct KeyboardUi {
    pub title: Gd<Label>,
    pub text: Gd<Label>,
    /// The Done key (its label says what Done does).
    pub done: Gd<Button>,
}

/// Lay the keyboard out in `v`; `connect` wires each button to its key.
pub fn build(v: &mut Gd<VBoxContainer>, connect: &mut dyn FnMut(&Gd<Button>, Key)) -> KeyboardUi {
    let title = w::label("Search", 44, ACCENT);
    add(v, &title);
    let mut text = w::label("", 40, TEXT);
    text.set_custom_minimum_size(Vector2::new(0.0, 72.0));
    text.set_clip_text(true);
    add(v, &text);
    let key = |text: &str, width: f32| {
        let mut b = w::button(text);
        b.set_custom_minimum_size(Vector2::new(width, KEY_H));
        b.add_theme_font_size_override("font_size", 36);
        b
    };
    for row in ROWS {
        let mut line = w::hbox();
        add(&mut line, &w::expand_h(godot::classes::Control::new_alloc()));
        for c in row.chars() {
            let b = key(&c.to_string(), KEY_W);
            connect(&b, Key::Char(c));
            add(&mut line, &b);
        }
        add(&mut line, &w::expand_h(godot::classes::Control::new_alloc()));
        add(v, &line);
    }
    let mut line = w::hbox();
    line.set_v_size_flags(SizeFlags::SHRINK_END);
    for (label, k, width) in [("Clear", Key::Clear, 150.0), ("Space", Key::Char(' '), 420.0), ("⌫", Key::Backspace, 150.0)] {
        let b = key(label, width);
        connect(&b, k);
        add(&mut line, &b);
    }
    let cancel = w::expand_h(key("Cancel", 160.0));
    connect(&cancel, Key::Cancel);
    add(&mut line, &cancel);
    let done = w::expand_h(key("Search", 200.0));
    connect(&done, Key::Done);
    add(&mut line, &done);
    add(v, &line);
    KeyboardUi { title, text, done }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_text() {
        let mut t = String::new();
        assert!(!apply(&mut t, Key::Char(' ')));
        for c in "ab  c".chars() {
            apply(&mut t, Key::Char(c));
        }
        assert_eq!(t, "ab c");
        assert!(apply(&mut t, Key::Backspace));
        assert_eq!(t, "ab ");
        assert!(!apply(&mut t, Key::Char('\n')));
        assert!(apply(&mut t, Key::Clear));
        assert!(!apply(&mut t, Key::Clear) && !apply(&mut t, Key::Backspace));
        for _ in 0..100 {
            apply(&mut t, Key::Char('é'));
        }
        assert_eq!(t.chars().count(), MAX_LEN);
        assert!(!apply(&mut t, Key::Done));
    }
}
