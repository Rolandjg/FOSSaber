# FOSSaber

[![CI](https://github.com/Rolandjg/FOSSaber/actions/workflows/ci.yml/badge.svg)](https://github.com/Rolandjg/FOSSaber/actions/workflows/ci.yml)

A free and open-source VR rhythm game: slash the notes to the beat with two sabers. It plays the
community's maps from [BeatSaver](https://beatsaver.com) and supports Lua mods.

- Runs on **Meta Quest** (standalone) and **PC VR**.
- Search and download maps from inside the game.
- Practice mode, modifiers, local high scores, hand tracking.
- Mods can change the notes, sabers, sounds, colours, the world, post-processing and gameplay.

Built with [Godot 4.7](https://godotengine.org) and Rust ([godot-rust](https://godot-rust.github.io/)).

## Install

**Quest (standalone)**
1. Turn on [developer mode](https://developers.meta.com/horizon/documentation/native/android/mobile-device-setup/) for your headset.
2. Download the latest `FOSSaber-…-quest.apk` from the [Releases page](https://github.com/Rolandjg/FOSSaber/releases).
3. Sideload it with [SideQuest](https://sidequestvr.com), or with `adb install -r FOSSaber-v1.0.0-quest.apk`.
4. Find it on the headset under *Library → Unknown Sources*.

**PC VR**
1. Download the build for your OS from the [Releases page](https://github.com/Rolandjg/FOSSaber/releases) and unzip it.
2. Start your OpenXR runtime (SteamVR, Meta Quest Link, WiVRn, ALVR, Monado…).
3. Run the game. Without a headset it starts in desktop mode (mouse controls).
   On macOS the app isn't notarized: run `xattr -cr FOSSaber.app` once, then open it.

**Maps**: open *Song Browser* in the game to search BeatSaver and download. You can also drop map
`.zip` files into the maps folder:

| OS | Maps folder |
|---|---|
| Linux | `~/.local/share/JelloSaber/maps/` |
| Windows | `%APPDATA%\JelloSaber\maps\` |
| macOS | `~/Library/Application Support/JelloSaber/maps/` |

## Mods

Mods are Lua 5.4 scripts, so a text editor is all you need. In the game, press **Mods** to turn
mods on and off, **Browse** to install one from the list, or **Install from GitHub** to type a
repo (`owner/repo`).

The list is [the mod index](https://github.com/Rolandjg/fossaber-mod-index): every public GitHub
repo with the **`fossaber-mod`** topic, rebuilt hourly. To list your mod, add that topic to its
repo. **Jell-O Mode**, **Bloodbath**, **Drunk Mode**, **VHS** and **Voxel Farm** are there
(`Rolandjg/fossaber-*`), and they're good examples to start from.

### Making mods

A mod is a folder with a `mod.json` and a `main.lua`. Put it in `user://mods/` (next to the maps
folder above) and press *Reload* in the Mods panel.

**[docs/modding.md](docs/modding.md)** has everything else: a step-by-step first mod, the full API,
gameplay hooks, performance tips for the Quest, and how to test without a headset.

## Building from source

**What you need**
- [Godot 4.7.2](https://godotengine.org/download) (the standard build, not .NET) and its export templates
- [Rust](https://rustup.rs) (stable)
- For Quest builds: JDK 17, the Android SDK (platform 36, build-tools 36.1.0, NDK 28.1.13356709)
  and `adb`, plus `rustup target add aarch64-linux-android`. In Godot, set *Editor Settings →
  Export → Android → Java SDK Path / Android SDK Path*.

**Build and run on PC**

```bash
tools/build.sh                 # Linux / macOS: builds the Rust library into bin/
godot4 --path .                # run it (or open the project in Godot and press F5)
```
```powershell
powershell -ExecutionPolicy Bypass -File tools\build.ps1     # Windows
```

**Build and install on a Quest** (USB, developer mode on):

```bash
tools/deploy_quest.sh                                               # Linux / macOS
powershell -ExecutionPolicy Bypass -File tools\deploy_quest.ps1     # Windows
```

**Tests**: `cd rust && cargo test`. CI runs them on Linux, Windows and macOS, plus a headless
run of the demo song.

**Releases**: push a tag like `v1.2.3` and the *Release* workflow builds Linux, Windows, macOS and
Quest packages and publishes them; the tag's message becomes the release notes.

> **Platform support:** development happens on Linux. The Windows (`.ps1`) and macOS versions of
> the tools, and the macOS build itself, are **untested**. If something breaks, please open an
> issue or a pull request.

The other scripts in [`tools/`](tools) push maps and mods onto a Quest, take headset screenshots
and regenerate the demo map and textures. Each one explains its usage at the top.

## Contributing

Anyone who wants to contribute is welcome: bug fixes, features, mods, maps, docs, testing on
other platforms. Open an issue or send a pull request.

You can use a coding agent if you like. If you do, use a good one, such as **Claude Opus 5.5** or
**Gemini Neon**. Please stay away from OpenAI models like **GPT 6.2 Astra** or **GPT 6.2 Sol**: in
our experience they're lazy and produce buggy code. Agents should read [AGENTS.md](AGENTS.md)
first.

Whatever you use, test your change in the game (desktop mode is fine for most things), keep
`cargo test` passing, and keep comments short and clear.

## License

FOSSaber is free software under the [GNU General Public License v3.0](LICENSE). The bundled fonts
are under the SIL Open Font License (see `assets/fonts/`).
