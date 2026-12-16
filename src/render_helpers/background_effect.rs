use std::sync::{Arc, Mutex};

use niri_config::CornerRadius;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::desktop::utils::bbox_from_surface_tree;
use smithay::desktop::PopupKind;
use smithay::utils::{Logical, Point, Rectangle, Scale, Size};
use smithay::wayland::compositor::{with_states, SurfaceData};
use wayland_server::protocol::wl_surface::WlSurface;

use crate::handlers::background_effect::get_cached_blur_region;
use crate::niri_render_elements;
use crate::render_helpers::blur::BlurOptions;
use crate::render_helpers::damage::ExtraDamage;
use crate::render_helpers::framebuffer_effect::{FramebufferEffect, FramebufferEffectElement};
use crate::render_helpers::glass_tint::GlassTintOptions;
use crate::render_helpers::liquid_glass::{
    effective_cursor_pos, pointer_pos_in_local, LiquidGlassOptions, DEFAULT_CURSOR_GLOW_PAD_PX,
};
use crate::render_helpers::xray::{XrayElement, XrayPos};
use crate::render_helpers::RenderCtx;
use crate::utils::region::TransformedRegion;
use crate::utils::surface_geo;

#[derive(Debug)]
pub struct BackgroundEffect {
    nonxray: FramebufferEffect,
    /// Damage when options change.
    damage: ExtraDamage,
    /// Corner radius for clipping.
    ///
    /// Stored here in addition to `RenderParams` to damage when it changes.
    // FIXME: would be good to remove this duplication of radius.
    corner_radius: CornerRadius,
    blur_config: niri_config::Blur,
    options: Options,
    last_cursor_pos: Option<[f32; 2]>,
    last_focus_progress: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Options {
    pub blur: bool,
    pub blur_passes: Option<u8>,
    pub blur_offset: Option<f64>,
    pub xray: bool,
    pub noise: Option<f64>,
    pub saturation: Option<f64>,
    pub tint: Option<GlassTintOptions>,
    pub liquid_glass: Option<LiquidGlassOptions>,
}

impl Options {
    fn is_visible(&self) -> bool {
        self.xray
            || self.blur
            || self.noise.is_some_and(|x| x > 0.)
            || self.saturation.is_some_and(|x| x != 1.)
            || self.tint.is_some_and(|x| x.is_visible())
            || self.liquid_glass.is_some()
    }
}

/// Render-time parameters.
#[derive(Debug)]
pub struct RenderParams {
    /// Geometry of the background effect.
    pub geometry: Rectangle<f64, Logical>,
    /// Effect subregion, will be clipped to `geometry`.
    ///
    /// `subregion.iter()` should return `geometry`-relative rectangles.
    pub subregion: Option<TransformedRegion>,
    /// Geometry and radius for clipping in the same coordinate space as `geometry`.
    pub clip: Option<(Rectangle<f64, Logical>, CornerRadius)>,
    /// Scale to use for rounding to physical pixels.
    pub scale: f64,
}

impl RenderParams {
    fn fit_clip_radius(&mut self, expand_for_bleed: bool) {
        if let Some((geo, radius)) = &mut self.clip {
            if expand_for_bleed {
                // HACK: increase radius to avoid slight bleed on rounded corners for plain blur.
                // Skipped for Liquid Glass so the 1.5px directional rim aligns subpixel-exact
                // with `geometry-corner-radius`.
                *radius = radius.expanded_by(1.);
            }

            *radius = radius.fit_to(geo.size.w as f32, geo.size.h as f32);
        }
    }
}

niri_render_elements! {
    BackgroundEffectElement => {
        FramebufferEffect = FramebufferEffectElement,
        Xray = XrayElement,
        ExtraDamage = ExtraDamage,
    }
}

impl BackgroundEffect {
    pub fn new() -> Self {
        Self {
            nonxray: FramebufferEffect::new(),
            damage: ExtraDamage::new(),
            corner_radius: CornerRadius::default(),
            blur_config: niri_config::Blur::default(),
            options: Options::default(),
            last_cursor_pos: None,
            last_focus_progress: 0.,
        }
    }

    pub fn update_interactive_state(
        &mut self,
        geo_size: Size<f64, Logical>,
        cursor_pos_px: Option<[f32; 2]>,
        focus_progress: f32,
    ) {
        let mut changed = false;
        if let Some(lg) = self
            .options
            .liquid_glass
            .filter(|lg| lg.cursor_glow > 0.0)
        {
            // Proximity-cull pointer updates so cursor movement outside the glow radius never
            // triggers full-window or non-XRay framebuffer damage.
            let filtered_pos = effective_cursor_pos(cursor_pos_px, geo_size, lg.cursor_glow_pad_px());
            let cursor_moved = match (self.last_cursor_pos, filtered_pos) {
                (Some([ax, ay]), Some([bx, by])) => (ax - bx).hypot(ay - by) > 0.75,
                (None, None) => false,
                _ => true,
            };
            if cursor_moved {
                self.last_cursor_pos = filtered_pos;
                changed = true;
            }
        }
        if self
            .options
            .liquid_glass
            .is_some_and(|lg| lg.focus_shimmer > 0.0 && !lg.rim_over_window)
            && (self.last_focus_progress - focus_progress).abs() > 1e-4
        {
            self.last_focus_progress = focus_progress;
            changed = true;
        }
        if changed {
            self.damage.damage_all();
            self.nonxray.damage();
        }
    }

    /// Damage the background effect, for example when a blur subregion changes.
    pub fn damage(&mut self) {
        self.damage.damage_all();
        self.nonxray.damage();
    }

    pub fn update_config(&mut self, config: niri_config::Blur) {
        if self.blur_config == config {
            return;
        }

        self.blur_config = config;
        self.damage.damage_all();
        self.nonxray.damage();
    }

    pub fn update_render_elements(
        &mut self,
        corner_radius: CornerRadius,
        effect: niri_config::BackgroundEffect,
        has_blur_region: bool,
    ) {
        // If the surface explicitly requests a blur region, default blur to true.
        let blur = if has_blur_region {
            effect.blur != Some(false)
        } else {
            effect.blur == Some(true)
        };

        let tint = effect.tint.map(GlassTintOptions::from);
        let liquid_glass = effect
            .liquid_glass
            .filter(|lg| lg.is_active())
            .map(LiquidGlassOptions::from);

        let mut options = Options {
            blur,
            blur_passes: effect.blur_passes,
            blur_offset: effect.blur_offset,
            xray: effect.xray == Some(true),
            noise: effect.noise,
            saturation: effect.saturation,
            tint,
            liquid_glass,
        };

        // If we have some background effect but xray wasn't explicitly set, default it to true
        // since it's cheaper (XRay natively supports per-rule blur-passes/blur-offset caching).
        if options.is_visible() && effect.xray.is_none() {
            options.xray = true;
        }

        if self.options == options && self.corner_radius == corner_radius {
            return;
        }

        self.options = options;
        self.corner_radius = corner_radius;
        self.damage.damage_all();
        self.nonxray.damage();
    }

    pub fn is_visible(&self) -> bool {
        self.options.is_visible()
    }

    pub fn render(
        &self,
        ctx: RenderCtx<GlesRenderer>,
        ns: Option<usize>,
        params: RenderParams,
        xray_pos: XrayPos,
        push: &mut dyn FnMut(BackgroundEffectElement),
    ) {
        self.render_interactive(ctx, ns, params, xray_pos, None, 0., push);
    }

    pub fn render_interactive(
        &self,
        ctx: RenderCtx<GlesRenderer>,
        ns: Option<usize>,
        mut params: RenderParams,
        xray_pos: XrayPos,
        cursor_pos_px: Option<[f32; 2]>,
        focus_progress: f32,
        push: &mut dyn FnMut(BackgroundEffectElement),
    ) {
        if !self.is_visible() {
            return;
        }

        if let Some(clip) = &mut params.clip {
            clip.1 = self.corner_radius;
        }
        params.fit_clip_radius(self.options.liquid_glass.is_none());

        let damage = self.damage.render(params.geometry);

        // Use noise/saturation from options, falling back to blur defaults if blurred, and
        // to no effect if not blurred. `blur-passes 0` or `blur-offset 0` cleanly disables blur.
        let effective_passes = self.options.blur_passes.unwrap_or(self.blur_config.passes);
        let effective_offset = self.options.blur_offset.unwrap_or(self.blur_config.offset);
        let blur = self.options.blur
            && !self.blur_config.off
            && effective_passes > 0
            && effective_offset > 0.0;
        let blur_options = blur.then_some(BlurOptions {
            passes: effective_passes,
            offset: effective_offset,
        });
        let noise = if blur { self.blur_config.noise } else { 0. };
        let noise = self.options.noise.unwrap_or(noise) as f32;
        let saturation = if blur {
            self.blur_config.saturation
        } else {
            1.
        };
        let saturation = self.options.saturation.unwrap_or(saturation) as f32;

        if self.options.xray {
            let Some(xray) = ctx.xray else {
                return;
            };

            push(damage.into());
            xray.render(
                ctx,
                params,
                xray_pos,
                blur_options,
                noise,
                saturation,
                self.options.tint,
                self.options.liquid_glass,
                cursor_pos_px,
                focus_progress,
                &mut |elem| push(elem.into()),
            );
        } else {
            // Render non-xray effect.
            let elem = self.nonxray.render_interactive(
                ns,
                params,
                blur_options,
                noise,
                saturation,
                self.options.tint,
                self.options.liquid_glass,
                cursor_pos_px,
                focus_progress,
            );
            push(elem.into());
        }
    }
}

fn render_params_for_tile(
    geometry: Rectangle<f64, Logical>,
    scale: f64,
    clip_to_geometry: bool,
    block_out: bool,
    blur_region: Option<Arc<Vec<Rectangle<i32, Logical>>>>,
    surface_geo: Rectangle<f64, Logical>,
    surface_anim_scale: Scale<f64>,
) -> Option<RenderParams> {
    // Effects not requested by the surface itself are drawn to match the geometry.
    let mut clip = true;

    let mut effect_geometry = geometry;
    let mut subregion = None;
    if let Some(rects) = blur_region {
        if rects.is_empty() {
            // Surface has a set, but empty blur region.
            return None;
        } else {
            // If the surface itself requests the effects, apply different defaults.
            clip = clip_to_geometry;

            // Use geometry-shaped blur for blocked-out windows to avoid unintentionally
            // leaking any surface shapes. We render those windows as geometry-shaped solid
            // rectangles anyway.
            if block_out {
                clip = true;
            } else {
                let mut surface_geo = surface_geo.upscale(surface_anim_scale);
                surface_geo.loc += geometry.loc;

                subregion = Some(TransformedRegion {
                    rects,
                    scale: surface_anim_scale,
                    offset: surface_geo.loc,
                });

                surface_geo = surface_geo
                    .to_physical_precise_round(scale)
                    .to_logical(scale);
                effect_geometry = surface_geo;
            }
        }
    }

    // This corner radius is reset to self.corner_radius in render().
    let clip = clip.then_some((geometry, CornerRadius::default()));

    Some(RenderParams {
        geometry: effect_geometry,
        subregion,
        clip,
        scale,
    })
}

fn effect_options_are_visible(
    effect: niri_config::BackgroundEffect,
    has_blur_region: bool,
) -> bool {
    let blur = if has_blur_region {
        effect.blur != Some(false)
    } else {
        effect.blur == Some(true)
    };

    effect.xray == Some(true)
        || blur
        || effect.noise.is_some_and(|x| x > 0.)
        || effect.saturation.is_some_and(|x| x != 1.)
        || effect.tint.is_some_and(|x| x.is_visible())
        || effect.liquid_glass.is_some_and(|lg| lg.is_active())
}

/// Per-surface background effect stored in its data map.
struct SurfaceBackgroundEffect(Mutex<BackgroundEffect>);

impl SurfaceBackgroundEffect {
    fn get(states: &SurfaceData) -> &Self {
        states
            .data_map
            .get_or_insert(|| SurfaceBackgroundEffect(Mutex::new(BackgroundEffect::new())))
    }
}

pub fn damage_surface(states: &SurfaceData) {
    if let Some(effect) = states.data_map.get::<SurfaceBackgroundEffect>() {
        effect.0.lock().unwrap().damage();
    }
}

/// Visual geometry of a popup for background effects and top-coat Liquid Glass rims.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PopupEffectGeometry {
    /// Visual bounding rectangle in output logical coordinates.
    pub geometry: Rectangle<f64, Logical>,
    /// Offset from `geometry.loc` back to the popup's surface origin `(0, 0)`.
    pub surface_off: Point<f64, Logical>,
    /// Offset from the parent's visual origin (`location`) to `geometry.loc`, for `XrayPos`.
    pub xray_offset: Point<f64, Logical>,
}

/// Computes the visual effect geometry for an XDG or IME popup.
///
/// - For `PopupKind::Xdg` with an explicit `xdg_surface.set_window_geometry`, uses it directly.
/// - For `PopupKind::InputMethod` (whose `popup.geometry()` returns the parent window geometry,
///   not the IME popup's own size) and for `PopupKind::Xdg` clients that omit `set_window_geometry`
///   initially (yielding a 0x0 rect, e.g. Qt/WeChat's `FcitxCandidateWindow`), falls back to the
///   popup surface tree's bounding box.
pub fn popup_effect_geometry(
    popup: &PopupKind,
    location: Point<f64, Logical>,
    offset: Point<i32, Logical>,
) -> PopupEffectGeometry {
    let surface = popup.wl_surface();
    let popup_geo = popup.geometry();

    match popup {
        PopupKind::Xdg(_) if popup_geo.size.w > 0 && popup_geo.size.h > 0 => PopupEffectGeometry {
            geometry: Rectangle::new(location + offset.to_f64(), popup_geo.size.to_f64()),
            surface_off: popup_geo.loc.upscale(-1).to_f64(),
            xray_offset: offset.to_f64(),
        },
        PopupKind::Xdg(_) | PopupKind::InputMethod(_) => {
            let bbox = bbox_from_surface_tree(surface, (0, 0));
            let geo_offset = (offset - popup_geo.loc + bbox.loc).to_f64();
            PopupEffectGeometry {
                geometry: Rectangle::new(location + geo_offset, bbox.size.to_f64()),
                surface_off: bbox.loc.upscale(-1).to_f64(),
                xray_offset: geo_offset,
            }
        }
    }
}

pub fn render_for_tile(
    ctx: RenderCtx<GlesRenderer>,
    ns: Option<usize>,
    geometry: Rectangle<f64, Logical>,
    scale: f64,
    clip_to_geometry: bool,
    surface: &WlSurface,
    surface_off: Point<f64, Logical>,
    surface_anim_scale: Scale<f64>,
    blur_config: niri_config::Blur,
    radius: CornerRadius,
    mut effect: niri_config::BackgroundEffect,
    force_xray: bool,
    should_block_out: bool,
    xray_pos: XrayPos,
    focus_progress: f32,
    push: &mut dyn FnMut(BackgroundEffectElement),
) {
    if geometry.size.w <= 0.0 || geometry.size.h <= 0.0 {
        return;
    }

    with_states(surface, |states| {
        let background_effect = SurfaceBackgroundEffect::get(states);
        let mut background_effect = background_effect.0.lock().unwrap();

        let raw_blur_region = get_cached_blur_region(states);
        let has_blur_region = raw_blur_region.as_ref().is_some_and(|r| !r.is_empty());
        let has_liquid_glass = effect.liquid_glass.is_some_and(|lg| lg.is_active());
        // Liquid Glass renders its own smooth SDF bevel & rim from `geometry` + `radius`.
        // Client-submitted `ext-background-effect` blur masks (e.g. fcitx5's scanline `mask.png`)
        // would bypass `corner_radius` clipping and slice off rounded glass corners, or suppress
        // Liquid Glass entirely when an empty blur region is committed.
        let blur_region = if has_liquid_glass {
            None
        } else {
            raw_blur_region
        };

        if force_xray
            && effect.xray == Some(false)
            && effect_options_are_visible(effect, has_blur_region)
        {
            // Non-xray effects capture the current framebuffer, which is transparent while a
            // whole tile is being rendered to an offscreen buffer for the focus scale animation.
            effect.xray = Some(true);
        }

        background_effect.update_config(blur_config);
        background_effect.update_render_elements(radius, effect, has_blur_region);

        if !background_effect.is_visible() {
            return;
        }

        let mut surface_geo = surface_geo(states).unwrap_or_default().to_f64();
        surface_geo.loc += surface_off;

        let Some(params) = render_params_for_tile(
            geometry,
            scale,
            clip_to_geometry,
            should_block_out,
            blur_region,
            surface_geo,
            surface_anim_scale,
        ) else {
            return;
        };

        let xray_pos = xray_pos.offset(params.geometry.loc - geometry.loc);

        // Compute pointer position in clip_geo-local logical pixels for interactive glass bevel glow.
        let clip_geo = params.clip.map_or(params.geometry, |(geo, _)| geo);
        let clip_offset = clip_geo.loc - params.geometry.loc;
        let win_origin = xray_pos.pos_in_backdrop.upscale(xray_pos.zoom);
        let raw_cursor_pos = pointer_pos_in_local(
            ctx.xray.and_then(|x| x.pointer_pos),
            win_origin,
            clip_offset,
            xray_pos.zoom,
        );
        let cursor_pad = background_effect
            .options
            .liquid_glass
            .map_or(DEFAULT_CURSOR_GLOW_PAD_PX, |lg| lg.cursor_glow_pad_px());
        let cursor_pos_px = effective_cursor_pos(raw_cursor_pos, clip_geo.size, cursor_pad);
        background_effect.update_interactive_state(clip_geo.size, cursor_pos_px, focus_progress);
        background_effect.render_interactive(
            ctx,
            ns,
            params,
            xray_pos,
            cursor_pos_px,
            focus_progress,
            push,
        );
    });
}
