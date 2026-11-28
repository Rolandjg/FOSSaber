-- Every texture of the farm, drawn pixel by pixel at load.
--
-- T.atlas: one 128 × 128 atlas (16 px cells) for the animals, trees, swords and props;
--   T.uv(name, w, h, ox, oy) is the pixel rectangle of a w × h face cut from a cell.
-- T.ground: separate 16 × 16 tiles for the terrain (grass, dirt, path, water…), which repeat
--   across big merged faces.

local U = require("lib.util")
local T = {}

local rnd = U.rng(1234)
local hex = U.hex

-- Fills a rect with `base`, then speckles a random `amount` (0..1) of pixels with variants.
local function noise_tile(img, x0, y0, w, h, base, variants, amount)
  img:rect(x0, y0, w, h, base)
  for y = 0, h - 1 do
    for x = 0, w - 1 do
      if rnd() < amount then img:set(x0 + x, y0 + y, variants[rnd(1, #variants)]) end
    end
  end
end

-- Paints pixel-art rows (one char per pixel, via pal) at x0, y0; unmapped chars are left alone.
local function art(img, x0, y0, rows, pal)
  for y, line in ipairs(rows) do
    for x = 1, #line do
      local c = pal[line:sub(x, x)]
      if c then img:set(x0 + x - 1, y0 + y - 1, c) end
    end
  end
end

-- ---- the atlas ----

local A = image.new(128, 128, "#ffffff")
local cells = {}
-- Names the 16 px atlas cell at column cx, row cy.
local function cell(name, cx, cy) cells[name] = { cx * 16, cy * 16 } end

-- plain white: faces that only show their vertex colour
cell("plain", 0, 0)

-- pig: pink with dark "old spot" patches
local pink = hex("#f4a3ad")
local pink_v = { hex("#ee97a3"), hex("#f8b3bb"), hex("#eb8f9c") }
cell("pig_skin", 1, 0)
noise_tile(A, 16, 0, 16, 16, pink, pink_v, 0.35)
cell("pig_spots", 2, 0)
noise_tile(A, 32, 0, 16, 16, pink, pink_v, 0.35)
art(A, 32, 0, {
  "................",
  "..ss..........s.",
  ".ssss........ss.",
  ".sss............",
  "................",
  "........ss......",
  ".......ssss.....",
  "........sss.....",
  "................",
  "..s.............",
  ".sss.........ss.",
  "..s.........ssss",
  ".............ss.",
  "......ss........",
  ".....sss........",
  "................",
}, { s = hex("#5b3a40") })
cell("pig_face", 3, 0)
noise_tile(A, 48, 0, 16, 16, pink, pink_v, 0.3)
art(A, 48, 0, {
  "........",
  ".dd..dd.",
  "..k..k..",
  "..k..k..",
  "r......r",
  "r......r",
  "........",
  "........",
}, { k = hex("#1d1416"), d = hex("#d9838f"), r = hex("#ff7d93") })
cell("pig_snout", 4, 0)
A:rect(64, 0, 16, 16, "#ffb0bc")
art(A, 64, 0, {
  "hhhhh",
  "hnhnh",
  "hnhnh",
  "ddddd",
}, { h = hex("#ffb3be"), n = hex("#a8475e"), d = hex("#f093a3") })
cell("pig_ear", 5, 0)
noise_tile(A, 80, 0, 16, 16, hex("#e88a98"), { hex("#de7d8c") }, 0.3)

-- cow: red-brown with a white face, belly and socks
local brown = hex("#8e4a2a")
local brown_v = { hex("#7f4124"), hex("#9a5532"), hex("#874629") }
local white = hex("#f3efe6")
cell("cow_hide", 6, 0)
noise_tile(A, 96, 0, 16, 16, brown, brown_v, 0.4)
cell("cow_patched", 7, 0)
noise_tile(A, 112, 0, 16, 16, brown, brown_v, 0.4)
art(A, 112, 0, {
  "................",
  "................",
  "................",
  "................",
  "................",
  "................",
  "................",
  "................",
  "..ww............",
  ".wwww......ww...",
  "wwwwww....wwwww.",
  "wwwwwwwwwwwwwwww",
  "wwwwwwwwwwwwwwww",
  "wwwwwwwwwwwwwwww",
  "wwwwwwwwwwwwwwww",
  "wwwwwwwwwwwwwwww",
}, { w = white })
cell("cow_face", 0, 1)
A:rect(0, 16, 16, 16, white)
art(A, 0, 16, {
  "bbwwwwwbb",
  "bwwwwwwwb",
  "bbkwwwkbb",
  "bbkwwwkbb",
  "bwwwwwwwb",
  "wwwwwwwww",
  "wwwwwwwww",
  "wwwwwwwww",
  "wwwwwwwww",
}, { b = brown, k = hex("#1b1210"), w = white })
cell("cow_muzzle", 1, 1)
A:rect(16, 16, 16, 16, "#f2b9a9")
art(A, 16, 16, {
  "ppppppp",
  "pnpppnp",
  "pnpppnp",
  "ddddddd",
}, { p = hex("#f2b9a9"), n = hex("#6a3a30"), d = hex("#dc9f8f") })
cell("cow_white", 2, 1)
noise_tile(A, 32, 16, 16, 16, white, { hex("#e8e2d6") }, 0.25)
cell("horn", 3, 1)
A:rect(48, 16, 16, 16, "#efe5c4")
A:rect(48, 16, 16, 3, "#5c5143")

-- hen: chestnut with speckled wings
cell("hen_body", 4, 1)
noise_tile(A, 64, 16, 16, 16, hex("#c47a3c"), { hex("#b56d33"), hex("#d48b4a") }, 0.4)
cell("hen_wing", 5, 1)
noise_tile(A, 80, 16, 16, 16, hex("#94562a"), { hex("#f0d9b0"), hex("#7c4520") }, 0.35)
cell("hen_face", 6, 1)
noise_tile(A, 96, 16, 16, 16, hex("#c47a3c"), { hex("#b56d33") }, 0.3)
art(A, 96, 16, { "....", "k..k", "....", "....", "....", "...." }, { k = hex("#141010") })

-- sheep: cream wool, black face
cell("wool", 7, 1)
noise_tile(A, 112, 16, 16, 16, hex("#f2ecdf"), { hex("#e3dac8"), hex("#fbf8f0"), hex("#d9cfbb") }, 0.5)
cell("sheep_face", 0, 2)
A:rect(0, 32, 16, 16, "#2c2522")
art(A, 0, 32, { "......", "......", ".w..w.", ".k..k.", "......", "..pp..", "......" },
  { w = hex("#f0f0f0"), k = hex("#0c0a09"), p = hex("#4a3b38") })

-- trees and wood
cell("bark", 1, 2)
A:rect(16, 32, 16, 16, "#6b4a2b")
for x = 0, 15 do
  for y = 0, 15 do
    local v = U.hash(x, y // 3, 7)
    if v < 0.3 then A:set(16 + x, 32 + y, "#5a3d22") elseif v > 0.8 then A:set(16 + x, 32 + y, "#7d5835") end
  end
end
cell("log_top", 2, 2)
for y = 0, 15 do
  for x = 0, 15 do
    local d = math.max(math.abs(x - 7.5), math.abs(y - 7.5))
    local c = (d > 6.5) and "#6b4a2b" or ((math.floor(d) % 2 == 0) and "#b38a57" or "#9c7546")
    A:set(32 + x, 32 + y, c)
  end
end
cell("leaves", 3, 2)
noise_tile(A, 48, 32, 16, 16, hex("#3f9b35"), { hex("#358a2d"), hex("#4fb040"), hex("#2c7525"), hex("#58bd47") }, 0.55)
cell("birch", 4, 2)
A:rect(64, 32, 16, 16, "#ebe7dc")
for k = 1, 14 do
  local x, y = rnd(0, 13), rnd(0, 15)
  A:rect(64 + x, 32 + y, rnd(1, 3), 1, "#2d2b28")
end
cell("birch_leaves", 5, 2)
noise_tile(A, 80, 32, 16, 16, hex("#7cc35a"), { hex("#6db24d"), hex("#8fd16a"), hex("#5ea242") }, 0.55)
cell("blossom", 6, 2)
noise_tile(A, 96, 32, 16, 16, hex("#f5a8ca"), { hex("#ea8cb6"), hex("#fcc6de"), hex("#ffffff"), hex("#de7aa8") }, 0.55)
cell("planks", 7, 2)
A:rect(112, 32, 16, 16, "#b98a50")
for y = 0, 15 do
  for x = 0, 15 do
    if y % 4 == 3 then A:set(112 + x, 32 + y, "#8f6535")
    elseif U.hash(x, y, 3) < 0.15 then A:set(112 + x, 32 + y, "#a77a44") end
  end
end
A:set(112 + 5, 32 + 1, "#8f6535"); A:set(112 + 12, 32 + 5, "#8f6535"); A:set(112 + 3, 32 + 9, "#8f6535"); A:set(112 + 10, 32 + 13, "#8f6535")

-- props
cell("hay_side", 0, 3)
noise_tile(A, 0, 48, 16, 16, hex("#d9b545"), { hex("#c9a33a"), hex("#e8c85a"), hex("#b8932f") }, 0.6)
A:rect(0, 52, 16, 1, "#8a6a22"); A:rect(0, 59, 16, 1, "#8a6a22")
cell("hay_top", 1, 3)
noise_tile(A, 16, 48, 16, 16, hex("#d9b545"), { hex("#c9a33a"), hex("#e8c85a"), hex("#b8932f") }, 0.6)
A:rect(20, 48, 1, 16, "#8a6a22"); A:rect(27, 48, 1, 16, "#8a6a22")
cell("barn", 2, 3)
A:rect(32, 48, 16, 16, "#a83a2c")
for y = 0, 15 do
  for x = 0, 15 do
    if x % 4 == 0 then A:set(32 + x, 48 + y, "#8a2c22")
    elseif U.hash(x, y, 11) < 0.12 then A:set(32 + x, 48 + y, "#b8483a") end
  end
end
cell("roof", 3, 3)
A:rect(48, 48, 16, 16, "#5b4a40")
for y = 0, 15 do
  for x = 0, 15 do
    if y % 4 == 0 then A:set(48 + x, 48 + y, "#3f332c")
    elseif U.hash(x, y, 13) < 0.2 then A:set(48 + x, 48 + y, "#6b5a4e") end
  end
end
cell("pumpkin", 4, 3)
A:rect(64, 48, 16, 16, "#e8862a")
for y = 0, 15 do
  for x = 0, 15 do if x % 4 == 1 then A:set(64 + x, 48 + y, "#c96a1c") end end
end
cell("pumpkin_top", 5, 3)
A:rect(80, 48, 16, 16, "#e8862a")
A:rect(86, 54, 4, 4, "#5f8a2a")
cell("bomb", 6, 3)
A:rect(96, 48, 16, 16, "#24262b")
for y = 0, 15 do
  for x = 0, 15 do
    local edge = x == 0 or y == 0 or x == 15 or y == 15
    if edge then A:set(96 + x, 48 + y, "#3a3d44")
    elseif (x == 2 or x == 13) and (y == 2 or y == 13) then A:set(96 + x, 48 + y, "#8a8f99")
    elseif U.hash(x, y, 21) < 0.15 then A:set(96 + x, 48 + y, "#1a1b1f") end
  end
end
-- glowing cracks
for _, p in ipairs({ { 5, 4 }, { 6, 5 }, { 6, 6 }, { 7, 7 }, { 8, 7 }, { 9, 8 }, { 9, 9 }, { 10, 10 }, { 8, 6 }, { 4, 9 }, { 5, 10 }, { 5, 11 } }) do
  A:set(96 + p[1], 48 + p[2], "#ff8a1e")
end
cell("hazard", 7, 3)
-- the bomb's band: riveted dark iron with glowing vents
A:rect(112, 48, 16, 16, "#3b3f47")
for x = 0, 15 do
  A:set(112 + x, 48, "#555a63")
  if x % 4 == 1 then
    A:set(112 + x, 49, "#ffb43a"); A:set(112 + x + 1, 49, "#ff7a1a")
  end
  if x % 4 == 3 then A:set(112 + x, 50, "#9aa0aa") end
end
cell("cloud", 0, 4)
A:rect(0, 64, 16, 16, "#ffffff")

-- ---- texture pack ----
-- The pack picked in the mod's settings: a folder of PNGs, each replacing the texture of the
-- same name (any size; resampled to 16 × 16). Packs come with the mod (packs/<name>/) or from
-- the player (data/packs/<name>/, which wins). See docs/modding.md for the names.

local picked = settings.get("pack")
T.PACK = nil
if picked and picked ~= "Built-in" then
  for _, dir in ipairs({ "data/packs/" .. picked .. "/", "packs/" .. picked .. "/" }) do
    if #mod.files(dir) > 0 then T.PACK = dir break end
  end
end
T.pack_used = {}

-- The pack's image for `name`, resampled to 16 × 16, or nil.
local function pack_image(name)
  if not T.PACK then return nil end
  local path = T.PACK .. name .. ".png"
  if not mod.exists(path) then return nil end
  local ok, src = pcall(image.load, path)
  if not ok then
    log("texture pack: " .. tostring(src))
    return nil
  end
  local w, h = src:width(), src:height()
  local img = image.new(16, 16, "#ffffff")
  for y = 0, 15 do
    for x = 0, 15 do img:set(x, y, src:get(x * w // 16, y * h // 16)) end
  end
  T.pack_used[#T.pack_used + 1] = name
  return img
end

for name, c in pairs(cells) do
  local img = name ~= "plain" and pack_image(name)
  if img then
    for y = 0, 15 do
      for x = 0, 15 do A:set(c[1] + x, c[2] + y, img:get(x, y)) end
    end
  end
end

T.atlas = A:texture()
T.ATLAS_SIZE = { 128, 128 }

-- The pixel rectangle of a w × h face cut from cell `name` (offset ox, oy inside it).
function T.uv(name, w, h, ox, oy)
  local c = cells[name] or cells.plain
  local x0, y0 = c[1] + (ox or 0), c[2] + (oy or 0)
  w = math.max(1, math.min(16, math.floor(w + 0.5)))
  h = math.max(1, math.min(16, math.floor(h + 0.5)))
  return { x0, y0, x0 + w, y0 + h }
end

T.PLAIN = { 1, 1, 15, 15 }

-- A cell of the atlas as a texture of its own (so it can repeat across big faces).
function T.cell_texture(name)
  local c = cells[name]
  local img = image.new(16, 16, "#ffffff")
  for y = 0, 15 do
    for x = 0, 15 do img:set(x, y, A:get(c[1] + x, c[2] + y)) end
  end
  return img:texture()
end

-- ---- terrain tiles (16 × 16 each, repeat across faces) ----

-- A 16 px terrain texture: the pack's image if it has one, else painted by paint(img).
local function tile(name, paint)
  local img = pack_image(name)
  if not img then
    img = image.new(16, 16, "#ffffff")
    paint(img)
  end
  return img:texture()
end

T.ground = {}
T.ground.grass = tile("grass", function(img)
  noise_tile(img, 0, 0, 16, 16, hex("#6cbb3c"), { hex("#5ea934"), hex("#7cca48"), hex("#55a02f"), hex("#86d24f") }, 0.55)
end)
-- Dirt speckle from row y0 down.
local function dirt(img, y0)
  noise_tile(img, 0, y0, 16, 16 - y0, hex("#8a5a35"), { hex("#7a4d2c"), hex("#9c6a40"), hex("#6b4226"), hex("#a77447") }, 0.5)
end
T.ground.dirt = tile("dirt", function(img) dirt(img, 0) end)
T.ground.grass_side = tile("grass_side", function(img)
  dirt(img, 0)
  for x = 0, 15 do
    local d = 3 + (U.hash(x, 0, 5) < 0.4 and 1 or 0) + (U.hash(x, 1, 5) < 0.15 and 1 or 0)
    for y = 0, d - 1 do
      img:set(x, y, (U.hash(x, y, 9) < 0.3) and "#5ea934" or "#6cbb3c")
    end
  end
end)
T.ground.path = tile("path", function(img)
  noise_tile(img, 0, 0, 16, 16, hex("#b38d5a"), { hex("#a17d4c"), hex("#c49f6a"), hex("#987246") }, 0.5)
  for k = 1, 6 do
    local x, y = rnd(0, 14), rnd(0, 14)
    img:rect(x, y, 2, 1, "#8f8a80")
    img:set(x, y + 1, "#77736b")
  end
end)
T.ground.water = tile("water", function(img)
  noise_tile(img, 0, 0, 16, 16, hex("#3f8fe0"), { hex("#4c9cea"), hex("#3582d2") }, 0.4)
  for k = 1, 5 do
    local x, y = rnd(0, 12), rnd(0, 15)
    img:rect(x, y, 3, 1, "#9fd2ff")
  end
end)
-- The second water frame: painted (or the pack's own water2.png), except when a pack has
-- water.png but no water2.png; then its water is reused so the two frames match.
local own_water2 = not T.PACK or mod.exists(T.PACK .. "water2.png") or not mod.exists(T.PACK .. "water.png")
if own_water2 then
  T.ground.water2 = tile("water2", function(img)
    noise_tile(img, 0, 0, 16, 16, hex("#3f8fe0"), { hex("#4c9cea"), hex("#3582d2") }, 0.4)
    for k = 1, 5 do
      local x, y = rnd(0, 12), rnd(0, 15)
      img:rect(x, y, 3, 1, "#9fd2ff")
    end
  end)
else
  T.ground.water2 = T.ground.water
end
T.ground.sand = tile("sand", function(img)
  noise_tile(img, 0, 0, 16, 16, hex("#e8d695"), { hex("#dcc884"), hex("#f2e3a8") }, 0.45)
end)

return T
