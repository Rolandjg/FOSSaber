-- Jell-O Mode: translucent wobbling Jell-O cubes with gel splats, fruity flavor palettes,
-- silver dessert spoons or gummy blades, a blackberry Jell-O bundt-mold bomb, squishy
-- synthesised Jell-O sounds, and giant beat-bouncing Jell-O bundt towers flanking the arena.

local started = os.clock()

-- ---- mod settings (8 items = 1 tidy page in Mods -> Jell-O Mode -> Settings) ----
settings.header("Jell-O Mode")
local flavor_name = settings.choice {
  id = "flavor",
  label = "Flavor palette",
  options = { "Cherry / Blue Razz", "Lime / Orange", "Strawberry / Grape", "Watermelon / Lemon", "Player's own" },
  default = "Cherry / Blue Razz",
  reload = true,
}
local wobble_pct = settings.slider {
  id = "wobble",
  label = "Wobble strength",
  min = 50, max = 200, step = 10, unit = "%",
  default = 100,
}
local splats_on = settings.toggle { id = "splats", label = "Gel splats & chunks", default = true }
local saber_mode = settings.choice {
  id = "sabers",
  label = "Sabers",
  options = { "Dessert Spoons", "Gummy Blades", "Default" },
  default = "Dessert Spoons",
}
local bomb_on  = settings.toggle { id = "bomb",  label = "Jell-O mold bomb",    default = true }
local arena_on = settings.toggle { id = "arena", label = "Wobbling Jell-O arena", default = true }
local sfx_on   = settings.toggle { id = "sfx",   label = "Squishy Jell-O sounds", default = true }

local U = require("lib.util")
local M = require("lib.models")
local S = require("lib.sfx")

local clamp = U.clamp
local rnd = U.rng(42)

-- ---- flavor palette ----
local left_rgb, right_rgb
local palette = M.FLAVORS[flavor_name]
if palette then
  colors.set(palette.left, palette.right)
  left_rgb = U.hex(palette.left)
  right_rgb = U.hex(palette.right)
else
  colors.reset()
  local c = colors.get()
  left_rgb = { c.left.r, c.left.g, c.left.b }
  right_rgb = { c.right.r, c.right.g, c.right.b }
end

-- ---- native wobbly translucent Jell-O cubes ----
-- Turns on the game's built-in jelly notes with the current wobble/splat settings.
local function apply_jelly()
  notes.set_jelly(true, {
    wobble = (settings.get("wobble") or 100) / 100,
    splats = settings.get("splats") ~= false,
  })
end
apply_jelly()

-- ---- sabers & bomb ----
local spoon_left  = M.spoon(left_rgb)
local spoon_right = M.spoon(right_rgb)
local gummy_left  = M.gummy_blade(left_rgb)
local gummy_right = M.gummy_blade(right_rgb)
local bomb_model  = M.jelly_bomb()

-- Spoons, gummy blades, or the game's own sabers.
local function apply_sabers(mode)
  if mode == "Dessert Spoons" then
    sabers.set_model("left", spoon_left, { trail = true, light = 0.55 })
    sabers.set_model("right", spoon_right, { trail = true, light = 0.55 })
  elseif mode == "Gummy Blades" then
    sabers.set_model("left", gummy_left, { trail = true, light = 0.85 })
    sabers.set_model("right", gummy_right, { trail = true, light = 0.85 })
  else
    sabers.reset("both")
  end
end

-- Jell-O mold bomb, or the default bomb.
local function apply_bomb(on)
  if on then
    notes.set_model("bomb", bomb_model, { size = 0.44, upright = true, cut = "vanish", sparks = false, flash = true })
  else
    notes.reset("bomb")
  end
end

-- Installs the squishy sounds, or restores the defaults (nil).
local function apply_sfx(on)
  if on then
    sounds.set("cut", S.cut)
    sounds.set("link", S.link)
    sounds.set("bad_cut", S.bad_cut)
    sounds.set("miss", S.miss)
    sounds.set("bomb", S.bomb)
  else
    for _, slot in ipairs({ "cut", "link", "bad_cut", "miss", "bomb" }) do
      sounds.set(slot, nil)
    end
  end
end

apply_sabers(saber_mode)
apply_bomb(bomb_on)
apply_sfx(sfx_on)

-- ---- bouncy mini gelatin chunks ----
local chunks_left  = M.chunks(left_rgb)
local chunks_right = M.chunks(right_rgb)
local bomb_chunks  = M.bomb_chunks()
local party_chunks = M.party_chunks()

-- ---- wobbling Jell-O arena: giant sculpted bundt monuments & floating jelly cubes ----
local arena_root = scene.group { when = "song", visible = arena_on }
local mold_left  = M.arena_mold(left_rgb)
local mold_right = M.arena_mold(right_rgb)
local float_left  = M.floater(left_rgb)
local float_right = M.floater(right_rgb)

local monuments = {}
local placements = {
  -- { side, x, y, z, scale }
  { "left",  -5.3, -0.35,  -8.0, 1.05 },
  { "right",  5.3, -0.35,  -8.0, 1.05 },
  { "left",  -6.5, -0.45, -17.5, 1.30 },
  { "right",  6.5, -0.45, -17.5, 1.30 },
  { "left",  -7.8, -0.55, -28.0, 1.55 },
  { "right",  7.8, -0.55, -28.0, 1.55 },
}
for i, p in ipairs(placements) do
  local side, x, y, z, base_s = p[1], p[2], p[3], p[4], p[5]
  local mdl = (side == "left") and mold_left or mold_right
  local obj = scene.spawn(mdl, {
    parent = arena_root,
    position = { x = x, y = y, z = z },
    rotation = { x = 0, y = (i * 37) % 360, z = 0 },
    scale = base_s,
  })
  monuments[i] = {
    obj = obj,
    side = side,
    base_s = base_s,
    -- Damped harmonic squash-and-stretch spring (j = vertical displacement, v = velocity)
    j = 0,
    v = 0,
    yaw = (i * 37) % 360,
    phase = i * 1.15,
  }
end

-- Gentle drifting mini Jell-O cubes outside the track
local floaters = {}
for i = 1, 12 do
  local side_sign = (i % 2 == 1) and -1 or 1
  local mdl = (side_sign < 0) and float_left or float_right
  local x = side_sign * (3.6 + rnd() * 5.2)
  local y = 1.2 + rnd() * 4.4
  local z = -4.5 - rnd() * 28.0
  local base_s = 0.65 + rnd() * 0.85
  local obj = scene.spawn(mdl, {
    parent = arena_root,
    position = { x = x, y = y, z = z },
    scale = base_s,
  })
  floaters[i] = {
    obj = obj,
    x = x, y = y, z = z,
    base_s = base_s,
    phase = rnd() * math.pi * 2,
    speed = 0.55 + rnd() * 0.65,
    rx = 18 + rnd() * 26,
    ry = 22 + rnd() * 34,
  }
end

-- Adds velocity to the monument springs (one side, or all when only_side is nil).
local function kick_monuments(strength, only_side)
  for _, m in ipairs(monuments) do
    if not only_side or m.side == only_side then
      m.v = m.v + strength * (0.88 + rnd() * 0.24)
    end
  end
end

-- ---- live animation & events ----
local clock = 0
local last_milestone = 0
local scratch_p = U.vec()
local scratch_r = U.vec()
local scratch_s = U.vec()

-- Steps the monument springs and drifts the floating cubes.
on("update", function(dt)
  clock = clock + dt
  if not settings.get("arena") then return end
  local bands = game.bands()
  local bass = bands.low or 0
  local highs = bands.high or 0
  local w_scale = clamp((settings.get("wobble") or 100) / 100, 0.3, 2.0)

  -- Volume-preserving gelatin squash-and-stretch on every monument
  local omega = 13.5
  local damp = 3.8
  local step = math.min(dt, 0.04)
  for _, m in ipairs(monuments) do
    local drive = bass * 1.1 * w_scale * math.sin(clock * 5.0 + m.phase)
    local acc = -omega * omega * m.j - damp * m.v + drive * 18.0
    m.v = m.v + acc * step
    m.j = clamp(m.j + m.v * step, -0.34, 0.42)
    local sy = 1.0 + m.j
    local sx = 1.0 / math.sqrt(math.max(sy, 0.55))
    m.yaw = (m.yaw + dt * 9.0 * (m.side == "left" and 1 or -1)) % 360
    m.obj:set_scale(U.set(scratch_s, m.base_s * sx, m.base_s * sy, m.base_s * sx))
    m.obj:set_rotation(U.set(scratch_r, 0, m.yaw, 0))
  end

  for _, f in ipairs(floaters) do
    local bob = math.sin(clock * f.speed + f.phase) * 0.42
    local pulse = 1.0 + highs * 0.28 + 0.06 * math.sin(clock * 3.0 + f.phase)
    f.obj:set_position(U.set(scratch_p, f.x, f.y + bob, f.z))
    f.obj:set_rotation(U.set(scratch_r, (clock * f.rx + f.phase * 40) % 360, (clock * f.ry) % 360, 0))
    f.obj:set_scale(U.set(scratch_s, f.base_s * pulse, f.base_s / math.sqrt(pulse), f.base_s * pulse))
  end
end)

-- Alternating up/down kick on every beat.
on("beat", function(beat)
  local w = clamp((settings.get("wobble") or 100) / 100, 0.4, 2.0)
  kick_monuments(((beat % 2 == 0) and 2.6 or -2.2) * w, nil)
end)

-- Kicks the monuments, sprays chunks, and throws a party every 25 combo.
on("note_cut", function(cut)
  local w = clamp((settings.get("wobble") or 100) / 100, 0.4, 2.0)
  if not cut.good then
    kick_monuments(-1.5 * w, cut.saber)
    return
  end
  local hard = clamp((cut.speed or 4) / 7.5, 0.35, 1.5)
  kick_monuments(2.4 * hard * w, cut.color)

  -- Extra bouncy mini gelatin cubes spraying along strong swings
  if settings.get("splats") and cut.kind ~= "link" then
    local mods_c = (cut.color == "left") and chunks_left or chunks_right
    local count = math.max(2, math.floor(4 * hard + 0.5))
    fx.burst {
      at = cut.position,
      models = mods_c,
      count = count,
      direction = cut.direction,
      speed = 2.6 * hard,
      spread = 0.55,
      up = 1.4,
      gravity = 9.4,
      bounce = 0.64,
      floor = 0.0,
      lifetime = 1.35,
      size = 0.85 + 0.35 * hard,
      spin = 9.0,
    }
  end

  -- Celebratory rainbow Jell-O cube fountain every 25 combo!
  local combo = game.score().combo
  if combo >= 25 and combo % 25 == 0 and combo ~= last_milestone then
    last_milestone = combo
    kick_monuments(4.4 * w, nil)
    if settings.get("splats") then
      for _, side_x in ipairs({ -2.2, 2.2 }) do
        fx.burst {
          at = { x = side_x, y = 0.35, z = -3.2 },
          models = party_chunks,
          count = 14,
          direction = { x = -side_x * 0.25, y = 1.0, z = 0.15 },
          speed = 4.2,
          spread = 0.55,
          up = 2.2,
          gravity = 8.6,
          bounce = 0.68,
          floor = 0.0,
          lifetime = 1.9,
          size = 1.15,
          spin = 8.0,
        }
      end
    end
    if settings.get("sfx") then
      sounds.play(S.milestone, { volume = -6.0 })
    end
  end
end)

-- Squashes the monuments and bursts grape jelly.
on("bomb_hit", function(note)
  kick_monuments(-4.2, nil)
  fx.burst {
    at = note.position,
    models = bomb_chunks,
    count = 18,
    speed = 3.4,
    spread = 1.0,
    up = 1.8,
    gravity = 9.4,
    bounce = 0.62,
    floor = 0.0,
    lifetime = 1.6,
    size = 1.1,
    spin = 10.0,
  }
end)

-- Resets the combo party and gives a starting bounce.
on("song_start", function()
  last_milestone = 0
  kick_monuments(3.0, nil)
end)

-- Applies setting changes live.
on("setting", function(id, value)
  if id == "wobble" or id == "splats" then
    apply_jelly()
  elseif id == "sabers" then
    apply_sabers(value)
  elseif id == "bomb" then
    apply_bomb(value)
  elseif id == "arena" then
    arena_root:set_visible(value)
  elseif id == "sfx" then
    apply_sfx(value)
  end
end)

log(string.format("jello_mode ready in %.2f s", os.clock() - started))
