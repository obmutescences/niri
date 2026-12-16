use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Mutex;

use glam::Mat3;
use niri_config::CornerRadius;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::gles::Uniform;
use smithay::utils::{Logical, Point, Rectangle, Size};
use smithay::wayland::compositor::{with_states, SurfaceData};
use wayland_server::protocol::wl_surface::WlSurface;

use super::renderer::NiriRenderer;
use super::shader_element::ShaderRenderElement;
use super::shaders::{ProgramType, Shaders};

/// Default proximity padding when no custom `cursor_glow_radius` is active.
pub const DEFAULT_CURSOR_GLOW_PAD_PX: f32 = 520.0;

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct LiquidGlassOptions {
    /// 0.0 = squircle, 1.0 = convex, 2.0 = lip, 3.0 = prism
    pub bevel_profile: f32,
    pub bevel_px: f64,
    pub ior: f64,
    pub thickness: f64,
    pub refraction_scale: f64,
    pub bevel_clarity: f64,
    pub dispersion: f64,
    pub edge_vibrancy: f64,
    pub frost: f64,
    pub rim_color: [f32; 4],
    pub rim_width: f64,
    pub rim_strength: f64,
    pub rim_iridescence: f64,
    pub specular_strength: f64,
    pub caustic_strength: f64,
    pub light_angle: f64,
    pub inner_shadow: f64,
    pub interior_warp: f64,
    pub adaptive_contrast: bool,
    pub cursor_glow: f64,
    pub cursor_glow_radius: f64,
    pub focus_shimmer: f64,
    pub rim_over_window: bool,
}

impl LiquidGlassOptions {
    /// Proximity bounding-box pad in logical px matching the shader's `2.85 * sigma` falloff cutoff.
    pub fn cursor_glow_pad_px(&self) -> f32 {
        (self.cursor_glow_radius as f32 * 2.85).clamp(64.0, 1750.0)
    }

    /// Maximum refraction UV displacement in logical pixels for non-XRay offscreen halo capture.
    pub fn max_refraction_halo_px(&self) -> f64 {
        let bevel_disp = if self.bevel_px > 0.0
            && self.thickness > 0.001
            && self.ior > 1.001
            && self.refraction_scale > 0.001
        {
            (self.bevel_px * 2.4)
                .max(self.thickness * 1.35)
                .min(88.0)
        } else {
            0.0
        };
        let warp_disp = (self.interior_warp.abs() * 24.0).min(48.0);
        (bevel_disp + warp_disp).min(96.0)
    }
}

impl From<niri_config::LiquidGlass> for LiquidGlassOptions {
    fn from(config: niri_config::LiquidGlass) -> Self {
        let bevel_profile = match config.bevel_profile {
            niri_config::LiquidGlassProfile::Squircle => 0.0,
            niri_config::LiquidGlassProfile::Convex => 1.0,
            niri_config::LiquidGlassProfile::Lip => 2.0,
            niri_config::LiquidGlassProfile::Prism => 3.0,
        };
        Self {
            bevel_profile,
            bevel_px: config.bevel_px.clamp(0.0, 256.0),
            ior: config.ior.clamp(1.0, 3.0),
            thickness: config.thickness.clamp(0.0, 256.0),
            refraction_scale: config.refraction_scale.clamp(0.0, 5.0),
            bevel_clarity: config.bevel_clarity.clamp(0.0, 1.0),
            dispersion: config.dispersion.clamp(0.0, 3.0),
            edge_vibrancy: config.edge_vibrancy.clamp(0.0, 3.0),
            frost: config.frost.clamp(0.0, 2.0),
            rim_color: config.rim_color.to_array_unpremul(),
            rim_width: config.rim_width.clamp(0.0, 24.0),
            rim_strength: config.rim_strength.clamp(0.0, 5.0),
            rim_iridescence: config.rim_iridescence.clamp(0.0, 2.0),
            specular_strength: config.specular_strength.clamp(0.0, 5.0),
            caustic_strength: config.caustic_strength.clamp(0.0, 5.0),
            light_angle: config.light_angle,
            inner_shadow: config.inner_shadow.clamp(0.0, 2.0),
            interior_warp: config.interior_warp.clamp(-5.0, 5.0),
            adaptive_contrast: config.adaptive_contrast,
            cursor_glow: config.cursor_glow.clamp(0.0, 5.0),
            cursor_glow_radius: config.cursor_glow_radius.clamp(20.0, 600.0),
            focus_shimmer: config.focus_shimmer.clamp(0.0, 5.0),
            rim_over_window: config.rim_over_window,
        }
    }
}

/// Returns whether a window-local pointer coordinate is close enough to visibly affect
/// `cursor_glow`. Used to cull damage so pointer movement elsewhere on the output stays at 0 FPS.
pub fn cursor_in_proximity(pos: Option<[f32; 2]>, size: Size<f64, Logical>, pad: f32) -> bool {
    let Some([x, y]) = pos else {
        return false;
    };
    let w = size.w as f32;
    let h = size.h as f32;
    x >= -pad && x <= w + pad && y >= -pad && y <= h + pad
}

/// Filters `cursor_pos_px` to `None` whenever the cursor is outside the glow proximity box.
pub fn effective_cursor_pos(
    pos: Option<[f32; 2]>,
    size: Size<f64, Logical>,
    pad: f32,
) -> Option<[f32; 2]> {
    if cursor_in_proximity(pos, size, pad) {
        pos
    } else {
        None
    }
}

/// Computes the 2x2 inverse linear map from window geometry UV (`coords_geo`) back to texture UV
/// (`v_coords`), packed as `[m00, m10, m01, m11]`.
pub fn geo_to_tex_linear(input_to_geo: Mat3) -> [f32; 4] {
    let inv = if input_to_geo.determinant().abs() > 1e-8 {
        input_to_geo.inverse()
    } else {
        Mat3::IDENTITY
    };
    [inv.x_axis.x, inv.x_axis.y, inv.y_axis.x, inv.y_axis.y]
}

pub fn extend_liquid_glass_uniforms(
    uniforms: &mut Vec<Uniform<'static>>,
    liquid_glass: Option<LiquidGlassOptions>,
    cursor_pos_px: Option<[f32; 2]>,
    focus_progress: f32,
) {
    let enabled = liquid_glass.is_some();
    let lg = liquid_glass.unwrap_or_default();
    let (cursor_glow, cursor_pos) = match cursor_pos_px {
        Some(pos) if enabled && lg.cursor_glow > 0.0 => (lg.cursor_glow as f32, pos),
        _ => (0.0f32, [-10000.0f32, -10000.0f32]),
    };

    uniforms.extend([
        Uniform::new("lg_enabled", if enabled { 1.0f32 } else { 0.0f32 }),
        Uniform::new("lg_bevel_profile", lg.bevel_profile),
        Uniform::new("lg_bevel_px", lg.bevel_px as f32),
        Uniform::new("lg_ior", lg.ior as f32),
        Uniform::new("lg_thickness", lg.thickness as f32),
        Uniform::new("lg_refraction_scale", lg.refraction_scale as f32),
        Uniform::new("lg_bevel_clarity", lg.bevel_clarity as f32),
        Uniform::new("lg_dispersion", lg.dispersion as f32),
        Uniform::new("lg_edge_vibrancy", lg.edge_vibrancy as f32),
        Uniform::new("lg_frost", lg.frost as f32),
        Uniform::new("lg_rim_color", lg.rim_color),
        Uniform::new("lg_rim_width", lg.rim_width as f32),
        Uniform::new("lg_rim_strength", lg.rim_strength as f32),
        Uniform::new("lg_rim_iridescence", lg.rim_iridescence as f32),
        Uniform::new("lg_specular_strength", lg.specular_strength as f32),
        Uniform::new("lg_caustic_strength", lg.caustic_strength as f32),
        Uniform::new("lg_light_angle", (lg.light_angle as f32).to_radians()),
        Uniform::new("lg_inner_shadow", lg.inner_shadow as f32),
        Uniform::new("lg_interior_warp", lg.interior_warp as f32),
        Uniform::new(
            "lg_adaptive_contrast",
            if lg.adaptive_contrast { 1.0f32 } else { 0.0f32 },
        ),
        Uniform::new("lg_cursor_glow", cursor_glow),
        Uniform::new("lg_cursor_glow_radius", lg.cursor_glow_radius as f32),
        Uniform::new("lg_cursor_pos", cursor_pos),
        Uniform::new(
            "lg_focus_shimmer",
            if enabled {
                lg.focus_shimmer as f32
            } else {
                0.0f32
            },
        ),
        Uniform::new("lg_focus_progress", focus_progress),
        Uniform::new(
            "lg_rim_over_window",
            if lg.rim_over_window { 1.0f32 } else { 0.0f32 },
        ),
    ]);
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct GlassRimParams {
    size: Size<f64, Logical>,
    corner_radius: CornerRadius,
    scale: f32,
    alpha: f32,
    rim_color: [f32; 4],
    rim_width: f32,
    rim_strength: f32,
    rim_iridescence: f32,
    light_angle: f32,
    bevel_px: f32,
    cursor_glow: f32,
    cursor_glow_radius: f32,
    cursor_pos: [f32; 2],
    focus_shimmer: f32,
    focus_progress: f32,
}

/// Persistent top-coat Liquid Glass rim overlay (`rim-over-window`) rendered above a window or
/// layer surface. Keeps a stable element `Id` and only bumps its commit counter when visual inputs
/// actually change (with proximity-culled pointer updates for 0 FPS idle settling).
#[derive(Debug)]
pub struct GlassRimOverlay {
    inner: ShaderRenderElement,
    params: Option<GlassRimParams>,
}

impl Default for GlassRimOverlay {
    fn default() -> Self {
        Self::new()
    }
}

impl GlassRimOverlay {
    pub fn new() -> Self {
        Self {
            inner: ShaderRenderElement::empty(ProgramType::GlassRim, Kind::Unspecified),
            params: None,
        }
    }

    pub fn has_shader(renderer: &mut impl NiriRenderer) -> bool {
        Shaders::get(renderer)
            .program(ProgramType::GlassRim)
            .is_some()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        area: Rectangle<f64, Logical>,
        corner_radius: CornerRadius,
        scale: f32,
        alpha: f32,
        options: LiquidGlassOptions,
        cursor_pos_px: Option<[f32; 2]>,
        focus_progress: f32,
    ) -> Option<ShaderRenderElement> {
        if !options.rim_over_window
            || alpha <= 0.001
            || area.size.w <= 1.0
            || area.size.h <= 1.0
        {
            return None;
        }

        let eff_cursor = if options.cursor_glow > 0.0001 {
            effective_cursor_pos(cursor_pos_px, area.size, options.cursor_glow_pad_px())
        } else {
            None
        };
        let (cursor_glow, cursor_pos) = match eff_cursor {
            Some(pos) => (options.cursor_glow as f32, pos),
            None => (0.0f32, [-10000.0f32, -10000.0f32]),
        };

        let fp = focus_progress.abs();
        let active_shimmer = options.focus_shimmer > 0.0001 && fp > 0.001 && fp < 0.999;

        if (options.rim_strength <= 0.0001 || options.rim_width <= 0.0001)
            && cursor_glow <= 0.0001
            && !active_shimmer
        {
            return None;
        }

        let radius = corner_radius.fit_to(area.size.w as f32, area.size.h as f32);
        let new_params = GlassRimParams {
            size: area.size,
            corner_radius: radius,
            scale,
            alpha,
            rim_color: options.rim_color,
            rim_width: options.rim_width as f32,
            rim_strength: options.rim_strength as f32,
            rim_iridescence: options.rim_iridescence as f32,
            light_angle: (options.light_angle as f32).to_radians(),
            bevel_px: options.bevel_px as f32,
            cursor_glow,
            cursor_glow_radius: options.cursor_glow_radius as f32,
            cursor_pos,
            focus_shimmer: options.focus_shimmer as f32,
            focus_progress: if active_shimmer { focus_progress } else { 0.0 },
        };

        let needs_update = match self.params {
            None => true,
            Some(prev) => {
                let cursor_moved = (prev.cursor_glow - new_params.cursor_glow).abs() > 1e-4
                    || (prev.cursor_glow_radius - new_params.cursor_glow_radius).abs() > 1e-3
                    || (new_params.cursor_glow > 0.0
                        && (prev.cursor_pos[0] - new_params.cursor_pos[0])
                            .hypot(prev.cursor_pos[1] - new_params.cursor_pos[1])
                            > 0.75);
                let shimmer_changed =
                    (prev.focus_progress - new_params.focus_progress).abs() > 1e-4;
                prev.size != new_params.size
                    || prev.corner_radius != new_params.corner_radius
                    || (prev.scale - new_params.scale).abs() > 1e-4
                    || (prev.alpha - new_params.alpha).abs() > 1e-4
                    || prev.rim_color != new_params.rim_color
                    || (prev.rim_width - new_params.rim_width).abs() > 1e-4
                    || (prev.rim_strength - new_params.rim_strength).abs() > 1e-4
                    || (prev.rim_iridescence - new_params.rim_iridescence).abs() > 1e-4
                    || (prev.light_angle - new_params.light_angle).abs() > 1e-4
                    || (prev.bevel_px - new_params.bevel_px).abs() > 1e-4
                    || (prev.focus_shimmer - new_params.focus_shimmer).abs() > 1e-4
                    || cursor_moved
                    || shimmer_changed
            }
        };

        if needs_update {
            self.params = Some(new_params);
            let uniforms = Rc::new([
                Uniform::new("geo_size", [area.size.w as f32, area.size.h as f32]),
                Uniform::new("corner_radius", <[f32; 4]>::from(radius)),
                Uniform::new("lg_bevel_px", new_params.bevel_px),
                Uniform::new("lg_rim_color", new_params.rim_color),
                Uniform::new("lg_rim_width", new_params.rim_width),
                Uniform::new("lg_rim_strength", new_params.rim_strength),
                Uniform::new("lg_rim_iridescence", new_params.rim_iridescence),
                Uniform::new("lg_light_angle", new_params.light_angle),
                Uniform::new("lg_cursor_glow", new_params.cursor_glow),
                Uniform::new("lg_cursor_glow_radius", new_params.cursor_glow_radius),
                Uniform::new("lg_cursor_pos", new_params.cursor_pos),
                Uniform::new("lg_focus_shimmer", new_params.focus_shimmer),
                Uniform::new("lg_focus_progress", new_params.focus_progress),
            ]);
            self.inner
                .update(area.size, None, scale, alpha, uniforms, HashMap::new());
        }

        Some(self.inner.clone().with_location(area.loc))
    }
}

/// Per-surface top-coat Liquid Glass rim overlay stored in its `SurfaceData` map (used by popups).
struct SurfaceGlassRim(Mutex<GlassRimOverlay>);

impl SurfaceGlassRim {
    fn get(states: &SurfaceData) -> &Self {
        states
            .data_map
            .get_or_insert(|| SurfaceGlassRim(Mutex::new(GlassRimOverlay::new())))
    }
}

/// Renders an optional top-coat Liquid Glass rim overlay (`rim-over-window`) for a surface whose
/// overlay state lives in its `SurfaceData` map (such as XDG or IME popups).
#[allow(clippy::too_many_arguments)]
pub fn render_surface_glass_rim(
    surface: &WlSurface,
    area: Rectangle<f64, Logical>,
    corner_radius: CornerRadius,
    scale: f32,
    alpha: f32,
    options: LiquidGlassOptions,
    cursor_pos_px: Option<[f32; 2]>,
) -> Option<ShaderRenderElement> {
    with_states(surface, |states| {
        SurfaceGlassRim::get(states).0.lock().unwrap().render(
            area,
            corner_radius,
            scale,
            alpha,
            options,
            cursor_pos_px,
            0.0,
        )
    })
}

/// Computes pointer position in `clip_geo`-local logical pixels from output pointer position.
pub fn pointer_pos_in_local(
    pointer_pos: Option<Point<f64, Logical>>,
    win_origin_in_backdrop: Point<f64, Logical>,
    clip_offset: Point<f64, Logical>,
    zoom: f64,
) -> Option<[f32; 2]> {
    let ptr = pointer_pos?;
    let z = zoom.max(1e-4);
    let clip_origin = win_origin_in_backdrop + clip_offset.upscale(z);
    let local = (ptr - clip_origin).downscale(z);
    Some([local.x as f32, local.y as f32])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_proximity_culls_distant_pointer() {
        let size = Size::from((800.0, 600.0));
        let pad = DEFAULT_CURSOR_GLOW_PAD_PX;
        assert!(cursor_in_proximity(Some([400.0, 300.0]), size, pad));
        assert!(cursor_in_proximity(Some([-pad, 0.0]), size, pad));
        assert!(cursor_in_proximity(
            Some([800.0 + pad, 600.0 + pad]),
            size,
            pad
        ));
        assert!(!cursor_in_proximity(Some([-pad - 1.0, 300.0]), size, pad));
        assert!(!cursor_in_proximity(
            Some([800.0 + pad + 1.0, 300.0]),
            size,
            pad
        ));
        assert!(!cursor_in_proximity(None, size, pad));
        assert_eq!(effective_cursor_pos(Some([2000.0, 2000.0]), size, pad), None);
    }

    #[test]
    fn pointer_pos_accounts_for_clip_offset_and_zoom() {
        let local = pointer_pos_in_local(
            Some(Point::from((300.0, 200.0))),
            Point::from((100.0, 50.0)),
            Point::from((20.0, 10.0)),
            0.5,
        )
        .unwrap();
        assert!((local[0] - 380.0).abs() < 1e-3);
        assert!((local[1] - 290.0).abs() < 1e-3);
    }

    #[test]
    fn max_refraction_halo_scales_for_aggressive_settings() {
        let mut opts = LiquidGlassOptions::from(niri_config::LiquidGlass::default());
        assert!(opts.max_refraction_halo_px() > 0.0);
        assert!(opts.max_refraction_halo_px() <= 96.0);

        opts.bevel_px = 128.0;
        opts.interior_warp = 4.0;
        assert!(opts.max_refraction_halo_px() <= 96.0);

        opts.bevel_px = 0.0;
        opts.interior_warp = 0.0;
        assert_eq!(opts.max_refraction_halo_px(), 0.0);
    }
}
