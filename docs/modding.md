# Modding FOSSaber

Mods change how the game looks, sounds and plays. They're written in **Lua 5.4**, a small
language that's easy to pick up, and you don't need any tools: a text editor is enough.

A mod can:

- replace the **notes** with your own 3D models (built in Lua or loaded from glTF),
- replace the **sabers**,
- change the **colours**,
- replace the **sounds** (cuts, bad cuts, bombs, misses…) with your own files or sounds you
  generate in code,
- build a whole new **world** around the track: ground, sky, fog, sun, lights, animated objects,
- throw **particles** when notes are cut,
- hook into the **rendering pipeline**: full-screen shader passes on the finished frame (VHS
  tape, drunk vision, colour grading…) and the camera's tonemapping, glow and colour adjustments,
- add **gameplay**: change the chart before a song starts, move notes as they fly, give or take
  points and energy, react to every cut and miss.

---

## Installing mods

Open the menu and press **Mods** (top of the middle panel, next to Quit).

- **Turn a mod on or off**: pick it in the list, then press **Turn on** / **Turn off**. Changes
  apply right away; no restart needed. Mods that are on show a filled dot ●, and a ⚠ means the
  mod hit an error (pick it to see the message).
- **Browse**: press **Browse** for the list of mods anyone can install. **Search** narrows it
  (every word must match the name, author or description). Pick one and press **Install**; a
  mod you have shows ●, and ↑ when there's a newer version (press **Update**). See
  [Getting your mod listed](#getting-your-mod-listed).
- **Install from GitHub**: for a mod that isn't listed, press **Install from GitHub**, type the repository as
  `owner/repo` (for example `someone/cool-saber-mod`) and press **Install**. The game
  downloads it, unpacks it and turns it on. You can also type `owner/repo@branch` (or a tag)
  for a particular version, or paste a full `https://github.com/owner/repo` link. Installing a
  mod you already have updates it.
- **Priority**: while the Mods screen is open, the right panel lists the mods that are on,
  top to bottom. See [Using several mods together](#using-several-mods-together).
- **Settings**: mods that have options show a **Settings** button; it opens the mod's own panel.
- **Delete**: the bin button removes an installed mod.

Installing by hand works too: copy the mod's folder (the one with `mod.json` and `main.lua` in
it) into the mods folder and press **Reload**:

| System | Mods folder |
|---|---|
| Linux | `~/.local/share/JelloSaber/mods/` |
| Windows | `%APPDATA%\JelloSaber\mods\` |
| Quest | app-private: use *Browse* or *Install from GitHub*, or `tools/push_mod_quest.sh path/to/mod` with a debug build |

### Using several mods together

The **Priority** panel (on the right while **Mods** is open) lists the mods that are on, with
the highest priority at the top. Each row shows what that mod gives you right now. **Drag a row
up or down** to change the order. A mod you turn on or install goes to the top.

Everything a mod changes falls into one of these parts:

| Part | What it covers | When two mods both have it |
|---|---|---|
| **Notes** | the left/right note look (`notes.set_model`, `notes.set_jelly`) | the higher mod's |
| **Bombs** | the bomb look | the higher mod's |
| **Sabers** | the saber models | the higher mod's |
| **Colours** | the note/saber colours | the higher mod's |
| **Sounds** | replaced game sounds | the higher mod's |
| **World** | its scenery: objects, sky, fog, sun, hidden arena | the higher mod's |
| **Gameplay** | chart changes, moving notes, score and energy | all of them (they stack) |
| **Effects** | shader passes and post-processing | all of them, the top mod's on top |

**Pick a mod in the list** to see the parts it adds. Each part is a switch. Turn one off and that
mod stops providing it, so the next mod down that has it takes over. A part another mod
wins is dimmed, with **▲ name** under it showing which mod has it.

So if you like one mod's world and another mod's sabers, put the world mod on top and switch
its **Sabers** off. Or, to take only the sabers from a mod, put it at the very top and switch
off everything except **Sabers**.

The order and the switches are saved and apply right away.

> Mods run in a sandbox: they can't read or write your files (only their own folder and their
> own saved data), can't run programs, and a mod stuck in a loop is stopped instead of freezing
> the game. Still, only install mods from people you trust.

---

## Your first mod

A mod is a folder with two files:

```
my_first_mod/
  mod.json    ← who the mod is
  main.lua    ← the entry point: the game runs this file when the mod is turned on
```

**`mod.json`**

```json
{
  "id": "my_first_mod",
  "name": "My First Mod",
  "version": "1.0.0",
  "author": "you",
  "description": "Green and gold notes, and a spinning cube.",
  "api": 1
}
```

- `id` (required): lowercase letters, digits, `_` and `-`. It must be unique; it names the
  installed folder and your saved data.
- `name` (required): what the menu shows.
- `version`, `author`, `description`, `url`: shown in the menu.
- `api`: the version of this Lua API you wrote the mod for (currently `1`).

**`main.lua`**

```lua
log("Hello from " .. mod.name)

colors.set("#30ff60", "#ffcc00")          -- left notes green, right notes gold

local cube = models.box{ size = 0.5, color = "#ff4080" }
local spinner = scene.spawn(cube, { position = {x = -2, y = 1.5, z = -4} })

local t = 0
on("update", function(dt)
  t = t + dt
  spinner:set_rotation({ x = t * 40, y = t * 90, z = 0 })
end)
```

Put the folder in your mods folder, open **Mods**, press **Reload**, pick *My First Mod* and
**Turn on**. Edit `main.lua`, press **Reload**, and you see the change straight away.

`log(...)` prints to the game's console (start the game from a terminal with
`godot4 --path .` to see it, or read `logs/godot.log` in the game's data folder). Errors show
in the Mods menu next to the mod and in the log, with the file and line.

> **Examples**: these are all in the Browse list, and their repos are worth reading.
>
> **Voxel Farm** ([`Rolandjg/fossaber-voxel-farm`](https://github.com/Rolandjg/fossaber-voxel-farm)), a whole blocky farm
> world made only in Lua: pig and cow notes, sword sabers, generated animal sounds, food
> particles, and animals and trees that move to the music. Read it for working examples of
> nearly everything below.
>
> **Bloodbath** ([`Rolandjg/fossaber-bloodbath`](https://github.com/Rolandjg/fossaber-bloodbath)) shows notes that turn with their cut direction
> (`upright = false`, `size = false`): meat blocks with a bone on the side the swing starts
> from, plus blood sprays aimed along `cut.direction` and splats pooled on the track.
>
> **Jell-O Mode** ([`Rolandjg/fossaber-jello-mode`](https://github.com/Rolandjg/fossaber-jello-mode)) enables the engine's translucent wobbling Jell-O cubes
> and gel splats via `notes.set_jelly`, alongside sculpted dessert spoons, gummy blades, a
> blackberry Jell-O bundt-mold bomb, squishy synthesised SFX, and beat-bouncing Jell-O towers.
>
> **VHS** ([`Rolandjg/fossaber-vhs`](https://github.com/Rolandjg/fossaber-vhs)) makes the game look like a worn rental tape: colour bleed, wobbly
> tracking, scanlines, tape hiss and the odd glitch band rolling down the screen. It's one
> [`render.pass`](#render-the-rendering-pipeline) with an intensity slider and a toggle that
> drives a parameter.
>
> **Drunk Mode** ([`Rolandjg/fossaber-drunk-mode`](https://github.com/Rolandjg/fossaber-drunk-mode)): during songs the world sways and turns, splits into
> drifting double vision, smears outward and swims in colour, and the bass knocks it sideways.
> It shows how to drive shader parameters from Lua every frame: `on("update")` turns
> `game.bands()` into a kick and a sway clock and sends them with `pass:set`.

### Folder layout

Everything is relative to your mod's folder. A bigger mod might look like:

```
cool_mod/
  mod.json
  main.lua            ← always the entry point
  lib/
    shapes.lua        ← require("lib.shapes")
  sounds/
    cut1.ogg
    cut2.ogg
  textures/
    skin.png
  models/
    sword.glb
  README.md           ← anything else is fine too
```

For GitHub, the repository can be the mod folder itself (`mod.json` and `main.lua` at the top)
or contain it in a subfolder; the installer picks the shallowest folder that has both files.

### Getting your mod listed

Add the topic **`fossaber-mod`** to your mod's public GitHub repo (the ⚙ next to *About* on the
repo's page). Within an hour it shows up in every player's **Browse** list. How it works:

- [`Rolandjg/fossaber-mod-index`](https://github.com/Rolandjg/fossaber-mod-index) runs a GitHub
  Action every hour. It searches for repos with the topic, checks each one's `mod.json` at the
  default branch's latest commit, and publishes the result as one `index.json`. The game reads
  only that file.
- The list shows your `mod.json`'s `name`, `author`, `version` and `description`, and the
  repo's stars. A repo whose `mod.json` lacks a valid `id` and `name` is left out (the index's
  Action log says why).
- Players install the commit the index checked. Push a change and within the hour it shows as
  an update for everyone who has the mod.
- Installed mods remember where they came from in `installed_from.json` in their folder.

### Data folder (texture packs)

Every path a mod loads is inside its own folder, except paths starting with `data/`: those
are in the mod's **data folder**, `mod_data/<id>/` in the game's data folder. That's where
players put files for a mod, such as a texture pack, without touching the mod itself (so an
update or reinstall keeps them). Mods can only read from it.

| System | Data folder |
|---|---|
| Linux | `~/.local/share/JelloSaber/mod_data/<id>/` |
| Windows | `%APPDATA%\JelloSaber\mod_data\<id>\` |
| Quest | `tools/push_mod_quest.sh --data <id> <folder> <path>` copies a folder to `mod_data/<id>/<path>/` |

```lua
if mod.exists("data/grass.png") then
  grass = textures.load("data/grass.png")
end
for _, name in ipairs(mod.folders("data/packs")) do print("a pack:", name) end
```

Pair it with a [settings](#settings-your-mods-panel) choice so players can pick what to use.

**Voxel Farm** texture packs are folders of PNGs. A PNG named after one of its textures
replaces it (any size, resampled to 16 × 16; pixels with alpha under 0.5 are holes); leave out
any you don't want to change. Pick one in **Mods → Voxel Farm → Settings → Texture pack**. The
list has the packs that come with the mod (`packs/<name>/`, like the sample *Autumn*) and the
player's own, from `mod_data/voxel_farm/packs/<name>/` (Quest:
`tools/push_mod_quest.sh --data voxel_farm my_pack packs/MyPack`).

| Group | Names |
|---|---|
| Ground (repeat across the terrain) | `grass` (top), `grass_side`, `dirt`, `path`, `sand`, `water`, `water2` (second water frame; defaults to `water`) |
| Trees and buildings | `bark`, `log_top`, `leaves`, `birch`, `birch_leaves`, `blossom`, `planks`, `barn`, `roof`, `hay_side`, `hay_top`, `pumpkin`, `pumpkin_top`, `cloud` |
| Pig | `pig_skin` (legs, head), `pig_spots` (body), `pig_face`, `pig_snout`, `pig_ear` |
| Cow | `cow_hide`, `cow_patched` (body sides), `cow_white` (socks, belly), `cow_face`, `cow_muzzle`, `horn` |
| Hen and sheep | `hen_body`, `hen_wing`, `hen_face`, `wool`, `sheep_face` |
| Bomb | `bomb`, `hazard` |

Most animal faces show the top-left part of its texture (a face 8 px wide and 6 px tall
shows the 8 × 6 pixels at the top left), so put the important bits there.

### Testing without the headset

Run the game on your computer (`godot4 --path .`): the menus work with the mouse. To try a mod
in a song straight away, without touching your saved settings:

```
godot4 --path . --xr-mode off -- --demo --mods=my_first_mod
```

`--demo` skips the menus and lets the autoplayer cut the notes; `--mods=a,b` turns on exactly
those mods for that run, highest priority first.

---

## The basics

### Coordinates

- Metres. **+X** is right, **+Y** is up, **−Z** is forward (down the track, where the notes come
  from). The player stands at the origin; **y = 0 is the floor**.
- Notes reach the player about 0.6 m in front of them, at heights between roughly 0.8 m and 1.9 m.
- The built-in scenery: the track (`"track"`, 4 m wide, along the Z axis at y = 0) and the arena
  (`"arena"`: the hall, its lights and a floor 4.5 m below the track). Hide them with
  `scene.hide(...)` to build your own world.

### Values

- **Vectors**: `{x = 1, y = 2, z = 3}` or `{1, 2, 3}`. A single number means the same on all
  three axes (handy for `scale = 2`).
- **Angles**: degrees. Rotations are `{x = pitch, y = yaw, z = roll}`.
- **Colours**: `"#rrggbb"`, `"#rrggbbaa"`, `"#rgb"`, or `{r, g, b}` / `{r, g, b, a}` with
  numbers from 0 to 1 (`{1, 0.5, 0}` is orange). Colours above 1 glow.
- **Options tables**: most functions take a table of named options; anything you leave out has
  a sensible default.

### Events

Everything your mod does after it loads happens in **event handlers**:

```lua
on("note_cut", function(cut)
  if cut.good then log("nice cut at", cut.position.x, cut.position.y) end
end)
```

You can register several handlers for the same event. See the [event list](#events-1).

### Load once, then react

`main.lua` runs once when the mod is turned on (and again on **Reload**). Build your models,
textures and sounds there, at the top level, not inside `update`: building them is the slow
part, using them is cheap.

---

## API reference

### `mod`, `log`, `print`, `api_version`

| | |
|---|---|
| `mod.id`, `mod.name`, `mod.version` | from `mod.json` |
| `mod.path` | the mod's folder (`res://mods/x` or `user://mods/x`) |
| `mod.data_path` | the mod's data folder (`user://mod_data/x`), see [Data folder](#data-folder-texture-packs) |
| `mod.exists(path)` | `true` if that file is there (a path in your mod, or `data/...`) |
| `mod.files(path)`, `mod.folders(path)` | the names of the files / folders in a folder, sorted (`{}` if it isn't there) |
| `log(...)` / `log.info(...)` / `print(...)` | print a line to the console |
| `log.warn(...)`, `log.error(...)` | the same, as a warning or error |
| `api_version` | the game's Lua API version (`1`) |
| `require("lib.name")` | runs `lib/name.lua` from your mod once and returns what it returns |

The standard Lua libraries `string`, `table`, `math`, `utf8` and `coroutine` are there, plus
`os.clock()`, `os.time()` and `os.date()` (a table). `io`, the rest of `os`, `dofile`,
`loadfile` and `debug` aren't. `load(text)` works for Lua source text.

### Events

`on(event, function(...) end)`

| Event | Arguments | When |
|---|---|---|
| `"update"` | `dt` (seconds) | every frame, in the menus and in songs |
| `"song_start"` | `song` | a song starts (or restarts) from the top |
| `"song_end"` | `result` | the results show (finished or failed) |
| `"pause"`, `"resume"` | | the song pauses / starts again after the countdown |
| `"menu"` | | back to the menus |
| `"beat"` | `beat` (whole number) | on every beat while playing |
| `"note_spawn"` | `note` | a note (or bomb) appears in the distance |
| `"note_cut"` | `cut` | a note was cut, well or badly |
| `"note_miss"` | `note` | a note flew past uncut |
| `"bomb_hit"` | `note` (with `position`) | a saber touched a bomb |
| `"wall_hit"` | | the player's head went into a wall |
| `"light"` | `light` | the map's light show does something ([see below](#light-events)) |
| `"chart"` | `chart` | before a song starts: change the chart ([see below](#changing-the-chart)) |
| `"note_update"` | `note` | every frame for every flying note ([see below](#moving-notes-as-they-fly)) |
| `"unload"` | | the mod is about to be turned off or reloaded |
| `"setting"` | `id, value` | the player changed one of your [settings](#settings-your-mods-panel) |

**`song`**: `title`, `artist`, `mapper`, `difficulty`, `characteristic`, `bpm`, `duration`
(seconds).

**`result`**: `score`, `accuracy` (0–1), `rank` (`"SS"`, `"S"`, `"A"`…), `good`, `bad`,
`missed`, `failed` (true/false).

**`note`**: `id` (its number in the chart), `color` (`"left"`, `"right"` or `"bomb"`), `kind`
(`"note"`, `"chain_head"`, `"link"` or `"bomb"`), `time` (song seconds when it reaches the
player), `x`, `y` (its spot on the grid, metres), `dot` (true for notes with no arrow), `dx`,
`dy` (the arrow's swing direction on the note's face), `variant` (which of the models you gave
`notes.set_model` it wears: 1, 2, …; `nil` if it wears the game's own).

<a id="light-events"></a>**`light`**: the map's lighting, as it happens. Every event has `type`, `time`, `beat` and
`generated` (true when the map has no lighting of its own and the game made a show from its
notes). By `type`:

| `type` | Extra fields |
|---|---|
| `"light"` | `group` (`"back"`, `"ring"`, `"left"`, `"right"`, `"center"`, `"left_extra"`, `"right_extra"`, the same names as `game.lights()`), `action` (`"off"`, `"on"`, `"flash"`, `"fade"`, `"transition"`), `color` (`"left"`, `"right"`, `"white"`), `brightness` (0–2) |
| `"boost"` | `on`: the brighter colour set on or off |
| `"ring_spin"`, `"ring_zoom"` | |
| `"laser_speed"` | `hand` (`"left"`/`"right"`), `speed` (0 = still) |

```lua
-- The sun flares when the centre lights flash.
on("light", function(e)
  if e.type == "light" and e.group == "center" and e.action == "flash" then flare = e.brightness end
end)
```

Events skipped by seeking (practice mode, restarts) aren't sent.

**`cut`**: everything in `note`, plus `good` (true/false), `reason` (`"good"`,
`"wrong_color"` or `"wrong_direction"`), `position` (where, world), `direction` (the swing
direction, a unit vector), `speed` (m/s), `saber` (`"left"` or `"right"`).

### `game`: what's going on

| | |
|---|---|
| `game.phase()` | `"menu"`, `"playing"`, `"paused"`, `"countdown"` or `"results"` |
| `game.time()` | song time in seconds (negative during the lead-in) |
| `game.beat()` | song position in beats |
| `game.bpm()` | the song's BPM |
| `game.song()` | the `song` table above, or `nil` |
| `game.dt()` | the last frame's length (s) |
| `game.score()` | `{score, combo, multiplier, energy, good, bad, missed, accuracy}` |
| `game.add_score(n)` | give (or, negative, take) points |
| `game.add_energy(x)` | add energy (0–1 scale; negative drains it and can fail the level) |
| `game.bands()` | the music right now: `{low, mid, high}`, about 0–1 |
| `game.lights()` | the light show's colours: `{back, ring, left, right, center, left_extra, right_extra}` |
| `game.head()` | the player's head position |

```lua
-- Bounce something to the bass.
on("update", function()
  local b = game.bands()
  speaker:set_scale(1 + b.low * 0.5)
end)
```

### `colors`

| | |
|---|---|
| `colors.set(left, right)` | the note, saber, arc and wall colours (`nil` keeps one side) |
| `colors.reset()` | back to the player's own colours |
| `colors.get()` | `{left = {r, g, b, a}, right = …}` |

You can call `colors.set` any time, even every frame (it only does work when the colours change).

### `models`: 3D models

Models are what you put in the world, on notes and in the player's hands.

**Quick boxes**

```lua
local crate = models.box{ size = {x = 1, y = 0.5, z = 1}, color = "#a0703a" }
```

`models.box{...}` takes the same options as `builder:box` plus the look options of
`builder:build` (below). Its `color` tints the whole model, so it can go above 1 to glow
(`color = {3, 1.4, 0.3}` is a hot spark).

**Building models out of parts**

```lua
local b = models.builder()
b:box{ from = {x = -0.2, y = 0, z = -0.2}, to = {x = 0.2, y = 0.4, z = 0.2}, color = "#ffffff" }
b:box{ size = {x = 0.1, y = 0.1, z = 0.3}, position = {x = 0, y = 0.3, z = 0.3},
       rotation = {x = 20, y = 0, z = 0}, color = "#ff8800" }
local thing = b:build{ roughness = 0.6 }
```

`models.builder(opts)` makes an empty builder. Option: `texture_size = {w, h}`, so that UVs
are in **pixels** of a texture that size instead of 0–1 (handy for pixel art).

`builder:box{...}`: a box.

| Option | |
|---|---|
| `from`, `to` | two opposite corners, **or** |
| `size`, `position` | its size and centre |
| `rotation` | degrees, turned about `pivot` (default: the box's centre) |
| `color` | its colour (multiplied with the texture) |
| `uv` | `{u0, v0, u1, v1}`: the texture rectangle every face shows |
| `faces` | per face: `faces = { south = {u0, v0, u1, v1}, up = {uv = {...}, color = "#..."}, down = false }`. Faces are `south` (+Z, toward the player), `north` (−Z), `east` (+X), `west` (−X), `up`, `down`. `false` leaves a face out. |

Each face's texture rectangle is seen from outside the box, upright: on the side faces the top of
the rectangle is the top of the box; on `up` the top of the rectangle points to `north`.

`builder:quad{ points = {a, b, c, d}, uv = {u0, v0, u1, v1}, color = … }`: a flat four-cornered
face; points go top-left, top-right, bottom-right, bottom-left **as seen from the front**.

`builder:triangle{ points = {a, b, c}, uvs = {{u, v}, {u, v}, {u, v}}, color = … }`: points go
clockwise as seen from the front.

`builder:add(other_builder, { position, rotation, scale, color })`: copy another builder's
shapes in (moved, turned, scaled, tinted). Great for repeating a part (legs, fence posts…).

`builder:count()`: how many triangles so far.

`builder:build{...}` → a model. Look options (all optional):

| Option | Default | |
|---|---|---|
| `texture` | none | a texture (`textures.load` or `image:texture()`) |
| `pixelated` | `true` | sharp texture pixels (set `false` for smooth photos) |
| `color` | white | tint for the whole model |
| `emission` | `0` | how much it glows by itself |
| `unshaded` | `false` | flat colour, no lighting |
| `roughness` | `0.85` | 0 = glossy, 1 = matte |
| `metallic` | `0` | 0–1 |
| `inside` | dark red | the colour inside a cut note |
| `fog` | `true` | fades into the fog with distance; `false` for things in the sky (clouds, a sun) |
| `cutout` | automatic | see-through pixels (below) |
| `sway` | off | sways in the wind: `true`, a number (metres), or `{amount = 0.05, speed = 0.5, music = 0}` ([below](#swaying)) |

Faces are drawn from both sides, and anything with texture alpha under 0.5 is see-through
(cut-out), so leaves, grass and fences work. The game checks whether a model has anything
see-through (a texture with alpha, or colours with alpha below 1); a model without draws
faster on the Quest. Set `cutout = true` or `false` to decide yourself.

<a id="swaying"></a>**Swaying** (grass, flowers, leaves, banners): the graphics card moves the model, so
a field of a thousand flowers costs nothing in Lua and nothing per frame. Mark which parts sway
with `sway = weight` on `box`, `quad`, `triangle` or `add`: that part gets 0 at its lowest point
up to `weight` at its highest, so it bends from its foot. Then build with the `sway` look option:

```lua
local field = models.builder()
for i = 1, 300 do
  local tuft = models.builder()
  tuft:box{ from = {x = 0, y = 0, z = 0}, to = {x = 0.05, y = 0.4, z = 0.05}, color = "#5ea934" }
  field:add(tuft, { position = {x = math.random() * 20 - 10, y = 0, z = -math.random() * 30}, sway = 1 })
end
local grass = field:build{ unshaded = true, sway = { amount = 0.06, speed = 0.7, music = 1.5 } }
```

`amount` is how far (m) a part with weight 1 moves, `speed` how many swings a second, and
`music` how much the bass pushes it (1 is about double on a strong beat). Neighbouring parts
swing out of step, because the phase comes from where they are. A model with `sway` but no
weights (a loaded glTF, say) sways by height, rooted at its base. Build each plant on its own
builder and `add` it with `sway`, as above, so each one bends from its own foot and not from the
bottom of the whole field.

**Loading models**: `models.load("models/sword.glb", look_options)` loads a glTF 2.0 file
(`.glb` or `.gltf`) and merges it into one model. Each part keeps its material colour; the first
texture found is used for the whole model (or pass `texture = …`). Export from Blender with
*glTF 2.0*, +Y up.

`model:bounds()` returns its min and max corners, `model:size()` its size.

### `textures` and `image`: pictures

```lua
local skin = textures.load("textures/skin.png")      -- .png, .jpg or .webp

-- Or draw one pixel by pixel:
local img = image.new(16, 16, "#6b8f3a")             -- width, height, fill colour
for i = 0, 40 do
  img:set(math.random(0, 15), math.random(0, 15), "#557a2c")
end
img:rect(0, 0, 16, 3, "#8b5a2b")                     -- x, y, w, h, colour
local grass = img:texture()
```

| | |
|---|---|
| `image.new(w, h, fill)` | a blank image (up to 4096 × 4096) |
| `image.load(path)` | an image from a file, to draw on |
| `img:set(x, y, color)`, `img:get(x, y)` | one pixel (0-based; `get` returns `{r, g, b, a}`) |
| `img:fill(color)`, `img:rect(x, y, w, h, color)` | fill everything / a rectangle |
| `img:width()`, `img:height()` | |
| `img:texture()` | turn it into a texture for models |
| `textures.load(path)` | a texture from a file |
| `tex:width()`, `tex:height()` | |

### `notes`: what the notes look like

```lua
notes.set_model("left", pig_model, {   -- or a list of models: see below
  size = 0.5,                -- fit the model into 0.5 m (false = use it as it is)
  rotation = {x = 0, y = 0, z = 0},
  offset = {x = 0, y = 0, z = 0},
  upright = true,            -- stays upright instead of turning with the arrow
  arrow = true,              -- show the arrow/dot on the front
  cut = "split",             -- "split": two halves fly apart; "vanish": it just disappears
  sparks = false,            -- the built-in spark spray
  flash = true,              -- the built-in flash of light
  particles = { model = drop_model, count = 6, size = 0.6 },  -- see fx.burst
})
```

`notes.set_model(target, model, options)`: `target` is `"left"`, `"right"`, `"both"` or `"bomb"`.
Model space: **+Z faces the player**, +Y is up. The model is centred and scaled to `size` (the
built-in cubes are 0.48 m). The arrow sits just in front of the model's front. Chain links use the
same model at half size.

**Several models**: pass a list, and each note wears one of them. Entries are models or tables
with a `model` and their own `weight` (how often, relative to the others; default 1),
`particles`, `size`, `rotation`, `offset` and `scale` (the rest comes from the options):

```lua
notes.set_model("left", {
  { model = pig, weight = 4 },
  { model = sheep, weight = 1, size = 0.55, particles = { model = wool, count = 5 } },
}, { size = 0.6, particles = { models = { porkchop, bacon }, count = 3 } })
```

Which note wears which model is fixed by the chart, so a song looks the same every time you play
it, and a chain's links wear the same model as their head. The `variant` field of the note
events tells you which one a note has (1 = the first in the list).

`notes.set_jelly(enabled, options)`: switch the built-in notes between the default reflective
metallic/glass look and translucent wobbling Jell-O cubes. Options (all optional): `wobble`
(number `0..3`, default `1.0` — scales spring jiggle on cubes and cut halves) and `splats`
(boolean, default `true` — burst gel droplets that splat on the track instead of sparks). Can be
combined with `notes.set_model("bomb", ...)` to replace bombs while keeping Jell-O cubes.

`notes.reset(target)` (or `notes.reset()` for all, including `set_jelly`) brings back the
built-in look.

Hit detection doesn't change with the model: the hitbox is the same as the cube's.

### `sabers`

```lua
sabers.set_model("both", sword, { rotation = {x = 0, y = 0, z = 0}, offset = {x = 0, y = 0, z = 0},
                                  scale = 1, trail = true, light = 0.3 })
```

`sabers.set_model(hand, model, options)`: `hand` is `"left"`, `"right"` or `"both"`. Model space:
the **grip is at the origin and the blade points along −Z** (away from the hand), +Y is up from
the back of the hand. The blade that cuts is always 1 m long from about 7 cm in front of the
grip, so make the visible blade about that long. `trail` keeps the motion trail; `light` (0–1)
is how much the blade lights up things around it.

| | |
|---|---|
| `sabers.reset(hand)` | the built-in saber (the player's chosen style) back |
| `sabers.pulse(hand, strength, seconds)` | a controller vibration (0–1) |
| `sabers.tip(hand)`, `sabers.base(hand)` | where the blade's tip / base is now |

### `sounds`

```lua
local moo = sounds.load("sounds/moo.ogg")          -- .ogg, .wav or .mp3
sounds.set("cut_left", { moo, sounds.load("sounds/moo2.ogg") })   -- a list: one is picked each time
sounds.set("bomb", sounds.load("sounds/boom.wav"))
```

`sounds.set(slot, sound or list)` replaces a game sound. Slots: `"cut"` (both colours),
`"cut_left"`, `"cut_right"`, `"bad_cut"`, `"link"` (chain links), `"bomb"`, `"miss"` and
`"wall"`. `sounds.set(slot, nil)` gives the slot back to the game. Cut and link sounds scale in
volume and pitch with swing strength.

`sounds.play(sound, { at = position, volume = 0, pitch = 1 })` (or `sound:play{...}`) plays a
sound now: from `at` in the world if given, otherwise flat (like a UI sound). `volume` is in
decibels (−6 is half as loud), `pitch` 1 is normal.

**Generating sounds**: no audio files needed.

```lua
local blip = sounds.generate{
  duration = 0.2,           -- seconds
  rate = 22050,             -- samples per second
  sample = function(t, i)   -- t: time (s), i: sample number; return -1..1
    local env = 1 - t / 0.2
    return math.sin(t * 660 * 2 * math.pi) * env * 0.5
  end,
}
```

`sound:length()` is its length in seconds.

### `scene`: your world

```lua
scene.hide("arena", "track")           -- remove the built-in scenery
scene.environment{
  background = "#87ceeb",
  sky = { top = "#3a6fd8", horizon = "#bfe3ff", ground = "#4d7a35" },
  ambient = "#ffffff", ambient_energy = 0.6,
  sun = { color = "#fff4dd", energy = 1.2, rotation = {x = -50, y = 30, z = 0} },
  fog = { color = "#bfe3ff", from = 30, to = 140 },
}
local ground = scene.spawn(models.box{ size = {x = 60, y = 0.2, z = 160}, color = "#5a9a3a" },
                           { position = {x = 0, y = -0.1, z = -50} })
```

| | |
|---|---|
| `scene.spawn(model, options)` | put a model in the world; returns an **object** |
| `scene.group(options)` | an empty object to hang other objects on |
| `scene.label(text, options)` | 3D text. Extra options: `size` (font size, 64), `color`, `billboard` (always face the player), `pixel_size` (0.004), `outline` (8) |
| `scene.light(options)` | a light. Extra options: `type` (`"omni"`, `"spot"` or `"directional"`), `color`, `energy`, `range`, `angle` (spot) |
| `scene.hide(...)`, `scene.show(...)` | built-in parts: `"arena"`, `"track"`, `"hall"`, `"floor"` |
| `scene.environment{...}` | see below |

Object options: `position`, `rotation`, `scale`, `visible`, `tint` (colour), `parent` (another
object: position and rotation are then relative to it), and `when`: `"always"` (default),
`"song"` (only while a song is on) or `"menu"` (only in the menus). The built-in track and arena
only show during songs; your objects show everywhere unless you say otherwise.

**Objects** have these methods:

| | |
|---|---|
| `obj:set_position(v)`, `obj:position()` | relative to its parent |
| `obj:set_rotation(v)`, `obj:rotation()` | degrees |
| `obj:set_scale(v)`, `obj:scale()` | a number or a vector |
| `obj:set_transform(position, rotation, scale)` | all three in one call (`nil` keeps that one): cheaper than three calls, for things you move every frame |
| `obj:set_visible(b)`, `obj:visible()` | |
| `obj:look_at(v)` | turn its −Z toward a point |
| `obj:set_tint(color)` | tint a model (and everything under it) |
| `obj:set_model(model)` | swap a model object's model |
| `obj:set_text(text)` | labels only |
| `obj:set_color(color)` | lights and labels |
| `obj:set_energy(x)` | lights only |
| `obj:add(child)` | hang another object on this one |
| `obj:destroy()` | remove it |

Animate objects in `on("update", ...)`. Hanging parts on groups makes animation easy: a chicken's
head on a group at its neck turns with one `set_rotation`.

**`scene.environment{...}`** (every option is optional):

| Option | |
|---|---|
| `background` | the colour behind everything |
| `sky` | `{top, horizon, ground, sharpness}`: a gradient sky dome; `false` removes it |
| `ambient`, `ambient_energy` | the light that's everywhere |
| `sun` | `{color, energy, rotation}`: the main light (rotation in degrees; `{x = -90}` shines straight down) |
| `fog` | `{color, from, to, amount}`: your models fade into `color` between `from` and `to` metres away; `false` turns it off |

Fog only applies to mod models (and pairs well with a sky whose horizon is the fog colour).

### `fx`: particles

```lua
fx.burst{
  at = cut.position,            -- where
  model = drumstick,            -- or models = {a, b, c} (they take turns)
  count = 6,
  speed = 2, spread = 0.6,      -- launch speed (m/s) and randomness (0 = all the same way)
  direction = cut.direction,    -- roughly which way (default: every way)
  up = 1.5,                     -- extra upward speed
  gravity = 9.8, bounce = 0.35, floor = 0,
  lifetime = 1.5, size = 1, spin = 6,
}
```

Pieces fly, fall, bounce on the floor (`floor` is its height) and shrink away at the end of their
`lifetime`. At most 256 are alive at once. `particles = {...}` in `notes.set_model` takes the
same options (without `at` and `direction`) and fires on every cut of that note.

### `render`: the rendering pipeline

Mods can add their own **shader passes** to the end of the game's rendering pipeline, and change
the camera's post-processing. Both belong to the **Effects** part, so they stack with other
mods' effects.

**Shader passes** run on the finished frame. They run after everything is drawn (Jell-O notes,
glass walls and saber glow included) and before tonemapping, once per eye in VR. The VR menus are
separate layers, so passes never touch them. (On a desktop the menus are in the 3D world and do
get the effect.)

```lua
local vhs = render.pass{
  shader = "shaders/vhs.frag",      -- a file in your mod, or: code = [[ ... ]]
  params = { amount = 0.6, tint = "#ffd0a0" },
  when = "always",                  -- "always", "song" or "menu"
}
vhs:set("amount", settings.get("intensity") / 100)   -- cheap: fine every frame
```

The shader file is **GLSL** (version 450). It defines one function, `vec4 effect(vec2 uv)`, which
returns the colour of the pixel at `uv` (`(0, 0)` is the top-left of the screen and `(1, 1)` the
bottom-right):

```glsl
// shaders/vhs.frag: wobble the picture sideways and tint it.
vec4 effect(vec2 uv) {
    uv.x += sin(uv.y * 300.0 + TIME * 4.0) * 0.001 * amount;
    vec3 c = source(uv).rgb;
    return vec4(mix(c, c * tint.rgb, amount), 1.0);
}
```

What your code can use:

| | |
|---|---|
| `source(uv)` | the picture so far (the game's, or the pass before yours), clamped at the edges |
| `TIME` | seconds since the game started |
| `SONG_TIME`, `BEAT` | song time (s) and song position in beats (`fract(BEAT)` is the phase within the beat) |
| `BANDS` | the music right now: `vec3(low, mid, high)`, about 0–1 |
| `IN_SONG` | `true` while a song is on |
| `EYE` | `0` for the left eye (and on a desktop), `1` for the right |
| `RESOLUTION`, `TEXEL`, `ASPECT` | the picture's size in pixels, the size of one pixel in uv, width ÷ height |
| `luma(c)`, `hash12(p)` | brightness of a colour; a 0–1 pseudo-random number for a `vec2` |
| your params | by name |

Colours are **linear and HDR**: bright things can go above 1, and tonemapping comes after you.
Centre warps on `(0.5, 0.5)` so they feel right in a headset.

`render.pass{...}` options:

| Option | |
|---|---|
| `shader` / `code` | the GLSL file in your mod (any extension; `.frag` is a good one) or the source text |
| `params` | up to 5 values your shader reads by name: a number is a `float`, `{x, y}` a `vec2`, `{x, y, z}` a `vec3`, a colour (`"#rrggbb"`, `{r = …, g = …, b = …}`) a `vec4` |
| `when` | `"always"` (default), `"song"` or `"menu"` |
| `order` | the order among your own passes (lower runs first) |
| `enabled` | start switched on (`true`) or off |

Params are `#define`s, so pick distinctive names: a param called `d` turns every `d` in your
shader into it. Names can't start with `fx` or `gl_`, or be one of the built-ins above.

The shader is compiled straight away. If it has a mistake, `render.pass` raises an error with
the compiler's message and the line in your file, and it shows in the Mods menu.

A pass returns an object:

| | |
|---|---|
| `pass:set(name, value)` | change a param (same kind of value as declared) |
| `pass:get(name)` | its value |
| `pass:set_enabled(on)`, `pass:enabled()` | switch it on or off |
| `pass:remove()` | delete it |

Passes chain: each one reads what the one before it made. Your passes run in their `order`;
across mods, lower-priority mods' passes run first, so the top mod's effect is on top (VHS above
Drunk Mode puts the tape look over the double vision). Up to 8 passes can be on at once.

A pass's `changed` setting callbacks often need the pass, which is created after the settings.
Declare the variable first:

```lua
local tape
settings.slider{ id = "intensity", label = "Intensity", min = 0, max = 100, step = 5, unit = "%",
                 default = 60, changed = function(v) if tape then tape:set("amount", v / 100) end end }
tape = render.pass{ shader = "shaders/vhs.frag", params = { amount = settings.get("intensity") / 100 } }
```

**Post-processing**: `render.environment{...}` changes the camera's own processing (every option
is optional; reloading the mods puts the game's back):

| Option | |
|---|---|
| `tonemap` | `"linear"`, `"reinhard"`, `"filmic"`, `"aces"` or `"agx"` |
| `exposure`, `white` | tonemap exposure and white point |
| `glow` | `{intensity, strength, bloom, threshold}`, or `true` / `false` |
| `adjust` | `{brightness, contrast, saturation}` (1 = unchanged), or `false` |

### `input`

`input.button(hand, name)`: true while held. `name` is `"trigger"`, `"grip"`, `"primary"` (A/X)
or `"secondary"` (B/Y). (The game itself uses the trigger in menus and the menu button to pause.)

### `settings`: your mod's panel

Any mod can have its own panel in the menu: **Mods → your mod → Settings**. Add controls from
`main.lua` and they show up in the order you add them. The game saves what the player picks
and gives it back next time, so you only ever *read* the values.

```lua
settings.header("Look")
settings.choice { id = "pack", label = "Texture pack", options = {"Built-in", "Autumn"},
                  default = "Built-in", reload = true }
settings.toggle { id = "clouds", label = "Clouds", default = true,
                  changed = function(on) cloud:set_visible(on) end }
settings.slider { id = "speed", label = "Hop speed", min = 0, max = 200, step = 10,
                  unit = "%", default = 100 }
settings.header("Fun")
settings.text("Parties happen every 50 combo.")
settings.button { label = "Throw a party now", press = function() party() end }

-- Read a value any time:
local speed = settings.get("speed") / 100
```

| Control | Options | Its value |
|---|---|---|
| `settings.toggle{...}` | `id`, `label`, `default` (`false`) | `true` / `false` |
| `settings.slider{...}` | `id`, `label`, `min` (0), `max` (1), `step` (none: smooth), `unit` (shown after the number, like `"%"`), `default` (`min`) | a number |
| `settings.choice{...}` | `id`, `label`, `options` (a list of names), `default` (the first) | the picked name |
| `settings.button{...}` | `label`, `press` (a function), `id` (optional) | (none) |
| `settings.header(text)` | | a heading |
| `settings.text(text)` | | a line or two of text |

Every control with a value also takes:

- `changed = function(value) ... end`: runs when the player changes it.
- `reload = true`: for things you only read while loading (like which textures to build).
  Changing it runs every mod again from the top, so just read `settings.get` at load.

Each `settings.toggle/slider/choice` call returns the current value too:
`local clouds = settings.toggle{...}`.

| | |
|---|---|
| `settings.get(id)` | the current value |
| `settings.set(id, value)` | change it from your code (saved; doesn't call `changed`) |
| `on("setting", function(id, value) ... end)` | one function for every change |

Ids are yours to pick, unique within the mod. A mod can add up to 64 controls; the panel
shows 8 per page. Values are saved in `mod_data/<id>.settings.json`. If you rename an option,
players who had picked the old one get the default.

### `storage`: saving things

```lua
local best = storage.get("best_combo") or 0
on("song_end", function(r)
  storage.set("best_combo", math.max(best, game.score().combo))
end)
```

`storage.set(key, value)` saves numbers, strings, booleans and tables (up to 1 MB per mod);
`storage.get(key)` reads it back, also in later sessions. `storage.set(key, nil)` deletes it.

---

## Gameplay mods

### Changing the chart

The `"chart"` event runs just before a song starts. Change the table and the song plays your
version. Return the table (or a new one).

```lua
-- Mirror mode: swap colours and flip left/right.
on("chart", function(chart)
  local flip = { left = "right", right = "left", up_left = "up_right", up_right = "up_left",
                 down_left = "down_right", down_right = "down_left" }
  for _, n in ipairs(chart.notes) do
    n.lane = 3 - n.lane
    n.color = (n.color == "left") and "right" or "left"
    n.direction = flip[n.direction] or n.direction
  end
  return chart
end)
```

`chart.bpm`, and three lists:

- `chart.notes`: `{beat, time, lane, layer, color, direction, angle}`. `lane` is 0–3 (left to
  right), `layer` 0–2 (bottom to top), `color` `"left"`/`"right"`, `direction` one of `"up"`,
  `"down"`, `"left"`, `"right"`, `"up_left"`, `"up_right"`, `"down_left"`, `"down_right"`,
  `"any"` (a dot); `angle` turns the arrow by that many degrees.
- `chart.bombs`: `{beat, time, lane, layer}`.
- `chart.walls`: `{beat, time, duration (beats), lane, layer, width, height}`.

Each object has both `beat` and `time` (seconds); change either one. Add objects with
`table.insert(chart.notes, {beat = 12, lane = 1, layer = 0, color = "left", direction = "down"})`
and remove them with `table.remove`. Arcs and chains stay as the map has them.

### Moving notes as they fly

```lua
-- Notes weave side to side on their way in.
on("note_update", function(note)
  local sway = math.sin(note.progress * math.pi * 3) * 0.3 * (1 - note.progress)
  return { offset = {x = sway, y = 0, z = 0} }
end)
```

The `"note_update"` handler gets every flying note, every frame. Besides the `note` fields it has
`progress` (0 when it appears, 1 when it reaches the player) and `position` (where it is now,
world). Return `nil` to leave it alone, or a table with any of `offset` (added to its position),
`rotation` (degrees; it turns `upright` models too), `scale`, `visible`. You may return the same
table every time (fill it in and hand it back), which saves making a new one per note. Only the first mod with a `note_update` handler moves a
note. This runs a lot (dozens of notes × 90 frames a second), so keep it short.

The hit test follows the note's real path, not your offset, so keep offsets small or have them
shrink to nothing as `progress` reaches 1, like the example.

### Rules and scoring

```lua
-- Combo bonus: every 50 in a row is worth 1000 extra.
on("note_cut", function(cut)
  if cut.good and game.score().combo % 50 == 0 then game.add_score(1000) end
end)

-- Sudden death: any mistake drains all energy.
on("note_miss", function() game.add_energy(-1) end)
on("note_cut", function(cut) if not cut.good then game.add_energy(-1) end end)
```

---

## Performance (Quest)

The Quest 2 has to draw everything twice, 90 times a second, on a phone chip. Some tips:

- **Build at load, not per frame.** Make models, textures and sounds at the top of `main.lua`.
- **Merge static scenery.** One builder with 500 boxes is one model: far cheaper to draw than
  500 objects. Only things that move need to be their own objects.
- **Keep object counts sane**: a few hundred static objects is fine; thousands is not. Same
  for triangles: hundreds of thousands is too many.
- **Lights are expensive** on the Quest. Prefer `unshaded` or `emission` for glowing things, and
  the sun plus ambient light for everything else.
- **Keep `update` and `note_update` light.** No building models or images in them.
- **Move things with one call**: `obj:set_transform(pos, rot, scale)` instead of
  `set_position` + `set_rotation` + `set_scale`. Reuse the vector tables.
- **Let plants sway on the graphics card** (`sway`) instead of animating them as objects.
- Small textures (16–256 px) look great with `pixelated = true`.
- **Keep textures solid** unless you need holes: models with nothing see-through skip the
  alpha test, which tiled mobile GPUs like the Quest's draw faster.
- **`unshaded = true`** with the shading baked into the colours (lighter tops, darker sides) is
  the cheapest way to draw a big world, and gives the classic blocky look.
- Merged faces that are very large get their fog from their corners; keep big ground faces
  under about 10 m across.
- **Shader passes cost a full screen per eye, each.** One or two are fine. Keep each under
  about a dozen `source()` reads per pixel and avoid long loops. With no pass on, the game
  skips the extra work entirely.

A single call into your mod that takes longer than 0.25 s (10 s for loading `main.lua`) is
stopped with a "took too long" error.

---

## Troubleshooting

- **The mod isn't in the list**: the folder needs both `mod.json` and `main.lua`, and must sit
  directly in the mods folder (not inside another folder). Press **Reload**.
- **⚠ next to the mod**: pick it to see the error, with the file and line. Fix it and press
  **Reload**.
- **"needs a newer game"**: the mod's `api` is higher than this game's; update the game.
- **Install failed**: the repo must be public and have a folder with `mod.json` and `main.lua`.
- **My mod isn't in Browse**: it needs the `fossaber-mod` topic on a public repo and a valid
  `mod.json`; give the hourly index time, then press **Refresh**.
- **My model is invisible**: check its size and position (metres; y = 0 is the floor), and that
  it isn't lost in the fog. Faces are drawn from both sides, so winding never hides them.
- **My mod's sabers (or notes, world…) don't show**: another mod higher in the **Priority**
  list has that part, or the part is switched off for your mod. Pick your mod in the Priority
  panel to see which.
- **My model is too dark**: there's little light by default (the game's arena is a dark hall).
  Set `scene.environment{ ambient = "#ffffff", ambient_energy = 0.6, sun = {...} }`, or give the
  model some `emission`.
