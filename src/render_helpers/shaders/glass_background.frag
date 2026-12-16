#version 100

//_DEFINES_

#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif

precision highp float;
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif
uniform sampler2D tex_sharp;

uniform float alpha;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

uniform float niri_scale;

uniform vec2 geo_size;
uniform vec4 corner_radius;
uniform mat3 input_to_geo;
// 2x2 inverse linear transform mapping delta in coords_geo -> delta in v_coords:
// [m00, m10, m01, m11] (column-major).
uniform vec4 geo_to_tex_linear;
uniform float has_sharp_tex;
// 1.0 when compositing an upper transparent XRay layer over a backdrop pass:
// prevents double-painting tint, frost, and glass lighting over transparent pixels.
uniform float is_overlay_pass;

uniform float noise;
uniform float saturation;
uniform vec4 bg_color;

uniform vec4 tint_from;
uniform vec4 tint_to;
uniform float tint_angle;
uniform float tint_mode;
uniform float tint_opacity;
uniform float tint_linear_size;
uniform float tint_linear_depth;
uniform float tint_radial_size;
uniform float tint_radial_depth;
uniform float tint_oklab;

uniform float lg_enabled;
// 0.0 = squircle, 1.0 = convex, 2.0 = lip, 3.0 = prism
uniform float lg_bevel_profile;
uniform float lg_bevel_px;
uniform float lg_ior;
uniform float lg_thickness;
uniform float lg_refraction_scale;
uniform float lg_bevel_clarity;
uniform float lg_dispersion;
uniform float lg_edge_vibrancy;
uniform float lg_frost;
uniform vec4 lg_rim_color;
uniform float lg_rim_width;
uniform float lg_rim_strength;
uniform float lg_rim_iridescence;
uniform float lg_specular_strength;
uniform float lg_caustic_strength;
uniform float lg_light_angle;
uniform float lg_inner_shadow;
uniform float lg_interior_warp;
uniform float lg_adaptive_contrast;
uniform float lg_cursor_glow;
uniform float lg_cursor_glow_radius;
uniform vec2 lg_cursor_pos;
uniform float lg_focus_shimmer;
uniform float lg_focus_progress;
uniform float lg_rim_over_window;

float niri_rounding_alpha(vec2 coords, vec2 size, vec4 corner_radius);

// Map a delta in window-normalized coords_geo space to texture UV space.
// Unifies XRay, Non-XRay, Halo padding, Overview zoom, and rotated outputs.
vec2 geo_delta_to_tex(vec2 delta_geo) {
    return vec2(
        geo_to_tex_linear.x * delta_geo.x + geo_to_tex_linear.z * delta_geo.y,
        geo_to_tex_linear.y * delta_geo.x + geo_to_tex_linear.w * delta_geo.y
    );
}

// Exact signed distance to a rounded rectangle (negative inside, 0 on boundary).
// p is centered at the window center with +X right, +Y down (same as coords_geo).
// cr = (top_left, top_right, bottom_right, bottom_left).
float sd_rounded_box(vec2 p, vec2 half_size, vec4 cr) {
    float r = (p.x > 0.0)
        ? ((p.y < 0.0) ? cr.y : cr.z)
        : ((p.y < 0.0) ? cr.x : cr.w);
    r = clamp(r, 0.0, min(half_size.x, half_size.y));

    vec2 q = abs(p) - half_size + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

// Crease-free smooth-max interior bevel SDF and C2-continuous unit outward normal.
// Eliminates the 45-degree corner miter seam for ANY corner_radius (including 0) and ANY bevel width.
vec3 sd_smooth_bevel(vec2 p, vec2 half_size, vec4 cr, float band_width) {
    float r = (p.x > 0.0)
        ? ((p.y < 0.0) ? cr.y : cr.z)
        : ((p.y < 0.0) ? cr.x : cr.w);
    r = clamp(r, 0.0, min(half_size.x, half_size.y));

    vec2 sign_p = vec2(p.x < 0.0 ? -1.0 : 1.0, p.y < 0.0 ? -1.0 : 1.0);
    vec2 s = abs(p) - half_size; // <= 0 inside box

    // Outer smooth width matches circular corner radius r along the 45-deg diagonal:
    // 4 * (1 - 1/sqrt(2)) = 1.1715729.
    float k_outer = max(1.1715729 * r, 2.0);
    float h0 = clamp(0.5 + 0.5 * (s.y - s.x) / k_outer, 0.0, 1.0);
    float d0 = mix(s.x, s.y, h0) + k_outer * h0 * (1.0 - h0);

    // Smoothly widen corner rounding deeper inside the bevel so inner iso-contours remain
    // rounded even when band_width >> corner_radius. Guaranteed monotonic (dk/dd <= 1.65 < 4).
    float k_inner = max(k_outer, band_width * 1.15);
    float depth_t = smoothstep(0.0, max(band_width, 1.0), max(-d0, 0.0));
    float k = mix(k_outer, k_inner, depth_t);

    float h = clamp(0.5 + 0.5 * (s.y - s.x) / k, 0.0, 1.0);
    float dist_smooth = mix(s.x, s.y, h) + k * h * (1.0 - h);

    // C2 Hermite angle interpolation -> continuous-curvature (squircle-like) unit normal.
    float hs = h * h * (3.0 - 2.0 * h);
    float ang = hs * 1.57079632; // PI / 2
    vec2 grad = vec2(cos(ang), sin(ang)) * sign_p;

    return vec3(dist_smooth, grad);
}

// Evaluates bevel cross-section height h(u) in [0, 1] and slope dh/du for u in [0, 1]
// (u = 0 at outer edge, u = 1 at flat interior plateau).
vec2 eval_bevel_profile(float u, float profile_mode) {
    float cu = clamp(u, 0.0, 1.0);
    float t = 1.0 - cu;
    float t2 = t * t;
    float t3 = t2 * t;
    float t4 = t2 * t2;

    // 0: Apple Convex Squircle h(u) = (1 - (1 - u)^4)^(1/4): C2 flat at u = 1 (zero inner seam).
    float sq_inner = max(1.0 - t4, 0.025);
    float h_sq = pow(sq_inner, 0.25);
    float s_sq = t3 / pow(sq_inner, 0.75);

    if (profile_mode < 0.5) {
        return vec2(h_sq, s_sq);
    } else if (profile_mode < 1.5) {
        // 1: Bold full-width convex dome (stronger curvature across the entire bevel band).
        float h_cv = clamp(1.0 - t2 * t, 0.0, 1.0);
        float s_cv = 2.6 * pow(max(t, 0.0001), 1.45);
        return vec2(h_cv, s_cv);
    } else if (profile_mode < 2.5) {
        // 2: Pronounced liquid droplet lip (steep outer convex meniscus + inner concave dip).
        float dip_env = smoothstep(0.18, 0.85, cu) * (1.0 - smoothstep(0.82, 1.0, cu));
        float s_lip = s_sq * 1.18 - 0.85 * sin(cu * 3.14159265) * dip_env;
        float h_lip = clamp(h_sq - 0.14 * dip_env, 0.0, 1.0);
        return vec2(h_lip, s_lip);
    } else {
        // 3: Dual-ridge faceted crystal prism (outer steep facet + secondary inner catch-ridge).
        float ridge_d = (cu - 0.54) / 0.16;
        float ridge = exp(-(ridge_d * ridge_d));
        float s_prism = s_sq * 1.12 + 1.25 * ridge * (1.0 - smoothstep(0.78, 1.0, cu));
        float h_prism = clamp(h_sq * 0.85 + 0.15 * smoothstep(0.35, 0.72, cu), 0.0, 1.0);
        return vec2(h_prism, s_prism);
    }
}

// Continuous thin-film Fresnel interference rainbow spectrum (C-infinity periodic in phase).
vec3 thin_film_iridescence(float phase) {
    return 0.55 + 0.45 * cos(6.2831853 * (phase + vec3(0.0, 0.33, 0.67)));
}

// Interleaved Gradient Noise (Jorge Jimenez) — far smoother than white noise.
float ign(vec2 px) {
    return fract(52.9829189 * fract(dot(px, vec2(0.06711056, 0.00583715))));
}

vec3 srgb_to_linear(vec3 c) {
    vec3 clamped = max(c, vec3(0.0));
    return step(vec3(1e-6), clamped) * pow(max(clamped, vec3(1e-6)), vec3(2.2));
}

vec3 linear_to_srgb(vec3 c) {
    vec3 clamped = max(c, vec3(0.0));
    return step(vec3(1e-6), clamped) * pow(max(clamped, vec3(1e-6)), vec3(1.0 / 2.2));
}

vec3 linear_to_oklab(vec3 c) {
    vec3 lms = vec3(
        0.4122214708 * c.r + 0.5363325363 * c.g + 0.0514459929 * c.b,
        0.2119034982 * c.r + 0.6806995451 * c.g + 0.1073969566 * c.b,
        0.0883024619 * c.r + 0.2817188376 * c.g + 0.6299787005 * c.b
    );
    vec3 clamped = max(lms, vec3(0.0));
    lms = step(vec3(1e-6), clamped) * pow(max(clamped, vec3(1e-6)), vec3(1.0 / 3.0));
    return vec3(
        0.2104542553 * lms.x + 0.7936177850 * lms.y - 0.0040720468 * lms.z,
        1.9779984951 * lms.x - 2.4285922050 * lms.y + 0.4505937099 * lms.z,
        0.0259040371 * lms.x + 0.7827717662 * lms.y - 0.8086757660 * lms.z
    );
}

vec3 oklab_to_linear(vec3 c) {
    vec3 lms = vec3(
        c.x + 0.3963377774 * c.y + 0.2158037573 * c.z,
        c.x - 0.1055613458 * c.y - 0.0638541728 * c.z,
        c.x - 0.0894841775 * c.y - 1.2914855480 * c.z
    );
    lms = lms * lms * lms;
    return clamp(vec3(
        4.0767416621 * lms.x - 3.3077115913 * lms.y + 0.2309699292 * lms.z,
        -1.2684380046 * lms.x + 2.6097574011 * lms.y - 0.3413193965 * lms.z,
        -0.0041960863 * lms.x - 0.7034186147 * lms.y + 1.7076147010 * lms.z
    ), 0.0, 1.0);
}

vec4 mix_tint_colors(vec4 c1, vec4 c2, float t) {
    if (tint_oklab < 0.5) {
        return mix(c1, c2, t);
    }
    vec3 lab1 = linear_to_oklab(srgb_to_linear(c1.rgb));
    vec3 lab2 = linear_to_oklab(srgb_to_linear(c2.rgb));
    vec3 rgb = linear_to_srgb(oklab_to_linear(mix(lab1, lab2, t)));
    return vec4(rgb, mix(c1.a, c2.a, t));
}

vec4 compute_tint(vec2 uv) {
    vec2 size = max(geo_size, vec2(1.0));
    vec2 p = uv * size;
    float t;
    vec4 from = tint_from;

    if (tint_mode < 0.5) {
        float angle = radians(tint_angle);
        vec2 dir = vec2(sin(angle), -cos(angle));
        float extent = max(dot(abs(dir), size), 1.0);
        float raw_t = clamp(dot(p - size * 0.5, dir) / extent + 0.5, 0.0, 1.0);
        float solid = clamp(tint_linear_size, 0.0, 1.0);
        t = clamp((raw_t - solid) / max(1.0 - solid, 0.0001), 0.0, 1.0);
        from.a = clamp(from.a * clamp(tint_linear_depth, 0.0, 1.0), 0.0, 1.0);
    } else {
        vec2 d = (p - size * 0.5) / (max(size.x, size.y) * 0.5);
        float r = clamp(length(d), 0.0, 1.0);
        float inner = clamp(tint_radial_size, 0.0, 1.0);
        t = clamp((r - inner) / max(1.0 - inner, 0.0001), 0.0, 1.0);
        from.a = clamp(from.a * clamp(tint_radial_depth, 0.0, 1.0), 0.0, 1.0);
    }

    return mix_tint_colors(from, tint_to, t);
}

vec3 apply_saturation(vec3 rgb, float sat) {
    const vec3 w = vec3(0.2126, 0.7152, 0.0722);
    return clamp(mix(vec3(dot(rgb, w)), rgb, sat), 0.0, 1.0);
}

vec3 unpremul(vec4 c) {
    return c.a > 0.0001 ? clamp(c.rgb / c.a, 0.0, 1.0) : vec3(0.0);
}

// Color-preserving Screen blend: adds luminous glass highlights without greying out deep hues.
vec3 screen_blend(vec3 base, vec3 light) {
    return 1.0 - (1.0 - clamp(base, 0.0, 1.0)) * (1.0 - clamp(light, 0.0, 1.0));
}

// Rotated 4-tap micro-Kawase filter on `tex_sharp` so mid-bevel transitions smoothly from
// heavy blur -> light blur -> crystal clear rim without sharp-on-blur ghosting.
vec4 sample_sharp_soft(vec2 uv, float r_px, vec2 size) {
    if (r_px <= 0.16) {
        vec4 s = texture2D(tex_sharp, clamp(uv, vec2(0.0005), vec2(0.9995)));
#if defined(NO_ALPHA)
        s.a = 1.0;
#endif
        return s;
    }
    vec2 ox = geo_delta_to_tex(vec2(r_px / size.x, 0.0));
    vec2 oy = geo_delta_to_tex(vec2(0.0, r_px / size.y));
    vec2 d1 = ox + oy;
    vec2 d2 = ox - oy;
    vec4 s = texture2D(tex_sharp, clamp(uv + d1, vec2(0.0005), vec2(0.9995)))
           + texture2D(tex_sharp, clamp(uv - d1, vec2(0.0005), vec2(0.9995)))
           + texture2D(tex_sharp, clamp(uv + d2, vec2(0.0005), vec2(0.9995)))
           + texture2D(tex_sharp, clamp(uv - d2, vec2(0.0005), vec2(0.9995)));
    s *= 0.25;
#if defined(NO_ALPHA)
    s.a = 1.0;
#endif
    return s;
}

// Sample blurred background, progressively blending soft->sharp background inside the bevel.
vec4 sample_glass_bg(vec2 uv, float clarity, vec2 size) {
    vec2 c_uv = clamp(uv, vec2(0.0005), vec2(0.9995));
    vec4 blurred = texture2D(tex, c_uv);
#if defined(NO_ALPHA)
    blurred.a = 1.0;
#endif
    if (has_sharp_tex > 0.5 && clarity > 0.005) {
        float soft_r = (1.0 - clarity) * 2.0;
        vec4 sharp = sample_sharp_soft(c_uv, soft_r, size);
        return mix(blurred, sharp, clarity);
    }
    return blurred;
}

void main() {
    vec3 coords_geo = input_to_geo * vec3(v_coords, 1.0);
    vec2 uv_geo = coords_geo.xy;

    float inside_geo = step(0.0, uv_geo.x) * step(uv_geo.x, 1.0)
        * step(0.0, uv_geo.y) * step(uv_geo.y, 1.0);

    if (inside_geo <= 0.0) {
        gl_FragColor = vec4(0.0);
        return;
    }

    vec2 size = max(geo_size, vec2(1.0));
    vec2 half_size = size * 0.5;
    float min_half = min(half_size.x, half_size.y);

    // Base texture UV, with smooth radial spherical lens warp (-5..5, zero hard box-clamp seams).
    vec2 uv_base = v_coords;
    if (lg_enabled > 0.5 && abs(lg_interior_warp) > 0.0001) {
        vec2 d_geo = uv_geo - 0.5;
        float r2 = dot(d_geo, d_geo);
        float warp = clamp(lg_interior_warp, -5.0, 5.0);
        float k = warp * 0.42;
        float mag = (k * r2) / (1.0 + abs(k) * r2 * 1.28);
        vec2 off_geo = d_geo * mag;
        uv_base -= geo_delta_to_tex(off_geo);
    }

    vec3 rgb = vec3(0.0);
    float out_a = 0.0;

    vec3 glass_normal = vec3(0.0, 0.0, 1.0);
    float dist_outer = -min_half;
    float inner_smooth = min_half;
    vec2 grad_smooth = vec2(0.0, -1.0);
    float bevel_u = 1.0;
    float meniscus_weight = 0.0;
    float band_width = 0.0;
    float ior = clamp(lg_ior, 1.0, 3.0);

    if (lg_enabled > 0.5) {
        vec2 pos_px = (uv_geo - 0.5) * size;
        band_width = lg_bevel_px > 0.001
            ? clamp(lg_bevel_px, 1.0, max(min_half * 0.90, 1.0))
            : 0.0;

        dist_outer = sd_rounded_box(pos_px, half_size, corner_radius);

        vec3 smooth_sdf = sd_smooth_bevel(
            pos_px,
            half_size,
            corner_radius,
            band_width > 0.5 ? band_width : 8.0
        );
        inner_smooth = max(-smooth_sdf.x, 0.0);
        grad_smooth = smooth_sdf.yz;

        // Fast path for flat interior (~80-90% of window pixels): single texture tap,
        // skipping bevel profile, Snell refraction, dispersion, and meniscus Fresnel math.
        if (band_width > 0.5 && inner_smooth < band_width) {
            bevel_u = clamp(inner_smooth / band_width, 0.0, 1.0);
            float edge_t = 1.0 - bevel_u;
            vec2 prof = eval_bevel_profile(bevel_u, lg_bevel_profile);

            // Responsive surface normal driven cleanly by lg_refraction_scale (0..5).
            float slope = prof.y / (1.0 + abs(prof.y) * 0.14);
            float aspect_depth = clamp(lg_thickness / max(band_width, 1.0), 0.25, 3.0);
            float ref_scale = max(lg_refraction_scale, 0.0);
            float tilt = slope * aspect_depth * 0.55 * ref_scale;
            glass_normal = normalize(vec3(grad_smooth * tilt, 1.0));
            meniscus_weight = smoothstep(0.0, 1.0, edge_t);

            // Broad crisp clarity across the curved meniscus so refraction stands out clearly.
            float clarity = clamp(lg_bevel_clarity * smoothstep(0.0, 0.85, edge_t), 0.0, 1.0);

            if (ior > 1.001 && lg_thickness > 0.001 && ref_scale > 0.001) {
                vec3 refr = refract(vec3(0.0, 0.0, -1.0), glass_normal, 1.0 / ior);
                float local_depth = lg_thickness * (0.45 + 0.55 * prof.x) * (0.65 + 0.35 * ref_scale);
                vec2 delta_px = (refr.xy / max(-refr.z, 0.22)) * local_depth;

                // Generous piecewise-C1 soft ceiling: linear up to 65% of max_disp, smooth rolloff
                // above so bold settings visibly bend light without hard clamping artifacts.
                // Guard minVal <= maxVal for short popups (e.g. ~40px tall IME candidate bars).
                float max_disp_hi = max(min_half * 0.85, 1.0);
                float max_disp = clamp(
                    max(band_width * 2.4, lg_thickness * 1.35),
                    min(24.0, max_disp_hi),
                    max_disp_hi
                );
                float d_len = length(delta_px);
                float knee = max_disp * 0.65;
                if (d_len > knee) {
                    float excess = d_len - knee;
                    float head = max_disp - knee;
                    float clamped_len = knee + (excess * head) / (excess + head);
                    delta_px *= clamped_len / d_len;
                    d_len = clamped_len;
                }

                // Physical Cauchy chromatic dispersion: Blue bends MORE (n_B > n_G > n_R),
                // Red bends LESS. Auto-upgrades to 5-tap continuous rainbow prism when bold!
                float max_split = clamp(band_width * 1.25, 6.0, 32.0);
                float raw_split = min(d_len * lg_dispersion * 0.55, max_split);
                float split_ratio = d_len > 0.001 ? (raw_split / d_len) : 0.0;

                if (raw_split > 2.2) {
                    vec2 disp_uv = geo_delta_to_tex((delta_px * split_ratio) / size);
                    vec2 uv_c = uv_base + geo_delta_to_tex(delta_px / size);

                    vec4 s0 = sample_glass_bg(uv_c - disp_uv, clarity, size);
                    vec4 s1 = sample_glass_bg(uv_c - disp_uv * 0.5, clarity, size);
                    vec4 s2 = sample_glass_bg(uv_c, clarity, size);
                    vec4 s3 = sample_glass_bg(uv_c + disp_uv * 0.5, clarity, size);
                    vec4 s4 = sample_glass_bg(uv_c + disp_uv, clarity, size);

                    vec3 c0 = unpremul(s0);
                    vec3 c1 = unpremul(s1);
                    vec3 c2 = unpremul(s2);
                    vec3 c3 = unpremul(s3);
                    vec3 c4 = unpremul(s4);

                    // Energy-conserving 5-band spectral reconstruction (R + Y + G + C + B = 1.0).
                    rgb = vec3(
                        c0.r * 0.75 + c1.r * 0.25,
                        c1.g * 0.30 + c2.g * 0.40 + c3.g * 0.30,
                        c3.b * 0.25 + c4.b * 0.75
                    );
                    out_a = s2.a;
                } else if (split_ratio > 0.0008) {
                    vec2 disp_uv = geo_delta_to_tex((delta_px * split_ratio) / size);
                    vec2 uv_c = uv_base + geo_delta_to_tex(delta_px / size);
                    vec4 s_g = sample_glass_bg(uv_c, clarity, size);
                    vec4 s_r = sample_glass_bg(uv_c - disp_uv, clarity, size);
                    vec4 s_b = sample_glass_bg(uv_c + disp_uv, clarity, size);
                    rgb = vec3(unpremul(s_r).r, unpremul(s_g).g, unpremul(s_b).b);
                    out_a = s_g.a;
                } else {
                    vec2 uv_g = uv_base + geo_delta_to_tex(delta_px / size);
                    vec4 s_g = sample_glass_bg(uv_g, clarity, size);
                    rgb = unpremul(s_g);
                    out_a = s_g.a;
                }
            } else {
                vec4 s_g = sample_glass_bg(uv_base, clarity * 0.65, size);
                rgb = unpremul(s_g);
                out_a = s_g.a;
            }
        } else {
            vec4 s_g = sample_glass_bg(uv_base, 0.0, size);
            rgb = unpremul(s_g);
            out_a = s_g.a;
        }
    } else {
        vec4 s_g = sample_glass_bg(uv_base, 0.0, size);
        rgb = unpremul(s_g);
        out_a = s_g.a;
    }

    // In upper transparent XRay overlay passes, never paint tint/glass lighting onto empty pixels
    // where the underlying backdrop pass already rendered the Liquid Glass surface.
    if (is_overlay_pass > 0.5 && out_a <= 0.0001) {
        gl_FragColor = vec4(0.0);
        return;
    }
    float fx_mask = is_overlay_pass > 0.5 ? out_a : 1.0;

    // --- Physically ordered optical color pipeline ---
    // 1. Global backdrop saturation + WWDC25 beveled meniscus "Color Spill" edge vibrancy.
    if (saturation != 1.0) {
        rgb = apply_saturation(rgb, saturation);
    }
    if (lg_enabled > 0.5 && meniscus_weight > 0.001 && abs(lg_edge_vibrancy - 1.0) > 0.001) {
        float edge_sat = mix(1.0, lg_edge_vibrancy, meniscus_weight);
        rgb = apply_saturation(rgb, edge_sat);
    }

    // Linear perceptual luminance of transmitted background.
    float bg_lum = dot(rgb * rgb, vec3(0.2126, 0.7152, 0.0722));

    // 2. WWDC25-style adaptive glass legibility & translucent frost lift.
    if (lg_enabled > 0.5) {
        if (lg_adaptive_contrast > 0.5) {
            float dark_factor = 1.0 - smoothstep(0.02, 0.28, bg_lum);
            float bright_factor = smoothstep(0.58, 0.96, bg_lum);
            rgb = clamp(
                rgb * (1.0 - bright_factor * 0.14) + vec3(dark_factor * 0.075) * fx_mask,
                0.0,
                1.0
            );
        }

        if (lg_frost > 0.0001) {
            float frost_adapt = lg_adaptive_contrast > 0.5
                ? mix(1.15, 0.55, smoothstep(0.15, 0.85, bg_lum))
                : 1.0;
            float frost_a = clamp(lg_frost * 0.28 * frost_adapt * fx_mask, 0.0, 0.75);
            rgb = screen_blend(rgb, vec3(0.95, 0.97, 1.0) * frost_a);
        }
    }

    // 3. Oklab/sRGB gradient tint with Beer-Lambert optical path absorption at beveled edges.
    if (tint_opacity > 0.0001) {
        vec4 t_col = compute_tint(uv_geo);
        float ndotv_t = clamp(glass_normal.z, 0.35, 1.0);
        float optical_depth = lg_enabled > 0.5 ? (1.0 / ndotv_t) : 1.0;
        float base_a = clamp(t_col.a * tint_opacity * fx_mask, 0.0, 0.999);
        float a = clamp(1.0 - pow(max(1.0 - base_a, 0.0001), optical_depth), 0.0, 1.0);
        vec3 premul_bg = rgb * out_a;
        vec3 premul_out = t_col.rgb * a + premul_bg * (1.0 - a);
        out_a = a + out_a * (1.0 - a);
        rgb = out_a > 0.0001 ? clamp(premul_out / out_a, 0.0, 1.0) : vec3(0.0);
    }

    // 4. Panel-space IGN micro-frost grain (moves with the glass panel, zero screen-door lock).
    if (noise > 0.0) {
        vec2 panel_px = uv_geo * size * niri_scale;
        rgb = clamp(rgb + (ign(panel_px) - 0.5) * noise, 0.0, 1.0);
    }

    // 5. Liquid Glass lighting: directional underside shadow, Schlick Fresnel, luminous caustic
    //    ring, configurable directional rim + thin-film iridescence, dynamic pointer light, shimmer.
    if (lg_enabled > 0.5) {
        vec2 light_2d = vec2(-sin(lg_light_angle), cos(lg_light_angle));
        float inner_outer = max(-dist_outer, 0.0);

        // 5a. Tight directional underside depth shadow ONLY opposite the key light.
        if (lg_inner_shadow > 0.0001 && band_width > 0.5) {
            float shadow_width = clamp(band_width * 0.65, 5.0, 22.0);
            if (inner_smooth < shadow_width) {
                float s_fall = 1.0 - smoothstep(0.0, shadow_width, inner_smooth);
                float opp_mask = 0.20 + 0.80 * max(dot(grad_smooth, -light_2d), 0.0);
                rgb *= 1.0 - clamp(lg_inner_shadow * s_fall * opp_mask * 0.42 * fx_mask, 0.0, 0.78);
            }
        }

        // Physical Schlick Fresnel (cap F0 IOR at 1.85 so high refraction IOR doesn't grey flat faces).
        vec3 V = vec3(0.0, 0.0, 1.0);
        float ndotv = clamp(dot(glass_normal, V), 0.0, 1.0);
        float ior_f = min(ior, 1.85);
        float r0 = (ior_f - 1.0) / (ior_f + 1.0);
        float f0 = r0 * r0;
        float om = max(1.0 - ndotv, 0.0);
        float om2 = om * om;
        float fresnel = f0 + (1.0 - f0) * om2 * om2 * om;

        // Dual directional specular lights aligned with lg_light_angle.
        vec3 L_key = normalize(vec3(light_2d * 0.82, 0.57));
        vec3 L_fill = normalize(vec3(-light_2d * 0.78, 0.62));
        vec3 H_key = normalize(L_key + V);
        vec3 H_fill = normalize(L_fill + V);

        float nh_key = max(dot(glass_normal, H_key), 0.0);
        float nh_fill = max(dot(glass_normal, H_fill), 0.0);
        float spec_key = nh_key > 0.0001 ? pow(nh_key, 24.0) : 0.0;
        float spec_fill = (nh_fill > 0.0001 ? pow(nh_fill, 16.0) : 0.0) * 0.52;

        // Directional weighting around the perimeter (key corner + opposite caustic bounce).
        float dir_key = pow(max(dot(grad_smooth, light_2d), 0.0), 1.35);
        float dir_opp = pow(max(dot(grad_smooth, -light_2d), 0.0), 1.85) * 0.62;
        float dir_weight = 0.16 + 0.84 * dir_key + dir_opp;

        // Optional thin-film Fresnel iridescence seamlessly wrapping all 4 corners.
        vec3 eff_rim_rgb = lg_rim_color.rgb;
        if (lg_rim_iridescence > 0.001) {
            float iri_phase = atan(grad_smooth.y, grad_smooth.x) * 0.15915494
                + om * 1.35
                + (uv_geo.x - uv_geo.y) * 0.25;
            vec3 iri = thin_film_iridescence(iri_phase) * 1.35;
            eff_rim_rgb = mix(
                lg_rim_color.rgb,
                lg_rim_color.rgb * iri,
                clamp(lg_rim_iridescence * 0.55, 0.0, 1.0)
            );
        }

        // Adaptive contrast: generous & radiant on dark backdrops, controlled on white.
        float adapt_light = lg_adaptive_contrast > 0.5
            ? mix(1.22, 0.62, smoothstep(0.12, 0.92, bg_lum))
            : 1.0;

        // Dedicated luminous inner caustic light-concentration ring inside the meniscus.
        float caustic_band = meniscus_weight * (1.0 - smoothstep(0.28, 0.92, bevel_u));
        if (lg_caustic_strength > 0.0001 && caustic_band > 0.001) {
            // Color-preserving optical brightening of the refracted backdrop itself.
            float c_boost = caustic_band * (0.24 + 0.34 * dir_weight)
                * lg_caustic_strength * adapt_light * fx_mask;
            rgb = clamp(rgb * (1.0 + clamp(c_boost, 0.0, 1.35)), 0.0, 1.0);
        }

        // Configurable flush-to-edge directional outer glass rim (strictly edge0 < edge1).
        float aa_px = 1.0 / max(niri_scale, 0.5);
        float rw = max(lg_rim_width, 0.0);
        float rim_outer = rw > 0.001
            ? (1.0 - smoothstep(rw * 0.28, rw + aa_px * 0.9, inner_outer))
            : 0.0;
        float bg_rim = lg_rim_over_window > 0.5
            ? 0.0
            : (rim_outer * dir_weight * lg_rim_strength * 0.85);

        float total_spec = (
            fresnel * meniscus_weight * 0.85 * lg_specular_strength
            + (spec_key + spec_fill) * meniscus_weight * 0.95 * lg_specular_strength
            + caustic_band * dir_weight * 0.26 * lg_caustic_strength
            + bg_rim
        ) * lg_rim_color.a * adapt_light * fx_mask;

        if (total_spec > 0.0005) {
            rgb = screen_blend(rgb, eff_rim_rgb * clamp(total_spec, 0.0, 0.96));
        }

        // 5b. Interactive dynamic pointer point-light with configurable spread radius.
        float cur_sigma = max(lg_cursor_glow_radius, 20.0);
        float cur_edge_limit = max(band_width * 1.5, rw + 4.0 * aa_px);
        if (lg_cursor_glow > 0.0001 && (inner_smooth < cur_edge_limit || inner_outer < rw + 4.0 * aa_px)) {
            vec2 p_local = uv_geo * size;
            vec2 to_cur = lg_cursor_pos - p_local;
            float d_cur = length(to_cur);
            float cur_falloff = exp(-(d_cur * d_cur) / (2.0 * cur_sigma * cur_sigma));
            cur_falloff *= 1.0 - smoothstep(cur_sigma * 2.2, cur_sigma * 2.85, d_cur);
            vec3 L_cur = normalize(vec3(to_cur, 48.0));
            vec3 H_cur = normalize(L_cur + V);
            float cur_spec = pow(max(dot(glass_normal, H_cur), 0.0), 12.0);
            float cur_rim = lg_rim_over_window > 0.5 ? 0.0 : (rim_outer * 0.95);
            float cur_energy = (cur_rim + meniscus_weight * (0.38 + 0.82 * cur_spec))
                * cur_falloff * lg_cursor_glow * lg_rim_color.a * 0.85 * fx_mask;
            if (cur_energy > 0.0005) {
                rgb = screen_blend(rgb, eff_rim_rgb * clamp(cur_energy, 0.0, 0.95));
            }
        }

        // 5c. One-shot glossy diagonal glass shimmer sweep on focus gain (core + soft halo).
        float fp = abs(lg_focus_progress);
        if (lg_rim_over_window < 0.5 && lg_focus_shimmer > 0.0001 && fp > 0.001 && fp < 0.999) {
            float sx = lg_focus_progress >= 0.0 ? uv_geo.x : (1.0 - uv_geo.x);
            float diag = sx * 0.65 + uv_geo.y * 0.35;
            float sweep_pos = fp * 1.6 - 0.3;
            float d_core = (diag - sweep_pos) * 9.0;
            float d_halo = (diag - sweep_pos) * 4.0;
            float band = exp(-(d_core * d_core)) * 0.72 + exp(-(d_halo * d_halo)) * 0.38;
            float env = sin(fp * 3.14159265);
            float shimmer = clamp(band * env * lg_focus_shimmer * 0.42 * fx_mask, 0.0, 0.88);
            rgb = screen_blend(rgb, eff_rim_rgb * shimmer);
        }
    }

    // 6. Re-premultiply, composite bg_color behind transparent regions, and apply rounded-corner AA.
    vec4 color = vec4(rgb * out_a, out_a);
    color = color + bg_color * (1.0 - color.a);
    color = color * niri_rounding_alpha(uv_geo * size, size, corner_radius);
    color = color * alpha;

#if defined(DEBUG_FLAGS)
    if (tint == 1.0)
        color = vec4(0.0, 0.2, 0.0, 0.2) + color * 0.8;
#endif

    gl_FragColor = color;
}
