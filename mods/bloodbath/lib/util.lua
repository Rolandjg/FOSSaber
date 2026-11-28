-- Small helpers: a seeded random generator, value noise, colours, and boxes with baked
-- face shading (for unshaded models).

local U = {}

-- Seeded Park-Miller RNG. r() in [0,1), r(a) in [0,a), r(a, b) integer in [a, b].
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

-- Smooth 2D value noise in [0, 1].
function U.noise(x, y, seed)
  local xi, yi = math.floor(x), math.floor(y)
  local fx, fy = x - xi, y - yi
  fx = fx * fx * (3 - 2 * fx)
  fy = fy * fy * (3 - 2 * fy)
  local a, b = hash(xi, yi, seed), hash(xi + 1, yi, seed)
  local c, d = hash(xi, yi + 1, seed), hash(xi + 1, yi + 1, seed)
  local top = a + (b - a) * fx
  return top + ((c + (d - c) * fx) - top) * fy
end

-- Fractal noise, 0..1.
function U.fbm(x, y, seed, octaves)
  local sum, amp, norm = 0, 1, 0
  for o = 1, octaves or 3 do
    sum = sum + U.noise(x, y, seed + o * 17) * amp
    norm = norm + amp
    x, y, amp = x * 2.03, y * 2.03, amp * 0.5
  end
  return sum / norm
end

-- "#rrggbb" to {r, g, b} in 0..1.
function U.hex(s)
  s = s:gsub("#", "")
  return { tonumber(s:sub(1, 2), 16) / 255, tonumber(s:sub(3, 4), 16) / 255, tonumber(s:sub(5, 6), 16) / 255 }
end

-- Linear blend of two colours.
function U.mix(a, b, t)
  return { a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t, a[3] + (b[3] - a[3]) * t }
end

-- Scales a colour.
function U.mul(c, k)
  return { c[1] * k, c[2] * k, c[3] * k }
end

function U.clamp(x, a, b)
  if x < a then return a elseif x > b then return b end
  return x
end

-- Baked face shading for unshaded models (light from above, slightly in front).
U.SHADE = { up = 1.0, south = 0.85, north = 0.6, east = 0.75, west = 0.7, down = 0.45 }
local FACES = { "up", "south", "north", "east", "west", "down" }

-- A box from a to b ({x, y, z} lists) with shaded per-face colours.
function U.box(bld, a, b, color, opt)
  opt = opt or {}
  local faces = {}
  for _, name in ipairs(FACES) do
    if opt.skip and opt.skip[name] then
      faces[name] = false
    else
      faces[name] = { uv = opt.uv, color = U.mul(color, U.SHADE[name]) }
    end
  end
  bld:box { from = a, to = b, faces = faces }
end

-- Fresh {x, y, z}, for reuse with U.set.
function U.vec() return { x = 0, y = 0, z = 0 } end

-- Fills v in place and returns it (avoids a table per call).
function U.set(v, x, y, z)
  v.x, v.y, v.z = x, y, z
  return v
end

return U
