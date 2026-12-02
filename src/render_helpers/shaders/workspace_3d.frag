precision highp float;

uniform float niri_alpha;
uniform float niri_scale;
uniform sampler2D tex;
uniform vec2 view_size;
uniform vec2 view_origin;
uniform vec2 tex_size;
uniform vec2 dest_size;
// Workspace center in screen-center coordinates (logical px; +x right, +y down).
uniform float center_x;
uniform float center_y;
// Workspace center depth offset in logical px (+z recedes away from camera).
uniform float z_offset;
// 3D rotation around horizontal X axis in radians.
// Negative tilts top edge away (+Z); positive tilts bottom edge away (+Z).
uniform float rotate_x;
// 3D rotation around vertical Y axis in radians.
// Positive pushes right edge away (+Z) and swings left edge closer (-Z).
uniform float rotate_y;
// In-plane roll around Z axis in radians (positive rotates clockwise on screen).
uniform float rotate_z;
// Virtual camera focal length in logical px: (H / 2) / tan(fov / 2).
uniform float focal;
// Additional 2D scale applied to the workspace plane.
uniform vec2 ws_scale;
// Dynamic corner radius in logical px (0 at rest).
uniform float corner_radius;
// Depth/tilt darkening amount in [0, 1].
uniform float dim_amount;
// Subtle diagonal specular glass sheen intensity in [0, 1].
uniform float sheen_strength;

varying vec2 niri_v_coords;

float sd_rounded_box(vec2 p, vec2 b, float r) {
    float cr = min(r, min(b.x, b.y));
    vec2 q = abs(p) - b + vec2(cr);
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - cr;
}

void main() {
    // Screen coordinates centered at output center (+x right, +y down).
    vec2 s = (niri_v_coords - 0.5) * dest_size;

    float cx = cos(rotate_x);
    float sx = sin(rotate_x);
    float cy = cos(rotate_y);
    float sy = sin(rotate_y);

    // Orthonormal plane basis after R_y(rotate_y) * R_x(rotate_x):
    // reduces identically to pure X-axis tilt when rotate_y == 0.
    vec3 u_axis = vec3(cy, 0.0, sy);
    vec3 v_axis = vec3(-sy * sx, cx, cy * sx);
    vec3 normal = vec3(-sy * cx, -sx, cy * cx);

    // Exact ray-plane intersection from camera O = (0, 0, -focal) along ray D = (s.x, s.y, focal)
    // with plane passing through P_c = (center_x, center_y, z_offset) and normal N.
    vec3 ray = vec3(s.x, s.y, focal);
    float denom = dot(ray, normal);
    if (denom <= 0.001) {
        discard;
    }

    vec3 center_from_cam = vec3(center_x, center_y, focal + z_offset);
    float numer = dot(center_from_cam, normal);
    float t = numer / denom;
    if (t <= 0.001) {
        discard;
    }

    // 3D intersection offset from plane center P_c in camera space.
    vec3 delta = vec3(t * s.x - center_x, t * s.y - center_y, (t - 1.0) * focal - z_offset);

    // Project onto workspace plane local coordinates centered at P_c, then apply in-plane Z roll.
    float lx0 = dot(delta, u_axis);
    float ly0 = dot(delta, v_axis);
    float cz = cos(rotate_z);
    float sz = sin(rotate_z);
    float lx = lx0 * cz + ly0 * sz;
    float ly = -lx0 * sz + ly0 * cz;

    vec2 half_plane = (view_size * 0.5) * ws_scale;
    float min_ws_scale = max(min(ws_scale.x, ws_scale.y), 0.01);
    // Perspective-adaptive 1 physical pixel anti-aliasing width.
    float aa_px = max(t / max(niri_scale * min_ws_scale, 0.5), 0.5 / max(niri_scale, 1.0));

    float dist = sd_rounded_box(vec2(lx, ly), half_plane, corner_radius * min_ws_scale);
    float mask = 1.0 - smoothstep(-aa_px * 0.5, aa_px * 0.5, dist);
    if (mask <= 0.001) {
        discard;
    }

    // Map local plane coordinates back into exact viewport-locked offscreen texture UV.
    vec2 local_px = vec2(lx / max(ws_scale.x, 0.001), ly / max(ws_scale.y, 0.001)) + view_size * 0.5;
    vec2 uv = (local_px + view_origin) / max(tex_size, vec2(1.0));
    vec4 color = texture2D(tex, clamp(uv, vec2(0.0), vec2(1.0)));

    // Depth & tilt darkening (Lambertian cosine shading + explicit dim).
    float shade = clamp(1.0 - dim_amount, 0.05, 1.0);
    color.rgb *= shade;

    // Subtle moving diagonal glass reflection sweep tied to 3D tilt angle (X and Y axes).
    if (sheen_strength > 0.001 && color.a > 0.001) {
        vec2 local_uv = local_px / max(view_size, vec2(1.0));
        vec2 centered = (local_uv - 0.5) * 2.0;
        vec2 sweep_bias = vec2(
            clamp(rotate_y * 1.4, -1.2, 1.2) * 0.55,
            clamp(rotate_x * 1.4, -1.2, 1.2) * 0.55
        );
        float d_beam = dot(centered - sweep_bias, vec2(0.45, 0.89));
        float beam = exp(-(d_beam * d_beam) * 5.5);
        color.rgb = min(
            color.rgb + vec3(0.92, 0.96, 1.0) * (beam * sheen_strength * 0.24 * color.a),
            vec3(color.a)
        );
    }

    gl_FragColor = color * (niri_alpha * mask);
}
