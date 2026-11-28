-- VHS: the whole picture as a worn rental tape. Colour bleeds sideways, the tracking wobbles,
-- scanlines and tape hiss sit on top, and now and then a glitch band rolls down the screen.
-- Kept subtle enough to read notes; menus in VR are separate layers and stay clean.

local tape

settings.header("Tape")
settings.slider { id = "intensity", label = "Intensity", min = 0, max = 100, step = 5, unit = "%", default = 60,
  changed = function(v) if tape then tape:set("amount", v / 100) end end }
settings.toggle { id = "glitch", label = "Glitch bands", default = true,
  changed = function(v) if tape then tape:set("glitch", v and 1 or 0) end end }

tape = render.pass {
  shader = "shaders/vhs.frag",
  params = {
    amount = settings.get("intensity") / 100,
    glitch = settings.get("glitch") and 1 or 0,
  },
  when = "always",
}
