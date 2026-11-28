-- Helpers for Jell-O Mode: deterministic RNG, colour math, vector scratch, and radial flutes.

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

-- "#rrggbb" to {r, g, b} in 0..1.
function U.hex(s)
  s = s:gsub("#", "")
  return {
    tonumber(s:sub(1, 2), 16) / 255,
    tonumber(s:sub(3, 4), 16) / 255,
    tonumber(s:sub(5, 6), 16) / 255,
  }
end

-- Linear blend of two colours.
function U.mix(a, b, t)
  return {
    a[1] + (b[1] - a[1]) * t,
    a[2] + (b[2] - a[2]) * t,
    a[3] + (b[3] - a[3]) * t,
  }
end

-- Scales a colour.
function U.mul(c, k)
  return { c[1] * k, c[2] * k, c[3] * k }
end

function U.clamp(x, a, b)
  if x < a then return a elseif x > b then return b end
  return x
end

-- Fresh {x, y, z}, for reuse with U.set.
function U.vec()
  return { x = 0, y = 0, z = 0 }
end

-- Fills v in place and returns it (avoids a table per call).
function U.set(v, x, y, z)
  v.x, v.y, v.z = x, y, z
  return v
end

-- Place `count` boxes arranged radially around the Y axis (great for fluted bundt cakes,
-- scalloped saucers, collars, and whipped-cream rosettes) with guaranteed outward normals.
function U.fluted_ring(b, opts)
  local count = opts.count or 10
  local radius = opts.radius or 0.2
  local y = opts.y or 0
  local w = opts.width or 0.08
  local h = opts.height or 0.1
  local d = opts.depth or 0.08
  local tilt = opts.tilt or 0
  local color = opts.color or { 1, 1, 1 }
  local alt = opts.alt_color
  local phase = opts.phase or 0
  for k = 0, count - 1 do
    local deg = k * (360 / count) + phase
    local rad = math.rad(deg)
    local c = (alt and (k % 2 == 1)) and alt or color
    b:box {
      size = { x = w, y = h, z = d },
      position = { x = math.sin(rad) * radius, y = y, z = math.cos(rad) * radius },
      rotation = { x = tilt, y = deg, z = 0 },
      color = c,
    }
  end
end

return U
