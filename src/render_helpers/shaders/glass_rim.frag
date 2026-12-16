precision highp float;

#if defined(DEBUG_FLAGS)
uniform float niri_tint;
#endif

uniform float niri_alpha;
uniform float niri_scale;
uniform vec2 geo_size;
uniform vec4 corner_radius;

uniform float lg_bevel_px;
uniform vec4 lg_rim_color;
uniform float lg_rim_width;
uniform float lg_rim_strength;
uniform float lg_rim_iridescence;
uniform float lg_light_angle;
uniform float lg_cursor_glow;
uniform float lg_cursor_glow_radius;
uniform vec2 lg_cursor_pos;
uniform float lg_focus_shimmer;
uniform float lg_focus_progress;

varying vec2 niri_v_coords;

float niri_rounding_alpha(vec2 coords, vec2 size, vec4 corner_radius);

float sd_rounded_box(vec2 p, vec2 half_size, vec4 cr) {
    float r = (p.x > 0.0)
        ? ((p.y < 0.0) ? cr.y : cr.z)
        : ((p.y < 0.0) ? cr.x : cr.w);
    r = clamp(r, 0.0, min(half_size.x, half_size.y));

    vec2 q = abs(p) - half_size + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

// Crease-free C2-continuous outward normal matching glass_background.frag.
vec2 sd_smooth_bevel_grad(vec2 p, vec2 half_size, vec4 cr, float band_width) {
    float r = (p.x > 0.0)
        ? ((p.y < 0.0) ? cr.y : cr.z)
        : ((p.y < 0.0) ? cr.x : cr.w);
    r = clamp(r, 0.0, min(half_size.x, half_size.y));

    vec2 sign_p = vec2(p.x < 0.0 ? -1.0 : 1.0, p.y < 0.0 ? -1.0 : 1.0);
    vec2 s = abs(p) - half_size;

    float k_outer = max(1.1715729 * r, 2.0);
    float h0 = clamp(0.5 + 0.5 * (s.y - s.x) / k_outer, 0.0, 1.0);
    float d0 = mix(s.x, s.y, h0) + k_outer * h0 * (1.0 - h0);

    float k_inner = max(k_outer, band_width * 1.15);
    float depth_t = smoothstep(0.0, max(band_width, 1.0), max(-d0, 0.0));
    float k = mix(k_outer, k_inner, depth_t);

    float h = clamp(0.5 + 0.5 * (s.y - s.x) / k, 0.0, 1.0);
    float hs = h * h * (3.0 - 2.0 * h);
    float ang = hs * 1.57079632;
    return vec2(cos(ang), sin(ang)) * sign_p;
}

vec3 thin_film_iridescence(float phase) {
    return 0.55 + 0.45 * cos(6.2831853 * (phase + vec3(0.0, 0.33, 0.67)));
}

void main() {
    vec2 size = max(geo_size, vec2(1.0));
    vec2 px = niri_v_coords * size;
    vec2 half_size = size * 0.5;
    vec2 pos_px = px - half_size;

    float aa_px = 1.0 / max(niri_scale, 0.5);
    float dist_outer = sd_rounded_box(pos_px, half_size, corner_radius);
    float inner_outer = max(-dist_outer, 0.0);

    float fp = abs(lg_focus_progress);
    float has_shimmer = (lg_focus_shimmer > 0.0001 && fp > 0.001 && fp < 0.999) ? 1.0 : 0.0;

    float rw = max(lg_rim_width, 0.0);
    float cur_rim_w = max(rw * 1.5, 3.0 * aa_px);
    float max_rim_depth = max(rw + 1.5 * aa_px, lg_cursor_glow > 0.0001 ? (cur_rim_w + 1.5 * aa_px) : 0.0);

    // Fast discard for interior pixels when no shimmer sweep is active.
    if (has_shimmer < 0.5 && inner_outer > max_rim_depth) {
        gl_FragColor = vec4(0.0);
        return;
    }

    float rim_alpha = 0.0;
    vec3 eff_rim_rgb = lg_rim_color.rgb;

    if (inner_outer <= max_rim_depth && max_rim_depth > 0.001) {
        float band = clamp(max(lg_bevel_px, 8.0), 1.0, max(min(half_size.x, half_size.y) * 0.90, 1.0));
        vec2 grad = sd_smooth_bevel_grad(pos_px, half_size, corner_radius, band);

        if (lg_rim_iridescence > 0.001) {
            float iri_phase = atan(grad.y, grad.x) * 0.15915494
                + (niri_v_coords.x - niri_v_coords.y) * 0.30;
            vec3 iri = thin_film_iridescence(iri_phase) * 1.35;
            eff_rim_rgb = mix(
                lg_rim_color.rgb,
                lg_rim_color.rgb * iri,
                clamp(lg_rim_iridescence * 0.55, 0.0, 1.0)
            );
        }

        // Flush-to-edge configurable directional outer glass rim (strictly edge0 < edge1).
        if (rw > 0.001 && lg_rim_strength > 0.0001) {
            float rim_outer = 1.0 - smoothstep(rw * 0.28, rw + aa_px * 0.9, inner_outer);
            vec2 light_2d = vec2(-sin(lg_light_angle), cos(lg_light_angle));
            float dir_key = pow(max(dot(grad, light_2d), 0.0), 1.35);
            float dir_opp = pow(max(dot(grad, -light_2d), 0.0), 1.85) * 0.62;
            float dir_weight = 0.16 + 0.84 * dir_key + dir_opp;

            rim_alpha += rim_outer * dir_weight * lg_rim_strength * 0.78;
        }

        // Interactive pointer proximity glint concentrated along the outer top-coat rim.
        if (lg_cursor_glow > 0.0001) {
            float cur_sigma = max(lg_cursor_glow_radius, 20.0);
            float d_cur = length(px - lg_cursor_pos);
            float cur_falloff = exp(-(d_cur * d_cur) / (2.0 * cur_sigma * cur_sigma));
            cur_falloff *= 1.0 - smoothstep(cur_sigma * 2.2, cur_sigma * 2.85, d_cur);
            float rim_cur = 1.0 - smoothstep(cur_rim_w * 0.25, cur_rim_w + aa_px * 1.1, inner_outer);
            rim_alpha += rim_cur * cur_falloff * lg_cursor_glow * 0.82;
        }
    }

    // One-shot glossy directional diagonal glass shimmer sweep on focus gain.
    if (has_shimmer > 0.5) {
        float sx = lg_focus_progress >= 0.0 ? niri_v_coords.x : (1.0 - niri_v_coords.x);
        float diag = sx * 0.65 + niri_v_coords.y * 0.35;
        float sweep_pos = fp * 1.6 - 0.3;
        float d_core = (diag - sweep_pos) * 9.0;
        float d_halo = (diag - sweep_pos) * 4.0;
        float band = exp(-(d_core * d_core)) * 0.72 + exp(-(d_halo * d_halo)) * 0.38;
        float env = sin(fp * 3.14159265);
        rim_alpha += band * env * lg_focus_shimmer * 0.34;
    }

    float out_a = clamp(rim_alpha * lg_rim_color.a, 0.0, 0.96);
    vec4 color = vec4(eff_rim_rgb * out_a, out_a);
    color *= niri_rounding_alpha(px, size, corner_radius);
    color *= niri_alpha;

#if defined(DEBUG_FLAGS)
    if (niri_tint == 1.0)
        color = vec4(0.0, 0.2, 0.0, 0.2) + color * 0.8;
#endif

    gl_FragColor = color;
}
