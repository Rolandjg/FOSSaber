//! Pointing along the on-screen keyboard plays a tune: each key the pointer comes onto sounds
//! the next note of a well-known melody (the rhythm is whatever your hand does). The melodies
//! take turns, from a random one each run.

use std::collections::HashMap;

use godot::classes::{AudioStreamPlayer, AudioStreamWav};
use godot::prelude::*;

use crate::audio;

struct Melody {
    notes: &'static str,
    /// Semitones, to bring every tune into about the same range as the menu sounds.
    transpose: i8,
}

const MELODIES: [Melody; 14] = [
    // Axel F (the "Crazy Frog" tune).
    Melody {
        notes: "F4 Ab4 F4 F4 Bb4 F4 Eb4 F4 C5 F4 F4 Db5 C5 Ab4 F4 C5 F5 F4 Eb4 Eb4 C4 G4 F4",
        transpose: 0,
    },
    // Korobeiniki (the Tetris tune).
    Melody {
        notes: "E5 B4 C5 D5 C5 B4 A4 A4 C5 E5 D5 C5 B4 C5 D5 E5 C5 A4 A4 \
                D5 F5 A5 G5 F5 E5 C5 E5 D5 C5 B4 B4 C5 D5 E5 C5 A4 A4",
        transpose: -7,
    },
    // Gran Vals (the Nokia ringtone).
    Melody { notes: "E5 D5 F#4 G#4 C#5 B4 D4 E4 B4 A4 C#4 E4 A4", transpose: 0 },
    // Für Elise.
    Melody {
        notes: "E5 D#5 E5 D#5 E5 B4 D5 C5 A4 C4 E4 A4 B4 E4 G#4 B4 C5 \
                E4 E5 D#5 E5 D#5 E5 B4 D5 C5 A4 C4 E4 A4 B4 E4 C5 B4 A4",
        transpose: 0,
    },
    // In the Hall of the Mountain King.
    Melody {
        notes: "B3 C#4 D4 E4 F#4 D4 F#4 F4 C#4 F4 E4 C4 E4 \
                B3 C#4 D4 E4 F#4 D4 F#4 B4 A4 F#4 D4 F#4 A4",
        transpose: 5,
    },
    // L'Amour Toujours (Gigi D'Agostino): the synth riff over D, F#m, Bm, G.
    Melody {
        notes: "D5 A5 D5 G5 D5 F#5 D5 C#5 A5 C#5 G5 C#5 F#5 C#5 \
                D5 A5 D5 G5 D5 F#5 D5 D5 A5 D5 G5 D5 F#5 D5",
        transpose: -12,
    },
    // Ode to Joy.
    Melody {
        notes: "E4 E4 F4 G4 G4 F4 E4 D4 C4 C4 D4 E4 E4 D4 D4 \
                E4 E4 F4 G4 G4 F4 E4 D4 C4 C4 D4 E4 D4 C4 C4",
        transpose: 5,
    },
    // Five Hours (Deorro): the drop lead, G minor.
    Melody {
        notes: "G4 G4 Bb4 G4 C5 Bb4 A4 G4 F4 G4 G4 Bb4 G4 C5 Bb4 A4 Bb4 C5 \
                G4 G4 Bb4 G4 C5 Bb4 A4 G4 F4 D4 F4 G4",
        transpose: 0,
    },
    // Scary Monsters and Nice Sprites (Skrillex): the intro lead, G minor.
    Melody {
        notes: "G4 G4 Bb4 G4 C5 D5 C5 Bb4 G4 G4 Bb4 G4 F5 D5 C5 Bb4 \
                G4 G4 Bb4 G4 C5 D5 F5 D5 C5 Bb4 A4 Bb4 G4",
        transpose: 0,
    },
    // Sandstorm (Darude).
    Melody {
        notes: "B4 B4 B4 B4 B4 B4 B4 B4 B4 B4 B4 B4 E5 E5 E5 E5 E5 E5 E5 \
                D5 D5 D5 D5 D5 D5 D5 A4 A4 B4 B4 B4 B4 B4 B4 B4 B4 B4 B4 B4 B4 \
                E5 E5 E5 E5 E5 E5 E5 B4 B4 B4 B4 B4 B4 B4",
        transpose: 0,
    },
    // Better Off Alone (Alice Deejay): the synth riff, G# minor.
    Melody {
        notes: "B4 B4 G#4 B4 B4 G#4 B4 C#5 B4 B4 G#4 B4 B4 G#4 F#4 E4 \
                B4 B4 G#4 B4 B4 G#4 B4 C#5 D#5 C#5 B4 G#4 F#4 E4",
        transpose: 0,
    },
    // One More Time (Daft Punk): "one more time, we're gonna celebrate, oh yeah, all right...".
    Melody {
        notes: "F#4 F#4 E4 D4 D4 D4 E4 F#4 E4 A4 F#4 A4 F#4 F#4 E4 D4 E4 D4 \
                F#4 F#4 E4 D4 D4 D4 E4 F#4 E4 A4 F#4 A4 F#4 F#4 E4 D4 E4 D4",
        transpose: 5,
    },
    // Strobe (deadmau5): the lead over G#m, E, B, F#.
    Melody {
        notes: "G#4 B4 D#5 G#5 D#5 B4 E4 G#4 B4 E5 B4 G#4 D#4 F#4 B4 D#5 B4 F#4 \
                F#4 A#4 C#5 F#5 C#5 A#4 D#5 C#5 B4 C#5 D#5 F#5 D#5",
        transpose: -2,
    },
    // Language (Porter Robinson): the chorus lead-out, F# minor.
    Melody {
        notes: "A4 B4 C#5 E5 C#5 B4 A4 F#4 A4 B4 C#5 E5 F#5 E5 C#5 B4 \
                A4 B4 C#5 E5 C#5 B4 A4 F#4 E4 F#4 A4 B4 C#5 B4 A4",
        transpose: 0,
    },
];

/// The MIDI note for a name like `C4`, `F#4` or `Bb3` (C4 = 60).
fn midi(name: &str) -> Option<u8> {
    let mut chars = name.chars();
    let base = match chars.next()? {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest = chars.as_str();
    let (shift, octave) = match rest.chars().next()? {
        '#' => (1, &rest[1..]),
        'b' => (-1, &rest[1..]),
        _ => (0, rest),
    };
    let octave: i32 = octave.parse().ok()?;
    u8::try_from(12 * (octave + 1) + base + shift).ok()
}

/// A melody's notes as transposed MIDI numbers. Panics on a bad note name (static data).
fn melody_notes(m: &Melody) -> Vec<u8> {
    m.notes
        .split_whitespace()
        .map(|n| midi(n).unwrap_or_else(|| panic!("bad note {n}")) as i32 + m.transpose as i32)
        .map(|n| n as u8)
        .collect()
}

/// Which note comes next.
struct Sequence {
    melodies: Vec<Vec<u8>>,
    which: usize,
    pos: usize,
}

impl Sequence {
    /// All melodies, starting at melody `start` (wrapped).
    fn new(start: usize) -> Self {
        let melodies: Vec<Vec<u8>> = MELODIES.iter().map(melody_notes).collect();
        Self { which: start % melodies.len(), melodies, pos: 0 }
    }

    /// Next note; moves on to the next melody at the end of this one.
    fn next_note(&mut self) -> u8 {
        let n = self.melodies[self.which][self.pos];
        self.pos += 1;
        if self.pos == self.melodies[self.which].len() {
            self.next_melody();
        }
        n
    }

    /// A tune left half-played moves on to the next one.
    fn restart(&mut self) {
        if self.pos > 0 {
            self.next_melody();
        }
    }

    /// Go to the start of the next melody.
    fn next_melody(&mut self) {
        self.which = (self.which + 1) % self.melodies.len();
        self.pos = 0;
    }
}

pub struct HoverTunes {
    seq: Sequence,
    /// Taken in turn, so one note's tail rings on under the next.
    players: Vec<Gd<AudioStreamPlayer>>,
    turn: usize,
    streams: HashMap<u8, Gd<AudioStreamWav>>,
}

impl HoverTunes {
    /// Players to round-robin over; the first melody is picked from the clock.
    pub fn new(players: Vec<Gd<AudioStreamPlayer>>) -> Self {
        // Clock nanoseconds as a cheap random start, so each session opens on a different tune.
        let since_epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let start = since_epoch.map_or(0, |d| d.subsec_nanos()) as usize;
        Self { seq: Sequence::new(start), players, turn: 0, streams: HashMap::new() }
    }

    /// The keyboard just opened.
    pub fn restart(&mut self) {
        self.seq.restart();
    }

    /// Play the next note of the current melody on the next player.
    pub fn play_next(&mut self) {
        if self.players.is_empty() {
            return;
        }
        let note = self.seq.next_note();
        let stream = self.streams.entry(note).or_insert_with(|| audio::ui_note(note)).clone();
        let n = self.players.len();
        let p = &mut self.players[self.turn];
        self.turn = (self.turn + 1) % n;
        p.set_stream(&stream);
        p.play();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_names() {
        assert_eq!(midi("C4"), Some(60));
        assert_eq!(midi("A4"), Some(69));
        assert_eq!(midi("F#4"), Some(66));
        assert_eq!(midi("Bb3"), Some(58));
        assert_eq!(midi("H4"), None);
        assert_eq!(midi("C"), None);
    }

    #[test]
    fn melodies_parse_and_sit_in_the_menu_range() {
        for m in &MELODIES {
            let notes = melody_notes(m);
            assert!(notes.len() >= 8, "{}", m.notes);
            assert!(notes.iter().all(|&n| (58..=79).contains(&n)), "{}: {notes:?}", m.notes);
        }
    }

    #[test]
    fn tunes_take_turns() {
        let mut s = Sequence::new(0);
        let first = melody_notes(&MELODIES[0]);
        let played: Vec<u8> = (0..first.len()).map(|_| s.next_note()).collect();
        assert_eq!(played, first);
        assert_eq!((s.which, s.pos), (1, 0));
        // Restarting at the top of a tune keeps it; part-way through moves on.
        s.restart();
        assert_eq!(s.which, 1);
        s.next_note();
        s.restart();
        assert_eq!((s.which, s.pos), (2, 0));
    }
}
