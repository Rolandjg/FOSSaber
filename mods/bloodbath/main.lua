-- Bloodbath: blocks of raw meat, butcher's cleavers, blood that sprays along your swing and
-- pools on the track, and a charred skull for a bomb.
--
-- How to read a block: a bone sticks out of the side your swing STARTS from, and the glowing
-- arrow on the dark front panel points the way to swing (its wide side toward the bone). The
-- whole block turns with the cut direction. Swing from the bone, through the meat.

local started = os.clock()

settings.header("Gore")
settings.choice { id = "blood", label = "Blood", options = { "Light", "Heavy", "Absurd" }, default = "Heavy" }
settings.toggle { id = "splatter", label = "Track splatter", default = true }
settings.toggle { id = "squelch", label = "Squelch sounds", default = true }
settings.toggle { id = "cleavers", label = "Cleavers", default = true }

local U = require("lib.util")
local M = require("lib.meat")
local S = require("lib.sfx")

local clamp = U.clamp
local rnd = U.rng(7)

-- ---- colours, notes, bomb ----

colors.set("#e0101c", "#2f8fff")

local note_opts = {
  size = false,            -- the model is built at the cube's real size, bone and all
  upright = false,         -- turn with the cut direction, so the bone always marks the start
  arrow = true,
  cut = "split",
  sparks = false,
  flash = false,
}
notes.set_model("left", M.block(M.PALETTES.red, 3), note_opts)
notes.set_model("right", M.block(M.PALETTES.blue, 8), note_opts)
notes.set_model("bomb", M.skull(), { size = 0.5, upright = true, cut = "vanish", flash = false })

-- ---- sabers ----

local cleaver = {
  left = M.cleaver(U.hex("#ff1a2a"), 5),
  right = M.cleaver(U.hex("#2f8fff"), 9),
}
-- Swaps both sabers to cleavers, or back to the defaults.
local function apply_sabers(on)
  for _, hand in ipairs({ "left", "right" }) do
    if on then
      sabers.set_model(hand, cleaver[hand], { trail = true, light = 0.15 })
    else
      sabers.reset(hand)
    end
  end
end

-- ---- sounds ----

sounds.set("bad_cut", S.crunch)
sounds.set("miss", S.drip)
sounds.set("bomb", S.blast)

-- ---- blood on the track ----

local SPLATS = 48
local splat_models = M.splats(6)
local pool, next_splat = {}, 1
for k = 1, SPLATS do
  local o = scene.spawn(splat_models[(k - 1) % #splat_models + 1], { visible = false, when = "song" })
  pool[k] = { obj = o, age = -1, size = 1 }
end
local pending = {}         -- splats still falling: { at, x, z, size }
local clock = 0
local v = U.vec()
local rot = U.vec()

-- Hides every splat and drops the ones still falling.
local function clear_splats()
  for _, s in ipairs(pool) do
    s.age = -1
    s.obj:set_visible(false)
  end
  pending = {}
end

-- Places the next pooled splat on the track (oldest is reused).
local function drop_splat(x, z, size)
  local s = pool[next_splat]
  next_splat = next_splat % SPLATS + 1
  s.age, s.size = 0, size
  s.obj:set_position(U.set(v, clamp(x, -1.85, 1.85), 0.003, z))
  s.obj:set_rotation(U.set(rot, 0, rnd() * 360, 0))
  s.obj:set_scale(0.01)
  s.obj:set_visible(true)
end

-- Lands due splats and grows fresh ones to full size.
on("update", function(dt)
  clock = clock + dt
  for i = #pending, 1, -1 do
    local p = pending[i]
    if clock >= p.at then
      drop_splat(p.x, p.z, p.size)
      table.remove(pending, i)
    end
  end
  for _, s in ipairs(pool) do
    if s.age >= 0 then
      s.age = s.age + dt
      -- spreads out fast, then sits there until it's reused
      local k = s.size * (1 - (1 - math.min(s.age / 0.18, 1)) ^ 3)
      if s.age < 0.25 then s.obj:set_scale(U.set(v, k, 1, k)) end
    end
  end
end)

-- ---- gore ----

local AMOUNT = { Light = 0.5, Heavy = 1, Absurd = 2.2 }

-- Blood spray, chunks, track splats and squelch, scaled by swing speed.
on("note_cut", function(cut)
  local amt = AMOUNT[settings.get("blood")] or 1
  local at, dir = cut.position, cut.direction
  if not cut.good then
    -- a bad cut: a dull spurt and a crunch, no spray
    fx.burst { at = at, models = M.drops, count = math.floor(5 * amt + 0.5), speed = 1.2, spread = 1, up = 0.5,
               gravity = 9.8, bounce = 0, floor = 0, lifetime = 1.2, spin = 0, size = 1 }
    return
  end
  local hard = clamp((cut.speed or 3) / 6, 0.4, 1.6)
  local link = cut.kind == "link"
  local k = amt * hard * (link and 0.4 or 1)
  -- the spray follows the blade, the mist hangs about, chunks and bone fall out of the cut
  fx.burst { at = at, models = M.drops, count = math.floor(10 * k + 0.5), direction = dir, speed = 3.2 * hard, spread = 0.45,
             up = 0.6, gravity = 9.8, bounce = 0, floor = 0, lifetime = 1.6, spin = 0, size = 1 }
  fx.burst { at = at, models = M.mist, count = math.floor(8 * k + 0.5), speed = 1.4, spread = 1, up = 0.4,
             gravity = 2.5, bounce = 0, floor = 0, lifetime = 0.8, spin = 0, size = 1 }
  if not link then
    fx.burst { at = at, models = M.chunks, count = math.max(1, math.floor(2 * amt + 0.5)), speed = 1.6, spread = 1,
               up = 1.6, gravity = 9.8, bounce = 0.15, floor = 0, lifetime = 1.8, spin = 8, size = 1 }
    if amt > 1 or rnd() < 0.35 * amt then
      fx.burst { at = at, models = M.shards, count = 2, speed = 2.2, spread = 1, up = 1.8, gravity = 9.8,
                 bounce = 0.3, floor = 0, lifetime = 1.5, spin = 12, size = 1 }
    end
  end
  if settings.get("splatter") then
    local n = (link and 0 or 1) + ((amt > 1 and rnd() < 0.6) and 1 or 0)
    for i = 1, n do
      pending[#pending + 1] = {
        at = clock + 0.25 + rnd() * 0.2,
        x = at.x + dir.x * (0.3 + rnd() * 0.4) + (rnd() - 0.5) * 0.3,
        z = at.z + 0.4 + rnd() * 0.9,
        size = (0.7 + rnd() * 0.6) * (0.8 + 0.2 * hard),
      }
    end
  end
  if settings.get("squelch") then
    sounds.play(S.squelch[rnd(1, #S.squelch)], { at = at, volume = link and -14 or -7, pitch = 0.9 + rnd() * 0.25 })
  end
  sabers.pulse(cut.saber, 0.25, 0.05)
end)

-- Soot, bone shards and blood from the skull.
on("bomb_hit", function(note)
  local at = note.position
  fx.burst { at = at, model = M.soot, count = 10, speed = 2, spread = 1, up = 1, gravity = 3, lifetime = 1.2, spin = 6 }
  fx.burst { at = at, models = M.shards, count = 12, speed = 3.5, spread = 1, up = 1.5, gravity = 9.8, bounce = 0.3,
             floor = 0, lifetime = 1.6, spin = 12 }
  fx.burst { at = at, models = M.drops, count = 14, speed = 3, spread = 1, up = 1, gravity = 9.8, bounce = 0, floor = 0,
             lifetime = 1.6, spin = 0 }
end)

on("song_start", clear_splats)
on("menu", clear_splats)

-- Applies setting changes live.
on("setting", function(id, value)
  if id == "cleavers" then apply_sabers(value) end
  if id == "splatter" and not value then clear_splats() end
end)

apply_sabers(settings.get("cleavers"))

log(string.format("bloodbath ready in %.2f s", os.clock() - started))
