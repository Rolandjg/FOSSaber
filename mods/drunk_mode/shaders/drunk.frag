// Drunk vision. `drunk` = how much (0.45 tipsy .. 1.8 wasted), `kick` = smoothed bass punch,
// `clock` = sway time from Lua (speeds up with the music).

// Rotates v by a radians.
vec2 rot(vec2 v, float a) {
    float s = sin(a), c = cos(a);
    return vec2(c * v.x - s * v.y, s * v.x + c * v.y);
}

// One smeared copy: four taps along the line from the centre.
vec3 smear(vec2 p, vec2 dir) {
    return (source(p).rgb + source(p - dir).rgb + source(p - dir * 2.0).rgb + source(p - dir * 3.0).rgb) * 0.25;
}

// Sway, zoom and ripple, then double vision, radial smear, colour wash and a beat vignette.
vec4 effect(vec2 uv) {
    float d = drunk;
    float k = kick;
    float w = clock;
    float beat = 1.0 - fract(BEAT);                       // spikes on each beat, fades through it

    // Sway: turn and drift about the screen centre, slow breathing zoom. Work in aspect-correct space.
    vec2 q = (uv - 0.5) * vec2(ASPECT, 1.0);
    float ang = (sin(w * 0.45) * 0.035 + sin(w * 0.23 + 1.3) * 0.02) * d * (1.0 + k * 0.8);
    q = rot(q, ang);
    q *= 1.0 - (0.02 + 0.015 * sin(w * 0.6)) * d - 0.012 * k * d;
    q += vec2(sin(w * 0.31), sin(w * 0.27 + 2.0)) * 0.015 * d * (1.0 + k);
    // Gentle swimming ripple.
    q += vec2(sin(q.y * 3.0 + w * 0.9), sin(q.x * 2.5 + w * 0.7)) * 0.006 * d;
    vec2 p = q / vec2(ASPECT, 1.0) + 0.5;

    // Double vision: two copies drifting apart and back together.
    float split = (0.003 + 0.007 * (0.5 + 0.5 * sin(w * 0.8))) * d + 0.005 * k * d * beat;
    vec2 off = rot(vec2(split, 0.0), sin(w * 0.37) * 0.6);

    // Radial smear outward from the centre, stronger towards the edges.
    vec2 rad = (p - 0.5) * (0.006 * d + 0.006 * k * d);

    vec3 col = mix(smear(p - off, rad), smear(p + off, rad), 0.5);

    // Colour wash: a slow warm/cool drift, slightly oversaturated.
    vec3 tint = 0.5 + 0.5 * cos(vec3(0.0, 2.1, 4.2) + w * 0.25);
    col *= mix(vec3(1.0), 0.8 + 0.4 * tint, 0.25 * min(d, 1.5));
    float l = luma(col);
    col = mix(vec3(l), col, 1.0 + 0.15 * d);

    // Pulsing vignette that closes in on the beat.
    vec2 v = uv - 0.5;
    float vig = dot(v, v) * (1.0 + 0.4 * d) * (1.0 + 0.3 * sin(w * 1.1) + 0.5 * k * beat);
    col *= clamp(1.0 - vig, 0.0, 1.0);

    return vec4(max(col, 0.0), 1.0);
}
