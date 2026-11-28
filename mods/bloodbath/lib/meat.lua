-- The meat blocks, the charred skull bomb, the gore that flies off a cut and the blood
-- that splats on the track. Textures are painted pixel by pixel at load.
--
-- Reading a block: a note's local +Y is the way to swing. Every block has a bone sticking out
-- of the side the swing STARTS from (local −Y), and the game's glowing arrow sits on the dark
-- front panel with its wide side toward the bone. Swing from the bone, through the meat.

local U = require("lib.util")
local hex, mix, clamp = U.hex, U.mix, U.clamp

local M = {}

M.HALF = 0.24          -- the built-in cubes are 0.48 m

-- ---- textures: 128 × 80 atlas ----
-- (0,0)–(64,64) marbled meat · (64,0)–(128,64) front panel · bottom row: bone, marrow, fat
local W, H = 128, 80
M.SIZE = { W, H }
M.UV = {
  meat = { 0, 0, 64, 64 },
  panel = { 64, 0, 128, 64 },
  bone = { 2, 66, 14, 78 },
  marrow = { 18, 66, 30, 78 },
  fat = { 34, 66, 46, 78 },
}

-- Sets one pixel, clamping each channel to 0..1.
local function put(img, x, y, c) img:set(x, y, { clamp(c[1], 0, 1), clamp(c[2], 0, 1), clamp(c[3], 0, 1) }) end

-- Paints the block's texture atlas (meat, panel, bone, marrow, fat cells).
-- p: { dark, meat, bright, fat, panel, rim, vein }
local function paint(p, seed)
  local img = image.new(W, H, "#000000")
  -- marbled meat: muscle grain with streaks of fat running through it
  for y = 0, 63 do
    for x = 0, 63 do
      local n = U.fbm(x * 0.09, y * 0.09, seed, 4)
      local grain = U.noise(x * 0.6, y * 0.08, seed + 5) * 0.25
      local c = mix(p.dark, p.meat, clamp(n * 1.4 - 0.2 + grain, 0, 1))
      c = mix(c, p.bright, clamp((U.noise(x * 0.25, y * 0.25, seed + 9) - 0.7) * 3, 0, 1))
      local streak = math.abs(math.sin(x * 0.11 + y * 0.05 + U.fbm(x * 0.05, y * 0.05, seed + 3, 3) * 9))
      if streak < 0.06 then c = mix(c, p.fat, 0.85) elseif streak < 0.12 then c = mix(c, p.fat, 0.35) end
      if p.vein and U.noise(x * 0.18, y * 0.18, seed + 21) > 0.5 and math.abs(U.noise(x * 0.18, y * 0.18, seed + 21) - 0.53) < 0.012 then
        c = mix(c, p.vein, 0.8)
      end
      put(img, x, y, c)
    end
  end
  -- front panel: dark and wet, a lighter rim like a bevel, so the white arrow pops
  for y = 0, 63 do
    for x = 0, 63 do
      local e = math.min(x, y, 63 - x, 63 - y)
      local n = U.fbm(x * 0.12, y * 0.12, seed + 40, 3)
      local c = mix(U.mul(p.panel, 0.7), p.panel, n)
      if e < 3 then
        c = mix(p.rim, p.dark, e / 3 * 0.6)
      elseif e < 6 then
        c = mix(c, U.mul(p.panel, 0.45), 1 - (e - 3) / 3)      -- a dark groove inside the rim
      end
      put(img, 64 + x, y, c)
    end
  end
  -- bone, marrow, fat
  local bone, bone2 = hex("#efe6cf"), hex("#c9bc9a")
  for y = 64, 79 do
    for x = 0, 15 do put(img, x, y, mix(bone2, bone, U.noise(x * 0.5, y * 0.5, seed + 60))) end
    for x = 16, 31 do
      local d = math.sqrt((x - 23.5) ^ 2 + (y - 71.5) ^ 2)
      put(img, x, y, d < 4 and hex("#7a1010") or mix(bone2, bone, U.noise(x * 0.5, y * 0.5, seed + 61)))
    end
    for x = 32, 47 do put(img, x, y, mix(p.fat, hex("#ffffff"), U.noise(x * 0.4, y * 0.4, seed + 62) * 0.4)) end
  end
  return img:texture()
end

M.PALETTES = {
  -- left: fresh red meat
  red = { dark = hex("#4a0408"), meat = hex("#b3141e"), bright = hex("#e0404a"), fat = hex("#f3d6cc"),
          panel = hex("#3a0307"), rim = hex("#e02030"), inside = { 1.2, 0.04, 0.08 } },
  -- right: cold blue corpse flesh with dark veins
  blue = { dark = hex("#14223e"), meat = hex("#3c6fae"), bright = hex("#7fb2e6"), fat = hex("#dfe8f2"),
           panel = hex("#0c1730"), rim = hex("#2f8fff"), vein = hex("#2a0e3a"), inside = { 1.0, 0.03, 0.06 } },
}

-- ---- the note: a block of meat with a bone out of its −Y side ----
function M.block(palette, seed)
  local tex = paint(palette, seed)
  local b = models.builder { texture_size = M.SIZE }
  local h = M.HALF
  local uv = M.UV
  b:box { from = { -h, -h, -h }, to = { h, h, h }, faces = {
    south = uv.panel, north = uv.meat, east = uv.meat, west = uv.meat, up = uv.meat, down = uv.meat,
  } }
  -- a collar of fat where the bone comes out
  b:box { from = { -0.06, -h - 0.012, -0.06 }, to = { 0.06, -h, 0.06 }, uv = uv.fat }
  -- the shaft and the two knuckles of a cartoon bone
  b:box { from = { -0.03, -h - 0.07, -0.03 }, to = { 0.03, -h - 0.012, 0.03 }, uv = uv.bone,
          faces = { down = false, up = uv.marrow, south = uv.bone, north = uv.bone, east = uv.bone, west = uv.bone } }
  for _, sx in ipairs({ -1, 1 }) do
    b:box { size = { x = 0.06, y = 0.05, z = 0.06 }, position = { x = sx * 0.036, y = -h - 0.085, z = 0 }, uv = uv.bone }
  end
  return b:build { texture = tex, pixelated = false, roughness = 0.3, metallic = 0.0, emission = 0.18,
                   inside = palette.inside, cutout = false }
end

-- ---- the bomb: a charred skull with glowing red eyes ----
function M.skull()
  local b = models.builder()
  -- Shaded box from two corners (skull units).
  local function box(x0, y0, z0, x1, y1, z1, c) U.box(b, { x0, y0, z0 }, { x1, y1, z1 }, c) end
  local bone, dark, char = hex("#5a524c"), hex("#120c0c"), hex("#3a3330")
  box(-7, -1, -7, 7, 9, 6, bone)               -- cranium
  box(-7.3, 2, -5, 7.3, 7, 4, char)            -- temples
  box(-6, -5, -5, 6, -1, 6, bone)              -- cheekbones
  box(-5, -9, -4, 5, -6, 5, bone)              -- jaw
  box(-4.6, -6, -3.6, 4.6, -5, 4.6, dark)      -- the gap between the teeth
  for i = -2, 2 do                              -- teeth
    box(i * 1.8 - 0.7, -6.6, 4.6, i * 1.8 + 0.7, -4.4, 5.2, hex("#b8ab92"))
  end
  for _, s in ipairs({ -1, 1 }) do
    local x0, x1 = (s < 0) and -5.4 or 1.2, (s < 0) and -1.2 or 5.4
    box(x0, 0.2, 5.8, x1, 4.6, 6.2, dark)      -- eye socket
    local cx = (x0 + x1) / 2
    box(cx - 0.9, 1.5, 6.2, cx + 0.9, 3.3, 6.5, { 1, 0.08, 0.05 })   -- eye
  end
  box(-1, -3.4, 5.8, 1, -0.4, 6.2, dark)       -- nose
  box(-0.6, 5, 5.9, 0.6, 9.2, 6.2, dark)       -- a crack up the forehead
  box(0.4, 7.5, 5.9, 2.2, 8.4, 6.2, dark)
  return b:build { unshaded = true, inside = { 0.25, 0.02, 0.02 } }
end

-- ---- gore ----
-- Unshaded box of size sx, sy, sz (metres).
local function unlit_box(sx, sy, sz, c) return models.box { size = { x = sx, y = sy, z = sz }, color = c, unshaded = true } end

M.drops = {
  unlit_box(0.022, 0.022, 0.022, hex("#a00010")),
  unlit_box(0.032, 0.03, 0.032, hex("#7a000c")),
  unlit_box(0.045, 0.02, 0.045, hex("#c0101c")),
  unlit_box(0.018, 0.04, 0.018, hex("#8c0010")),
}
M.mist = { unlit_box(0.012, 0.012, 0.012, hex("#d0182a")), unlit_box(0.016, 0.016, 0.016, hex("#90000e")) }
M.chunks = {
  models.box { size = { x = 0.07, y = 0.05, z = 0.06 }, color = "#9c1620", roughness = 0.35, emission = 0.2 },
  models.box { size = { x = 0.05, y = 0.05, z = 0.05 }, color = "#b8303a", roughness = 0.35, emission = 0.2 },
  models.box { size = { x = 0.05, y = 0.035, z = 0.04 }, color = "#f0d0c4", roughness = 0.5, emission = 0.15 },
}
M.shards = {
  unlit_box(0.014, 0.06, 0.014, hex("#e8dcc0")),
  unlit_box(0.02, 0.035, 0.012, hex("#cfc2a0")),
}
M.soot = unlit_box(0.07, 0.07, 0.07, hex("#1a1210"))

-- Blood pools for the track: flat blobs with satellite droplets, lying on y = 0.
function M.splats(n)
  local out = {}
  for k = 1, n do
    local r = U.rng(100 + k * 31)
    local b = models.builder()
    local col = { hex("#5c0008"), hex("#76000c"), hex("#480006") }
    local blobs = 5 + r(0, 3)
    for i = 1, blobs do
      local a = r() * math.pi * 2
      local d = (i == 1) and 0 or (0.04 + r() * 0.1)
      local s = (i == 1) and 0.16 or (0.06 + r() * 0.08)
      b:box { size = { x = s, y = 0.002, z = s * (0.6 + r() * 0.8) }, position = { x = math.cos(a) * d, y = 0.001 + i * 0.0002, z = math.sin(a) * d },
              rotation = { x = 0, y = r() * 90, z = 0 }, color = col[r(1, 3)] }
    end
    for i = 1, 6 + r(0, 6) do
      local a = r() * math.pi * 2
      local d = 0.14 + r() * 0.22
      local s = 0.012 + r() * 0.025
      b:box { size = { x = s, y = 0.002, z = s }, position = { x = math.cos(a) * d, y = 0.001, z = math.sin(a) * d },
              rotation = { x = 0, y = r() * 90, z = 0 }, color = col[r(1, 3)] }
    end
    out[k] = b:build { roughness = 0.08, metallic = 0.2, emission = 0.25, cutout = false }
  end
  return out
end

-- ---- cleavers: grip at the origin, blade along −Z, its flat faces ±X, edge toward −Y ----
-- A colour strip runs down the spine and the grip is wrapped in the saber's colour, so you
-- always know which hand is which.
function M.cleaver(glow, seed)
  local b = models.builder()
  local r = U.rng(seed)
  local steel, steel2, edge = hex("#aeb3ba"), hex("#8e939b"), hex("#eef2f6")
  -- Shaded box from two corners (metres); skip lists hidden faces.
  local function box(x0, y0, z0, x1, y1, z1, c, skip) U.box(b, { x0, y0, z0 }, { x1, y1, z1 }, c, { skip = skip }) end
  -- grip, wrapped in the hand's colour with dark bands
  box(-0.017, -0.02, -0.02, 0.017, 0.02, 0.14, hex("#2a1a14"))
  for i = 0, 5 do
    local z = 0.12 - i * 0.024
    box(-0.019, -0.022, z - 0.016, 0.019, 0.022, z, U.mul(glow, 0.8))
  end
  box(-0.022, -0.024, 0.14, 0.022, 0.024, 0.16, steel2)          -- pommel
  box(-0.026, -0.05, -0.035, 0.026, 0.045, -0.02, steel2)        -- bolster
  -- blade: a heavy cleaver that runs into a long chopping blade, segment by segment
  local Z0, Z1 = -0.035, -1.08
  local segs = 21
  local len = (Z1 - Z0) / segs
  for i = 0, segs - 1 do
    local za, zb = Z0 + i * len, Z0 + (i + 1) * len
    local t = i / (segs - 1)
    local spine = 0.045 - 0.012 * t
    local low = -0.075 + 0.015 * t
    if t > 0.82 then low = low + (t - 0.82) / 0.18 * 0.085 end   -- the clipped point
    local th = 0.004 * (1 - t * 0.3)
    box(-th, low + 0.008, zb, th, spine, za, (i % 2 == 0) and steel or steel2)
    box(-th * 0.6, low, zb, th * 0.6, low + 0.008, za, edge)      -- honed edge
    box(-th - 0.001, spine - 0.006, zb, th + 0.001, spine + 0.004, za, glow)   -- spine strip
  end
  -- a ragged coat of blood along the edge on the front half of the blade, both flats
  local coat = hex("#7a000c")
  for i = 9, segs - 1 do
    local za, zb = Z0 + i * len, Z0 + (i + 1) * len
    local t = i / (segs - 1)
    local low = -0.075 + 0.015 * t
    if t > 0.82 then low = low + (t - 0.82) / 0.18 * 0.085 end
    local depth = (t - 0.4) * 0.05 * (0.5 + r())         -- deeper toward the tip
    local x = 0.004 * (1 - t * 0.3) + 0.0004
    for _, s in ipairs({ -1, 1 }) do
      box(s * x - 0.0003, low + 0.006, zb, s * x + 0.0003, low + 0.008 + depth, za, coat, { up = true, down = true })
    end
  end
  return b:build { unshaded = true }
end

return M
