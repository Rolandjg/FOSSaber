-- Procedural dessert models for Jell-O Mode:
--   - Silver dessert spoons dipped in colored Jell-O (sabers)
--   - Faceted translucent-styled gummy blades (sabers)
--   - Blackberry Jell-O bundt-mold bomb with a glowing hazard cherry
--   - Giant fluted arena Jell-O bundt monuments with whipped cream & cherries
--   - Bouncy miniature Jell-O cubes & celebration confetti

local U = require("lib.util")
local hex, mix, mul = U.hex, U.mix, U.mul

local M = {}

M.FLAVORS = {
  ["Cherry / Blue Razz"] = { left = "#ff1f3d", right = "#1a88ff" },
  ["Lime / Orange"]      = { left = "#38e828", right = "#ff7816" },
  ["Strawberry / Grape"] = { left = "#ff3b7c", right = "#8e34ff" },
  ["Watermelon / Lemon"] = { left = "#ff2e63", right = "#ffe026" },
}

-- ---- silver dessert spoon saber (grip at origin, bowl extending along -Z to ~-1.02 m) ----
function M.spoon(flavor_rgb)
  local b = models.builder()
  local silver = hex("#d8e0ec")
  local bright = hex("#f2f6ff")
  local dark = hex("#7a8496")
  local grip = mix(flavor_rgb, hex("#ffffff"), 0.12)
  local gel = mix(flavor_rgb, hex("#ffffff"), 0.25)

  -- Rounded silver pommel & ergonomic colored grip
  b:box { size = { x = 0.030, y = 0.022, z = 0.036 }, position = { x = 0, y = 0, z = 0.14 }, color = bright }
  b:box { size = { x = 0.026, y = 0.018, z = 0.15 }, position = { x = 0, y = 0, z = 0.05 }, color = grip }
  -- Silver accent rings framing the grip
  b:box { size = { x = 0.032, y = 0.024, z = 0.016 }, position = { x = 0, y = 0, z = 0.115 }, color = bright }
  b:box { size = { x = 0.034, y = 0.024, z = 0.020 }, position = { x = 0, y = 0, z = -0.03 }, color = bright }

  -- Elegant tapered spoon neck running down -Z
  local neck = {
    { z = -0.14, w = 0.022, h = 0.011, l = 0.22, y = 0.002 },
    { z = -0.35, w = 0.018, h = 0.009, l = 0.22, y = 0.004 },
    { z = -0.54, w = 0.024, h = 0.009, l = 0.18, y = 0.002 },
  }
  for _, s in ipairs(neck) do
    b:box { size = { x = s.w, y = s.h, z = s.l }, position = { x = 0, y = s.y, z = s.z }, color = silver }
  end
  -- Decorative thin groove along the neck spine
  b:box { size = { x = 0.008, y = 0.012, z = 0.44 }, position = { x = 0, y = 0.004, z = -0.34 }, color = dark }

  -- Sculpted concave spoon bowl (-0.63 to -1.03 m)
  b:box { size = { x = 0.064, y = 0.010, z = 0.12 }, position = { x = 0, y = -0.006, z = -0.68 },
          rotation = { x = 8, y = 0, z = 0 }, color = silver }
  b:box { size = { x = 0.088, y = 0.010, z = 0.16 }, position = { x = 0, y = -0.016, z = -0.81 }, color = bright }
  b:box { size = { x = 0.068, y = 0.010, z = 0.11 }, position = { x = 0, y = -0.008, z = -0.94 },
          rotation = { x = -11, y = 0, z = 0 }, color = bright }
  b:box { size = { x = 0.042, y = 0.009, z = 0.06 }, position = { x = 0, y = 0.004, z = -1.005 },
          rotation = { x = -18, y = 0, z = 0 }, color = bright }
  -- Curved raised bowl rims on left & right sides
  for _, sx in ipairs({ -1, 1 }) do
    b:box { size = { x = 0.024, y = 0.010, z = 0.25 }, position = { x = sx * 0.052, y = -0.003, z = -0.81 },
            rotation = { x = 0, y = sx * 4, z = sx * 34 }, color = bright }
    b:box { size = { x = 0.020, y = 0.009, z = 0.11 }, position = { x = sx * 0.036, y = 0.002, z = -0.94 },
            rotation = { x = -10, y = -sx * 24, z = sx * 30 }, color = silver }
  end

  -- Glistening scoop of Jell-O resting inside the spoon bowl (clearly marks left/right hand!)
  b:box { size = { x = 0.066, y = 0.028, z = 0.15 }, position = { x = 0, y = 0.006, z = -0.82 }, color = gel }
  b:box { size = { x = 0.046, y = 0.022, z = 0.10 }, position = { x = 0, y = 0.022, z = -0.83 }, color = mix(gel, hex("#ffffff"), 0.30) }

  return b:build { roughness = 0.16, metallic = 0.78, emission = 0.14, cutout = false }
end

-- ---- glossy gummy candy blade (grip at origin, blade along -Z to -1.04 m) ----
function M.gummy_blade(flavor_rgb)
  local b = models.builder()
  local cream = hex("#fff6ec")
  local silver = hex("#d2d8e8")
  local deep = mul(flavor_rgb, 0.72)
  local bright = mix(flavor_rgb, hex("#ffffff"), 0.35)

  -- Candy-cane & cream dessert wand hilt
  b:box { size = { x = 0.034, y = 0.034, z = 0.032 }, position = { x = 0, y = 0, z = 0.14 }, color = silver }
  b:box { size = { x = 0.028, y = 0.028, z = 0.16 }, position = { x = 0, y = 0, z = 0.045 }, color = cream }
  for k = 0, 3 do
    b:box { size = { x = 0.031, y = 0.031, z = 0.014 }, position = { x = 0, y = 0, z = 0.10 - k * 0.038 }, color = flavor_rgb }
  end
  -- Whipped-cream emitter rosette collar (ring in XY plane around z = -0.055)
  for k = 0, 7 do
    local deg = k * 45
    local rad = math.rad(deg)
    b:box {
      size = { x = 0.018, y = 0.018, z = 0.022 },
      position = { x = math.sin(rad) * 0.022, y = math.cos(rad) * 0.022, z = -0.055 },
      rotation = { x = 0, y = 0, z = -deg },
      color = cream,
    }
  end
  b:box { size = { x = 0.044, y = 0.044, z = 0.026 }, position = { x = 0, y = 0, z = -0.055 }, color = cream }

  -- Faceted gummy blade segments tapering gently toward a rounded candy tip
  local segs = 6
  for k = 0, segs - 1 do
    local z = -0.15 - k * 0.145
    local t = k / (segs - 1)
    local w = 0.036 - t * 0.010
    local col = (k % 2 == 0) and flavor_rgb or mix(flavor_rgb, bright, 0.22)
    b:box { size = { x = w, y = w, z = 0.15 }, position = { x = 0, y = 0, z = z },
            rotation = { x = 0, y = 0, z = (k % 2) * 22.5 }, color = col }
    -- Sugar-glaze highlight core running inside the gummy rod
    b:box { size = { x = w * 0.45, y = w * 0.45, z = 0.152 }, position = { x = 0, y = 0, z = z }, color = bright }
  end
  -- Rounded gummy tip
  b:box { size = { x = 0.020, y = 0.020, z = 0.055 }, position = { x = 0, y = 0, z = -1.01 },
          rotation = { x = 0, y = 0, z = 45 }, color = deep }

  return b:build { roughness = 0.08, metallic = 0.04, emission = 0.42, cutout = false }
end

-- ---- blackberry Jell-O bundt-mold bomb (dark plum fluted mold on silver saucer + hazard cherry) ----
function M.jelly_bomb()
  local b = models.builder()
  local plate = hex("#b4bccd")
  local plate_rim = hex("#e2e8f5")
  local plum_dark = hex("#180620")
  local plum_mid = hex("#2e0a3d")
  local hazard = { 1.75, 0.14, 0.24 }
  local cream = hex("#f0e8f5")

  -- Silver dessert saucer underneath
  U.fluted_ring(b, { count = 10, radius = 0.145, y = -0.155, width = 0.095, height = 0.018, depth = 0.06, color = plate_rim })
  b:box { size = { x = 0.26, y = 0.022, z = 0.26 }, position = { x = 0, y = -0.162, z = 0 }, color = plate }

  -- Stepped fluted blackberry Jell-O bundt body (two scalloped tiers)
  U.fluted_ring(b, {
    count = 10, radius = 0.12, y = -0.075, width = 0.086, height = 0.14, depth = 0.085,
    tilt = -12, color = plum_dark, alt_color = plum_mid,
  })
  U.fluted_ring(b, {
    count = 10, radius = 0.088, y = 0.045, width = 0.068, height = 0.115, depth = 0.068,
    tilt = -16, color = plum_mid, alt_color = plum_dark, phase = 18,
  })
  -- Dark center recess cap
  b:box { size = { x = 0.09, y = 0.14, z = 0.09 }, position = { x = 0, y = -0.02, z = 0 }, color = hex("#0b0310") }

  -- Glowing crimson warning spikes & central hazard cherry on top
  U.fluted_ring(b, {
    count = 5, radius = 0.125, y = 0.01, width = 0.024, height = 0.024, depth = 0.065,
    tilt = -20, color = hazard, phase = 9,
  })
  U.fluted_ring(b, {
    count = 6, radius = 0.062, y = 0.115, width = 0.032, height = 0.030, depth = 0.032, color = cream,
  })
  b:box { size = { x = 0.072, y = 0.072, z = 0.072 }, position = { x = 0, y = 0.155, z = 0 },
          rotation = { x = 12, y = 25, z = 10 }, color = hazard }
  -- Curved cherry stem
  b:box { size = { x = 0.010, y = 0.062, z = 0.010 }, position = { x = 0.012, y = 0.212, z = 0 },
          rotation = { x = 0, y = 0, z = -22 }, color = hex("#22cc55") }

  return b:build { roughness = 0.10, metallic = 0.14, emission = 0.22, inside = { 0.42, 0.05, 0.55 }, cutout = false }
end

-- ---- giant fluted arena Jell-O bundt monument (origin at base y = 0 for clean squash & stretch) ----
function M.arena_mold(flavor_rgb)
  local b = models.builder()
  local deep = mul(flavor_rgb, 0.65)
  local mid = flavor_rgb
  local glow = mix(flavor_rgb, hex("#ffffff"), 0.28)
  local chrome = hex("#9aa6be")
  local plate = hex("#cfd8ea")
  local cream = hex("#fff6ee")
  local cherry = { 1.45, 0.12, 0.22 }

  -- Sleek chrome dessert pedestal
  U.fluted_ring(b, { count = 12, radius = 1.05, y = 0.10, width = 0.56, height = 0.16, depth = 0.42, color = plate })
  b:box { size = { x = 1.85, y = 0.18, z = 1.85 }, position = { x = 0, y = 0.09, z = 0 }, color = chrome }

  -- 3 sculpted scalloped gelatin tiers tapering gracefully like a classic Jell-O bundt cake
  U.fluted_ring(b, {
    count = 12, radius = 0.86, y = 0.48, width = 0.46, height = 0.62, depth = 0.48,
    tilt = -10, color = mid, alt_color = deep,
  })
  U.fluted_ring(b, {
    count = 12, radius = 0.68, y = 0.96, width = 0.37, height = 0.50, depth = 0.38,
    tilt = -14, color = glow, alt_color = mid, phase = 15,
  })
  U.fluted_ring(b, {
    count = 12, radius = 0.48, y = 1.32, width = 0.28, height = 0.34, depth = 0.28,
    tilt = -18, color = mid, alt_color = glow,
  })
  -- Solid inner gelatin core so there are no gaps between flutes
  b:box { size = { x = 1.15, y = 1.15, z = 1.15 }, position = { x = 0, y = 0.74, z = 0 },
          rotation = { x = 0, y = 45, z = 0 }, color = deep }

  -- Whipped-cream crown & gleaming cherry garnish
  U.fluted_ring(b, {
    count = 8, radius = 0.30, y = 1.54, width = 0.22, height = 0.20, depth = 0.22,
    tilt = -10, color = cream,
  })
  b:box { size = { x = 0.34, y = 0.22, z = 0.34 }, position = { x = 0, y = 1.62, z = 0 },
          rotation = { x = 0, y = 45, z = 0 }, color = cream }
  b:box { size = { x = 0.26, y = 0.26, z = 0.26 }, position = { x = 0, y = 1.82, z = 0 },
          rotation = { x = 12, y = 30, z = 14 }, color = cherry }
  b:box { size = { x = 0.035, y = 0.24, z = 0.035 }, position = { x = 0.05, y = 2.02, z = 0 },
          rotation = { x = 0, y = 0, z = -22 }, color = hex("#32d462") }

  return b:build { roughness = 0.10, metallic = 0.08, emission = 0.34, cutout = false }
end

-- ---- glossy floating mini Jell-O cube for the arena ----
function M.floater(flavor_rgb)
  local b = models.builder()
  local bright = mix(flavor_rgb, hex("#ffffff"), 0.26)
  b:box { size = { x = 0.34, y = 0.34, z = 0.34 }, color = flavor_rgb }
  b:box { size = { x = 0.18, y = 0.18, z = 0.36 }, color = bright }
  b:box { size = { x = 0.36, y = 0.18, z = 0.18 }, color = bright }
  return b:build { roughness = 0.06, metallic = 0.04, emission = 0.42, cutout = false }
end

-- ---- bouncy mini gelatin chunks for cuts, bombs and combo parties ----
function M.chunks(flavor_rgb)
  local bright = mix(flavor_rgb, hex("#ffffff"), 0.28)
  local deep = mul(flavor_rgb, 0.75)
  return {
    models.box { size = { x = 0.048, y = 0.048, z = 0.048 }, color = flavor_rgb, roughness = 0.06, emission = 0.42, cutout = false },
    models.box { size = { x = 0.036, y = 0.044, z = 0.036 }, color = bright, roughness = 0.06, emission = 0.48, cutout = false },
    models.box { size = { x = 0.056, y = 0.032, z = 0.048 }, color = deep, roughness = 0.08, emission = 0.36, cutout = false },
  }
end

-- Debris for a bomb hit: dark grape jelly, a red glint, a cream blob.
function M.bomb_chunks()
  return {
    models.box { size = { x = 0.065, y = 0.055, z = 0.065 }, color = "#3a0e4d", roughness = 0.08, emission = 0.35, cutout = false },
    models.box { size = { x = 0.048, y = 0.048, z = 0.048 }, color = "#1f0729", roughness = 0.08, emission = 0.25, cutout = false },
    models.box { size = { x = 0.042, y = 0.042, z = 0.042 }, color = { 1.5, 0.15, 0.25 }, roughness = 0.08, emission = 0.6, cutout = false },
    models.box { size = { x = 0.038, y = 0.030, z = 0.038 }, color = "#fff6ee", roughness = 0.2, emission = 0.2, cutout = false },
  }
end

-- One jelly cube per party colour.
function M.party_chunks()
  local cols = { "#ff284c", "#2094ff", "#40eb34", "#ff921a", "#b042ff", "#ffe32e" }
  local out = {}
  for i, hex_c in ipairs(cols) do
    out[i] = models.box { size = { x = 0.06, y = 0.06, z = 0.06 }, color = hex_c, roughness = 0.06, emission = 0.55, cutout = false }
  end
  return out
end

return M
