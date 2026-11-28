-- Drunk Mode: a woozy full-screen shader while a song plays. The picture sways and turns about
-- the centre, splits into two drifting copies, smears outward and swims in colour. The bass
-- gives it an extra shove. Menus are left alone.

local LEVELS = { Tipsy = 0.45, Drunk = 1.0, Wasted = 1.8 }

local level = 1.0
local clock, kick = 0, 0

settings.header("Drinks")
settings.choice { id = "how", label = "How drunk", options = { "Tipsy", "Drunk", "Wasted" }, default = "Drunk",
  changed = function(v) level = LEVELS[v] or 1.0 end }
settings.toggle { id = "beat", label = "Sway to the bass", default = true }

level = LEVELS[settings.get("how")] or 1.0

local fx = render.pass {
  shader = "shaders/drunk.frag",
  params = { drunk = level, kick = 0, clock = 0 },
  when = "song",
}

-- Follows the bass with a smoothed kick and feeds the shader.
on("update", function(dt)
  local bass = 0
  if settings.get("beat") then bass = game.bands().low or 0 end
  -- Fast attack, slow release: a thump knocks you over, then you drift back.
  local rate = bass > kick and 12 or 1.5
  kick = kick + (bass - kick) * math.min(1, dt * rate)
  -- The sway clock runs faster when the music hits.
  clock = clock + dt * (1 + kick * 1.5)
  fx:set("drunk", level)
  fx:set("kick", kick)
  fx:set("clock", clock)
end)
