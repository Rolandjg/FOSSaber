// Worn VHS tape. `amount` scales everything (0 = clean), `glitch` 0/1 turns the rolling bands on.

// Smooth 1D value noise.
float noise1(float x) {
    float i = floor(x);
    float f = fract(x);
    return mix(hash12(vec2(i, 3.7)), hash12(vec2(i + 1.0, 3.7)), f * f * (3.0 - 2.0 * f));
}

// Tracking wobble, rolling glitch band, colour bleed, noise and scanlines.
vec4 effect(vec2 uv) {
    float a = clamp(amount, 0.0, 1.5);
    float t = TIME;

    // Tracking wobble: a slow sideways drift per line, plus fine jitter.
    float wobble = (noise1(uv.y * 6.0 + t * 1.3) - 0.5) * 0.004
                 + (hash12(vec2(floor(uv.y * 240.0), floor(t * 30.0))) - 0.5) * 0.0012;

    // Glitch band: a strip that rolls down every few seconds and tears the picture sideways.
    float band = 0.0;
    if (glitch > 0.5) {
        float cycle = 7.0;
        float k = floor(t / cycle);
        float ph = fract(t / cycle);
        float on = step(hash12(vec2(k, 1.1)), 0.75);           // most cycles get one
        float y = ph * 1.4 - 0.2;                                    // centre, top to bottom
        float d = abs(uv.y - y);
        band = on * smoothstep(0.04, 0.0, d);
        wobble += band * (hash12(vec2(floor(uv.y * 90.0), floor(t * 20.0))) - 0.5) * 0.04;
    }
    vec2 p = uv + vec2(wobble * a, 0.0);

    // Chroma bleed: red and blue pulled apart, then a soft sideways smear of the colour.
    float off = (0.0035 + band * 0.006) * a;
    float r = source(p + vec2(off, 0.0)).r;
    vec3 c = source(p).rgb;
    float b = source(p - vec2(off, 0.0)).b;
    vec3 smear = (source(p + vec2(off * 2.5, 0.0)).rgb + source(p - vec2(off * 2.5, 0.0)).rgb) * 0.5;
    vec3 col = vec3(r, c.g, b);
    // Tape keeps luma sharp but smears chroma: keep this pixel's brightness, blend in neighbour colour.
    float l = luma(col);
    vec3 chroma = mix(col - l, smear - luma(smear), 0.5 * a);
    col = l + chroma;

    // Washed out, a little warm.
    col = mix(vec3(luma(col)), col, 1.0 - 0.3 * a);
    col *= mix(vec3(1.0), vec3(1.04, 1.0, 0.92), a);

    // Scanlines (fixed count so they read the same at any resolution).
    float lines = 0.5 + 0.5 * sin(uv.y * 900.0);
    col *= 1.0 - 0.18 * a * lines;

    // Tape hiss, and a brighter noisy smear inside the glitch band.
    float n = hash12(uv * RESOLUTION * 0.5 + vec2(floor(t * 24.0) * 17.0, 0.0));
    col += (n - 0.5) * 0.045 * a;
    col += band * n * n * 0.07 * a;

    // Soft vignette.
    vec2 q = uv - 0.5;
    col *= 1.0 - dot(q, q) * 0.9 * a;

    return vec4(max(col, 0.0), 1.0);
}
