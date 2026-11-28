-- The farm valley: voxel terrain (1 m blocks, merged into a handful of models), a dirt path
-- down the middle where the notes fly, pens, a pond, a barn, fences, flowers, trees, clouds
-- and a blocky sun. Everything static is merged; the trees, clouds and sun are objects so
-- main.lua can animate them.

local U = require("lib.util")
local T = require("lib.tex")
local W = {}

local floor, abs, max, min = math.floor, math.abs, math.max, math.min
local clamp = U.clamp

-- ---- the layout ----

local X0, X1 = -64, 64      -- cells x = X0 .. X1-1
local Z0, Z1 = -172, 44     -- cells z = Z0 .. Z1-1
local NX, NZ = X1 - X0, Z1 - Z0
local PATH = 3              -- the path: |x| < 3

-- rectangles {x0, z0, x1, z1} (metres)
W.PEN_L = { -15, -21, -6, -8 }
W.PEN_R = { 6, -23, 16, -9 }
W.POND = { cx = 10.5, cz = -31, rx = 4.2, rz = 3.4 }
W.BARN = { -27, -44, -18, -35 }

-- Is (x, z) inside rectangle r, grown by margin m?
local function inside(r, x, z, m)
  m = m or 0
  return x >= r[1] - m and x <= r[3] + m and z >= r[2] - m and z <= r[4] + m
end
W.inside = inside

-- Squared elliptical distance from the pond centre: < 1 is water.
local function pond_d(x, z)
  local p = W.POND
  local dx, dz = (x - p.cx) / p.rx, (z - p.cz) / p.rz
  return dx * dx + dz * dz
end

-- Ground height (whole blocks) and surface at a cell centre.
local function cell(x, z)
  local ax = abs(x)
  if ax < PATH then return 0, "path" end
  local pd = pond_d(x, z)
  if pd < 1 then return -1, "water" end
  if pd < 1.6 then return 0, "sand" end
  if inside(W.PEN_L, x, z, 2) or inside(W.PEN_R, x, z, 2) or inside(W.BARN, x, z, 3) then return 0, "grass" end
  local n = U.noise(x / 17, z / 17, 1) * 0.78 + U.noise(x / 7, z / 7, 2) * 0.22
  local ramp = clamp((ax - 9) / 20, 0, 1)
  local back = clamp((z - 8) / 18, 0, 1)
  local far = clamp((-z - 60) / 70, 0, 1)
  local m = max(ramp, back * 0.9)
  local h = m * (n * 11 + 1.5) + far * ramp * 7 + back * 3 - 3
  if ax > 46 then h = h + (ax - 46) / 2 end
  h = floor(h)
  if h < 0 then h = 0 end
  -- little one-block mounds near the path
  if h == 0 and ax > 6 and U.noise(x / 2.7, z / 2.7, 5) > 0.8 then h = 1 end
  return h, "grass"
end

local H, M = {}, {}
for k = 1, NZ do
  for i = 1, NX do
    local h, m = cell(X0 + i - 0.5, Z0 + k - 0.5)
    H[(k - 1) * NX + i], M[(k - 1) * NX + i] = h, m
  end
end

-- The ground's height under a point (m).
function W.ground(x, z)
  local i, k = floor(x) - X0 + 1, floor(z) - Z0 + 1
  if i < 1 or i > NX or k < 1 or k > NZ then return 0 end
  local h = H[(k - 1) * NX + i]
  return max(h, 0)
end

-- The surface type ("grass", "path", "sand", "water") under a point.
function W.surface(x, z)
  local i, k = floor(x) - X0 + 1, floor(z) - Z0 + 1
  if i < 1 or i > NX or k < 1 or k > NZ then return "grass" end
  return M[(k - 1) * NX + i]
end

-- ---- terrain meshes ----

local SH = U.SHADE
local MAXQ = 10             -- merged faces stay small enough for per-vertex fog
local WATER_Y = -0.14

local tops = { grass = models.builder(), path = models.builder(), sand = models.builder(), water = models.builder() }
local sides = { grass = models.builder(), dirt = models.builder(), sand = models.builder() }

-- Greedy merge of the top faces: from each unmerged cell, grow a run of equal cells (same
-- height and surface) along x, then add whole rows along z; both capped at MAXQ.
local done = {}
for k = 1, NZ do
  for i = 1, NX do
    local id = (k - 1) * NX + i
    if not done[id] then
      local hh, mm = H[id], M[id]
      local w = 1
      while i + w <= NX and w < MAXQ and not done[id + w] and H[id + w] == hh and M[id + w] == mm do w = w + 1 end
      local d = 1
      while k + d <= NZ and d < MAXQ do
        local ok = true
        for j = 0, w - 1 do
          local id2 = (k + d - 1) * NX + i + j
          if done[id2] or H[id2] ~= hh or M[id2] ~= mm then ok = false; break end
        end
        if not ok then break end
        d = d + 1
      end
      for dk = 0, d - 1 do
        for j = 0, w - 1 do done[(k + dk - 1) * NX + i + j] = true end
      end
      local x0, z0 = X0 + i - 1, Z0 + k - 1
      local x1, z1 = x0 + w, z0 + d
      local y = (mm == "water") and WATER_Y or hh
      -- a gentle patchiness, lighter up the hills
      local v = 0.94 + 0.08 * U.hash(i // 4, k // 4, 17) + min(hh, 10) * 0.012
      tops[mm]:quad { points = { { x0, y, z0 }, { x1, y, z0 }, { x1, y, z1 }, { x0, y, z1 } }, uv = { 0, 0, w, d }, color = { v, v, v } }
    end
  end
end

-- Side faces wherever a column stands above its neighbour (runs along an edge are merged).
local function side_quad(mat, a, b, lo, hi, shade, len)
  -- a, b: the top edge's two ends (x, z) as seen from outside, left to right
  local top_tex = sides.dirt
  if mat == "grass" then
    top_tex = sides.grass
  elseif mat == "sand" then
    top_tex = sides.sand
  end
  local c = { shade, shade, shade }
  top_tex:quad { points = { { a[1], hi, a[2] }, { b[1], hi, b[2] }, { b[1], hi - 1, b[2] }, { a[1], hi - 1, a[2] } }, uv = { 0, 0, len, 1 }, color = c }
  if hi - 1 > lo then
    sides.dirt:quad { points = { { a[1], hi - 1, a[2] }, { b[1], hi - 1, b[2] }, { b[1], lo, b[2] }, { a[1], lo, a[2] } }, uv = { 0, 0, len, hi - 1 - lo }, color = c }
  end
end

-- Column height at cell (i, k), or fallback outside the map.
local function hget(i, k, fallback)
  if i < 1 or i > NX or k < 1 or k > NZ then return fallback end
  return H[(k - 1) * NX + i]
end

-- east / west faces: where the neighbour column is lower, merge the run along z
for i = 1, NX do
  for _, dir in ipairs({ 1, -1 }) do
    local k = 1
    while k <= NZ do
      local id = (k - 1) * NX + i
      local h, n = H[id], hget(i + dir, k, H[id])
      if n < h then
        local e = k
        while e + 1 <= NZ and H[e * NX + i] == h and hget(i + dir, e + 1, h) == n and M[e * NX + i] == M[id] do e = e + 1 end
        local x = (dir > 0) and (X0 + i) or (X0 + i - 1)
        local za, zb = Z0 + k - 1, Z0 + e
        if dir > 0 then
          side_quad(M[id], { x, zb }, { x, za }, n, h, SH.east, e - k + 1)
        else
          side_quad(M[id], { x, za }, { x, zb }, n, h, SH.west, e - k + 1)
        end
        k = e + 1
      else
        k = k + 1
      end
    end
  end
end
-- north / south faces: same, merged along x
for k = 1, NZ do
  for _, dir in ipairs({ 1, -1 }) do
    local i = 1
    while i <= NX do
      local id = (k - 1) * NX + i
      local h, n = H[id], hget(i, k + dir, H[id])
      if n < h then
        local e = i
        while e + 1 <= NX and H[id + (e - i) + 1] == h and hget(e + 1, k + dir, h) == n and M[id + (e - i) + 1] == M[id] do e = e + 1 end
        local z = (dir > 0) and (Z0 + k) or (Z0 + k - 1)
        local xa, xb = X0 + i - 1, X0 + e
        if dir > 0 then
          side_quad(M[id], { xa, z }, { xb, z }, n, h, SH.south, e - i + 1)
        else
          side_quad(M[id], { xb, z }, { xa, z }, n, h, SH.north, e - i + 1)
        end
        i = e + 1
      else
        i = i + 1
      end
    end
  end
end

local G = T.ground
-- Builds one unshaded terrain model with a repeating tile texture.
local function terrain_model(b, tex)
  return b:build { texture = tex, unshaded = true }
end
W.terrain = {
  terrain_model(tops.grass, G.grass), terrain_model(tops.path, G.path), terrain_model(tops.sand, G.sand),
  terrain_model(sides.grass, G.grass_side), terrain_model(sides.dirt, G.dirt), terrain_model(sides.sand, G.sand),
}
W.water = { terrain_model(tops.water, G.water), terrain_model(tops.water, G.water2) }

W.triangles = 0
for _, b in pairs(tops) do W.triangles = W.triangles + b:count() end
for _, b in pairs(sides) do W.triangles = W.triangles + b:count() end

-- ---- boxes in metres with repeating textures ----

-- A box with each face's UVs = its size in metres (one tile per metre × `tiles`).
local function mbox(b, x0, y0, z0, x1, y1, z1, opt)
  opt = opt or {}
  local t = opt.tiles or 1
  local sx, sy, sz = (x1 - x0) * t, (y1 - y0) * t, (z1 - z0) * t
  local faces = {
    south = { 0, 0, sx, sy }, north = { 0, 0, sx, sy }, east = { 0, 0, sz, sy }, west = { 0, 0, sz, sy },
    up = { 0, 0, sx, sz }, down = { 0, 0, sx, sz },
  }
  if opt.skip then for name in pairs(opt.skip) do faces[name] = false end end
  U.box(b, { x0, y0, z0 }, { x1, y1, z1 }, opt.color or { 1, 1, 1 }, { faces = faces, rotation = opt.rotation, pivot = opt.pivot })
end

-- ---- trees ----

local TEX = {
  bark = T.cell_texture("bark"), birch = T.cell_texture("birch"), leaves = T.cell_texture("leaves"),
  birch_leaves = T.cell_texture("birch_leaves"), blossom = T.cell_texture("blossom"), planks = T.cell_texture("planks"),
  barn = T.cell_texture("barn"), roof = T.cell_texture("roof"),
}

local NO_ENDS = { up = true, down = true }
-- A 1 m square trunk, open at both ends, into builder b.
local function trunk_into(b, ox, oy, oz, height)
  mbox(b, ox - 0.5, oy, oz - 0.5, ox + 0.5, oy + height, oz + 0.5, { skip = NO_ENDS })
end
-- The canopy, from its base (y = 0) up.
-- (Faces hidden inside the canopy are left out.)
local function canopy_into(b, ox, oy, oz, kind)
  -- box relative to the canopy origin
  local function bx(x0, y0, z0, x1, y1, z1, skip) mbox(b, ox + x0, oy + y0, oz + z0, ox + x1, oy + y1, oz + z1, { skip = skip }) end
  if kind == "birch" then
    bx(-1.5, 0, -1.5, 1.5, 2, 1.5)
    bx(-1.5, 2, -0.5, 1.5, 3, 0.5, { down = true })
    bx(-0.5, 2, -1.5, 0.5, 3, -0.5, { down = true, south = true })
    bx(-0.5, 2, 0.5, 0.5, 3, 1.5, { down = true, north = true })
    bx(-0.5, 3, -0.5, 0.5, 3.6, 0.5, { down = true })
  else
    bx(-2.5, 0, -1.5, 2.5, 2, 1.5)
    bx(-1.5, 0, -2.5, 1.5, 2, -1.5, { south = true })
    bx(-1.5, 0, 1.5, 1.5, 2, 2.5, { north = true })
    bx(-1.5, 2, -1.5, 1.5, 3, 1.5, { down = true })
    bx(-1.5, 3, -0.5, 1.5, 4, 0.5, { down = true })
    bx(-0.5, 3, -1.5, 0.5, 4, -0.5, { down = true, south = true })
    bx(-0.5, 3, 0.5, 0.5, 4, 1.5, { down = true, north = true })
  end
end
W.KINDS = { "oak", "birch", "blossom", "oak" }
-- The far forest's canopies and the flowers sway on the GPU, and lean harder on the bass.
W.FOREST_SWAY = { amount = 0.18, speed = 0.35, music = 1.0 }
W.PLANT_SWAY = { amount = 0.05, speed = 0.7, music = 1.5 }
local LEAF_TEX = { oak = TEX.leaves, birch = TEX.birch_leaves, blossom = TEX.blossom }
local TRUNK_TEX = { oak = TEX.bark, birch = TEX.birch, blossom = TEX.bark }

-- Models for animated trees: trunk[kind][height], canopy[kind].
W.trunk, W.canopy = {}, {}
for kind, ltex in pairs(LEAF_TEX) do
  W.trunk[kind] = {}
  for hgt = 3, 6 do
    local b = models.builder()
    trunk_into(b, 0, 0, 0, hgt)
    W.trunk[kind][hgt] = b:build { texture = TRUNK_TEX[kind], unshaded = true }
  end
  local b = models.builder()
  canopy_into(b, 0, 0, 0, kind)
  W.canopy[kind] = b:build { texture = ltex, unshaded = true }
end

-- Where trees go: animated ones near the path, a static forest on the hills.
local rnd = U.rng(77)
-- Can a tree stand at (x, z)? Off the path, pens, barn and pond, on grass, ~5.5 m from trees in r.
local function free(x, z, r)
  if abs(x) < 6.5 then return false end
  if inside(W.PEN_L, x, z, 2.5) or inside(W.PEN_R, x, z, 2.5) or inside(W.BARN, x, z, 4) then return false end
  if pond_d(x, z) < 2.6 then return false end
  if W.surface(x, z) ~= "grass" then return false end
  for _, t in ipairs(r) do
    local dx, dz = t.x - x, t.z - z
    if dx * dx + dz * dz < 30 then return false end
  end
  return true
end
W.trees = {}
local placed = {}
local tries = 0
while #W.trees < 30 and tries < 4000 do
  tries = tries + 1
  local x = (rnd() < 0.5 and -1 or 1) * (7 + rnd() * 22)
  local z = 14 - rnd() * 84
  if free(x, z, placed) then
    local t = { x = floor(x) + 0.5, z = floor(z) + 0.5, kind = W.KINDS[rnd(1, #W.KINDS)], h = rnd(3, 6) }
    t.y = W.ground(t.x, t.z)
    W.trees[#W.trees + 1] = t
    placed[#placed + 1] = t
  end
end
do
  local trunks = { oak = models.builder(), birch = models.builder() }
  local leaves = { oak = models.builder(), birch = models.builder(), blossom = models.builder() }
  local n = 0
  tries = 0
  while n < 140 and tries < 8000 do
    tries = tries + 1
    local x = (rnd() < 0.5 and -1 or 1) * (14 + rnd() * 44)
    local z = 40 - rnd() * 205
    local far = abs(x) > 30 or z < -75 or z > 16
    if far and free(x, z, placed) then
      local t = { x = floor(x) + 0.5, z = floor(z) + 0.5 }
      local kind = W.KINDS[rnd(1, #W.KINDS)]
      local h = rnd(3, 6)
      local y = W.ground(t.x, t.z)
      trunk_into((kind == "birch") and trunks.birch or trunks.oak, t.x, y, t.z, h)
      local c = models.builder()
      canopy_into(c, t.x, y + h - 1, t.z, kind)
      leaves[kind]:add(c, { sway = 1 })
      placed[#placed + 1] = t
      n = n + 1
    end
  end
  W.forest = {
    trunks.oak:build { texture = TEX.bark, unshaded = true }, trunks.birch:build { texture = TEX.birch, unshaded = true },
    leaves.oak:build { texture = TEX.leaves, unshaded = true, sway = W.FOREST_SWAY },
    leaves.birch:build { texture = TEX.birch_leaves, unshaded = true, sway = W.FOREST_SWAY },
    leaves.blossom:build { texture = TEX.blossom, unshaded = true, sway = W.FOREST_SWAY },
  }
  for _, b in pairs(trunks) do W.triangles = W.triangles + b:count() end
  for _, b in pairs(leaves) do W.triangles = W.triangles + b:count() end
end

-- ---- fences, the barn, props ----
do
  local f = models.builder()
  -- posts and two rails from (xa, za) to (xb, zb); axis-aligned lines only
  local function fence_line(xa, za, xb, zb)
    local len = math.sqrt((xb - xa) ^ 2 + (zb - za) ^ 2)
    local n = math.max(1, floor(len / 1.5 + 0.5))
    for s = 0, n do
      local x, z = xa + (xb - xa) * s / n, za + (zb - za) * s / n
      mbox(f, x - 0.13, 0, z - 0.13, x + 0.13, 1.15, z + 0.13, { tiles = 2, skip = { down = true } })
    end
    for _, y in ipairs({ 0.45, 0.85 }) do
      if xa == xb then
        mbox(f, xa - 0.05, y, math.min(za, zb), xa + 0.05, y + 0.14, math.max(za, zb), { tiles = 2 })
      else
        mbox(f, math.min(xa, xb), y, za - 0.05, math.max(xa, xb), y + 0.14, za + 0.05, { tiles = 2 })
      end
    end
  end
  for _, p in ipairs({ W.PEN_L, W.PEN_R }) do
    fence_line(p[1], p[2], p[3], p[2])
    fence_line(p[1], p[4], p[3], p[4])
    fence_line(p[1], p[2], p[1], p[4])
    fence_line(p[3], p[2], p[3], p[4])
  end
  W.fences = f:build { texture = TEX.planks, unshaded = true }
  W.triangles = W.triangles + f:count()

  -- the barn: red plank walls, a stepped roof, a white-trimmed door
  local r = W.BARN
  local walls, roof, trim = models.builder(), models.builder(), models.builder()
  local x0, z0, x1, z1 = r[1], r[2], r[3], r[4]
  local wh = 4.5
  mbox(walls, x0, 0, z0, x1, wh, z1, { skip = { down = true, up = true } })
  local steps = 5
  local half = (z1 - z0) / 2
  for s = 0, steps - 1 do
    local inset = s * (half / steps)
    local ya, yb = wh + s * 0.75, wh + (s + 1) * 0.75
    mbox(roof, x0 - 0.5, ya, z0 - 0.6 + inset, x1 + 0.5, yb, z1 + 0.6 - inset, { skip = { down = s > 0 } })
    if s < steps - 1 then
      local gi = (s + 1) * (half / steps)
      mbox(walls, x0, yb, z0 + gi, x1, yb + 0.75, z1 - gi, { skip = { up = true, down = true } })
    end
  end
  local white = { 0.95, 0.94, 0.9 }
  local doorx0, doorx1 = (x0 + x1) / 2 - 1.6, (x0 + x1) / 2 + 1.6
  U.box(trim, { doorx0, 0, z1 }, { doorx1, 3.4, z1 + 0.06 }, U.hex("#6b2a20"))
  U.box(trim, { doorx0 - 0.2, 0, z1 }, { doorx0, 3.6, z1 + 0.12 }, white)
  U.box(trim, { doorx1, 0, z1 }, { doorx1 + 0.2, 3.6, z1 + 0.12 }, white)
  U.box(trim, { doorx0 - 0.2, 3.4, z1 }, { doorx1 + 0.2, 3.6, z1 + 0.12 }, white)
  U.box(trim, { doorx0, 1.6, z1 + 0.06 }, { doorx1, 1.8, z1 + 0.1 }, white)
  local cx = (doorx0 + doorx1) / 2
  for _, a in ipairs({ 47, -47 }) do
    U.box(trim, { cx - 0.1, 0.1, z1 + 0.07 }, { cx + 0.1, 3.3, z1 + 0.11 }, white, { rotation = { x = 0, y = 0, z = a } })
  end
  -- a hay loft window
  U.box(trim, { cx - 0.8, 5.0, z1 - 1.4 }, { cx + 0.8, 6.2, z1 - 1.34 }, U.hex("#3a1f18"))
  W.barn = {
    walls:build { texture = TEX.barn, unshaded = true }, roof:build { texture = TEX.roof, unshaded = true }, trim:build { unshaded = true },
  }

  -- hay bales and pumpkins (atlas: 16 px = 1 m)
  local p = models.builder { texture_size = T.ATLAS_SIZE }
  -- a 1 m hay bale standing at (x, y, z)
  local function hay(x, y, z)
    U.box(p, { x - 0.5, y, z - 0.5 }, { x + 0.5, y + 1, z + 0.5 }, { 1, 1, 1 }, { faces = {
      south = T.uv("hay_side", 16, 16), north = T.uv("hay_side", 16, 16), east = T.uv("hay_side", 16, 16),
      west = T.uv("hay_side", 16, 16), up = T.uv("hay_top", 16, 16), down = false } })
  end
  -- a pumpkin of size s (m) on the ground
  local function pumpkin(x, z, s)
    U.box(p, { x - s / 2, 0, z - s / 2 }, { x + s / 2, s, z + s / 2 }, { 1, 1, 1 }, { faces = {
      south = T.uv("pumpkin", 16, 16), north = T.uv("pumpkin", 16, 16), east = T.uv("pumpkin", 16, 16),
      west = T.uv("pumpkin", 16, 16), up = T.uv("pumpkin_top", 16, 16), down = false } })
  end
  hay(x1 + 1.2, 0, z1 - 1); hay(x1 + 2.2, 0, z1 - 1); hay(x1 + 1.2, 0, z1 - 2); hay(x1 + 1.7, 1, z1 - 1.5)
  hay(W.PEN_L[3] - 1.5, 0, W.PEN_L[2] + 1.5)
  hay(W.PEN_R[1] + 1.5, 0, W.PEN_R[2] + 1.5); hay(W.PEN_R[1] + 2.5, 0, W.PEN_R[2] + 1.5)
  for _, q in ipairs({ { -5, -27, 0.7 }, { -4.6, -28.4, 0.55 }, { -5.8, -28, 0.6 }, { 5, -5, 0.6 }, { 4.6, -3.8, 0.45 }, { -4.8, 3.5, 0.6 } }) do
    pumpkin(q[1], q[2], q[3])
  end
  -- a water trough in the cow pen
  local tr = W.PEN_R
  U.box(p, { tr[3] - 3.5, 0, tr[4] - 1.6 }, { tr[3] - 1, 0.6, tr[4] - 0.8 }, { 1, 1, 1 }, { uv = T.uv("planks", 16, 6) })
  U.box(p, { tr[3] - 3.3, 0.45, tr[4] - 1.45 }, { tr[3] - 1.2, 0.62, tr[4] - 0.95 }, U.hex("#4c9cea"), { uv = T.PLAIN })
  W.props = p:build { texture = T.atlas, unshaded = true }
end

-- ---- flowers, tufts, lily pads ----
do
  local d = models.builder()
  local r = U.rng(4242)
  local stem = U.hex("#3f8f2e")
  local kinds = {
    { U.hex("#e8322c"), U.hex("#2a1a14") }, -- poppy
    { U.hex("#ffd21f"), U.hex("#f29a14") }, -- dandelion
    { U.hex("#4f7cff"), U.hex("#ffe36b") }, -- cornflower
    { U.hex("#ffffff"), U.hex("#ffd21f") }, -- daisy
    { U.hex("#c074ff"), U.hex("#ffe36b") }, -- violet
  }
  -- a flower on the ground; kind = {petal colour, eye colour}
  local function flower(x, z, kind)
    local y = W.ground(x, z)
    local s = 0.8 + r() * 0.5
    local f = models.builder()
    U.box(f, { x - 0.03, y, z - 0.03 }, { x + 0.03, y + 0.3 * s, z + 0.03 }, stem, { skip = { down = true } })
    -- the head: petals round the sides, the eye on top
    local c, e = kind[1], kind[2]
    local SH = U.SHADE
    f:box { from = { x - 0.08, y + 0.3 * s, z - 0.08 }, to = { x + 0.08, y + 0.3 * s + 0.12, z + 0.08 }, faces = {
      up = { color = e }, down = false, south = { color = U.mul(c, SH.south) }, north = { color = U.mul(c, SH.north) },
      east = { color = U.mul(c, SH.east) }, west = { color = U.mul(c, SH.west) } } }
    d:add(f, { sway = 1 })
  end
  -- two blades of grass
  local function tuft(x, z)
    local y = W.ground(x, z)
    local g = U.mix(U.hex("#4f9a2c"), U.hex("#86d24f"), r())
    local hgt = 0.15 + r() * 0.25
    local t = models.builder()
    U.box(t, { x - 0.03, y, z - 0.03 }, { x + 0.03, y + hgt, z + 0.03 }, g, { skip = { down = true } })
    U.box(t, { x + 0.06, y, z + 0.04 }, { x + 0.11, y + hgt * 0.7, z + 0.09 }, g, { skip = { down = true } })
    d:add(t, { sway = hgt / 0.4 })
  end
  local n, tries = 0, 0
  while n < 60 and tries < 3000 do
    tries = tries + 1
    local cx = (r() < 0.5 and -1 or 1) * (3.4 + r() * 24)
    local cz = 10 - r() * 70
    if W.surface(cx, cz) == "grass" and not inside(W.BARN, cx, cz, 1) then
      local kind = kinds[r(1, #kinds)]
      for k = 1, r(3, 6) do
        local x, z = cx + (r() - 0.5) * 2.4, cz + (r() - 0.5) * 2.4
        if abs(x) > 3.2 and W.surface(x, z) == "grass" then flower(x, z, kind) end
      end
      for k = 1, 3 do
        local x, z = cx + (r() - 0.5) * 3, cz + (r() - 0.5) * 3
        if abs(x) > 3.2 and W.surface(x, z) == "grass" then tuft(x, z) end
      end
      n = n + 1
    end
  end
  -- lily pads on the pond
  local p = W.POND
  for k = 1, 6 do
    local a = k * 1.1
    local x, z = p.cx + math.cos(a) * p.rx * 0.55, p.cz + math.sin(a) * p.rz * 0.5
    U.box(d, { x - 0.3, WATER_Y + 0.01, z - 0.3 }, { x + 0.3, WATER_Y + 0.05, z + 0.3 }, U.hex("#3f9b35"))
    if k % 2 == 0 then U.box(d, { x - 0.08, WATER_Y + 0.05, z - 0.08 }, { x + 0.08, WATER_Y + 0.16, z + 0.08 }, U.hex("#ff9ad0")) end
  end
  W.decor = d:build { unshaded = true, sway = W.PLANT_SWAY }
  W.triangles = W.triangles + d:count()
end

-- ---- clouds and the sun (in the sky: no fog) ----
W.clouds = {}
do
  local r = U.rng(99)
  for v = 1, 3 do
    local b = models.builder()
    local cw, cd = 5 + v, 3 + v
    for i = 0, cw - 1 do
      for k = 0, cd - 1 do
        local dx, dz = (i - (cw - 1) / 2) / (cw / 2), (k - (cd - 1) / 2) / (cd / 2)
        if dx * dx + dz * dz < 1.05 - r() * 0.35 then
          -- soft shading: clouds are lit through
          b:box { from = { i * 3.5, 0, k * 3.5 }, to = { (i + 1) * 3.5, 2, (k + 1) * 3.5 }, faces = {
            up = { color = { 1, 1, 1 } }, down = { color = { 0.86, 0.88, 0.92 } },
            south = { color = { 0.95, 0.96, 0.98 } }, north = { color = { 0.92, 0.93, 0.96 } },
            east = { color = { 0.95, 0.96, 0.98 } }, west = { color = { 0.92, 0.93, 0.96 } } } }
        end
      end
    end
    W.clouds[v] = b:build { unshaded = true, fog = false, color = { 1, 1, 1 } }
  end
end
-- a round pixel sun with eight stubby rays (main.lua spins it)
do
  local b = models.builder()
  local P = 1.8
  -- a pixel disc of radius r rows, z thick, one box per row
  local function disc(r, z, color)
    for row = -r, r do
      local hw = math.floor(math.sqrt(r * r - row * row) + 0.5)
      U.box(b, { -hw * P, (row - 0.5) * P, -z }, { hw * P, (row + 0.5) * P, z }, color, { shade = false })
    end
  end
  disc(6, 0.5, U.hex("#ffc93c"))
  disc(4, 0.6, U.hex("#ffe27a"))
  disc(2, 0.7, U.hex("#fff6c8"))
  for k = 0, 7 do
    U.box(b, { 7.6 * P, -0.7 * P, -0.4 }, { 10.4 * P, 0.7 * P, 0.4 }, U.hex("#ffb52e"),
      { shade = false, rotation = { x = 0, y = 0, z = k * 45 }, pivot = { 0, 0, 0 } })
  end
  W.sun = b:build { unshaded = true, fog = false, emission = 0.3 }
end

return W
