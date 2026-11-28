-- Small helpers shared by the Voxel Farm mod: a seeded random generator, value noise,
-- colours, and boxes with baked voxel-style face shading.

local U = {}

-- A seeded random generator (Park–Miller), so the farm looks the same every time.
-- r() → 0..1, r(n) → 0..n, r(a, b) → whole number a..b.
function U.rng(seed)
  local s = seed % 2147483647
  if s <= 0 then s = s + 2147483646 end
  return function(a, b)
    s = (s * 16807) % 2147483647
    local x = (s - 1) / 2147483646
    if b then return a + math.floor(x * (b - a + 1)) end
    if a then return x * a end
    return x
  end
end

-- Integer lattice hash in [0, 1].
local function hash(x, y, seed)
  local h = (x * 374761393 + y * 668265263 + seed * 1442695041) & 0xffffffff
  h = ((h ~ (h >> 13)) * 1274126177) & 0xffffffff
  return ((h ~ (h >> 16)) & 0xffff) / 65535
end
U.hash = hash

-- Smooth value noise, 0..1.
function U.noise(x, y, seed)
  local xi, yi = math.floor(x), math.floor(y)
  local fx, fy = x - xi, y - yi
  fx = fx * fx * (3 - 2 * fx)
  fy = fy * fy * (3 - 2 * fy)
  local a, b = hash(xi, yi, seed), hash(xi + 1, yi, seed)
  local c, d = hash(xi, yi + 1, seed), hash(xi + 1, yi + 1, seed)
  return (a + (b - a) * fx) + ((c + (d - c) * fx) - (a + (b - a) * fx)) * fy
end

-- "#rrggbb" → {r, g, b} (0..1).
function U.hex(s)
  s = s:gsub("#", "")
  return { tonumber(s:sub(1, 2), 16) / 255, tonumber(s:sub(3, 4), 16) / 255, tonumber(s:sub(5, 6), 16) / 255 }
end

-- Scales a colour's rgb, keeping any alpha.
function U.mul(c, k)
  return { c[1] * k, c[2] * k, c[3] * k, c[4] }
end

-- Linear blend of two colours.
function U.mix(a, b, t)
  return { a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t, a[3] + (b[3] - a[3]) * t }
end

function U.clamp(x, a, b)
  if x < a then return a elseif x > b then return b end
  return x
end

-- How bright each face of a box is (the sun is high and to the right): baked into the
-- vertex colours, the classic voxel look, and it costs nothing to draw.
U.SHADE = { up = 1.0, south = 0.84, north = 0.7, east = 0.78, west = 0.64, down = 0.5 }
local FACE_NAMES = { "up", "south", "north", "east", "west", "down" }

-- A box from `a` to `b` ({x, y, z} lists) in builder `bld`.
-- opt: uv (every face), faces = {name = uv rect | false}, shade (default true),
--      skip = {name = true}, rotation / pivot (passed through).
function U.box(bld, a, b, color, opt)
  opt = opt or {}
  local faces = {}
  local shade = opt.shade ~= false
  for _, name in ipairs(FACE_NAMES) do
    local f = opt.faces and opt.faces[name]
    if f == false or (opt.skip and opt.skip[name]) then
      faces[name] = false
    else
      local uv = (type(f) == "table" and f) or opt.uv
      faces[name] = { uv = uv, color = shade and U.mul(color, U.SHADE[name]) or color }
    end
  end
  bld:box { from = a, to = b, faces = faces, rotation = opt.rotation, pivot = opt.pivot }
end

-- Extrude a pixel sprite into boxes (runs of one colour along a row become one box).
-- rows: list of strings, palette: char → colour ("." and " " are empty).
-- place(col0, col1, row) → from, to: where a run of columns sits in model space.
function U.sprite(bld, rows, palette, place, opt)
  for r, line in ipairs(rows) do
    local c = 1
    local n = #line
    while c <= n do
      local ch = line:sub(c, c)
      local e = c
      while e < n and line:sub(e + 1, e + 1) == ch do e = e + 1 end
      local col = palette[ch]
      if col then
        local a, b = place(c - 1, e, r - 1)
        U.box(bld, a, b, col, opt)
      end
      c = e + 1
    end
  end
end

-- A reusable {x, y, z} table, so per-frame updates don't make garbage.
function U.vec()
  return { x = 0, y = 0, z = 0 }
end

-- Fills v in place and returns it.
function U.set(v, x, y, z)
  v.x, v.y, v.z = x, y, z
  return v
end

return U
