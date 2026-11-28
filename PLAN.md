# FOSSaber — Project Plan

A rhythm-slashing VR game for Meta Quest 2 that plays community maps from **BeatSaver**,
with squishy Jell-O cubes. Uses our own name, art and sounds, and no assets from the original game.

---

## 1. Tech stack (decisions)

| Concern | Choice | Why |
|---|---|---|
| Engine | **Godot 4.7** + **Rust (godot-rust / gdext 0.5)** for all game logic; GLSL shaders for heavy work | Runs on Linux and Windows, has first-class OpenXR, exports a Quest APK; Rust gives fast, safe code for parsing, hit detection and mesh slicing |
| Platforms | **Linux + Windows** (PC VR, desktop fallback) and **Quest standalone** (Android arm64) | One Rust crate built for 3 targets; see README |
| XR | Godot OpenXR + **godot_openxr_vendors** plugin (Meta loader) | The same code runs on PC VR and on standalone Quest |
| Renderer | Mobile renderer (Vulkan) | Required for decent Quest 2 performance |
| PC tethered testing | **WiVRn** (or ALVR) over USB/Wi-Fi + Monado/SteamVR | ⚠️ Meta Quest Link (Air Link / Link cable) is **Windows-only**. On Nobara, WiVRn is the best OpenXR runtime for the Quest |
| Fast device testing | `adb` + Godot "One-click deploy" to the Quest over USB | Often faster than streaming. adb is already installed |
| Desktop testing | Desktop-mode fallback (mouse-look; fake hands later) | Lets us iterate on logic without wearing the headset |
| Map source | BeatSaver public API (`api.beatsaver.com`) | Search, sort, metadata, zip downloads |

## 2. Map format (what we have to parse)

A BeatSaver map is a `.zip` containing:
- `Info.dat` (or `info.dat`): song name, artist, mapper, BPM, `songTimeOffset`, audio filename, cover image, and difficulty sets (Standard, OneSaber, NoArrows, 360/90...). Each difficulty has its file, **note jump speed (NJS)** and **note jump offset**.
- Audio: `.egg` (Ogg Vorbis under another name). Godot loads it at runtime with `AudioStreamOggVorbis.load_from_buffer`.
- Difficulty `.dat` files. There are **three schema versions**, and we must support all of them:
  - **v2**: `_notes` (`_time` in beats, `_lineIndex` 0–3, `_lineLayer` 0–2, `_type` 0=red/1=blue/3=bomb, `_cutDirection` 0–8), `_obstacles`, `_sliders` (arcs).
  - **v3**: `colorNotes`, `bombNotes`, `obstacles`, `sliders` (**arcs**, the "line you follow"), `burstSliders` (**chains**), `bpmEvents`. Keys are short (`b`, `x`, `y`, `c`, `d`, `a` angle offset).
  - **v4**: notes are split into index arrays plus shared `colorNotesData` metadata. The audio/BPM data moves to a separate `.audio.dat`/BPMInfo file.
- A **loader layer** converts every version into one internal model: `Note`, `Bomb`, `Wall`, `Arc`, `Chain`, `BpmChange`. The rest of the game only ever sees that model.
- Lighting events: we ignore them at first and add simple light shows later.

## 3. Core gameplay design

**Spawning and timing**
- The song clock comes from the audio playback position (`AudioStreamPlayer.get_playback_position()` plus output-latency compensation), never from frame time. This prevents drift.
- Beats become seconds through the BPM map, which handles BPM changes.
- Jump distance comes from NJS and offset, using the community "half-jump duration" formula. Notes spawn far away, fly toward the player and land on the 4×3 grid at the hit time.

**Sabers**
- Sabers are attached to the controller grip poses, with an adjustable rotation offset in settings.
- **Hand tracking (no controllers needed)**: when bare hands are tracked, the grip pose is built from the
  hand joints (blade out of the thumb side of the fist, tilt adjustable), smoothed with a One Euro filter.
  Hands win over controllers when both report data. No haptics with hands, so touches also flash the blade.
- Each saber records a short history of tip and base positions (about 20 samples). The history is used for cut-plane estimation, swing angles and trail rendering.

**Hit detection, with grace**
- Hitbox: each cube's collision box is **larger than its visual**, roughly 0.5 m wide and 0.8 m deep along the travel axis. The swept volume between saber frames is tested so fast swings at 72–120 Hz can't tunnel through a cube.
- Direction check: the cut passes if the swing direction projected onto the note face is **within about 60° of the arrow**. This is generous, like the real feel. Dot notes accept any direction.
- Bad cut means wrong color or wrong direction. It breaks the combo and gives a small penalty. A miss is a note that passes the player.
- Bombs are hit by any saber contact. Walls drain energy while the player's head is inside them.

**Scoring** (community-standard model, 115 max per note)
- **Pre-swing, up to 70 points**: the angle swung before the cut. 100° or more gives full points.
- **Post-swing, up to 30 points**: the follow-through after the cut. 60° or more gives full points. It is measured over the next frames, so the score "finishes" a moment after the hit.
- **Accuracy, up to 15 points**: how close the cut plane passes to the cube center.
- **Chains**: the head scores up to 85, and each link is worth 20 flat.
- **Arcs**: no direct points. They give the player flow and guide them into the next note's pre-swing.
- **Combo multiplier**: x1, then x2 after 2 hits, x4 after 4 more, x8 after 8 more. A miss drops the multiplier one level and resets the combo.
- **Energy bar**: hits fill it and misses, bombs and walls drain it. Fail when it is empty, with an optional No-Fail modifier.
- **Ranks** from the percentage of the max possible score: SS ≥90, S ≥80, A ≥65, B ≥50, C ≥35, D ≥20, otherwise E.
- **Hit feedback**: floating score text, controller haptics, and color-coded accuracy.

## 4. Jell-O slicing (the signature feature)
1. **Phase A, simple**: on a cut, spawn two half-cube meshes that are pre-split along the cut plane (a CSG or cached split), each with a velocity and a spin.
2. **Phase B, real slicing**: a runtime mesh slicer cuts any convex mesh by the actual saber plane and caps the cut face with a "jelly interior" material.
3. **Phase C, Jell-O physics**: a **vertex-shader soft-body**. Each cube carries spring state (offset, velocity) driven by its own motion and by impulses. The shader wobbles the vertices with a falloff from the impact point. Sliced halves wobble on impact and while flying.
4. **Phase D, polish**: translucent subsurface-style material with Fresnel and refraction. These effects are cheap fakes so they stay fast on Quest. Add jiggle-squish sound effects, gel particles and splats on the floor.
- Performance budget: Quest 2 at 72/90 Hz. Shaders must stay mobile-friendly, and we pool every object (no allocations during play).

## 5. Menus and features (full VR game shell)
- **VR UI**: Godot `Control` scenes rendered onto 3D panels through a SubViewport, with laser-pointer interaction from the sabers or hands.
- **Menu layout**: three panels side by side like a triple-monitor desk (settings and modifiers left, Solo middle, song browser right), no main menu.
- **Song browser**:
  - The **Online** tab uses the BeatSaver API. It supports text search, sorting (Latest, Relevance, Rating, Curated), filters (difficulty, NPS, BPM, duration, ranked, mapper, tags, automapper exclusion) and paging. Cover art loads asynchronously, the audio preview plays, and Download fetches the zip.
  - The **Local library** tab lists maps in `user://maps/`. It supports search and sorting (title, artist, mapper, BPM, date added, best score) and favorites.
  - The **Detail panel** shows the cover, stats, characteristic and difficulty pickers, the leaderboard (local scores), and Play.
- **Settings**: player height (auto-measure button or manual), saber offset and rotation, note colors, NJS override, master/music/SFX volume, audio latency calibration, left-handed mode, reduce-motion options, and haptic strength.
- **Modifiers**: No Fail, No Bombs, No Walls, No Arrows, Faster/Slower Song, Ghost Notes.
- **Pause menu** (menu button): Resume, Restart, Quit. A short countdown plays before resuming.
- **Results screen**: score, rank, accuracy %, max combo, misses, good/bad cut counts, average swing scores, a "New best!" banner, and saving to local high scores.
- **Persistence**: JSON files in `user://` for settings, scores and the library index.

## 6. Project structure
```
jello_saber/
  project.godot
  jello_saber.gdextension
  addons/godotopenxrvendors/
  src/                   # Godot scenes (.tscn) that use the Rust node types
  assets/                # our own models, sounds, shaders, fonts
  bin/                   # built extension libs per platform (generated)
  tools/                 # build.sh / build.ps1 / deploy_quest.sh
  rust/src/
    game/                # SongClock, BpmMap, GameState, Settings, ScoreKeeper  (not `core`: that name shadows Rust's core crate)
    maps/                # model, info (Info.dat v2/v4), beatmap (v2/v3/v4 + audio data), source (zip/folder), package
    net/                 # BeatSaverClient (search, details, download, covers)
    gameplay/            # NoteSpawner, Note, Bomb, Wall, Arc, Chain, Saber, CutDetector
    jelly/               # MeshSlicer, JellyBody (jelly shaders live in assets/)
    ui/                  # menu logic, song browser, settings, results, VR pointer
    mods/                # Lua 5.4 modding: ModHost, sandboxed runtimes, the Lua API, GitHub installs
    (tests: `cargo test`: pure-Rust parsers, scoring, timing math, no engine needed)
  mods/                  # mods shipped with the game (each: mod.json + main.lua)
  docs/modding.md        # the modding guide and API reference
  export_presets.cfg     # Quest / Linux / Windows exports
```

## 7. Milestones (each one is playable and testable)

| # | Milestone | Done when |
|---|---|---|
| **M0** ✅ | Environment setup | Godot 4 + Android SDK/JDK installed, an empty XR scene runs on the Quest via APK **and** tethered via WiVRn, and we can see our hands |
| **M1** ✅ | Sabers | Two colored sabers track the controllers **or bare hands**, with trails and haptics/flash on touch |
| **M2** ✅ | Map loading | Load a local BeatSaver zip (v2, v3 **and v4**), parse it into MapModel, play the `.egg`. Unit tests for the parsers |
| **M3** ✅ | Notes fly and get hit | Notes spawn, sync to the music, and get cut with the forgiving hit detection and direction check. Plain cubes split in two |
| **M4** ✅ | Scoring and game loop | 115-point scoring, combo, multiplier, energy, fail, end of song, results screen, local high scores |
| **M5** ✅ | Bombs, walls, arcs, chains | Every object type works |
| **M6** ✅ | VR menus and settings | Main menu, laser pointer, settings including height calibration, pause menu, modifiers |
| **M7** ✅ | Song browser | BeatSaver search, sort and filter, previews, downloads, and a local library with search and sort |
| **M8** ✅ | Jell-O v1 | Runtime plane slicing with a jelly interior cap, and a wobble shader on cubes and halves |
| **M9** ✅ | Jell-O v2 and graphics | Translucent material, particles, environment, simple lighting events |
| **M9c** ✅ | Graphics pass | A 360° night-time venue (worn concrete floor with reflections, panelled walls, pillars, trusses, stage, LED screen, skyline, sky), haze, light shafts and spotlights, new sabers, a restyled menu, and a Graphics quality setting |
| **M9b** | Sound design | Hit, miss, bomb and jiggle-squish sounds. **On hold**: the sounds will be made by hand |
| **M10** | Ship | Quest performance pass (72/90 Hz locked), signed release APK, sideload instructions |
| **M11** ✅ | Mods | Lua 5.4 mods (one `main.lua` entry point + `mod.json`) that change the notes, sabers, sounds, colours, scenery and gameplay; a Mods menu that turns them on and off live and installs from GitHub; `docs/modding.md`; a shipped example mod (Voxel Farm) |

**M2 notes**: checked against 7 real BeatSaver maps (2020–2026, v2.0–v3.3), loading every difficulty.
v4 is covered by handwritten fixtures, since no v4 map turned up in the sample. Maps load on the main thread (~60 ms on Quest
for a typical map; very large lighting-heavy maps take ~0.5 s on PC), so move loading to a background thread in M7.
Label3D's default font has no CJK glyphs; add a fallback font in M6/M7.

**M3 notes**: notes appear one half jump early (community HJD formula, `game/jump.rs`), rise from the bottom row to their
layer, and cross the hit plane (`HIT_Z` = 0.6 m in front of the player) on the beat. Hit detection sweeps the blade
between frames in note-local space, so the note's own motion counts and fast swings can't tunnel. The hitbox is
0.5 × 0.5 × 0.8 m, the arrow tolerance is 60°, and a blade moving slower than 0.8 m/s across the face doesn't cut. Cut cubes are split by the
real saber plane with a convex slicer (`jelly/slicer.rs`, which already covers Phase B's slicing for boxes) and the halves wobble with the M1 spring.
The desktop `--demo` autoplayer cuts the demo Hard chart 76/76. Bombs, walls, arcs and chains are parsed but not shown yet (M5).
Halves still build a small ArrayMesh per cut; cache or pool these in the M10 performance pass.

**M4 notes**: swing rating (`game/swing.rs`) follows the blade direction (base → tip) through the saber history (now 64
samples): the pre-swing sums the rotation over the last 0.4 s until the blade turned the other way, and the follow-through is
fed one frame at a time after the cut until it reverses, reaches 60° or 0.4 s pass (a new cut by the same saber also ends it).
Steps under 0.4° are treated as tracking jitter. Accuracy is the cut plane's distance from the cube centre, full points at 0 and
none at 0.24 m (the community 0.3 range scaled to our 0.4 m cube). `game/score.rs` holds the multiplier ladder, energy
(start 0.5; +0.01 good, −0.10 bad, −0.15 miss/bomb, −1.3/s in walls), ranks and the max-score formula (tested against the
closed form). The live % is against the notes judged so far, so a finished run's % is against the whole chart.
High scores live in `user://scores.json`, top 10 per level keyed by the BeatSaver level hash (SHA-1 of Info.dat plus the
difficulty files) + characteristic + difficulty. Failed runs, seeked ("practice") runs and No-Fail runs that ran out of energy
aren't saved. Failing winds the music down (pitch and volume) and shows the results. `--no-fail` turns No Fail on until the
M6 modifiers menu exists. Seeks are now told apart from clock jitter by a seek counter on `SongPlayer` (the M3 time-jump
heuristic misread 70 ms audio-clock corrections as seeks and re-armed cut notes), and the clock no longer snaps back for
small corrections. The desktop autoplayer now turns the blade through each swing (115° wind-up, 70° follow-through) and
full-combos the demo Hard chart at about 86–89% (S).

**M5 notes**: bombs and chain links share the note pool. A bomb goes off at any blade touch (any saber, any speed;
0.36 m hitbox) and breaks the combo (−0.15 energy); bombs that fly past are fine. Chains (`gameplay/chain.rs`): the colour
note at the chain's beat and cell becomes the head (one is made from the chain data if the map has none), worth up to 85
(pre-swing + accuracy, no follow-through). The links sit on a quadratic Bézier that leaves the head along its arrow
(control point half the head–tail distance out), with beats interpolated the same way, and each one scores a flat 20 when
the right saber touches it in any direction. Walls (`gameplay/wall.rs`, `walls.rs`, `assets/shaders/wall.gdshader`):
lanes are 0.6 m, wall units 0.65 m from the floor (a crouch wall starts at 1.3 m), and the front edge reaches the hit
plane on the beat. The head (the XR camera, an 8 cm sphere) going in breaks the combo once and drains 1.3 energy/s while
inside, the walls glow brighter as a warning, and a blade inside a wall buzzes. Arcs (`gameplay/arc.rs`, `arcs.rs`) are
cubic Béziers (control points `multiplier × 0.6 m` along the head's cut direction and back from the tail's), drawn as
one camera-facing ribbon mesh. Each point rides where a note due at that moment would be, and the ribbon disappears
as it reaches the hit plane. The mid-anchor (S-twist) mode isn't drawn yet. Wall heights don't follow player height until the
M6 settings. Chain heads count their 0 follow-through in the results' average cut.
The desktop autoplayer carries each chain swing past the last link, waits instead of moving its blade into a bomb's
path, and moves a stand-in head (the grey ball) to lean or duck out of the walls (`--no-dodge` makes it stand still). It
full-combos the demo Hard chart (84 notes incl. 8 links, 12 bombs, 5 walls, 3 arcs) at about 91% (SS) with no bombs or
walls hit; with `--no-dodge` it walks into the duck wall once. The demo's bombs moved to the bottom corners: they
used to sit in the cell the red saber had just swung up through, half a beat later, which is a mapping error.

**M6 notes**: menus are Godot `Control`s drawn into a `SubViewport` on a quad (`ui/panel.rs`; the viewport only renders
while the panel is shown). Each saber is a pointer (`ui/pointer.rs`): a laser along the blade, and a click is the trigger
or a *poke*, pushing the blade tip 2 cm through the panel after it was in front of it, so bare hands can use every menu.
Button signals only queue actions, which `MenuSystem` (`ui/menu.rs`) works off in its own `process`, so no handler runs
while a panel is borrowed. Since the FOSSaber rename the menu is three panels side by side, the side ones turned 50° in
toward the player around their inner edges (all on composition layers in XR): Settings on the left (Modifiers / Player /
Sabers / Audio / Comfort tabs, and the latency calibration: tap along to a metronome; median offset,
`game/calibration.rs`), Solo in the middle (paged list of local maps, cover, details, difficulty, best score, Play,
Quit), the song browser on the right (behind a *Browse BeatSaver* button, so nothing goes online unasked). Each panel
keeps its own screen; the keyboard opens on the panel whose search box it types into. Solo's song preview stays quiet
while the browser was used last or the calibration is up. Pause takes the middle panel alone, and a button strip sits
under the results (Retry / Pick another song). The button under the pointer pops out of its panel in 3D (`ui/pop.rs`): a solid slab 4 cm proud
and 6% bigger on a spring, its face cut live from the panel texture with a lit bevel, rounded walls shaded as if lit from above (baked into vertex colours, the menus have no lights) under a neon rim, and a soft shadow; pressing sinks it.
Pointers hit the raised face, mapped back onto the button, so hover doesn't flicker at its edges from an angle.
`GameSession` (was `MapPreview`) owns the song loop with phases Menu → Playing ⇄ Paused → Countdown (3 s) → Results.
Pausing: the controller menu button, Space/Escape, or the headset losing focus (the Quest system menu, which is
also how bare hands pause). Settings (`game/settings.rs`, `user://settings.json`, saved on every change, clamped on load):
player height (manual or measured from eye height + 10 cm; the note grid and walls move by half the difference to 1.80 m),
left-handed (the map is mirrored with hands swapped, `maps/mirror.rs`, and the colours swap), NJS override, six colour
presets, saber offset/tilt, vibration strength, Master/Music/SFX buses, audio latency (the song clock is held back by it),
reduce flashing (no beat flash) and calm cut halves. Modifiers (`game/modifiers.rs`): No Fail, No Bombs −10%,
No Walls −5%, No Arrows −30% (every note a dot), Ghost Notes +10% (cubes vanish at 40% of the approach, arrows at 75%),
Faster 120% +8% / Slower 85% −30% (the playback rate; notes fly in song time, so they speed up too). The multiplier
scales the saved and shown score, not the percentage or rank; score entries carry the modifier tags. `--demo` and
`--ui-script="Solo;Play;wait 3;pause;Resume"` (clicks buttons by their text through the panel input path) run with
default settings (`--mod=no-bombs,ghost,faster`, `--left-handed`, `--no-fail`) and never save them. Label3D/Control text
gets a `SystemFont` fallback chain (Noto CJK, Droid Sans Fallback, Windows CJK fonts) behind the default font. On Linux
Godot's own system fallback already rendered CJK, so this matters on Quest, where it is **not yet checked on the device**.
The song browser button is a disabled placeholder until M7. The pointer and poke paths are unit-tested, and the desktop
covers them through the mouse and the UI script, but they still need a check in the headset.

**M7 notes**: *Solo* became the local library and the *Song Browser* is the online part. They link to each other
("Get more songs…" / "My songs") rather than being two tabs of one screen. The library (`maps/library.rs`, engine side in
`map_library.rs`) caches each map's names, BPM, playable difficulties and level hash in `user://library.json` by path,
size and modification time. New or changed maps are indexed on a background thread (zips are read entry by entry from
disk, `ZipFileSource`), so a big library doesn't stall the menu. It searches every word across title, artist, mapper
and file name, and sorts by title, artist, mapper, BPM, newest or best score (best accuracy on any difficulty).
Favourites are kept by level hash. Maps now load on a background thread too (`PlayableMap`, `SongPlayer::load_async`);
only the Ogg stream is made on the main thread. Switching difficulty is still synchronous, which takes a few tens of
ms, up to ~0.5 s for huge lighting-heavy maps. Solo has separate characteristic and difficulty steppers
(`maps/model.rs`), the top three local scores, a ★ toggle, and the selected song's preview (Info.dat's preview start,
looped with fades). The on-screen keyboard (`ui/keyboard.rs`) also takes desktop typing.
The browser (`net/beatsaver.rs`, `net/http.rs`, `ui/browser.rs`) uses Godot's `HTTPRequest` (TLS on every platform) on
three lanes: search (1), covers and previews (3), downloads (1, streamed to `user://maps/.downloads/*.part`, then moved to
`user://maps/<id> (<song> - <mapper>).zip` and indexed; a zip that isn't a readable map is deleted again). The
User-Agent is a generic `FOSSaber/0.1 (Godot)`, and requests only go out on player actions. BeatSaver applies every filter
except difficulty, which it has no parameter for. That one is applied here, and the list fetches more pages (up to 5 per
page turn) until a filtered page is full. The mapper filter is just the text search, which matches mapper names. AI-made maps
(`automapper` left out) and Noodle/ME maps (`noodle=false&me=false`) are hidden by default. Our level hash matches
BeatSaver's (checked on a real download), so "in your library" is exact. Downloads also match by the `<id> (` file
name prefix. Sort, filters and the search text aren't saved between runs yet. Checked on the desktop (search, filters,
paging, covers, preview, download, play, library search/sort/favourites) with `--ui-script` and its new `shot` step. Linux,
Windows and Android builds compile, but none of it is **checked in the headset yet**, including Quest networking (the
export already has the INTERNET permission).

**M8 notes**: every cube is a soft body (`jelly/body.rs`, `JellyBody`) made of two damped springs played back by a vertex
shader (`assets/shaders/jelly.gdshaderinc`, included by `jelly_body`, `jelly_cap` and `jelly_mark.gdshader`). The **sway**
spring is how far the outer parts lag the core: each vertex moves by `sway × (r / 0.3 m)²`, so the middle stays put and
the corners swing. The **dent** spring pushes the surface in around an impact point (15 cm falloff, along the radial
direction rather than the face normal, which would crack the flat-shaded mesh open at its edges). Both add a small
surface ripple, and the normal is bent with the surface from two extra samples. The springs run on the CPU and reach the
shaders as two instance uniforms (`jelly_sway`, `jelly_dent`), which are only sent while something moves, so the
materials are shared. Cubes in flight sway with their path's own acceleration (inertia 3; the rise braking onto its row,
then a jiggle when it lands) after an upward 0.5 m/s fling as they pop in. The arrow and dot use the same shader with
their offset on the cube (`jelly_origin`), so they bend with the face. The dot is now a flat disc mesh so it needs no
rotation. Cut halves get a 2 m/s kick along the swing and a 1.5 m/s dent where the blade left the cut face, about
6 cm and 3 cm of bend (clamped at 7 and 6 cm). They ring out over the flight; in free fall the jelly feels no push of its
own. Calm debris halves both. The old whole-node squash basis is gone. Meshes are tessellated for the vertex shader:
cubes are 4×4 per face (`BoxMesh` subdivisions); the slicer's halves are split so no triangle edge is over 10 cm
(`jelly/tessellate.rs`, at most 4² per fan triangle, ≤ ~450 triangles per half). The cut face (`jelly_cap.gdshader`) is the
jelly interior: unlit, glowing in the core of the old cube and darker toward its skin, with a thin pale rind and a few
tiny suspended air bubbles (one hashed cell per 4.5 cm). It is worked out from the position inside the original cube
(`jelly_core`/`jelly_half` per piece), so both halves line up. Bombs aren't jelly: their shards keep the plain materials
and stay rigid. Checked on the desktop with screenshots, including a debug colouring that showed the spring values
reaching the shaders, and the autoplayer still full-combos the demo Hard chart. **Not yet checked in the headset**, including
the Quest GPU cost (it should be small: the vertex work skips cubes at rest and there is nothing new per pixel on the bodies).
Desktop runs are uncapped (vsync is off for XR) at ~1,700 fps. The 64-sample saber history then only spans ~40 ms, so
the autoplayer's pre-swing rates ~21/70 (≈57%, B). Pass `--max-fps 90` to get the headset numbers (≈89%, S). The M10
pass could make the history time-based.

**M9 notes**: lighting events are parsed from every schema into `Beatmap::lights` (`LightEvent`: the five groups'
off/on/flash/fade/transition in the left, right or white colour with a brightness; colour boost; ring spin and zoom; left/right
laser speed): v2 `_events`, v3 `basicBeatmapEvents` + `colorBoostBeatmapEvents`, and the v4 lightshow file
(`lightshowDataFilename`, `basicEvents`/`basicEventsData`, `colorBoostEvents`/`colorBoostEventsData`). A missing brightness
reads as full. v3 group lighting (`lightColorEventBoxGroups`) is environment-specific and isn't read: maps lit only that
way (most 2025 maps in a sample of six) and maps with no lighting get a show made from their notes (`auto_lights`: side
lasers flash with each hand's notes, back lasers and rings pulse every bar, rings spin every other bar). Left-handed
mode mirrors the lights with the notes. `game/lightshow.rs` turns the events into colours as a pure function of song time
(seeks and pauses need nothing special): flash = 2× burst, a little whiter, settling back in ~0.5 s; fade = the burst dying out
over 1.5 s; a transition blends from the previous state and arrives on its beat; boost swaps in paler, brighter colours.
The light colours are the saber colours. The arena (`arena.rs`, `assets/shaders/arena_light.gdshader`, one additive unlit
material per group) is procedural: a fan of six back lasers 62 m out, a tunnel of ten octagon rings (they spin 1/8 turn per
event, rippling ring by ring, and zoom between 4 and 6.5 m apart), four sweeping lasers on each side, and centre strips
along the lane edges plus a ring around the player. In the menus it breathes slowly in the saber colours, and a song's show
blends in over 0.5 s. The overall light goes to the `jelly_env_light` global shader parameter (declared in
`project.godot`) and tints the floor's emission. **Reduce flashing** now also plays flashes as plain on, fades slowly
without the burst, caps the brightness at 1 and low-passes every light (0.3 s), so nothing strobes.
The cube body (`jelly_body.gdshader`) is translucent (alpha-blended, no screen texture): each pixel traces its view ray
through the original box in object space (and stops at the cut plane on a half: the `jelly_cut` instance uniform), so thin
edges let the background through and the middle looks deep (Beer–Lambert, 3.5/m). A glowing heart (a sphere of 0.55× the
smallest half size) floats inside with real parallax, grazing angles go opaque with a sheen, and the arena light glows
inside, filtered by the jelly's colour. Cuts throw gel droplets (`jelly/droplets.rs` simulation, `gel_fx.rs` drawing two
MultiMeshes with one buffer upload each per frame): 12 per good cut, 4 per chain link and 7 per bad cut, along the swing and
out of both cut faces. They fall under gravity and leave lumpy splats on the floor that fade over 3–4.5 s (pools of 256
droplets and 96 splats). With calm cut halves the droplets fly at half speed. Bombs now burst into 36 sparks instead of splitting into shards.
Checked on the desktop with screenshots (demo map, generated show; a real v2 map with 2,051 light events, its own show;
the menu glow) and with 6 real maps through `real_maps`. The autoplayer still full-combos the demo Hard chart (89.3–89.6%, S,
at `--max-fps 90`). The sparks weren't seen on screen (the autoplayer never touches a bomb), and no real v4 map was available,
so the lightshow file is only checked against a handwritten fixture. **Not yet checked in the headset.** The Quest GPU cost
is the open question for M10: the translucent cubes and halves are blended (overdraw) and run about 40 ALU ops per pixel for
the ray, and glow was already on.

**M9c notes (graphics pass)**: the bare 20 m plane became a venue (`stage.rs`), all procedural and merged into one mesh
per material (`mesh_build.rs`: boxes get world-aligned UVs in metres, so textures line up across boxes). Room: side walls
at ±22 m, the far wall at −80 m and the back wall at +14 m, painted metal panels over a concrete plinth with a steel
coping and a louvre band. Concrete pillars every 12 m carry four box trusses (z 0, −24, −48, −72) at 15 m. Behind the
player there's a stage with steps, a 20 × 7.5 m LED screen (`led_wall.gdshader`: two wobbling jelly cubes and level bars in
the show's colours, drawn as LED dots up close), a neon "JELLO SABER" sign, speaker stacks and a crowd barrier. Outside
there are 90 seeded towers with lit windows and roof beacons (`city.gdshader`) under a static night sky (`night_sky.gdshader`:
no TIME, so the reflection cubemap is never rebuilt).
**Textures**: `tools/make_textures.py` (numpy + Pillow; all noise by FFT spectral synthesis, so everything tiles) writes
polished concrete (2 m slabs with saw-cut joints, aggregate, pores, cracks, scratches, stains, wet patches) and painted
metal panels (seams, bolts, ribs, grime streaks, worn edges): albedo, OpenGL-style normal and a packed ORM (concrete:
occlusion, roughness, wetness; panels: occlusion, roughness, metalness), plus a haze noise texture. They're imported
VRAM-compressed with mipmaps (BPTC/S3TC on PC, ETC2/ASTC on Quest), normals as two channels. The walls, pillars and stage
use `surface.gdshader`, which also washes the show's overall colour over them as bounce light.
**Reflections**: Mobile has no SSR, so the arena builds every light shape a second time under a node scaled −1 in y
(`Reflections`). These mirror copies are drawn first (render priority −2) with the `mirror` mode of `arena_light.gdshader`:
fatter and fainter the deeper they are, soft edged, and clipped to the room. The floor (`floor.gdshader`, priority −1,
alpha-blended, depth-writing) is see-through where it's glossy: mostly in the wet patches and at grazing angles. Below
the floor the sky draws its own dark mirror image, so nothing wrong shows through.
**Atmosphere** (Mobile has no volumetric fog either): exponential plus height fog, whose colour and the ambient light
follow the show every frame. Every laser sits in a shaft of lit haze (`beam_haze.gdshader`: the closest distance from the
view ray to the beam's axis gives a Gaussian glow, brighter when looking along the beam, with drifting smoke). Ten
spotlights hang from the trusses (`spot_cone.gdshader`) and sweep slowly, with a pool of light on the floor that follows
each one. There are also three drifting layers of low stage fog (`haze_sheet.gdshader`) and 700 dust motes
(`dust.gdshader`, one mesh: the vertex shader drifts them, wraps their box round the camera and billboards them).
Neon strips on the pillars, wall tops, plinths, stage edge and trusses belong to the show's light groups and are merged
into one mesh per group (`Bars`). Five omni lights in the group colours light the floor and walls, and each group's colour
is also a global (`arena_light_*`, for the LED screen). The tone mapper is now AgX, with softer bloom.
**Sabers**: a hilt built from parts (pommel with a glowing cap, a ribbed grip, a collar with a lit ring, vent slots and a
flared emitter); a blade core that is white-hot in the middle and saturated at the edges (`saber_blade.gdshader`); a
camera-facing glow ribbon with Gaussian falloff and rounded ends (`saber_glow.gdshader`); a trail coloured by age and
across its width (`saber_trail.gdshader`); and an omni light on each blade, which lights the floor, cubes and hands.
**Menu**: a deeper translucent panel, buttons with a lit top edge and a glow on hover, neon-glow headings, a two-tone
logo, and a steel bezel with neon edges and a soft halo behind every 3D panel.
**Graphics setting** (Settings → Comfort, `graphics.rs`, saved as `graphics`): Low / Medium / High, with High the default on
PC and Medium on Quest. Costly nodes join the `gfx_medium`/`gfx_high` groups. Low drops the floor reflections, haze
shafts, spotlight cones, dust, blade lights, two fog layers and three show lights. Demo runs take `--graphics=`, and
`--view=x,y,z,yaw,pitch` places the desktop camera for screenshots. On the desktop (uncapped, 1280×720) the demo runs at
about 1,040 fps on High and 1,170 on Low, versus about 1,700 before this pass. **Not yet checked in the headset**,
including the Quest GPU cost of the alpha-blended floor, the haze layers and the omni lights. That belongs to M10, and the
tiers are there so effects can be cut without code changes.

**Feel and graphics pass (2026-11-25)**, after a headset test:
- **Menu glow fix**: the main menu is a composition layer *behind* the eye buffer, seen through a punched hole, so the eye
  buffer's alpha decides what covers it. Additive shaders wrote alpha 1 over their whole card, which drew an opaque black
  box around the saber glow over the menu. Every additive shader now goes through `additive.gdshaderinc` (alpha = the
  light's brightness, colour divided back out, so the scene looks the same and empty parts of a card cover nothing).
- **Grace**: a good cut only has to pass through a generous box (0.8 m across the swing, 0.6 m along it, 1 m deep; dots
  0.72 m square), while a bad cut (wrong saber, or a wrong-way swing) has to touch the cube itself (0.42 m), so grazing the
  other colour or clipping a note on the wind-up does nothing. The swing direction is judged on this frame's blade motion
  *and* the last 35 ms of it, the better one counting, within 70° of the arrow.
- **Arrivals**: objects fly in from 40 m further down the track, braking hard to the jump speed exactly as the jump begins
  (`grid::fly_in`), rising from a little below and growing from 35% size, and cubes arrive turned off their angle
  (`arrival_tilt`) and settle with a small overshoot by 42% of the jump (`NotePath::settle`). Walls fly in the same way.
  Hit detection still uses the real path and angle.
- **Looks**: walls are energy volumes (`wall.gdshader`: the view ray is traced through the box and samples drifting
  filaments, with premultiplied alpha so the field darkens what's behind it); the track is a glossy hex-panelled floor
  (`track.gdshader`) whose seams pulse on each beat and that fakes reflections of the show; the rings are segmented
  octagon frames with arcs, ticks, corner chevrons, a chasing light and soft halos (`arena_ring.gdshader`); a haze sheet
  glows at the end of the tunnel (`haze.gdshader`); cut sparks are additive streaks that bounce along the track
  (`spark.gdshader`, `GelSim::cut_sparks`).
- **Quest 2 at 90 Hz** (was 72): Medium graphics, 1.25×, 2× MSAA (the project's `msaa_3d=2` is 4×). See the README on
  measuring with `ovrgpuprofiler` while the headset sits on a desk.

**Saber styles pass (2026-11-26)**: the object sabers (`saber_models.rs`, `saber_prop.gdshader`) got a second look.
- Each saber's omni light sat inside its own blade and blew a white spot onto the middle of it. The object models now live
  on render layer 11 (left) or 12 (right), and each light's cull mask leaves out its own layer. The saber's colour comes
  back as a soft even glow over the model (stronger with the touch flash), a saber-tinted reflection on steel, and parts
  dyed with it (vertex alpha below 1: the baguette's ribbon, the fish's fins and lateral line, a touch of the katana's cord).
  Metal also reflects a dim fake room around the studio band, so it never goes black.
- Triangles are now wound to match their normals (Godot flips the normal of a back face on a double-sided material, so
  half the old faces were lit from inside).
- Blades take a ridge position (`Mesh::blade(.., ridge, ..)`) and UV.y runs across them, so the shader knows the polished
  edge bevel from the flat. Each blade has its own finish: the katana a frosted temper line with sparkling crystals along
  it, the chef's knife Damascus layers, the cleaver black hammered forge scale with a ragged edge above a brushed flat.
- Fittings: a brass habaki and washers, an iron guard with a gold rim, a handle wrap drawn in the shader (diamonds of
  ray skin with a gold ornament under the cord); a rounded steel bolster, the tang showing along the handle, flush rivets
  and an end cap; a steel ferrule and brass rivets on the cleaver.
- The baguette and the fish are built with `Mesh::tube` (any cross-section, smoothed normals). The loaf is flat
  underneath with pointed ends, blistered crust, flour, and score cuts whose signed distance rides in UV2 so the shader
  draws crisp pale crumb and dark lips; the cuts' lips also stand up in the mesh. A ribbon and bow in the saber's colour.
  The fish is a mackerel: scales, wavy bars, gill covers, a mouth, round glossy eyes, rayed fins (forked tail, two
  dorsals, anal, pectorals) and twine where it meets the stick.
- Fine patterns (scales, fine brushing, sparkles, crumb grain) fade out once they are smaller than a pixel (`fwidth`), so
  they don't shimmer at a distance. `--showcase=<yaw>` holds the sabers still for close-up screenshots.
**Not yet checked in the headset**, including the prop shader's GPU cost on Quest (the baguette is the heaviest mesh,
about 9,000 triangles per hand).

Stretch goals: replays, a practice mode (start time, speed), 360/90-degree maps, Lightshow, mod-style "Noodle" ignore warnings, and a BeatLeader/ScoreSaber-style online leaderboard.

**M11 notes (mods)**: `rust/src/mods/`. Lua is mlua 0.12 with Lua 5.4 built from source, so it
cross-compiles with the NDK and mingw like everything else. Each enabled mod gets its own Lua
state with only the safe libraries, a `require` that only sees the mod's folder, a 256 MB memory
cap and a time budget per call (10 s to load, 0.25 s per event; an instruction-count hook stops
runaway loops). The game and Lua never call each other while holding a borrow: mods write
overrides into a thread-local `mods::State` (note and saber models, sound slots, colours,
hidden scenery) that the note field, sabers, hit sounds, arena and main scene read; the game
pushes events that `ModHost` (process priority 15, after the note field) dispatches the same
frame. The only synchronous calls are the `chart` hook (from `GameSession::start`) and the
per-note `note_update` hook (from `NoteField::update_notes`), and the API functions they can
reach never bind a game node. Any change reloads every mod from scratch and bumps
`State::generation`, which is how sabers, notes and scenery know to rebuild; colours have their
own counter so a mod can change them every frame cheaply. Mod models use one shader
(`mod_model.gdshaderinc`: vertex colour × texture × tint, alpha cut-out, a per-instance clip
plane so a cut note is the same mesh twice with each half discarded past the cut plane and a
cap colour on the back faces, and fog from two shader globals). GitHub installs fetch
`api.github.com/repos/<o>/<r>/zipball[/<ref>]` with the existing `HttpLane`, unpack the
shallowest folder with `mod.json` + `main.lua` to a staging folder and only then replace the old
copy. Enabled mods are kept in `user://mods.json`, mod data (`storage.*`) in
`user://mod_data/<id>.json`. Exports pack `mods/*` (include filter); a shipped mod's imported
assets (PNG, OGG, glTF) load through `ResourceLoader` in exports, since the originals aren't packed.

## 8. Risks and notes
- **Linux and Quest tethering**: Link doesn't exist on Linux. WiVRn is the plan; the APK deploy is the fallback.
- **Map format variety**: many maps use v3/v4, and some rely on mods (Noodle Extensions, Chroma). We support vanilla features and skip or warn on modded requirements (`_requirements` in Info.dat).
- **Audio latency** on Bluetooth or the Quest: a calibration screen fixes it.
- **Quest 2 GPU limits**: the jelly effects must be shader fakes, not real physics simulation.
- **Legal**: our own name and assets only. BeatSaver maps are user content downloaded by the player for personal use. We respect the API's rate limits and use a generic User-Agent.
