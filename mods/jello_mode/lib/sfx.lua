-- Synthesised squishy Jell-O sound effects, generated once at load:
--   - cut (4 takes): crisp airy slice + wet gloopy sweep + pitch-wobbling gelatin "thwop"
--   - link: bubbly ascending gelatin pop for chain links
--   - bad_cut: comical rubbery deflated boing-bloop
--   - miss: soft descending wet bloop
--   - bomb: big bassy squelchy wobble-splat
--   - milestone: sparkling sugary glockenspiel arpeggio for combo celebrations

local U = require("lib.util")
local S = {}

local RATE = 22050
local TAU = math.pi * 2
local sin, cos, exp, abs, floor, min = math.sin, math.cos, math.exp, math.abs, math.floor, math.min

-- Samples fn(t) for dur seconds, fades the last 6 ms, normalises to peak, returns a sound.
local function render(dur, peak, fn)
  local n = floor(dur * RATE)
  local buf, top = {}, 1e-9
  for i = 1, n do
    local v = fn((i - 1) / RATE)
    buf[i] = v
    if abs(v) > top then top = abs(v) end
  end
  local fade = min(floor(0.006 * RATE), n)
  for i = 0, fade - 1 do
    local idx = n - i
    buf[idx] = buf[idx] * (i / fade)
  end
  local k = peak / top
  return sounds.generate {
    duration = n / RATE,
    rate = RATE,
    sample = function(_, i) return (buf[i + 1] or 0) * k end,
  }
end

-- Attack/decay envelope (time constants in seconds).
local function env(t, atk, dec)
  return (1 - exp(-t / atk)) * exp(-t / dec)
end

-- Exponential pitch glide from f0 to f1 over `over` seconds, then holds.
local function sweep(t, f0, f1, over)
  local u = min(t / over, 1)
  return f0 * (f1 / f0) ^ u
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

-- Wet gelatin cut: fast airy slice, crisp contact pop, resonant gloop sweep, and a wobbling "thwop".
local function make_cut(seed)
  local r = U.rng(seed)
  local sw0 = 3200 + r() * 1400
  local sw1 = 620 + r() * 300
  local thwop0 = 128 + r() * 28
  local gloop0 = 540 + r() * 180
  local wobble_hz = 25 + r() * 7
  local bp, res, lp = bandpass(), bandpass(), lowpass()
  local ph = 0
  return render(0.30, 0.85, function(t)
    local n = r() * 2 - 1
    local swoosh = bp(n, sweep(t, sw0, sw1, 0.14), 1.35) * env(t, 0.004, 0.062)
    local wet = res(n, sweep(t, gloop0, gloop0 * 0.52, 0.10), 7.5) * env(t, 0.0025, 0.048)
    local wobble = 1 + 0.095 * sin(t * wobble_hz * TAU) * exp(-t / 0.085)
    local f = (thwop0 + 235 * exp(-t / 0.028)) * wobble
    ph = ph + f / RATE
    local thwop = (sin(ph * TAU) + 0.24 * sin(ph * 2 * TAU)) * env(t, 0.0018, 0.068)
    local click = (n - lp(n, 3800)) * env(t, 0.0004, 0.0035)
    return 1.35 * swoosh + 1.15 * wet + 0.72 * thwop + 0.45 * click
  end)
end

S.cut = {
  make_cut(101),
  make_cut(211),
  make_cut(307),
  make_cut(419),
}

-- Chain link: crisp bouncy gelatin bubble-pop.
S.link = (function()
  local r = U.rng(521)
  local bp = bandpass()
  local ph = 0
  return render(0.14, 0.65, function(t)
    local n = r() * 2 - 1
    local f = (240 + 260 * (1 - exp(-t / 0.025))) * (1 + 0.06 * sin(t * 34 * TAU))
    ph = ph + f / RATE
    local pop = sin(ph * TAU) * env(t, 0.0015, 0.032)
    local sw = bp(n, sweep(t, 5200, 1800, 0.06), 1.6) * env(t, 0.002, 0.024)
    return 0.75 * pop + 0.9 * sw
  end)
end)()

-- Bad cut: comical rubbery gelatin bounce-bloop.
S.bad_cut = (function()
  local r = U.rng(613)
  local lp = lowpass()
  local ph = 0
  return render(0.32, 0.78, function(t)
    local wob = 1 + 0.18 * sin(t * 21 * TAU) * exp(-t / 0.14)
    local f = (128 + 85 * exp(-t / 0.045)) * wob
    ph = ph + f / RATE
    local boing = (sin(ph * TAU) + 0.35 * sin(ph * 1.5 * TAU)) * env(t, 0.003, 0.095)
    local splat = lp(r() * 2 - 1, sweep(t, 1200, 260, 0.12)) * env(t, 0.004, 0.05)
    return 0.85 * boing + 0.65 * splat
  end)
end)()

-- Miss: soft descending wet gelatin drop.
S.miss = (function()
  local ph = 0
  return render(0.22, 0.42, function(t)
    local f = sweep(t, 360, 145, 0.15) * (1 + 0.06 * sin(t * 24 * TAU))
    ph = ph + f / RATE
    return sin(ph * TAU) * env(t, 0.004, 0.055)
  end)
end)()

-- Bomb: big wobbly gelatinous SPLAT-BOOM!
S.bomb = (function()
  local r = U.rng(733)
  local lp, bp = lowpass(), bandpass()
  local ph = 0
  return render(0.68, 0.92, function(t)
    local n = r() * 2 - 1
    local wob = 1 + 0.22 * sin(t * 15 * TAU) * exp(-t / 0.24)
    local f = (66 + 135 * exp(-t / 0.055)) * wob
    ph = ph + f / RATE
    local boom = sin(ph * TAU) * env(t, 0.002, 0.21)
    local splat = lp(n, sweep(t, 2400, 140, 0.32)) * env(t, 0.002, 0.15) * 2.1
    local gloop = bp(n, sweep(t, 950, 220, 0.24), 4.5) * env(t, 0.015, 0.13) * 1.3
    return boom + splat + gloop
  end)
end)()

-- Combo milestone: bubbly ascending sugary sparkle chime.
S.milestone = (function()
  local notes = { 587.33, 739.99, 880.0, 1174.66 }
  return render(0.42, 0.35, function(t)
    local sum = 0
    for k, f in ipairs(notes) do
      local d = (k - 1) * 0.042
      if t >= d then
        local lt = t - d
        sum = sum + (sin(lt * f * TAU) + 0.25 * sin(lt * f * 2 * TAU)) * env(lt, 0.003, 0.095)
      end
    end
    return sum
  end)
end)()

return S
