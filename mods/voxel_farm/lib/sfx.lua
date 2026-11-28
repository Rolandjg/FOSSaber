-- Every sound of the farm, synthesised at load: oinks and squeals, moos, clucks, a cartoon
-- "boing" for bad cuts, a "womp" for misses, a boom for bombs and little jingles.
--
-- Animal voices are a buzzy source (a sawtooth with jitter, a subharmonic and breath noise)
-- through three moving band-pass "formant" filters, the trick speech synths use.

local U = require("lib.util")
local S = {}

local RATE = 22050
local TAU = math.pi * 2
local sin, cos, exp, abs, floor, min, max = math.sin, math.cos, math.exp, math.abs, math.floor, math.min, math.max

-- Render dur seconds of fn(t), normalised to `peak`, as a sound.
local function render(dur, peak, fn)
  local n = floor(dur * RATE)
  local buf, top = {}, 1e-9
  for i = 1, n do
    local v = fn((i - 1) / RATE)
    buf[i] = v
    local a = abs(v)
    if a > top then top = a end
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

-- Hermite 0..1 ramp between a and b.
local function smoothstep(a, b, x)
  local t = U.clamp((x - a) / (b - a), 0, 1)
  return t * t * (3 - 2 * t)
end

-- Linear attack/sustain/release over normalised time u (a, r are fractions of the length).
local function adsr(u, a, r)
  if u < a then return u / a end
  if u > 1 - r then return max(0, (1 - u) / r) end
  return 1
end

-- A formant voice. o: dur, pitch(u), formants(u) → f1, f2, f3 (and optional levels for the
-- 2nd and 3rd), q = {q1, q2, q3},
-- gains = {g1, g2, g3}, env(u), breath, jitter, sub (subharmonic level), seed.
local function voice(o)
  local rnd = U.rng(o.seed or 7)
  local ph, ph2, jit = 0, 0, 0
  local b1, b2, b3 = bandpass(), bandpass(), bandpass()
  local q = o.q or { 4, 6, 8 }
  local g = o.gains or { 1, 0.6, 0.3 }
  local breath, jitter, sub = o.breath or 0, o.jitter or 0, o.sub or 0
  return function(t)
    local u = t / o.dur
    local f0 = o.pitch(u, t)
    if jitter > 0 then
      jit = jit + ((rnd() * 2 - 1) * jitter - jit) * 0.08
      f0 = f0 * (1 + jit)
    end
    ph = (ph + f0 / RATE) % 1
    ph2 = (ph2 + f0 * 0.5 / RATE) % 1
    local src = (2 * ph - 1) + sub * (ph2 < 0.5 and 1 or -1) + (rnd() * 2 - 1) * breath
    local f1, f2, f3, k2, k3 = o.formants(u, t)
    local out = b1(src, f1, q[1]) * g[1] + b2(src, f2, q[2]) * g[2] * (k2 or 1) + b3(src, f3, q[3]) * g[3] * (k3 or 1)
    return out * o.env(u, t)
  end
end

-- The blade going through: a short airy swish and a soft thump, mixed under each voice.
local function cut_hit(seed)
  local rnd = U.rng(seed)
  local lp = lowpass()
  local ph = 0
  return function(t)
    if t > 0.12 then return 0 end
    local n = rnd() * 2 - 1
    local hiss = (n - lp(n, 1800)) * exp(-t * 45)
    ph = ph + (60 + 140 * exp(-t * 40)) / RATE
    local thump = sin(TAU * ph) * exp(-t * 30)
    return hiss * 0.7 + thump * 0.6
  end
end

-- Mixes the blade hit with a voice that starts `delay` seconds later.
local function with_cut(seed, voice_fn, delay, level)
  local hit = cut_hit(seed)
  return function(t)
    local v = (t >= delay) and voice_fn(t - delay) or 0
    return v * level + hit(t)
  end
end

-- ---- pigs ----

-- Pig grunts: `grunts` rising-and-falling syllables over dur seconds.
local function oink(seed, dur, base, grunts)
  local vo = voice {
    dur = dur, seed = seed, breath = 0.35, jitter = 0.05, sub = 0.6, q = { 3, 5, 7 }, gains = { 1, 0.8, 0.35 },
    pitch = function(u)
      local k = (u * grunts) % 1
      return base + base * 0.45 * sin(math.pi * k)
    end,
    formants = function(u)
      local k = (u * grunts) % 1
      return 420 + 260 * k, 950 + 1000 * k, 2600
    end,
    env = function(u)
      local k = (u * grunts) % 1
      if k > 0.82 then return 0 end
      return sin(math.pi * k / 0.82) ^ 0.6
    end,
  }
  return render(dur + 0.03, 0.55, with_cut(seed, vo, 0.03, 1.4))
end

-- High pig squeal with a fast vibrato.
local function squeal(seed, dur, base)
  local vo = voice {
    dur = dur, seed = seed, breath = 0.12, jitter = 0.025, sub = 0.15, q = { 6, 8, 10 }, gains = { 1, 0.9, 0.4 },
    pitch = function(u, t)
      return (base + base * 0.8 * sin(math.pi * u ^ 0.6)) * (1 + 0.04 * sin(TAU * 16 * t))
    end,
    formants = function(u)
      local m = sin(math.pi * u)
      return 900 + 400 * m, 1900 + 700 * m, 3300
    end,
    env = function(u) return adsr(u, 0.08, 0.35) end,
  }
  return render(dur + 0.03, 0.5, with_cut(seed, vo, 0.03, 1.1))
end

S.pig = {
  oink(11, 0.42, 150, 2),
  oink(12, 0.26, 210, 1),
  squeal(13, 0.48, 620),
  oink(14, 0.36, 130, 2),
}

-- ---- cows ----

-- Cow moo, "mmm" opening to "ooo-ah"; wobble is the vibrato depth.
local function moo(seed, dur, base, wobble)
  local vo = voice {
    dur = dur, seed = seed, breath = 0.08, jitter = 0.012, sub = 0.3, q = { 4, 6, 8 }, gains = { 1, 0.55, 0.22 },
    pitch = function(u, t)
      local p = base + base * 0.25 * sin(math.pi * min(u * 1.5, 1)) - base * 0.22 * smoothstep(0.55, 1, u)
      return p * (1 + wobble * sin(TAU * 5 * t))
    end,
    formants = function(u)
      -- "mmm" (mouth shut: a low murmur), opening to "ooo-ah", closing a little at the end
      local m = smoothstep(0.05, 0.4, u) * (1 - 0.5 * smoothstep(0.6, 1, u))
      return 230 + 560 * m, 650 + 650 * m, 2200 + 400 * m, 0.25 + 0.75 * m, 0.1 + 0.9 * m
    end,
    env = function(u)
      local m = smoothstep(0.06, 0.38, u)
      return adsr(u, 0.1, 0.22) * (0.35 + 0.65 * m)
    end,
  }
  return render(dur + 0.03, 0.55, with_cut(seed, vo, 0.03, 1.3))
end

S.cow = {
  moo(21, 0.8, 105, 0.015),
  moo(22, 0.6, 132, 0.02),
  moo(23, 0.95, 92, 0.03),
}

-- ---- hens ----
-- One short hen cluck.
local function cluck(seed, base)
  local vo = voice {
    dur = 0.16, seed = seed, breath = 0.25, jitter = 0.04, sub = 0.1, q = { 5, 7, 9 }, gains = { 1, 0.8, 0.4 },
    pitch = function(u) return base * (1 + 0.35 * sin(math.pi * u ^ 0.5)) end,
    formants = function(u) return 800 + 200 * u, 1650, 2900 end,
    env = function(u) return adsr(u, 0.05, 0.5) end,
  }
  return render(0.17, 0.55, vo)
end
S.cluck = { cluck(31, 520), cluck(32, 600) }

-- ---- game sounds ----

-- bad cut: a wobbly cartoon "boing" over a dull knock
S.bad = render(0.42, 0.6, (function()
  local ph = 0
  local rnd = U.rng(41)
  return function(t)
    local f = 230 * (1 + 0.3 * sin(TAU * 13 * t) * exp(-t * 5)) * (1 - 0.15 * t)
    ph = (ph + f / RATE) % 1
    local tri = 1 - 4 * abs(ph - 0.5)
    local knock = (rnd() * 2 - 1) * exp(-t * 80) * 0.6
    return tri * exp(-t * 6) + knock
  end
end)())

-- miss: a low falling "womp"
S.miss = render(0.34, 0.45, (function()
  local ph = 0
  local lp = lowpass()
  return function(t)
    local f = 70 + 120 * exp(-t * 7)
    ph = (ph + f / RATE) % 1
    return lp(2 * ph - 1, 500) * adsr(t / 0.34, 0.05, 0.5)
  end
end)())

-- bomb: a boom with a thump and crackle
S.bomb = render(1.1, 0.8, (function()
  local rnd = U.rng(51)
  local lp, lp2 = lowpass(), lowpass()
  local ph = 0
  return function(t)
    local n = rnd() * 2 - 1
    local rumble = lp2(lp(n, 150 + 2600 * exp(-t * 5)), 900) * exp(-t * 2.6) * 2.2
    ph = ph + (34 + 50 * exp(-t * 6)) / RATE
    local thump = sin(TAU * ph) * exp(-t * 5)
    local crackle = (rnd() < 0.004 * exp(-t * 3)) and (rnd() * 2 - 1) or 0
    return rumble + thump * 1.1 + crackle * 0.8
  end
end)())

-- Plays a list of {freq, seconds} notes with a 110 ms echo.
-- fn: freq(f, lt) → pitch, wave(phase) → sample, env(lt, len) → level (lt = time into the note).
local function notes_tune(list, dur, fn)
  local ph = 0
  local echo, w = {}, 0
  local delay = floor(0.11 * RATE)
  return render(dur, 0.5, function(t)
    -- Find the note playing at t (past the end, hold the last one).
    local start, f, len = 0, list[#list][1], list[#list][2]
    local acc = 0
    for _, n in ipairs(list) do
      if t >= acc and t < acc + n[2] then start, f, len = acc, n[1], n[2] end
      acc = acc + n[2]
    end
    local lt = t - start
    ph = (ph + fn.freq(f, lt) / RATE) % 1
    local v = fn.wave(ph) * fn.env(lt, len)
    w = w + 1
    local e = echo[w - delay] or 0
    local out = v + e * 0.35
    echo[w] = out
    return out
  end)
end

-- a cheerful arpeggio for a good rank
S.jingle = notes_tune({ { 523, 0.1 }, { 659, 0.1 }, { 784, 0.1 }, { 1047, 0.45 } }, 1.0, {
  freq = function(f) return f end,
  wave = function(p) return (p < 0.5 and 0.6 or -0.6) + sin(TAU * p) * 0.4 end,
  env = function(lt, len) return exp(-lt * 6) * min(1, lt * 200) end,
})

-- a sad trombone for a failed song
S.sad = notes_tune({ { 392, 0.32 }, { 370, 0.32 }, { 349, 0.32 }, { 330, 0.75 } }, 1.8, {
  freq = function(f, lt) return f * (1 + ((f < 340) and 0.02 * sin(TAU * 6 * lt) or 0)) end,
  wave = function(p) return (2 * p - 1) * 0.7 + sin(TAU * p) * 0.3 end,
  env = function(lt, len) return min(1, lt * 25) * max(0, min(1, (len - lt) * 6)) end,
})

-- a bright two-note chime for combo milestones
S.chime = render(0.7, 0.5, function(t)
  local a = sin(TAU * 1047 * t) + 0.3 * sin(TAU * 1047 * 2.76 * t)
  local b = (t > 0.09) and (sin(TAU * 1568 * (t - 0.09)) + 0.3 * sin(TAU * 1568 * 2.76 * (t - 0.09))) * exp(-(t - 0.09) * 5) or 0
  return a * exp(-t * 6) + b
end)

return S
