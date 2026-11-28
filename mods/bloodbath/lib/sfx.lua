-- Wet sounds, synthesised at load: squelches layered on top of the game's own slash, a bone
-- crunch for bad cuts, a drip for misses and a wet blast for bombs.

local U = require("lib.util")
local S = {}

local RATE = 22050
local TAU = math.pi * 2
local sin, cos, exp, abs, floor, min = math.sin, math.cos, math.exp, math.abs, math.floor, math.min

-- Samples fn(t) for dur seconds, normalises to peak, returns a sound.
local function render(dur, peak, fn)
  local n = floor(dur * RATE)
  local buf, top = {}, 1e-9
  for i = 1, n do
    local v = fn((i - 1) / RATE)
    buf[i] = v
    if abs(v) > top then top = abs(v) end
  end
  local k = peak / top
  return sounds.generate { duration = n / RATE, rate = RATE, sample = function(_, i) return (buf[i + 1] or 0) * k end }
end

-- Stateful resonant band-pass filter (biquad); call per sample with (x, freq, q).
local function bandpass()
  local x1, x2, y1, y2 = 0, 0, 0, 0
  return function(x, f, q)
    local w = TAU * min(f, RATE * 0.45) / RATE
    local alpha = sin(w) / (2 * q)
    local y = (alpha * x - alpha * x2 + 2 * cos(w) * y1 - (1 - alpha) * y2) / (1 + alpha)
    x2, x1, y2, y1 = x1, x, y1, y
    return y
  end
end

-- Stateful one-pole low-pass; call per sample with (x, cutoff).
local function lowpass()
  local y = 0
  return function(x, f)
    y = y + (x - y) * (1 - exp(-TAU * f / RATE))
    return y
  end
end

-- A squelch: noise through resonant filters sweeping down (the "shlk"), a wet pop and a
-- low thud of meat.
local function squelch(seed, dur, f0, f1)
  local r = U.rng(seed)
  local bp1, bp2, lp = bandpass(), bandpass(), lowpass()
  local pops = {}
  for k = 1, 3 do pops[k] = { at = 0.02 + r() * dur * 0.5, f = 300 + r() * 500 } end
  return render(dur, 0.9, function(t)
    local u = t / dur
    local n = r() * 2 - 1
    local f = f0 * (f1 / f0) ^ u + 120 * sin(t * 37)
    local env = (u < 0.04) and u / 0.04 or exp(-(u - 0.04) * 5)
    local v = bp1(n, f, 4) * 1.4 + bp2(n, f * 2.3, 6) * 0.6
    for _, p in ipairs(pops) do
      local d = t - p.at
      if d > 0 and d < 0.05 then v = v + sin(d * p.f * TAU * (1 - d * 8)) * exp(-d * 90) * 0.8 end
    end
    local thud = sin(t * TAU * (95 - 40 * u)) * exp(-t * 22) * 1.2
    return lp(v * env, 3500) + thud
  end)
end

S.squelch = {
  squelch(11, 0.28, 1800, 260),
  squelch(23, 0.24, 2400, 340),
  squelch(37, 0.32, 1500, 200),
  squelch(41, 0.26, 2100, 300),
}

-- Bad cut: a dull bone crunch (clicks of cracking on a low knock).
S.crunch = (function()
  local r = U.rng(77)
  local bp, lp = bandpass(), lowpass()
  local cracks = {}
  for k = 1, 9 do cracks[k] = 0.01 + r() * 0.16 end
  return render(0.32, 0.9, function(t)
    local v = 0
    for _, c in ipairs(cracks) do
      local d = t - c
      if d > 0 and d < 0.012 then v = v + (r() * 2 - 1) * exp(-d * 400) end
    end
    v = bp(v, 2200, 1.5) * 2
    local knock = sin(t * TAU * (140 - 60 * t)) * exp(-t * 18)
    return lp(v + knock, 4000)
  end)
end)()

-- Miss: a fat drip.
S.drip = render(0.25, 0.7, function(t)
  local f = 500 + 1400 * (1 - exp(-t * 30))
  return sin(t * TAU * f) * exp(-t * 22) * ((t < 0.004) and t / 0.004 or 1)
end)

-- Bomb: a wet blast.
S.blast = (function()
  local r = U.rng(99)
  local lp, lp2 = lowpass(), lowpass()
  return render(1.1, 0.95, function(t)
    local n = r() * 2 - 1
    local boom = lp(n, 220 + 1800 * exp(-t * 9)) * exp(-t * 3.2) * 3
    local sub = sin(t * TAU * (55 + 60 * exp(-t * 8))) * exp(-t * 4)
    local wet = lp2(n, 1200) * exp(-((t - 0.12) * 12) ^ 2) * 1.5
    return boom + sub + wet
  end)
end)()

return S
