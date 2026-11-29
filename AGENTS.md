# AGENTS.md

FOSSaber: VR rhythm game. Godot 4.7.2 (Mobile renderer, OpenXR) + Rust GDExtension (gdext 0.5) holding
**all** game logic. Targets Quest 2 standalone (Android arm64) and PC VR (Linux/Windows; macOS untested).
Internal names still say `jello_saber` / `JelloSaber` (crate, package `com.jellosaber.game`, `user://` dir).
Roadmap: [PLAN.md](PLAN.md). Mod API docs: [docs/modding.md](docs/modding.md).

## Layout
```
project.godot, jello_saber.gdextension   project + extension manifest (reloadable = true)
src/main/*.tscn                          scenes; node types are Rust classes
rust/src/                                the crate (ignored by Godot via .gdignore)
  game/ maps/ gameplay/ jelly/           pure logic (scoring, map parsing v2/v3/v4, hit detection, mesh slicing): unit-tested
  mods/                                  Lua 5.4 runtime (mlua) + API exposed to mods
  ui/                                    VR menu panels (OpenXR quad layers), widgets, pointer
  net/                                   BeatSaver client, HTTP lane
  *.rs (top level)                       Godot nodes: note_field, game_session, main_scene, saber, arena, audio...
assets/shaders/                          .gdshader files; assets/maps/jello_demo.zip = bundled demo map
tools/                                   build/deploy/Quest helpers (.sh for Linux/macOS, .ps1 for Windows)
bin/, build/, android/                   generated, gitignored
```

## Build / test
- `tools/build.sh [debug|release] [native|linux|windows|macos|android|all]` → `bin/<platform>/<profile>/`. Editor hot-reloads after a build.
- `godot4 --path .` runs; no XR runtime → desktop mode. `cd rust && cargo test` (≈250 tests). Real maps: `JELLO_MAP_DIR=~/maps cargo test real_maps -- --ignored`.
- Quest: `tools/deploy_quest.sh [--log]` (build arm64 → export "Meta Quest" preset → adb install → launch). APK in `build/quest/`.
- CI (`.github/workflows/ci.yml`): `cargo test` + a headless `--demo` smoke run (`.github/scripts/smoke.sh`) on Linux/Windows/macOS. Release (`release.yml`): a `v*` tag builds all four packages and publishes the GitHub release; the APK is signed from the `ANDROID_KEYSTORE_*` repo secrets. Bump `version` in `rust/Cargo.toml`, `project.godot` and `export_presets.cfg` (and the Quest `version/code`) before tagging.
- Regenerate assets: `python3 tools/make_demo_map.py` (numpy, ffmpeg+libvorbis), `python3 tools/make_textures.py` (numpy, Pillow) then `godot4 --headless --import`.

## Running headless / without a headset
Flags go after `--`: `godot4 --path . --xr-mode off --max-fps 90 -- --demo`.
- `--demo` skips menus, autoplayer cuts notes (`--no-dodge`, `--no-bot`), `--map <zip>`, `--mod=no-bombs,ghost,speed=1.5`, `--no-fail`, `--left-handed`, `--saber=katana|chef_knife|cleaver|baguette|fish`, `--jello`, `--mods=a,b`, `--showcase=<yaw>`.
- `--ui-script="Play;wait 3;pause;shot paused;Resume"` clicks buttons by text (`Title*` = prefix); `shot` saves window + panels to `user://screens/`. `--view=x,y,z,yaw°,pitch°` moves the camera (`0,1.55,1.3,0,-4` shows all 3 panels).
- Isolate test downloads: `XDG_DATA_HOME=/tmp/jello godot4 ...`.
- Render debugging: `--diag --perf --msaa=0|2|4 --foveation=0..3 --scale= --hz= --tonemap= --menu-layer=under|front|off --hide=Lane,Arena,NoteField --park-sabers`.
- Quest (debug APK): `tools/quest_args.sh <flags>` writes `user://debug_args.txt` and restarts (no args clears); `tools/quest_shot.sh out.jpg` screenshots the compositor and fakes proximity so the headset stays awake on the desk; `tools/push_maps_quest.sh`, `tools/push_mod_quest.sh` (use `run-as`).
- Desktop keys in a song: Space/Esc pause, N next map, D next difficulty, R restart, ←/→ seek (practice), C/X checkpoint.

## Hard-won rules
- **Foveation off** (`xr/openxr/foveation_level=0`). With MSAA on Quest 2 it renders only the clear colour; MSAA off is ~27 fps. `xr_boot` sets 4× MSAA everywhere (`--msaa=` to profile).
- **Perf budget**: Quest 2 at 90 Hz = 11.1 ms. An empty frame is already ~7 ms; a song ~8.3 ms avg / 9.3 ms worst. Measure with `adb shell "ovrgpuprofiler -t -s 2"` (sum Binning+Render+StoreColor, skip Preempt), **not** VrApi `App=` or `--perf`: on a desk the system shell preempts and inflates wall-time.
- Never sample an OpenXR composition-layer panel's viewport texture in 3D: it's black.
- Never hide a composition layer or change `render_target_size_multiplier` mid-session: Godot destroys the old swapchains while the GPU/compositor still use them (GPU page faults, multi-second freeze, compositor crash on Quest 2). Panels park their layer instead (`panel.rs`); render scale applies at launch only (`xr_boot`).
- Thin bright lights alias at any resolution: MSAA shades once per pixel and the tonemapper clips at 1.0, so a smooth over-bright profile becomes a hard bar. Widen to >= ~1.6 px and clip-then-average across the pixel in the shader (`laser_line`, `pointer_laser`). Scale such pixel minimums by the `line_px_scale` global (√render scale, set by `xr_boot`): in raw eye pixels they look identical at every resolution.
- After `ovrgpuprofiler -e`, run `adb shell ovrgpuprofiler -d`: left on, its hook makes the compositor crash-prone.
- Song time comes from audio playback position + latency, never frame time.
- Map schemas v2/v3/v4 all convert to one internal model in `maps/`; the rest of the game sees only that.
- Paths: `user://` = `~/.local/share/JelloSaber/` (Linux), `%APPDATA%\JelloSaber\` (Windows), `~/Library/Application Support/JelloSaber/` (macOS), app-private on Quest. Files there: `settings.json`, `scores.json`, `library.json`, `maps/`, `mods/`, `mod_data/`.

## Design direction (user preferences)
- Menus: three side-by-side panels, UI only, in a vast dark hall (polished floor, glass hex track). No beams, smoke or dust. Terse panels: no hint/help text. Blade-cut style: tight chamfered corners, lit left edge, no soft rounded boxes.
- Notes: classic glossy clear-coat blocks with the arrow at the edge by default; the Jell-O look is the *Jell-O Mode* mod.
- Mods: none ship with the game. Browse lists the mod index (`Rolandjg/fossaber-mod-index`, an hourly Action indexing GitHub repos tagged `fossaber-mod`); the example mods live in `Rolandjg/fossaber-*` repos.
- Cuts: `slash.wav` is the slash sound; swing speed drives halves/sparks/haptics; hit-stop; restrained saber glow. Sabers touching: haptics + sparks, **never** a sound.
- Walls: translucent glass in per-side saber colours. Lighting: dark when quiet, rave-bright on peaks.

## Code style
- Short `///` header on every function, `//!` at the top of each module; comments explain why/units, not the obvious.
- Prefer plain, readable code over clever chains. Keep pure logic in testable modules, Godot glue in node files.
- Don't run broad refactors without need; keep `cargo test` green and check the change in desktop mode.
