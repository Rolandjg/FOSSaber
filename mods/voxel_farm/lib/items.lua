-- Pixel-art items extruded into boxes: the two swords, the food the animals drop, the bomb,
-- feathers and confetti.

local U = require("lib.util")
local T = require("lib.tex")
local An = require("lib.animals")
local hex = U.hex

local I = {}

-- Extrude rows of pixels (top row first) in the XY plane, centred on x, standing on y = 0,
-- `depth` thick along Z.
local function flat_sprite(rows, pal, px, depth)
  local b = models.builder()
  local w, h = #rows[1], #rows
  U.sprite(b, rows, pal, function(c0, c1, r)
    return { (c0 - w / 2) * px, (h - r - 1) * px, -depth / 2 }, { (c1 - w / 2) * px, (h - r) * px, depth / 2 }
  end)
  return b
end
I.flat_sprite = flat_sprite

-- ---- swords ----
-- Grip at the origin, blade along −Z; the width of the blade runs along Y and its flat faces
-- ±X (like the game's own swords). One column = one 2.5 cm pixel along the sword.
local PX = 0.025
local COLS = 49            -- pommel (0–1), grip (2–7), guard (8–9), blade (10–48)
local Z0 = 0.15            -- the pommel's end
-- Palette char of the sword pixel at row r (-4..4, 0 = centre line) and column c, or nil.
local function sword_char(r, c)
  local a = math.abs(r)
  if c <= 1 then
    if a <= 1 then return "P" elseif a == 2 then return "g" end
  elseif c <= 7 then
    if a <= 1 then return (c % 2 == 0) and "h" or "H" end
  elseif c <= 9 then
    if a == 4 then return "G" elseif a <= 3 then return (c == 9 and a <= 1) and "G" or "g" end
  else
    local t = c - 10
    local w = (t <= 33) and 2 or ((t <= 36) and 1 or 0)
    if a > w then return nil end
    if t == 38 then return "o" end
    if r == w and w > 0 then return "O" end
    if r == -w and w > 0 then return "o" end
    if r == 0 then return ((t + 3) % 11 == 0) and "w" or "l" end
    if r == -1 then return ((t % 7) == 2) and "w" or "m" end
    return ((t // 4) % 2 == 0) and "m" or "d"
  end
  return nil
end
local DEPTH = { P = 2.2, g = 2.0, G = 2.4, h = 1.6, H = 1.7, o = 1.0, O = 1.0, m = 1.2, d = 1.2, l = 1.4, w = 1.4 }

-- Builds a sword, merging runs of equal pixels along each row into one box.
local function sword(pal, look)
  local b = models.builder()
  for r = -4, 4 do
    local c = 0
    while c < COLS do
      local ch = sword_char(r, c)
      local e = c
      while e + 1 < COLS and sword_char(r, e + 1) == ch do e = e + 1 end
      if ch then
        local d = DEPTH[ch] * PX / 2
        local y0, y1 = (r - 0.5) * PX, (r + 0.5) * PX
        local za, zb = Z0 - c * PX, Z0 - (e + 1) * PX
        U.box(b, { -d, y0, zb }, { d, y1, za }, pal[ch])
      end
      c = e + 1
    end
  end
  return b:build(look)
end

I.diamond_sword = sword({
  o = hex("#0f5258"), O = hex("#0b3b41"), m = hex("#45dcd2"), d = hex("#2fbdb6"), l = hex("#b0fff7"), w = { 1.0, 1.0, 1.0 },
  g = hex("#24606a"), G = hex("#8ff7ef"), h = hex("#6b4a2b"), H = hex("#4a321c"), P = hex("#45dcd2"),
}, { unshaded = true, emission = 0.25 })

I.iron_sword = sword({
  o = hex("#4d4f53"), O = hex("#3a3c40"), m = hex("#cfd2d6"), d = hex("#b2b5ba"), l = hex("#f4f5f7"), w = { 1.0, 1.0, 1.0 },
  g = hex("#6f7277"), G = hex("#a9adb3"), h = hex("#6b4a2b"), H = hex("#4a321c"), P = hex("#8d9096"),
}, { unshaded = true, emission = 0.12 })

-- ---- food ----
local FPX = 0.022
local food_look = { unshaded = true }
I.porkchop = flat_sprite({
  "...www..",
  "..wpppw.",
  ".wpPpppw",
  ".wppPppw",
  ".wpppPpw",
  "..wpppw.",
  "...wbb..",
  "....bbb.",
}, { w = hex("#fff1e6"), p = hex("#f2898f"), P = hex("#d65f6c"), b = hex("#f3eedb") }, FPX, FPX * 1.6):build(food_look)

I.bacon = flat_sprite({
  "rw......",
  "wrw.....",
  ".wrw....",
  "..rwr...",
  "...wrw..",
  "....rwr.",
  ".....wrw",
  "......wr",
}, { r = hex("#c8424a"), w = hex("#fbe3d8") }, FPX, FPX * 1.2):build(food_look)

I.steak = flat_sprite({
  ".wwwww..",
  "wrrrrrw.",
  "wrRrrrrw",
  "wrrrRrrw",
  "wrrRrrrw",
  ".wrrrrw.",
  "..wwbbw.",
  "....bb..",
}, { w = hex("#f4e8da"), r = hex("#b9473b"), R = hex("#8a2c25"), b = hex("#efe8d2") }, FPX, FPX * 1.6):build(food_look)

I.milk = flat_sprite({
  "..bb..",
  "..ww..",
  ".wwww.",
  ".wwww.",
  ".wbbw.",
  ".wbbw.",
  ".wwww.",
  "..ww..",
}, { w = hex("#f8f8f6"), b = hex("#3a6fd8") }, FPX, FPX * 3):build(food_look)

I.wool_tuft = models.box { size = 0.09, color = "#f2ecdf", unshaded = true }
I.feather_brown = flat_sprite({ ".b.", "bwb", "bwb", "bwb", ".w." }, { b = hex("#b56d33"), w = hex("#f0d9b0") }, 0.02, 0.006):build(food_look)
I.feather_white = flat_sprite({ ".w.", "wgw", "wgw", "wgw", ".g." }, { w = hex("#ffffff"), g = hex("#d8d8d8") }, 0.02, 0.006):build(food_look)

-- confetti for parties: little coloured blocks
I.confetti = {}
for _, c in ipairs({ "#ff5d8f", "#ffd23f", "#3bceac", "#5aa9ff", "#b884ff", "#ff8c42" }) do
  I.confetti[#I.confetti + 1] = models.box { size = { x = 0.12, y = 0.12, z = 0.03 }, color = c, unshaded = true }
end
-- dust/smoke puffs for bad cuts and bombs
I.puff = models.box { size = 0.12, color = "#d8d2c4", unshaded = true }
I.soot = models.box { size = 0.1, color = "#2b2b30", unshaded = true }
I.spark = models.box { size = 0.06, color = { 3.0, 1.4, 0.3 }, unshaded = true }

-- ---- the bomb: a dark spiked mine with a hazard band and a lit fuse ----
do
  local b = models.builder { texture_size = T.ATLAS_SIZE }
  local part = An.part
  part(b, -4, -4, -4, 4, 4, 4, { all = { "bomb", 4, 4 } })
  part(b, -4.15, -1.0, -4.15, 4.15, 1.0, 4.15, { all = "hazard", up = false, down = false })
  local metal, tip = hex("#4a4e57"), hex("#8d939e")
  -- A spike on the mine at (cx, cy, cz), pointing along the axis normal n.
  local function spike(cx, cy, cz, nx, ny, nz)
    -- a stubby two-step spike sticking out along the normal n
    -- at: box corners centred o along n, half-size l along n and s across it
    local function at(o, s, l)
      local c = { cx + nx * o, cy + ny * o, cz + nz * o }
      local hx = (nx ~= 0) and l or s
      local hy = (ny ~= 0) and l or s
      local hz = (nz ~= 0) and l or s
      return c[1] - hx, c[2] - hy, c[3] - hz, c[1] + hx, c[2] + hy, c[3] + hz
    end
    local x0, y0, z0, x1, y1, z1 = at(0.8, 1.1, 0.8)
    part(b, x0, y0, z0, x1, y1, z1, nil, metal)
    x0, y0, z0, x1, y1, z1 = at(2.0, 0.5, 0.6)
    part(b, x0, y0, z0, x1, y1, z1, nil, tip)
  end
  for _, s in ipairs({ { 4, 0, 0, 1, 0, 0 }, { -4, 0, 0, -1, 0, 0 }, { 0, 0, 4, 0, 0, 1 }, { 0, 0, -4, 0, 0, -1 }, { 0, -4, 0, 0, -1, 0 } }) do
    local cx, cy, cz, nx, ny, nz = table.unpack(s)
    -- two spikes per side face (above and below the band), one underneath
    if ny == 0 then
      local ux, uz = (nz ~= 0) and 2.2 or 0, (nx ~= 0) and 2.2 or 0
      spike(cx + ux, 2.6, cz + uz, nx, ny, nz)
      spike(cx - ux, -2.6, cz - uz, nx, ny, nz)
    else
      spike(cx, cy, cz, nx, ny, nz)
    end
  end
  -- the fuse and its spark
  part(b, -0.6, 4, -0.6, 0.6, 6.2, 0.6, nil, hex("#6b5a48"))
  part(b, -0.6, 6.2, -0.6, 1.8, 7.2, 0.6, nil, hex("#6b5a48"))
  part(b, 1.2, 6.6, -0.9, 2.8, 8.2, 0.7, nil, hex("#ffd34a"))
  part(b, 1.6, 7.0, -0.5, 2.4, 7.8, 0.3, nil, hex("#ffffff"))
  I.bomb = b:build { texture = T.atlas, unshaded = true, emission = 0.6 }
end

return I
