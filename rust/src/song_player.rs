//! Loads a map package, plays its song and keeps the song clock.
//!
//! The song clock follows the audio playback position (latency-compensated), never frame time,
//! so notes can't drift from the music. A short lead-in runs before the audio starts so the
//! first notes have time to fly in (M3).
//!
//! M6: the Speed modifier changes the playback rate (the clock runs in song time, so the notes
//! speed up with it), and the Pitch modifier moves the pitch on its own: the player plays at the
//! speed (which shifts the pitch along with it) and the `Music` bus's pitch shifter puts it where
//! the player wants it. The shifter delays the sound a little, so the clock allows for that. The
//! player's audio latency setting holds the clock back behind the reported audio position too.
//!
//! M7: maps can load on a background thread ([`load_async`](SongPlayer::load_async)): the zip,
//! Info.dat, the default difficulty and the song file are read there, and only the audio stream is
//! made on the main thread. While idle in the menus it can play the song's preview (Info.dat's
//! preview start), looping with a fade.

use std::sync::mpsc::{channel, Receiver};

use godot::classes::{AudioServer, AudioStreamOggVorbis, AudioStreamPlayer, INode, Image, ImageTexture, Node};
use godot::global::Error as GdError;
use godot::prelude::*;

use crate::game::song_clock::SongClock;
use crate::map_library;
use crate::maps::model::{Beatmap, DifficultyInfo, MapInfo};
use crate::maps::package::{MapPackage, PlayableMap};

/// Covers are shown small; don't keep 2K textures around on Quest.
const MAX_COVER_PX: i32 = 512;
/// On a fail the music winds down (pitch and volume) over this many seconds, then stops.
const FAIL_FADE: f64 = 1.2;
const FAIL_PITCH: f32 = 0.35;
/// Menu previews: at least this long before looping, with fades in and out.
const PREVIEW_MIN: f64 = 12.0;
const PREVIEW_FADE: f64 = 1.0;
const PREVIEW_DB: f32 = -4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayState {
    Idle,
    LeadIn,
    Playing,
    Finished,
}

struct LoadedSong {
    package: MapPackage,
    /// Playable difficulties only, in Info.dat order.
    difficulties: Vec<DifficultyInfo>,
    selected: usize,
    beatmap: Beatmap,
    /// BeatSaver level hash, keys the high scores.
    hash: String,
}

#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct SongPlayer {
    song: Option<LoadedSong>,
    player: Option<Gd<AudioStreamPlayer>>,
    clock: SongClock,
    #[init(val = PlayState::Idle)]
    state: PlayState,
    paused: bool,
    /// Seconds into the fail wind-down.
    fail_fade: Option<f64>,
    seeks: u32,
    /// Playback rate and pitch (modifiers).
    #[init(val = 1.0)]
    speed: f64,
    #[init(val = 1.0)]
    pitch: f64,
    /// The pitch shifter's delay while it's on (s of real time).
    fx_latency: f64,
    /// Extra output latency from the settings (s of real time).
    latency: f64,
    /// Load tickets: the latest one asked for, and its background result channel.
    ticket: u64,
    loading: Option<(u64, Receiver<Result<PlayableMap, String>>)>,
    loaded: Option<(u64, Result<(), String>)>,
    /// Seconds into the menu preview, while one plays.
    preview: Option<f64>,
    /// Song time the audio starts at when the lead-in ends.
    audio_from: f64,
    base: Base<Node>,
}

#[godot_api]
impl INode for SongPlayer {
    /// Creates the `Music`-bus audio player.
    fn ready(&mut self) {
        let mut player = AudioStreamPlayer::new_alloc();
        player.set_name("Music");
        player.set_bus(crate::audio::MUSIC_BUS);
        self.base_mut().add_child(&player);
        self.player = Some(player);
    }

    /// Per frame: polls background loads, advances the clock, preview and fail fade.
    fn process(&mut self, delta: f64) {
        self.poll_load();
        if self.paused {
            return;
        }
        match self.state {
            PlayState::Idle => self.update_preview(delta),
            PlayState::Finished => {}
            PlayState::LeadIn => {
                let t = self.clock.advance(delta * self.speed);
                // Start the audio early by the latency, so it reaches the ears at song time 0;
                // with a song time offset the audio itself only begins at that song time.
                let audio_t = t + self.total_latency() * self.speed;
                if audio_t >= self.audio_from.max(self.offset()) {
                    let from = (audio_t - self.offset()).max(0.0);
                    self.player_mut().play_ex().from_position(from as f32).done();
                    self.state = PlayState::Playing;
                }
            }
            PlayState::Playing => {
                if let Some(f) = self.fail_fade.as_mut() {
                    *f += delta;
                    let k = (*f / FAIL_FADE).min(1.0);
                    if k >= 1.0 {
                        self.player_mut().stop();
                        self.reset_fade();
                        self.state = PlayState::Finished;
                        return;
                    }
                    // Pitch slides to FAIL_PITCH; volume falls linearly in amplitude (as dB).
                    let speed = self.speed as f32;
                    let gain = self.gain_db();
                    let player = self.player_mut();
                    player.set_pitch_scale(speed * (1.0 + (FAIL_PITCH - 1.0) * k as f32));
                    player.set_volume_db(gain + 20.0 * (1.0 - k as f32).max(1e-4).log10());
                }
                let player = self.player.as_ref().unwrap();
                if !player.is_playing() {
                    self.state = PlayState::Finished;
                    return;
                }
                let pos = player.get_playback_position() as f64;
                let song_delta = delta * self.speed;
                if pos <= 0.0 && self.clock.time() < self.offset().max(0.0) + 0.25 {
                    // The mixer hasn't produced a position yet right after play().
                    self.clock.advance(song_delta);
                } else {
                    let audio = AudioServer::singleton();
                    let behind = audio.get_output_latency() - audio.get_time_since_last_mix() + self.total_latency();
                    self.clock.sync(pos + self.offset() - behind * self.speed, song_delta);
                }
            }
        }
    }
}

impl SongPlayer {
    /// The audio player; panics if called before `ready`.
    fn player_mut(&mut self) -> &mut Gd<AudioStreamPlayer> {
        self.player.as_mut().expect("SongPlayer not ready")
    }

    /// Load a map from a `.zip` or an unzipped folder (`res://`, `user://` or absolute path),
    /// right now. On failure the previous song stays loaded.
    pub fn load(&mut self, path: &str) -> Result<(), String> {
        self.ticket += 1;
        self.loading = None;
        let spec = map_library::source_spec(path)?;
        let map = PlayableMap::open(spec.open().map_err(|e| e.to_string())?)?;
        self.finish_load(map)
    }

    /// Start loading a map on a background thread. The result comes from
    /// [`take_load_result`](Self::take_load_result) with the returned ticket; asking for another
    /// map first drops this one. On failure the previous song stays loaded.
    pub fn load_async(&mut self, path: &str) -> u64 {
        self.ticket += 1;
        let ticket = self.ticket;
        self.loaded = None;
        match map_library::source_spec(path) {
            Ok(spec) => {
                let (tx, rx) = channel();
                std::thread::spawn(move || {
                    let map = spec.open().map_err(|e| e.to_string()).and_then(PlayableMap::open);
                    let _ = tx.send(map);
                });
                self.loading = Some((ticket, rx));
            }
            Err(e) => {
                self.loading = None;
                self.loaded = Some((ticket, Err(e)));
            }
        }
        ticket
    }

    /// The outcome of the last [`load_async`](Self::load_async), once, with its ticket.
    pub fn take_load_result(&mut self) -> Option<(u64, Result<(), String>)> {
        self.loaded.take()
    }

    /// Pick up a finished background load, if any, and install it unless a newer load superseded it.
    fn poll_load(&mut self) {
        let Some((ticket, rx)) = self.loading.as_ref() else { return };
        let ticket = *ticket;
        let map = match rx.try_recv() {
            Ok(map) => map,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("loading crashed".to_string()),
        };
        self.loading = None;
        let result = map.and_then(|m| self.finish_load(m));
        self.loaded = Some((ticket, result));
    }

    /// Make the audio stream (main thread only) and switch to the new song.
    fn finish_load(&mut self, map: PlayableMap) -> Result<(), String> {
        let stream = AudioStreamOggVorbis::load_from_buffer(&PackedByteArray::from(map.song.as_slice()))
            .ok_or_else(|| format!("can't decode {} (expected Ogg Vorbis)", map.package.info.song_file))?;
        self.stop();
        self.player_mut().set_stream(&stream);
        let PlayableMap { package, difficulties, selected, beatmap, hash, .. } = map;
        let song = LoadedSong { package, difficulties, selected, beatmap, hash };
        log_song(&song);
        self.song = Some(song);
        Ok(())
    }

    /// Switch to the next playable difficulty (wrapping). Returns its index.
    pub fn next_difficulty(&mut self) -> Result<usize, String> {
        let (selected, n) = self.difficulty_position();
        if n == 0 {
            return Err("no song loaded".into());
        }
        self.select_difficulty((selected + 1) % n)
    }

    /// Switch to playable difficulty `index` (see [`difficulties`](Self::difficulties)).
    pub fn select_difficulty(&mut self, index: usize) -> Result<usize, String> {
        let song = self.song.as_mut().ok_or("no song loaded")?;
        if index == song.selected {
            return Ok(index);
        }
        let diff = song.difficulties.get(index).ok_or("no such difficulty")?;
        let beatmap = song.package.load_beatmap(diff).map_err(|e| e.to_string())?;
        song.selected = index;
        song.beatmap = beatmap;
        log_song(song);
        Ok(index)
    }


    /// Start at song time `from` after `lead_in` seconds of silence.
    pub fn play_from(&mut self, from: f64, lead_in: f64) {
        let from = from.clamp(0.0, (self.length() - 0.5).max(0.0));
        if self.song.is_none() {
            return;
        }
        self.preview = None;
        self.player_mut().stop();
        self.reset_fade();
        self.set_paused(false);
        self.apply_pitch(true);
        self.audio_from = from;
        self.clock.reset(from - lead_in.max(0.0));
        self.state = PlayState::LeadIn;
    }

    /// Stop playback and the preview, reset pitch, fade, pause and clock to idle.
    pub fn stop(&mut self) {
        self.preview = None;
        self.player_mut().stop();
        self.apply_pitch(false);
        self.reset_fade();
        self.paused = false;
        self.clock.reset(0.0);
        self.state = PlayState::Idle;
    }

    /// Forget the loaded song (its map was deleted).
    pub fn unload(&mut self) {
        self.stop();
        self.ticket += 1;
        self.loading = None;
        self.song = None;
        self.player_mut().set_stream(Gd::<godot::classes::AudioStream>::null_arg());
    }

    /// The player failed: wind the music down, then finish.
    pub fn fail_out(&mut self) {
        match self.state {
            PlayState::LeadIn => {
                self.player_mut().stop();
                self.state = PlayState::Finished;
            }
            PlayState::Playing if self.fail_fade.is_none() => {
                self.set_paused(false);
                self.fail_fade = Some(0.0);
            }
            _ => {}
        }
    }

    /// True while the fail fade-out is running.
    pub fn is_failing(&self) -> bool {
        self.fail_fade.is_some()
    }

    /// Cancel any fail fade: back to full volume at the speed's pitch.
    fn reset_fade(&mut self) {
        self.fail_fade = None;
        let speed = self.speed as f32;
        let gain = self.gain_db();
        let player = self.player_mut();
        player.set_pitch_scale(speed);
        player.set_volume_db(gain);
    }

    /// The loaded song's audio offset: the beatmap's time when the audio is at 0 (s).
    fn offset(&self) -> f64 {
        self.info().map_or(0.0, MapInfo::audio_offset)
    }

    /// The loaded song's loudness correction (dB).
    fn gain_db(&self) -> f32 {
        self.info().map_or(0.0, MapInfo::loudness_gain_db)
    }

    /// Pause or resume the audio (the clock follows the audio position).
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        self.player_mut().set_stream_paused(paused);
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Playback rate and pitch (1 = normal). Set them before [`play`](Self::play).
    pub fn set_speed_pitch(&mut self, rate: f64, pitch: f64) {
        self.speed = rate.clamp(0.25, 3.0);
        self.pitch = pitch.clamp(0.25, 3.0);
        if self.fail_fade.is_none() {
            let speed = self.speed as f32;
            self.player_mut().set_pitch_scale(speed);
        }
    }

    /// The pitch shifter on (for the song) or off (previews, menus).
    fn apply_pitch(&mut self, on: bool) {
        let ratio = if on { (self.pitch / self.speed) as f32 } else { 1.0 };
        crate::audio::set_music_pitch_shift(ratio);
        let shifting = (ratio - 1.0).abs() > 0.002;
        self.fx_latency = if shifting { crate::audio::pitch_shift_latency() } else { 0.0 };
    }

    /// Everything that makes the sound reach the ears later than the player reports (s).
    fn total_latency(&self) -> f64 {
        self.latency + self.fx_latency
    }

    /// Extra audio latency (ms) to hold the clock back by.
    pub fn set_latency_ms(&mut self, ms: f32) {
        self.latency = ms as f64 / 1000.0;
    }

    /// Jump to `time` seconds (clamped to the song).
    pub fn seek(&mut self, time: f64) {
        let length = self.length();
        let time = time.clamp(0.0, (length - 0.5).max(0.0));
        let audio_t = time - self.offset() + self.total_latency() * self.speed;
        if audio_t < 0.0 {
            // Before the audio begins (song time offset): wait for it in the lead-in.
            self.player_mut().stop();
            self.reset_fade();
            self.audio_from = time;
            self.state = PlayState::LeadIn;
            self.seeks = self.seeks.wrapping_add(1);
            self.clock.reset(time);
            return;
        }
        let audio_t = audio_t as f32;
        if matches!(self.state, PlayState::Idle | PlayState::Finished | PlayState::LeadIn) {
            self.state = PlayState::Playing;
            self.player_mut().play_ex().from_position(audio_t).done();
        } else {
            self.player_mut().seek(audio_t);
        }
        self.reset_fade();
        self.seeks = self.seeks.wrapping_add(1);
        // The next sync snaps the clock to the audio position.
        self.clock.reset(time);
    }

    /// Goes up on every seek, so listeners can tell a seek from clock jitter.
    pub fn seek_count(&self) -> u32 {
        self.seeks
    }

    pub fn state(&self) -> PlayState {
        self.state
    }

    /// Current song time in seconds (negative during the lead-in).
    pub fn time(&self) -> f64 {
        self.clock.time()
    }

    /// Current position in beats.
    pub fn beat(&self) -> f64 {
        self.song.as_ref().map_or(0.0, |s| s.beatmap.timing.seconds_to_beat(self.time()))
    }

    /// Song length in seconds of song time (0 if nothing is loaded): the audio's, shifted by
    /// the song time offset.
    pub fn length(&self) -> f64 {
        let audio = self.audio_length();
        if audio > 0.0 { (audio + self.offset()).max(0.0) } else { 0.0 }
    }

    /// The audio stream's length (s).
    fn audio_length(&self) -> f64 {
        self.player
            .as_ref()
            .and_then(|p| p.get_stream())
            .map_or(0.0, |s| s.get_length())
    }

    pub fn info(&self) -> Option<&MapInfo> {
        self.song.as_ref().map(|s| &s.package.info)
    }

    pub fn beatmap(&self) -> Option<&Beatmap> {
        self.song.as_ref().map(|s| &s.beatmap)
    }

    pub fn level_hash(&self) -> Option<&str> {
        self.song.as_ref().map(|s| s.hash.as_str())
    }

    pub fn difficulty(&self) -> Option<&DifficultyInfo> {
        self.song.as_ref().map(|s| &s.difficulties[s.selected])
    }

    /// The playable difficulties, in Info.dat order.
    pub fn difficulties(&self) -> &[DifficultyInfo] {
        self.song.as_ref().map_or(&[], |s| &s.difficulties)
    }

    /// (selected index, number of playable difficulties)
    pub fn difficulty_position(&self) -> (usize, usize) {
        self.song.as_ref().map_or((0, 0), |s| (s.selected, s.difficulties.len()))
    }

    /// Play the song's preview while idle in the menus (no-op if already playing one).
    pub fn start_preview(&mut self) {
        if self.state != PlayState::Idle || self.preview.is_some() || self.song.is_none() {
            return;
        }
        self.preview = Some(0.0);
        self.apply_pitch(false);
        let from = self.preview_window().0;
        let player = self.player_mut();
        player.set_pitch_scale(1.0);
        player.set_volume_db(-80.0);
        player.play_ex().from_position(from as f32).done();
    }

    /// Stop the menu preview, if one is playing.
    pub fn stop_preview(&mut self) {
        if self.preview.take().is_some() {
            self.player_mut().stop();
            self.reset_fade();
        }
    }

    pub fn is_previewing(&self) -> bool {
        self.preview.is_some()
    }

    /// (start, length) of the preview in seconds.
    fn preview_window(&self) -> (f64, f64) {
        let length = self.audio_length();
        let (start, dur) = self.info().map_or((0.0, 0.0), |i| (i.preview_start, i.preview_duration));
        let start = if start > 0.0 && start < length - 5.0 { start } else { length * 0.3 };
        (start.max(0.0), dur.max(PREVIEW_MIN).min((length - start).max(1.0)))
    }

    /// Advance the menu preview: fade in, play its window, fade out and loop.
    fn update_preview(&mut self, delta: f64) {
        let Some(t) = self.preview.as_mut() else { return };
        *t += delta;
        let t = *t;
        let (start, dur) = self.preview_window();
        if t >= dur {
            // Loop: back to the start, faded in again.
            self.preview = Some(0.0);
            let player = self.player_mut();
            player.set_volume_db(-80.0);
            player.play_ex().from_position(start as f32).done();
            return;
        }
        let k = (t / PREVIEW_FADE).min((dur - t) / PREVIEW_FADE).clamp(0.0, 1.0) as f32;
        let gain = self.gain_db();
        self.player_mut().set_volume_db(PREVIEW_DB + gain + 20.0 * k.max(1e-4).log10());
    }

    /// The cover art as a texture, downscaled for VR.
    pub fn cover_texture(&self) -> Option<Gd<ImageTexture>> {
        image_texture(&self.song.as_ref()?.package.cover_bytes()?, MAX_COVER_PX)
    }
}

/// A PNG, JPEG or WebP as a texture, no bigger than `max_px` on its long side.
pub fn image_texture(bytes: &[u8], max_px: i32) -> Option<Gd<ImageTexture>> {
    let buffer = PackedByteArray::from(bytes);
    let mut image = Image::new_gd();
    let err = if bytes.starts_with(b"\x89PNG") {
        image.load_png_from_buffer(&buffer)
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        image.load_jpg_from_buffer(&buffer)
    } else {
        image.load_webp_from_buffer(&buffer)
    };
    if err != GdError::OK || image.is_empty() {
        return None;
    }
    let (w, h) = (image.get_width(), image.get_height());
    if w.max(h) > max_px {
        let s = max_px as f32 / w.max(h) as f32;
        image.resize(((w as f32 * s) as i32).max(1), ((h as f32 * s) as i32).max(1));
    }
    image.generate_mipmaps();
    ImageTexture::create_from_image(&image)
}

/// Print a one-line summary of the loaded song and difficulty.
fn log_song(song: &LoadedSong) {
    let info = &song.package.info;
    let diff = &song.difficulties[song.selected];
    let m = &song.beatmap;
    godot_print!(
        "[SongPlayer] {} — {} [{}] | {} {} (map v{}, info v{}) | {} notes, {} bombs, {} walls, {} arcs, {} chains | {:.0} BPM, {:.2} NPS, NJS {}",
        info.title(),
        info.song_author,
        info.mapper,
        diff.characteristic,
        diff.display_name(),
        m.version,
        info.version,
        m.notes.len(),
        m.bombs.len(),
        m.walls.len(),
        m.arcs.len(),
        m.chains.len(),
        info.bpm,
        m.nps(),
        diff.njs,
    );
    for w in &m.warnings {
        godot_warn!("[SongPlayer] {}: {w}", diff.beatmap_file);
    }
}
