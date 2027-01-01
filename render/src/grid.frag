// Intersect the surface with the source cell planes in the limb's own
// coordinates. As cells shrink, keep the lines of their octree ancestors.
in vec3 v_grid;
flat in float v_cells;

float strongest(vec3 v) {
    return max(v.x, max(v.y, v.z));
}

vec3 grid_colour(vec3 base) {
    if (edges < 0.5 || v_cells < 1.0) return base;
    vec3 dx = dFdx(v_grid), dy = dFdy(v_grid);
    vec3 width = sqrt(dx * dx + dy * dy);
    // Suppress planes nearly parallel to a face, including the caps.
    vec3 weight = smoothstep(0.06, 0.32, width / max(length(width), 1e-8));
    vec3 cells = v_grid * v_cells;
    vec3 pixel = max(width * v_cells, vec3(1e-6));
    float line = 0.0, glow = 0.0, joint = 0.0;
    for (int i = 0; i < 3; ++i) {
        vec3 d = abs(fract(cells + 0.5) - 0.5) / pixel;
        vec3 fade = (1.0 - smoothstep(vec3(0.055), vec3(0.27), pixel)) * weight;
        float gain = i == 0 ? 0.58 : (i == 1 ? 0.76 : 0.94);
        line = max(line, gain * strongest((1.0 - smoothstep(vec3(0.0), vec3(1.0), d)) * fade));
        if (i > 0) {
            glow = max(glow, strongest((1.0 - smoothstep(vec3(0.0), vec3(2.4), d)) * fade));
            // Brass registration points where two major planes meet.
            vec3 dot_px = (1.0 - smoothstep(vec3(0.6), vec3(1.9), d)) * fade;
            dot_px *= 1.0 - smoothstep(vec3(0.028), vec3(0.060), pixel);
            joint = max(joint, strongest(min(dot_px, dot_px.yzx)));
        }
        cells *= 0.25;
        pixel *= 0.25;
    }
    vec3 enamel = base * vec3(0.44, 0.51, 0.58) + vec3(0.006, 0.024, 0.046);
    vec3 ink = mix(enamel, vec3(0.28, 0.95, 0.96), line);
    ink += vec3(0.025, 0.105, 0.12) * glow;
    return mix(ink, vec3(1.0, 0.76, 0.42), joint);
}
