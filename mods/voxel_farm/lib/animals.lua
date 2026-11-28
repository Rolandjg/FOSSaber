-- The farm animals, built out of boxes in "pixel" units (1 unit = 1 texture pixel), standing
-- on y = 0 and facing +Z. Each function returns a builder; scale it into metres with
-- `out:add(b, {scale = 1/16})`, or hand the built model to notes.set_model (which fits it).
--
-- Original designs: a spotted pig with floppy ears and a curly tail, a red-and-white cow
-- with horns, an ear tag and a bell, a chestnut hen, a black-faced sheep.

local U = require("lib.util")
local T = require("lib.tex")
local hex = U.hex

local A = {}
local WHITE = { 1, 1, 1 }

-- The faces of a box sx × sy × sz, each cut from a cell of the atlas at 1 unit = 1 px.
-- spec: {all = cell, south = cell | {cell, ox, oy} | false, …}
local DIMS = {
  south = function(x, y, z) return x, y end, north = function(x, y, z) return x, y end,
  east = function(x, y, z) return z, y end, west = function(x, y, z) return z, y end,
  up = function(x, y, z) return x, z end, down = function(x, y, z) return x, z end,
}
-- Builds the per-face UV table for U.box from a spec (missing faces fall back to spec.all, then plain).
local function faces_of(sx, sy, sz, spec)
  local f = {}
  for name, dim in pairs(DIMS) do
    local v = spec[name]
    if v == nil then v = spec.all end
    local w, h = dim(sx, sy, sz)
    if v == false then f[name] = false
    elseif type(v) == "string" then f[name] = T.uv(v, w, h)
    elseif type(v) == "table" then f[name] = T.uv(v[1], w, h, v[2], v[3])
    else f[name] = T.PLAIN end
  end
  return f
end

-- A textured box from two corners, in pixel units.
local function part(b, x0, y0, z0, x1, y1, z1, spec, color, opt)
  opt = opt or {}
  opt.faces = faces_of(x1 - x0, y1 - y0, z1 - z0, spec or {})
  U.box(b, { x0, y0, z0 }, { x1, y1, z1 }, color or WHITE, opt)
end
A.part = part

-- A builder sized for the shared texture atlas.
local function new()
  return models.builder { texture_size = T.ATLAS_SIZE }
end

-- ---- pig ----
-- len: body length (14 for the farm, short for a note so the face fills the front).
function A.pig(len)
  local L = len or 14
  local b = new()
  local zb, zf = -L / 2, L / 2
  local hoof = hex("#5b3a40")
  for _, x0 in ipairs({ -5, 2 }) do
    for _, z0 in ipairs({ zb, zf - 3 }) do
      part(b, x0, 0, z0, x0 + 3, 1, z0 + 3, { down = false }, hoof)
      part(b, x0, 1, z0, x0 + 3, 4, z0 + 3, { all = "pig_skin", up = false, down = false })
    end
  end
  part(b, -5, 3.5, zb, 5, 11, zf, { all = "pig_spots" })
  local hz = zf - 1
  part(b, -4, 6, hz, 4, 14, hz + 7, { all = "pig_skin", south = "pig_face" })
  part(b, -2.5, 7, hz + 7, 2.5, 10, hz + 8.2, { all = "pig_snout", north = false })
  -- floppy ears, tipping forward
  part(b, -4.3, 13.4, hz + 1, -1.3, 14.4, hz + 4, { all = "pig_ear" }, nil, { rotation = { x = 40, y = 0, z = -12 }, pivot = { -2.8, 13.9, hz + 1 } })
  part(b, 1.3, 13.4, hz + 1, 4.3, 14.4, hz + 4, { all = "pig_ear" }, nil, { rotation = { x = 40, y = 0, z = 12 }, pivot = { 2.8, 13.9, hz + 1 } })
  -- curly tail
  local tail = hex("#ee97a3")
  part(b, -0.5, 9, zb - 1, 0.5, 10, zb, nil, tail)
  part(b, 0.5, 9.5, zb - 1.8, 1.5, 10.5, zb - 0.8, nil, tail)
  part(b, -0.3, 10.3, zb - 2.2, 0.7, 11.3, zb - 1.4, nil, tail)
  return b
end

-- ---- cow ----
function A.cow(len, lift)
  local L = len or 20
  local lg = lift or 8          -- leg height (short legs for a note)
  local b = new()
  local zb, zf = -L / 2, L / 2
  -- A body part, raised by the leg height (the parts are drawn for 8-unit legs).
  local function p(x0, y0, z0, x1, y1, z1, spec, color, opt)
    part(b, x0, y0 + lg - 8, z0, x1, y1 + lg - 8, z1, spec, color, opt)
  end
  local hoof = hex("#3b2a22")
  for _, x0 in ipairs({ -7, 3 }) do
    for _, z0 in ipairs({ zb, zf - 4 }) do
      local sock = math.max(2, lg * 0.45)
      part(b, x0, 0, z0, x0 + 4, 1, z0 + 4, { down = false }, hoof)
      part(b, x0, 1, z0, x0 + 4, sock, z0 + 4, { all = "cow_white", up = false, down = false })
      part(b, x0, sock, z0, x0 + 4, lg + 0.5, z0 + 4, { all = "cow_hide", up = false, down = false })
    end
  end
  p(-7, 8, zb, 7, 19, zf, { all = "cow_patched", up = "cow_hide", north = "cow_hide", south = "cow_hide", down = "cow_white" })
  if lg >= 6 then p(-2, 6.8, zb + 2, 2, 8, zb + 5.5, { down = false }, hex("#f2a7b0")) end -- udder
  local hz = zf - 1
  p(-4.5, 13, hz, 4.5, 22, hz + 7, { all = "cow_hide", south = "cow_face", up = "cow_hide" })
  p(-3.5, 13, hz + 7, 3.5, 16.5, hz + 8.4, { all = "cow_muzzle", north = false })
  -- horns: out to the sides, then up
  local horn = { all = "horn" }
  p(-7, 20, hz + 2.5, -4.5, 21.4, hz + 4, horn, nil)
  p(-7.2, 21.4, hz + 2.6, -5.8, 23.6, hz + 3.9, horn, nil)
  p(4.5, 20, hz + 2.5, 7, 21.4, hz + 4, horn, nil)
  p(5.8, 21.4, hz + 2.6, 7.2, 23.6, hz + 3.9, horn, nil)
  -- ears, one with a yellow tag
  p(-7.5, 17.5, hz + 3, -4.5, 19, hz + 5, { all = "cow_hide" })
  p(4.5, 17.5, hz + 3, 7.5, 19, hz + 5, { all = "cow_hide" })
  p(-6.6, 16.4, hz + 5, -5.4, 18, hz + 5.6, nil, hex("#f5d63a"))
  -- collar and bell
  p(-4.7, 13.2, hz + 0.4, 4.7, 14.4, hz + 2, nil, hex("#5a3a24"))
  p(-1.2, 10.8, hz + 4.5, 1.2, 13.2, hz + 6.8, nil, hex("#f0c040"))
  p(-0.4, 10.3, hz + 5.3, 0.4, 10.8, hz + 6, nil, hex("#8a6a22"))
  return b
end

-- ---- hen (body and head apart, so the head can bob) ----
-- The head's origin is its neck; it sits at HEN_NECK on the body.
A.HEN_NECK = { 0, 8, 1.8 }
-- Legs, body and wings; the head is separate.
function A.hen_body()
  local b = new()
  local leg = hex("#f0b030")
  part(b, -2, 0, -0.5, -1, 3.2, 0.5, nil, leg)
  part(b, 1, 0, -0.5, 2, 3.2, 0.5, nil, leg)
  part(b, -2.5, 0, -0.5, -0.5, 0.5, 2, nil, leg)
  part(b, 0.5, 0, -0.5, 2.5, 0.5, 2, nil, leg)
  part(b, -3, 3, -4, 3, 9, 3, { all = "hen_body" })
  part(b, -3.8, 4, -3, -3, 8, 2, { all = "hen_wing" })
  part(b, 3, 4, -3, 3.8, 8, 2, { all = "hen_wing" })
  part(b, -2, 7, -5.5, 2, 11.5, -3.5, { all = "hen_wing" })
  return b
end
-- Head with beak, comb and wattle; origin at the neck.
function A.hen_head()
  local b = new()
  part(b, -2, 0, -1.5, 2, 6, 2, { all = "hen_body", south = "hen_face" })
  part(b, -1, 2.6, 2, 1, 4, 3.6, nil, hex("#f0a020"))      -- beak
  part(b, -0.5, 6, -1.2, 0.5, 8, 1.6, nil, hex("#e03a2a")) -- comb
  part(b, -0.6, 0.8, 2, 0.6, 2.6, 2.8, nil, hex("#e03a2a")) -- wattle
  return b
end

-- ---- sheep ----
function A.sheep()
  local b = new()
  local dark = hex("#2c2522")
  for _, x0 in ipairs({ -4.5, 2.5 }) do
    for _, z0 in ipairs({ -6, 4 }) do
      part(b, x0, 0, z0, x0 + 2, 6, z0 + 2, nil, dark)
    end
  end
  part(b, -6, 5, -8, 6, 15, 8, { all = "wool" })
  part(b, -3, 9, 7, 3, 16, 12, { all = "sheep_face" }, nil)
  part(b, -3.5, 15, 6.5, 3.5, 17.5, 10.5, { all = "wool" })
  part(b, -5.5, 13, 8, -3, 14.2, 10, nil, dark)
  part(b, 3, 13, 8, 5.5, 14.2, 10, nil, dark)
  part(b, -1, 11, -9.5, 1, 13, -8, { all = "wool" })
  return b
end

-- A builder's shapes scaled into metres, as a model.
function A.model(b, px, look)
  local out = models.builder()
  out:add(b, { scale = px or (1 / 16) })
  look = look or {}
  look.texture = T.atlas
  if look.unshaded == nil then look.unshaded = true end
  return out:build(look)
end

return A
