-- Voxel Farm: a blocky farm valley. Pigs and cows instead of notes, a diamond sword and an
-- iron sword, oinks and moos, food drops, and a farm that hops, bobs and sways to the music.
--
-- Everything (textures, models, sounds) is made right here in Lua; see lib/ for the parts.

local started = os.clock()

-- ---- the settings panel (Mods → Voxel Farm → Settings) ----
-- The texture pack is read while the textures are made, so it comes first and reloads the mod.

local packs, seen = { "Built-in" }, { ["Built-in"] = true }
for _, dir in ipairs({ "packs", "data/packs" }) do
  for _, name in ipairs(mod.folders(dir)) do
    if not seen[name] then packs[#packs + 1], seen[name] = name, true end
  end
end
settings.header("Look")
settings.choice { id = "pack", label = "Texture pack", options = packs, default = "Built-in", reload = true }
settings.toggle { id = "food", label = "Food drops", default = true, reload = true }
local U = require("lib.util")
local An = require("lib.animals")
local I = require("lib.items")
local W = require("lib.world")
local S = require("lib.sfx")
local T = require("lib.tex")
if T.PACK then log("texture pack: " .. T.PACK) end
if #T.pack_used > 0 then log("texture pack: " .. #T.pack_used .. " textures (" .. table.concat(T.pack_used, ", ") .. ")") end

local sin, cos, abs, min, max, floor, pi = math.sin, math.cos, math.abs, math.min, math.max, math.floor, math.pi
local clamp = U.clamp

-- ---- colours, notes, sabers, sounds ----

colors.set("#ff6f9f", "#d38a3e")

local pig_note = An.model(An.pig(6), 1, { inside = "#e2716f" })
local cow_note = An.model(An.cow(8, 4), 1, { inside = "#c4483e" })
-- Now and then a pink-dyed sheep on the left and a hen on the right (same colours, so the
-- sides still read at a glance).
local sheep_note = An.model(An.sheep(), 1, { inside = "#e2716f", color = { 1, 0.72, 0.84 } })
local hen_note
do
  local h = models.builder { texture_size = T.ATLAS_SIZE }
  h:add(An.hen_body())
  h:add(An.hen_head(), { position = An.HEN_NECK })
  hen_note = An.model(h, 1, { inside = "#c4483e" })
end

local food = settings.get("food")
-- A food drop: these models, three at a time.
local function drop(list)
  return food and { models = list, count = 3, speed = 2.2, spread = 0.8, up = 2.4,
                    lifetime = 1.7, size = 1.0, spin = 7, bounce = 0.3, floor = 0 } or nil
end
notes.set_model("left", {
  { model = pig_note, weight = 4 },
  { model = sheep_note, weight = 1, size = 0.56,
    particles = food and { model = I.puff, count = 5, speed = 1.4, spread = 1, up = 1.2, gravity = 3, lifetime = 1.0, spin = 3 } or nil },
}, { size = 0.6, offset = { x = 0, y = -0.05, z = 0 }, cut = "split", particles = drop { I.porkchop, I.bacon, I.porkchop } })
notes.set_model("right", {
  { model = cow_note, weight = 4 },
  { model = hen_note, weight = 1, size = 0.5,
    particles = food and { models = { I.feather_brown, I.feather_white }, count = 7, speed = 1.4, spread = 1, up = 1.5,
                           gravity = 1.2, lifetime = 1.6, spin = 5 } or nil },
}, { size = 0.64, offset = { x = 0, y = -0.05, z = 0 }, cut = "split", particles = drop { I.steak, I.milk, I.steak } })
notes.set_model("bomb", I.bomb, { size = 0.55 })

sabers.set_model("left", I.diamond_sword, { light = 0.15 })
sabers.set_model("right", I.iron_sword, { light = 0.1 })

-- Oinks on left cuts and moos on right cuts, or the default cut sounds.
local function animal_sounds(on)
  sounds.set("cut_left", on and S.pig or nil)
  sounds.set("cut_right", on and S.cow or nil)
end
sounds.set("bad_cut", S.bad)
sounds.set("miss", S.miss)
sounds.set("bomb", S.bomb)

-- ---- the world ----

scene.hide("arena", "track")
scene.environment {
  background = "#bfe3ff",
  sky = { top = "#4f93ee", horizon = "#cbe8ff", ground = "#8fc46a", sharpness = 2.2 },
  ambient = "#e8f2ff", ambient_energy = 0.8,
  sun = { color = "#fff1d6", energy = 1.2, rotation = { x = -50, y = 150, z = 0 } },
  fog = { color = "#cbe8ff", from = 40, to = 165 },
}

local objects = 0
-- scene.spawn, counting objects for the load log.
local function spawn(model, opts)
  objects = objects + 1
  return scene.spawn(model, opts)
end

for _, m in ipairs(W.terrain) do spawn(m) end
for _, m in ipairs(W.forest) do spawn(m) end
for _, m in ipairs(W.barn) do spawn(m) end
spawn(W.fences)
spawn(W.props)
spawn(W.decor)
local water = spawn(W.water[1])

-- the sun: a blocky square up in the sky that pulses with the bass
local sun_pos = { x = -55, y = 82, z = -115 }
local sun_group = scene.group { position = sun_pos }
sun_group:look_at({ x = 0, y = 1.7, z = 0 })
local sun = spawn(W.sun, { parent = sun_group })

local clouds = {}
do
  local r = U.rng(5)
  for k = 1, 9 do
    local c = { x = -90 + r() * 180, y = 30 + r() * 12, z = -150 + r() * 170, speed = 0.8 + r() * 0.8 }
    c.obj = spawn(W.clouds[(k - 1) % 3 + 1], { position = { x = c.x, y = c.y, z = c.z } })
    clouds[k] = c
  end
end

-- trees: a trunk object (sways from its foot) with the canopy on it (squashes and stretches)
local trees = {}
do
  local r = U.rng(8)
  for k, t in ipairs(W.trees) do
    local yaw = r(0, 3) * 90
    local trunk = spawn(W.trunk[t.kind][t.h], { position = { x = t.x, y = t.y, z = t.z }, rotation = { x = 0, y = yaw, z = 0 } })
    local canopy = spawn(W.canopy[t.kind], { parent = trunk, position = { x = 0, y = t.h - 1, z = 0 } })
    trees[k] = { trunk = trunk, canopy = canopy, yaw = yaw, phase = r() * 6.28, wild = r() * 0.6 + 0.7 }
  end
end

-- ---- the animals ----

local PX = 1 / 16
local mob_models = {
  pig = An.model(An.pig(14), PX),
  cow = An.model(An.cow(20), PX),
  sheep = An.model(An.sheep(), PX),
  hen = An.model(An.hen_body(), PX),
}
local hen_head = An.model(An.hen_head(), PX)
local NECK = { x = An.HEN_NECK[1] * PX, y = An.HEN_NECK[2] * PX, z = An.HEN_NECK[3] * PX }

-- Rectangle r shrunk by m on every side.
local function inset(r, m) return { r[1] + m, r[2] + m, r[3] - m, r[4] - m } end
local AREAS = {
  pen_l = inset(W.PEN_L, 1.3),
  pen_r = inset(W.PEN_R, 1.6),
  free_l = { -11, -6, -4.2, 6 },
  free_r = { 4.2, -6, 6.5, 4 },
}
-- kind, area, how many, hop height (m), every how many beats, size
local HERD = {
  { "pig", "pen_l", 4, 0.35, 2, 1.0 },
  { "hen", "pen_l", 3, 0.3, 1, 1.0 },
  { "cow", "pen_r", 3, 0.3, 2, 1.0 },
  { "sheep", "pen_r", 3, 0.4, 2, 1.0 },
  { "hen", "free_l", 2, 0.3, 1, 1.0 },
  { "hen", "free_r", 2, 0.3, 1, 1.0 },
}
local mobs, hens = {}, {}
local rnd = U.rng(31)
-- A random point inside an area rectangle.
local function pick(area)
  return area[1] + rnd() * (area[3] - area[1]), area[2] + rnd() * (area[4] - area[2])
end
for _, h in ipairs(HERD) do
  local kind, area = h[1], AREAS[h[2]]
  for n = 1, h[3] do
    local x, z = pick(area)
    local m = {
      kind = kind, area = area, x = x, z = z, yaw = rnd() * 360, tx = x, tz = z, wait = rnd() * 3,
      speed = (kind == "hen") and 0.9 or ((kind == "cow") and 0.45 or 0.6),
      hop_h = h[4], every = h[5], offset = rnd(0, 1), hop0 = -10, hop_len = 0.4, hop_k = 1, spin = 0,
      next_hop = 1 + rnd() * 6, peck = -10, next_peck = 1 + rnd() * 4,
    }
    m.obj = spawn(mob_models[kind], { position = { x = x, y = W.ground(x, z), z = z }, rotation = { x = 0, y = m.yaw, z = 0 } })
    if kind == "hen" then
      m.head = spawn(hen_head, { parent = m.obj, position = NECK })
      hens[#hens + 1] = m
    end
    mobs[#mobs + 1] = m
  end
end

-- ---- animation ----

local clock = 0            -- seconds since load (menus and songs)
local beat, beat_len = 0, 0.5
local energy = 0           -- the music's push, smoothed (0..1)
local party, sad = 0, 0    -- seconds of celebration / sulking left
local party_next = 0
local water_t, water_k = 0, 1
local v = U.vec()          -- scratch vectors (no garbage per frame)
local r3 = U.vec()
local sc = U.vec()
local sun_flash = 0        -- the map's centre lights flashing: the sun flares (0..1)

-- Starts a hop now: height (m) scaled by the Hops setting, len seconds, optional spin (degrees).
local function hop(m, height, len, spin)
  m.hop0, m.hop_len, m.hop_k = clock, len, height / m.hop_h * settings.get("hops") / 100
  m.spin = spin or 0
end

-- Turns towards (dx, dz) at up to 240 degrees per second.
local function face_toward(m, dx, dz, dt)
  local want = math.deg(math.atan(dx, dz))
  local d = (want - m.yaw + 540) % 360 - 180
  m.yaw = m.yaw + clamp(d, -240 * dt, 240 * dt)
end

-- Wanders, hops, squashes and (for hens) bobs the head; then places the model.
local function update_mob(m, dt, playing)
  -- wander inside the area, pausing now and then
  if m.wait > 0 then
    m.wait = m.wait - dt
  else
    local dx, dz = m.tx - m.x, m.tz - m.z
    local d = math.sqrt(dx * dx + dz * dz)
    if d < 0.2 then
      m.wait = 1 + rnd() * 4
      m.tx, m.tz = pick(m.area)
    else
      local s = m.speed * dt * (sad > 0 and 0.3 or 1)
      m.x, m.z = m.x + dx / d * s, m.z + dz / d * s
      face_toward(m, dx, dz, dt)
    end
  end
  -- idle hops in the menus
  if not playing and party <= 0 then
    m.next_hop = m.next_hop - dt
    if m.next_hop <= 0 then
      m.next_hop = 3 + rnd() * 7
      hop(m, m.hop_h * 0.7, 0.45)
    end
  end
  local y = W.ground(m.x, m.z)
  local u = (clock - m.hop0) / m.hop_len
  local spin = 0
  local squash = 1
  if u >= 0 and u < 1 then
    y = y + m.hop_h * m.hop_k * 4 * u * (1 - u)
    spin = m.spin * u
  elseif u >= 1 and u < 1.25 then
    squash = 1 - 0.12 * sin((u - 1) / 0.25 * pi)     -- a little squash on landing
  end
  if sad > 0 then squash = squash * 0.86 end
  m.obj:set_transform(U.set(v, m.x, y, m.z), U.set(r3, 0, m.yaw + spin, 0), U.set(sc, 1 / squash ^ 0.5, squash, 1 / squash ^ 0.5))
  -- hens bob their heads on the beat (and peck at the grass between songs)
  if m.head then
    local pitch
    if playing or party > 0 then
      local f = beat % 1
      pitch = 38 * (1 - f) ^ 3 - 6
    else
      m.next_peck = m.next_peck - dt
      if m.next_peck <= 0 then
        m.peck, m.next_peck = clock, 1.5 + rnd() * 4
      end
      local p = (clock - m.peck) / 0.5
      pitch = (p >= 0 and p < 1) and 65 * sin(p * pi) or 4 * sin(clock * 2 + m.x)
    end
    if sad > 0 then pitch = 30 end
    m.head:set_rotation(U.set(r3, pitch, 0, 0))
  end
end

-- Per frame: music energy, parties, animals, trees, clouds, sun, water frames.
on("update", function(dt)
  clock = clock + dt
  local phase = game.phase()
  local playing = phase == "playing" or phase == "countdown" or phase == "paused"
  if playing then
    beat = game.beat()
    local bpm = game.bpm()
    beat_len = (bpm and bpm > 0) and 60 / bpm or 0.5
    local b = game.bands()
    local want = clamp(b.low * 0.75 + b.mid * 0.45, 0, 1)
    energy = energy + (want - energy) * min(1, dt * 5)
  else
    beat = clock / 0.6
    energy = energy + (0 - energy) * min(1, dt * 2)
  end
  if party > 0 then
    party = party - dt
    party_next = party_next - dt
    if party_next <= 0 then
      party_next = 0.45
      for _, m in ipairs(mobs) do
        if rnd() < 0.6 then hop(m, m.hop_h * (1.2 + rnd() * 0.8), 0.42, (rnd() < 0.3) and 360 or 0) end
      end
      fx.burst { at = { x = (rnd() - 0.5) * 9, y = 3.2 + rnd() * 1.5, z = -3.5 - rnd() * 7 }, models = I.confetti, count = 16,
                 speed = 3, spread = 1, up = 3, gravity = 4, lifetime = 3, spin = 9, bounce = 0.1 }
    end
  end
  if sad > 0 then sad = sad - dt end

  for i = 1, #mobs do update_mob(mobs[i], dt, playing) end

  -- trees: a gentle sway between songs; in songs they swing with the beat, and go wild when
  -- the music pushes hard
  local f = beat % 1
  local pulse = (1 - f) ^ 3
  local wild = (party > 0) and 1 or energy
  for i = 1, #trees do
    local t = trees[i]
    local sway, sx, sy
    if playing or party > 0 then
      local amp = (1.5 + 10 * wild * t.wild) * settings.get("trees") / 100
      sway = sin(beat * pi + t.phase * 0.25) * amp
      local s = 0.1 * wild * pulse
      sy, sx = 1 + s * 1.4, 1 + s * 0.5
    else
      sway = sin(clock * 0.8 + t.phase) * 1.6
      local s = 0.025 * sin(clock * 1.3 + t.phase)
      sy, sx = 1 + s, 1 + s * 0.5
    end
    t.trunk:set_rotation(U.set(r3, sway * 0.35 * cos(t.phase), t.yaw, sway))
    t.canopy:set_scale(U.set(v, sx, sy, sx))
  end

  -- clouds drift, the sun spins slowly and thumps with the bass
  for i = 1, #clouds do
    local c = clouds[i]
    c.x = c.x + c.speed * dt
    if c.x > 100 then c.x = -100 end
    c.obj:set_position(U.set(v, c.x, c.y, c.z))
  end
  sun_flash = max(0, sun_flash - dt * 3)
  local sk = 1 + 0.18 * energy * pulse + 0.25 * sun_flash
  sun:set_scale(U.set(v, sk, sk, 1))
  sun:set_rotation(U.set(r3, 0, 0, clock * 6))

  water_t = water_t + dt
  if water_t > 0.5 then
    water_t, water_k = 0, 3 - water_k
    water:set_model(W.water[water_k])
  end
end)

-- Animals hop on their beat (every n beats, offset per animal).
on("beat", function(b)
  if party > 0 then return end
  -- fast songs: hop on every other beat
  local stride = (beat_len < 0.4) and 2 or 1
  for i = 1, #mobs do
    local m = mobs[i]
    local every = m.every * stride
    if (b + m.offset) % every == 0 and sad <= 0 then
      hop(m, m.hop_h * (0.6 + 0.8 * energy), min(0.45, beat_len * every * 0.85))
    end
  end
end)

-- ---- notes waddle and hop toward the player; bombs spin and throb ----

local adj = { offset = { x = 0, y = 0, z = 0 }, rotation = { x = 0, y = 0, z = 0 }, scale = 1 }
-- Notes waddle and bob until 70% of the way in; bombs spin and throb. Returns a reused table.
on("note_update", function(note)
  local p = note.progress
  local fade = clamp((0.7 - p) / 0.7, 0, 1)
  local o, r = adj.offset, adj.rotation
  if note.color == "bomb" then
    o.y, r.z = 0, 0
    r.y = (clock * 140 + note.id * 37) % 360
    adj.scale = 1 + 0.07 * sin(clock * 14 + note.id)
  else
    local w = beat * pi + note.id * 0.5
    o.y = 0.1 * abs(sin(w)) * fade
    r.y = 0
    r.z = 7 * sin(w) * fade
    adj.scale = 1
  end
  return adj
end)

-- ---- reactions ----

-- Puff on a bad cut; a party hop and confetti every 50 combo.
on("note_cut", function(cut)
  if not cut.good then
    fx.burst { at = cut.position, model = I.puff, count = 6, speed = 1.2, spread = 1, up = 0.6, gravity = -0.5,
               lifetime = 0.7, spin = 2, size = 1 }
    return
  end
  local combo = game.score().combo
  if combo > 0 and combo % 50 == 0 and settings.get("parties") then
    sounds.play(S.chime, { volume = -4 })
    for _, m in ipairs(mobs) do hop(m, m.hop_h * 1.8, 0.5, 360) end
    fx.burst { at = { x = 0, y = 3.5, z = -8 }, models = I.confetti, count = 30, speed = 3.5, spread = 1, up = 2,
               gravity = 4, lifetime = 2.5, spin = 9 }
  end
end)

-- A random hen is startled.
on("note_miss", function(note)
  if #hens == 0 then return end
  -- a hen is startled: a big flapping jump, feathers and a cluck
  local h = hens[rnd(1, #hens)]
  hop(h, 0.9, 0.6, 360)
  local at = { x = h.x, y = W.ground(h.x, h.z) + 0.5, z = h.z }
  fx.burst { at = at, models = { I.feather_brown, I.feather_white }, count = 8, speed = 1.2, spread = 1, up = 1.5,
             gravity = 1.2, lifetime = 1.6, spin = 5, floor = W.ground(h.x, h.z) }
  sounds.play(S.cluck[rnd(1, #S.cluck)], { at = at, volume = 2 })
end)

-- The map's light show: the sun flares with the centre lights, and a ring spin sends one
-- animal into a spinning hop.
on("light", function(e)
  if e.type == "light" and e.group == "center" and (e.action == "flash" or e.action == "fade") then
    sun_flash = min(1, e.brightness)
  elseif e.type == "ring_spin" and party <= 0 and sad <= 0 then
    local m = mobs[rnd(1, #mobs)]
    hop(m, m.hop_h * 1.4, 0.5, 360)
  end
end)

-- Soot and sparks.
on("bomb_hit", function(note)
  local at = note.position
  fx.burst { at = at, model = I.soot, count = 14, speed = 2.5, spread = 1, up = 1, gravity = 2, lifetime = 1.2, spin = 6 }
  fx.burst { at = at, model = I.spark, count = 12, speed = 4, spread = 1, up = 1.5, gravity = 6, lifetime = 0.6, spin = 0 }
end)

-- Clears any party or sulk.
on("song_start", function()
  party, sad = 0, 0
end)

-- Clears any party or sulk.
on("menu", function()
  party, sad = 0, 0
end)

-- Sulk on a fail, party on S/SS/A, a small hop otherwise.
on("song_end", function(result)
  if result.failed then
    sad = 6
    sounds.play(S.sad, { volume = -3 })
  elseif settings.get("parties") and (result.rank == "SS" or result.rank == "S" or result.rank == "A") then
    party, party_next = 9, 0
    sounds.play(S.jingle, { volume = -3 })
  else
    for _, m in ipairs(mobs) do hop(m, m.hop_h * 1.3, 0.45) end
  end
end)

-- ---- the rest of the settings panel ----

settings.toggle { id = "clouds", label = "Clouds", default = true, changed = function(on)
  for _, c in ipairs(clouds) do c.obj:set_visible(on) end
end }
settings.slider { id = "trees", label = "Tree craziness", min = 0, max = 200, step = 10, unit = "%", default = 100 }
settings.slider { id = "hops", label = "Hop height", min = 0, max = 200, step = 10, unit = "%", default = 100 }
settings.header("Sound and fun")
settings.toggle { id = "sounds", label = "Animal sounds", default = true, changed = animal_sounds }
settings.toggle { id = "parties", label = "Combo parties", default = true }
settings.button { label = "Throw a party now", press = function()
  party, party_next = 6, 0
  sounds.play(S.jingle, { volume = -3 })
end }

animal_sounds(settings.get("sounds"))
for _, c in ipairs(clouds) do c.obj:set_visible(settings.get("clouds")) end

log(string.format("farm ready: %d objects, ~%d terrain/scenery triangles, %d trees, %d animals, %.2f s",
  objects, W.triangles, #trees, #mobs, os.clock() - started))
