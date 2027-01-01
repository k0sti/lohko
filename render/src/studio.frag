in vec3 v_local;

// A rectangular softbox on the unit sphere. Blur its edges by the angular
// width of the reflection lobe, preserving the energy of narrow strips.
float panel(vec3 ray, vec3 axis, vec2 extent, float blur) {
    vec3 right = normalize(cross(vec3(0, 1, 0), axis));
    vec2 uv = vec2(dot(ray, right), dot(ray, cross(axis, right)));
    float facing = dot(ray, axis);
    vec2 d = abs(uv) - extent * facing;
    vec2 edge = 1.0 - smoothstep(vec2(-blur), vec2(blur), d);
    vec2 weight = extent / max(extent, vec2(blur));
    float falloff = clamp(0.52 + dot(uv / extent, vec2(0.5, 0.18)), 0.12, 1.0);
    return falloff * edge.x * edge.y * weight.x * weight.y * smoothstep(0.0, 0.3, facing);
}

vec3 studio(vec3 ray, float width) {
    float blur = 0.036 + width * 1.6;
    vec3 room = vec3(0.016, 0.018, 0.021) * (1.2 + ray.y + 0.8 * cos(ray.x * 9.0 + ray.z * 5.0));
    room += vec3(3.2, 3.5, 3.8) * panel(ray, normalize(vec3(-1, 0.72, 0.65)), vec2(0.37, 1.1), blur);
    room += vec3(3.2, 2.5, 1.9) * panel(ray, normalize(vec3(1, 0.1, 0.25)), vec2(0.12, 1.4), blur);
    room += vec3(8, 9, 10) * panel(ray, normalize(vec3(0.15, 1, -0.5)), vec2(1.3, 0.24), blur);
    room += vec3(1.5, 1.7, 2.0) * panel(ray, normalize(vec3(0.1, -1, 0.4)), vec2(1.1, 0.12), blur);
    room += vec3(1.4, 1.4, 1.5) * panel(ray, normalize(vec3(0.3, -0.5, -1.0)), vec2(0.34, 0.81), blur);
    room += vec3(0.7, 0.63, 0.57) * panel(ray, normalize(vec3(1., -0.9, -0.55)), vec2(0.5, 1.4), blur);
    room += vec3(0.6, 0.7, 0.8) * panel(ray, normalize(vec3(-0.22, 1.0, 0.72)), vec2(1.0, 0.1), blur);
    return mix(room, vec3(0.17, 0.19, 0.23), width);
}

// Display-referred base colours in, linear radiance until the last step.
vec3 display_colour(vec3 x) {
    x = max(x, vec3(0.0));
    // ACES fit by Krzysztof Narkowicz, 2016.
    vec3 y = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
    return pow(clamp(y, 0.0, 1.0), vec3(1.0 / 2.2));
}

#ifndef CLEAR
void main() {
    if (is_cut()) discard;
    vec3 base = pow(v_color.rgb, vec3(2.2));
    vec3 n = v_normal / max(length(v_normal), 0.001);
    vec3 dx = dFdx(n), dy = dFdy(n);
    float variance = min(0.08, 0.25 * (dot(dx, dx) + dot(dy, dy)));
    // Fine relief in model space. Fade it before the lattice becomes subpixel.
    vec3 p = v_local * 158.0;
    float footprint = max(length(dFdx(p)), length(dFdy(p)));
    float detail = grain * (1.0 - smoothstep(0.5, 1.5, footprint));
    if (detail > 0.0 && dot(n,n) > 0.01) {
        vec3 noise = grains(floor(p)).xyz;
        vec3 coarse = grains(floor(p * 0.38)).xyz;
        float amount = detail * mix(0.004, 0.23, v_finish.x * v_finish.x);
        vec3 slope = (noise + coarse * 0.38) * mix(1.0, 0.14, step(0.1, v_finish.y));
        n = normalize(n + amount * (slope - n * dot(slope, n)));
        base *= 1.0 + amount * (noise.z + coarse.y);
    }
    material(base, n);
    float width = min(1.0, sqrt(pow(rough, 4.0) + variance));
    rough = sqrt(width);
    vec3 light = v_shine;
    for (int i = 0; i < lights; ++i) {
        vec3 power = light_colour[i];
        if (i < shaded) {
            power *= comes(i) * (i == 0 ? under_clouds() : 1.0);
            light += power * max(0.0, dot(n, light_from[i]));
        }
        if (glossy) highlight(light_from[i], power * 0.18);
    }
    if (lamps > 0) light += near_light(vec3(0.0));
    vec3 colour = base * light;
    if (glossy) {
        vec3 ambient = studio(reflect(-eye_dir, face), width);
        vec3 f = fresnel(nv);
        colour *= (1.0 - metal) * (1.0 - f);
        colour += specular + ambient * f * (1.0 - width * 0.5);
    }
    vec3 result = mix(display_colour(colour), v_color.rgb, v_emit);
    result = mix(result, fog.rgb, v_haze);
    fragment = vec4(grid_colour(result), bloom ? v_emit : (tells > 0.5 ? dot(light, vec3(0.15, 0.29, 0.06)) : 1.0));
}
#endif
