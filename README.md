<h1 align="center"><img alt="niri" src="https://github.com/user-attachments/assets/07d05cd0-d5dc-4a28-9a35-51bae8f119a0"></h1>
<p align="center">A scrollable-tiling Wayland compositor.</p>
<p align="center">
    <a href="https://matrix.to/#/#niri:matrix.org"><img alt="Matrix" src="https://img.shields.io/badge/matrix-%23niri-blue?logo=matrix"></a>
    <a href="https://github.com/niri-wm/niri/blob/main/LICENSE"><img alt="GitHub License" src="https://img.shields.io/github/license/niri-wm/niri"></a>
    <a href="https://github.com/niri-wm/niri/releases"><img alt="GitHub Release" src="https://img.shields.io/github/v/release/niri-wm/niri?logo=github"></a>
</p>

<p align="center">
    <a href="https://niri-wm.github.io/niri/Getting-Started.html">Getting Started</a> | <a href="https://niri-wm.github.io/niri/Configuration%3A-Introduction.html">Configuration</a> | <a href="https://github.com/niri-wm/niri/discussions/325">Setup&nbsp;Showcase</a>
</p>

<img width="1280" height="720" alt="niri with a few windows open" src="https://github.com/user-attachments/assets/dea5909e-1859-4aaa-9d88-d37f9663e00b" />

## Extra Features in This Fork

This repository is a feature fork of [niri](https://github.com/niri-wm/niri). On top of upstream it adds the following features.

### Liquid Glass

A physically-based glass effect for windows and layer-shell surfaces (powered by a dedicated `glass_background.frag` shader), applied through `background-effect` in `window-rule` / `layer-rule`. It composes with `opacity`, `blur`, `noise`, `saturation` and `xray`, and supports one-line material presets, analytic-SDF Snell refraction, Cauchy RGB spectral dispersion, clear bevel edges with a frosted interior, luminance-adaptive contrast, interactive cursor glow, directional focus shimmer, Oklab gradient tints, and per-rule blur overrides:

```kdl
window-rule {
    background-effect {
        blur true
        // Optional per-rule blur overrides (automatically uses non-xray when differing from global blur).
        // blur-passes 3
        // blur-offset 3.5
        xray false
        saturation 1.2

        // Two-color gradient tint, independent of refraction. It replaces the
        // old `border { width 0 }` + `draw-border-with-background true` trick.
        tint {
            from "#0b1a1fcc"
            to "#1f4a5acc"
            angle 135          // CSS linear-gradient angle (default: 180)
            mode "linear"      // linear | radial
            opacity 0.55       // multiplies the colors' alpha (default: 1.0)
            oklab true         // perceptually uniform Oklab interpolation (default: true)
            // linear-size 0.2   // linear mode: solid start color fraction (0..1)
            // linear-depth 0.8  // linear mode: start color alpha multiplier (0..1)
            // radial-size 0.35  // radial mode: solid center color fraction (0..1)
            // radial-depth 0.8  // radial mode: center color alpha multiplier (0..1)
        }

        liquid-glass {
            // Use `off` in a more-specific rule to disable inherited liquid-glass.
            bevel-profile "lip"      // "squircle" | "convex" | "lip" (droplet) | "prism" (dual-ridge)
            bevel-px 24              // physical bevel width in logical px (0-256)
            ior 1.52                 // physical refractive index (1.0-3.0; water ~1.33, glass ~1.52, crystal ~2.0+)
            thickness 32             // optical glass thickness in logical px (0-256)
            refraction-scale 1.5     // direct bevel slope & refraction bend multiplier (0-5)
            bevel-clarity 0.90       // progressive clear refraction in bevel vs. frosted interior (0-1)
            dispersion 0.45          // Cauchy prism dispersion (0-3; auto 5-tap continuous rainbow when strong)
            edge-vibrancy 1.35       // WWDC25 meniscus color-spill saturation boost (0-3)
            frost 0.08               // translucent frost lift for dark backdrops (0-2)
            rim-color "#ffffff"      // directional rim & specular highlight color
            rim-width 2.2            // outer rim highlight width in logical px (0-24)
            rim-strength 1.1         // directional outer rim highlight intensity (0-5)
            rim-iridescence 0.0      // thin-film Fresnel rainbow iridescence along rim (0-2)
            specular-strength 0.95   // Fresnel + dual-light specular reflection (0-5)
            caustic-strength 0.85    // luminous inner caustic light-concentration ring (0-5)
            light-angle 135          // key light azimuth in degrees (135 = top-left key + bottom-right caustic)
            inner-shadow 0.10        // tight underside shadow opposite the key light (0-2)
            interior-warp 0.0        // radial whole-surface lens magnification (-5..5; 0 disables)
            adaptive-contrast true   // WWDC25-style dark/light adaptive glass luminosity & rim contrast
            cursor-glow 0.80         // dynamic point-light reflection along the bevel near pointer (0-5)
            cursor-glow-radius 180   // pointer light spread radius in logical px (20-600)
            focus-shimmer 0.85       // one-shot directional diagonal glass shimmer sweep on focus gain (0-5)
            rim-over-window false    // render crisp outer glass rim + iridescence + shimmer above window surface
        }
    }
}
```

- **Fully customizable optical knobs**: Choose between 4 crease-free bevel cross-sections (`squircle`, `convex`, `lip`, `prism`), tune physical refraction (`ior`, `thickness`, `refraction-scale`), 5-tap Cauchy prism `dispersion`, WWDC25 `edge-vibrancy` color spill, luminous `caustic-strength`, `rim-width` + `rim-iridescence`, wide radial `interior-warp` (`-5..5`), and optional `rim-over-window` top-coat overlay. Use `liquid-glass { off; }` in child rules to disable inherited glass.
- **Tint**: `tint` works with or without `liquid-glass`. When refraction is enabled, the gradient is mixed into the glass with Beer-Lambert optical thickness before the screen-blended specular & rim highlight, coloring the refracted surface instead of covering it. `oklab true` (default) interpolates in perceptually uniform Oklab space instead of sRGB. Both modes have a size/depth pair (`linear-size` / `linear-depth` for `mode "linear"`, `radial-size` / `radial-depth` for `mode "radial"`): `size` (`0..1`) keeps the start/center color solid along that fraction before blending, and `depth` (`0..1`) scales its alpha.
- **Per-rule blur & crease-free bevel**: `blur-passes` and `blur-offset` let individual window or layer rules override the global `blur {}` parameters (cached per-override in XRay). `bevel-px` gives a predictable physical bevel width across small panels and large windows using a crease-free smooth-max SDF (zero 45° corner miter seams regardless of corner radius).

### Keyboard-Driven Window Picker

A Super+Tab style overlay for switching windows by keyboard or mouse, rendered above a dimmed, blurred backdrop of the whole screen. Previews are rendered inside perspective-synced live frosted-glass cards (`picker_blur.frag` / `picker_glass.frag`) with unified rounded corners, XDG application icons (with frosted monogram fallback), subtle 3D hover tilt and specular glint, a top Liquid Glass HUD bar (clickable scope chips, live fuzzy search, active window title), workspace/output grouping, Hero shared-element transitions, and 0 FPS idle settling once animations finish. Toggle it with the `toggle-window-picker` action:

```kdl
binds {
    Mod+Tab repeat=false { toggle-window-picker; }
}
```

The picker is configurable under `window-picker`:

```kdl
window-picker {
    area-width 0.8       // fraction of the active output covered by the layout
    area-height 0.8
    max-scale 0.65       // maximum preview scale relative to real window size
    gap 24

    // Packing layout: "grid" (uniform columns) | "justified" (equal-height masonry rows)
    layout "grid"
    // Optional section grouping with glass header pills: "none" | "workspace" | "output"
    group-by "none"
    // Default collection scope (switchable live via Ctrl+Tab or HUD): "all" | "workspace" | "output"
    scope "all"
    // Top glass HUD bar with scope chips, `/` live fuzzy search, and active full title.
    show-hud true
    // Left-clicking empty backdrop space closes the picker.
    click-backdrop-to-close true

    label {
        font "Sans Bold"
        size 24
        text-color "#ffffffff"
        background-color "#161a22e6"
        border-color "#73dacaff"
        padding-x 14
        padding-y 7
        gap 12
        corner-radius 8
        // Optional custom alphabet; if too short for all windows,
        // labels switch to random two-letter combinations.
        // letters "ASDFGHJKL"
    }

    card {
        corner-radius 14
        shadow true
        tilt true                 // subtle 3D perspective tilt + specular glint on hover
        show-icons true           // render XDG app icons (or monogram fallback) in the info strip
        glass-border "#ffffff2a"  // 1px glass rim highlight around cards

        info {
            font "Sans"
            title-size 13.5
            app-id-size 10
            workspace-size 9.5
            title-color "#f6fbfcff"
            app-id-color "#d6e8ee96"
            workspace-color "#e8f7f9c8"
            padding-x 12
            padding-y 9
            height 58
        }

        // Live frosted-glass blur behind cards (also used by the top HUD bar and group headers).
        blur {
            on
            passes 2
            offset 2
        }
    }

    // Entry/exit motion styles:
    // hero | pop | slide | drop | burst | vortex | flip | cascade | orbit | wave | zoom | cycle
    // "hero" flies windows smoothly from/back to their real desktop positions.
    // "cycle" advances to the next style on each picker opening ("random" is an alias).
    motion {
        style "slide"
    }

    backdrop {
        brightness 0.55  // dim the rest of the screen
        color "#10131a33"
        saturation 0.85
        blur {
            on
            passes 3
            offset 3
        }
    }

    // Default open/close durations (ms), also used when `animation { curve ... }` omits `duration-ms`.
    animation-ms-open 180
    animation-ms-close 180

    // Stagger between consecutive previews (ms); 0 moves all cards together.
    stagger-ms 28

    // Highlight styling for the focused window and hovered/selected preview.
    // glow-pulse defaults to false so the idle picker uses 0% GPU.
    selection {
        focused-color "#73dacaff"
        hover-color "#73dacaff"
        glow true
        glow-pulse false
    }

    // Optional easing/spring override for open and close motion.
    // Springs support true overshoot bounce and can coexist with `duration-ms` to time-scale the spring.
    animation {
        duration-ms 220
        // curve "ease-out-cubic" // linear | ease-out-quad | ease-out-cubic | ease-out-expo | cubic-bezier x1 y1 x2 y2
        // spring damping-ratio=0.65 stiffness=320 epsilon=0.0001
        // off
    }
}
```

**Controls while open:**

- **Letter keys**: instant keycap jump (`BackSpace` clears a typed two-letter prefix).
- **Arrow keys / `Tab` / `Shift+Tab` / mouse wheel**: 2D grid navigation and cycling; **`Enter`** confirms the active card.
- **`/`**: enter live fuzzy search across window titles and app IDs (`BackSpace` edits or exits when empty, `Esc` exits search).
- **`Space`**: toggle Quick Look enlarged preview for the highlighted card (`Enter` or click preview to confirm; `Space`, `Esc`, or backdrop click to exit).
- **`Ctrl+Tab` / `Ctrl+Shift+Tab`** (or clicking HUD scope chips): cycle window scope (`All` / `Workspace` / `Output`).
- **`Ctrl+W` / `Delete` / middle-click on a card**: close that window directly without leaving the picker.
- **Left-click**: select a card (flies its preview back toward the real window while other cards scatter/fade out) or close on empty backdrop; **`Esc`** exits Quick Look, then search, then the picker.

Cards default to enabled; set `card { off }` to restore the preview-only look. Invalid `motion { style }` or `animation { curve }` values emit explicit config parse errors rather than falling back silently.

### Workspace Switch Zoom Dip

An optional zoom-out camera "dip" during workspace switch animations and live touchpad/mouse gestures, adding a smooth sense of depth and momentum. Disabled by default; enable it under `layout`:

```kdl
layout {
    workspace-dip {
        on

        // Drive mode:
        // "sync"     - follows switch/gesture progress with an asymmetric bell curve (default),
        //              or runs independent two-phase timing when duration-ms/curve/spring is set.
        // "velocity" - velocity-coupled spring camera unifying gestures, single switches,
        //              and rapid chained switches without double-dipping on spring rebounds.
        mode "velocity"

        strength 0.04          // peak zoom-out amount (0..1; 0.04 scales down to 0.96)
        distance-boost 0.25    // extra zoom depth for multi-workspace jumps (0..2; 0 disables)
        cruise-hold true       // keep cruising at dipped depth across rapid chained switches
        peak-position 0.5      // bell peak in sync mode (0.05..0.95; 0.5 = sin, ~0.35 matches springs)

        // Visual polish while dipped (automatically returns to 0 / 1.0 at rest):
        corner-radius 18       // dynamic rounded workspace corners in logical px (0..128)
        shadow-opacity 0.6     // workspace shadow opacity while dipped (0..1)
        backdrop-dim 0.2       // subtle backdrop darkening while dipped (0..1)
        backdrop-parallax 1.03 // subtle counter-zoom backdrop parallax (0.5..1.5; 1.0 disables)

        // Optional timing override (`duration-ms` scales both sync and velocity modes and can
        // coexist with `spring`; `spring` and `curve` remain mutually exclusive):
        // duration-ms 300
        // curve "ease-out-quad"
        // spring damping-ratio=0.6 stiffness=400 epsilon=0.0001
    }
}
```

Trying to switch past the first or last workspace triggers a built-in physical impulse-spring rubber-band nudge (no configuration needed), which can also couple into a subtle 3D tilt when `workspace-switch-3d` is enabled.

### Workspace Switch 3D

True 3D perspective transitions for workspace switches using an exact ray-plane perspective homography shader (`workspace_3d.frag`) backed by a 3-slot lazy offscreen FBO pool and viewport-locked offscreen rendering. Windows, layer-shell wallpapers, and per-workspace backgrounds all transform together cleanly and stay responsive during switches. Disabled by default; enable it under `layout`:

```kdl
layout {
    workspace-switch-3d {
        on

        // True 3D shader style: "cube" | "tilt-slide" | "fold" | "fan" | "swivel"
        style "cube"

        depth 0.6              // scale of far workspaces at full distance (0 = to nothing, 1 = no shrink)
        radius 1.0             // distance in screen heights over which the effect ramps to full
        curve-power 1.5        // ramp exponent (1 = linear, higher = concentrated near edges)
        gap-compression 0.0    // compress inter-workspace gap during transitions (0..1)

        // True 3D perspective geometry:
        angle 32               // maximum 3D rotation angle in degrees (0..85)
        fov 45                 // virtual camera field of view in degrees (15..110)
        cube-side "outside"    // "outside" | "inside" (for style "cube")
        velocity-tilt 1.0      // switch-velocity-to-tilt sensitivity (0..5; for style "tilt-slide")

        // Lighting, depth cues & polish:
        dim 0.3                // depth shading on tilted / distant workspaces (0..1)
        fade 0.15              // opacity fade on distant workspaces (0..1)
        sheen 0.12             // diagonal specular glass sheen sweep during 3D rotation (0..1)
        corner-radius 18       // dynamic rounded corners during switches; returns to 0 at rest (0..128)
        exempt-moving-windows true // keep windows moving between workspaces un-squashed in foreground
        bounce-3d true         // couple rubber-band edge bounce into a subtle 3D tilt impulse
    }
}
```

Available 3D styles:

- **`cube`** (default): seamless 90° vertical 3D cube with locked seams (`cube-side "outside"` or `"inside"`).
- **`tilt-slide`**: velocity-coupled gyroscopic slide whose tilt angle tracks real-time switch velocity (`velocity-tilt`).
- **`fold`**: symmetric book/page fold hinging along the shared horizontal seam between adjacent workspaces.
- **`fan`**: 3D pendulum fan wheel sweeping workspaces along a wide arc with Z-axis roll and 3D pitch/yaw depth.
- **`swivel`**: horizontal Y-axis revolving 3D stage with a concave panoramic wrap facing inward.

The effect runs only during workspace switches (or 3D edge bounce) and is skipped while the overview is open or animating. It composes with `workspace-dip`, automatically skips misaligned flat 2D workspace shadows during 3D transitions, and dissolves neighboring faces cleanly before the spring settle tail so no ghost edges linger on underdamped rebounds.

### Focus Animation

A multi-channel feedback animation when a window gains keyboard focus, making focus changes immediately legible. Supports a C∞-smooth single-phase analytical `impulse` spring (zero velocity kink) or seamless `two-phase` motion, 7 built-in presets, per-window-rule overrides, an automatic zero-FBO fast path (when only `nudge`, `lift`, `glow`, `opacity-transition-ms`, or Liquid Glass `focus-shimmer` are active), and sharp un-squashed popups. Configured under `layout` (and optionally overridden per `window-rule`):

```kdl
layout {
    focus-animation {
        on

        // Drive mode: "impulse" (C-infinity single-phase spring impulse, default) or "two-phase".
        mode "impulse"
        // Preset bundle: "pulse" | "pop" | "jelly" | "tilt" | "lift" | "nudge" | "glow".
        // Any explicit option below overrides the preset.
        // preset "jelly"

        // Timing: supports easing (duration-ms + curve), spring, or spring + duration-ms together
        // (time-scaling the spring to duration-ms while preserving its bounce shape).
        duration-ms 200
        curve "ease-out-quad"
        // spring damping-ratio=0.55 stiffness=900 epsilon=0.0001
        // in-duration-ms 55           // optional in-phase duration for mode "two-phase"
        // in-curve "ease-out-quad"    // optional in-phase curve for mode "two-phase"

        // Trigger guards & debounce:
        disable-on-solo false
        disable-on-floating false
        disable-on-fullscreen true
        disable-on-maximized false
        disable-on-open true
        disable-on-workspace-switch false
        debounce-ms 35                 // coalesce rapid focus flips

        // Top-level visual channels:
        brightness-pulse 0.06          // brief luminance flash (0..0.5)
        opacity-transition-ms 180      // smooth opacity interpolation on focus change (0 disables)
        lift 4                         // vertical elevation lift in logical px (-64..64) with shadow boost

        scale {
            on
            flash-scale 0.95           // <1 shrinks first, >1 expands first (0..2)
            jelly 0.45                 // area-preserving squash & stretch (0 = uniform, 0.3..0.65 = jelly)
            disable-on-solo true
            disable-on-floating true
        }

        // Directional momentum nudge along the focus shift direction.
        nudge {
            on
            distance 12                // logical px (0..120)
        }

        // Subtle 3D perspective swivel & click-point indentation.
        tilt {
            on
            angle 3.5                  // max tilt angle in degrees (0..25)
            pointer-press true         // tilt from pointer click location
        }

        // Rounded edge halo pulse or outward expanding ripple ring.
        glow {
            on
            style "ripple"             // "ripple" | "pulse"
            color "#31f6b9cc"
            spread 16                  // logical px (0..128)
            strength 0.85              // intensity multiplier (0..2)
        }
    }
}

// Per-window override example (disable or customize focus animation for specific apps):
window-rule {
    match app-id="^mpv$"
    focus-animation {
        off
    }
}
```

Built-in presets:

- **`pulse`**: snappy shrink flash (`flash-scale 0.86`) + subtle brightness pulse.
- **`pop`**: outward pop (`flash-scale 1.09`) + `8px` elevation lift + brightness pulse.
- **`jelly`**: area-preserving squash-and-stretch (`jelly 0.60`), directional `nudge`, `ripple` glow, subtle lift, and brightness pulse.
- **`tilt`**: 3D perspective tilt (`angle 14°`, `pointer-press true`), subtle shrink flash, `pulse` halo glow, and brightness pulse.
- **`lift`**: pure vertical elevation lift (`24px`) with dynamic shadow boost and brightness pulse (zero-FBO).
- **`nudge`**: directional momentum nudge (`32px`) + `ripple` glow (zero-FBO).
- **`glow`**: expanding rounded-border `ripple` ring (`spread 26`, `strength 1.15`) + brightness pulse (zero-FBO).

Setting `preset` together with `duration-ms` (without `curve`) keeps the preset's spring physics and time-scales it to `duration-ms`.

### UI Sound Effects

Optional feedback sounds for window open/close, keyboard focus changes and workspace switches, played through PipeWire's `pw-play` so playback never blocks the compositor. Every event is opt-in — it only plays if you point it at an audio file. Paths are passed straight to `pw-play`, so they **must be absolute** (`~` is not expanded; avoid relative paths):

```kdl
sounds {
    window-open "/home/yourname/.config/niri/sounds/open.ogg"
    window-close "/home/yourname/.config/niri/sounds/close.ogg"
    focus-change "/home/yourname/.config/niri/sounds/focus.ogg"
    workspace-switch "/home/yourname/.config/niri/sounds/switch.ogg"

    // Uncomment to mute everything without removing the paths.
    // off
}
```

A set of ready-made sounds ships in [`resources/sounds/`](resources/sounds) (`open`, `close`, `focus`, `switch`, plus `special_switch` as a longer alternative) — copy them somewhere stable like `~/.config/niri/sounds/` and reference them by absolute path, or use your own files. Supported formats are whatever `pw-play` decodes through libsndfile: **WAV, FLAC, OGG/Vorbis, Opus**; MP3 support depends on your libsndfile build.

Rapid events don't spam: same-kind sounds are rate-limited, and the focus-change sound stays silent for a short moment after an open/close so a single action never plays two overlapping cues.

### Animation Engine & Stability Improvements

- **Expanded easing curves & spring timing**: Adds `ease-in-quad`, `ease-in-out-cubic`, and `ease-out-back` (alongside `linear`, `ease-out-quad`, `ease-out-cubic`, `ease-out-expo`, and `cubic-bezier`) across `animations`, `focus-animation`, and `workspace-dip`. In `focus-animation`, `workspace-dip`, and `window-picker`, `spring` and `duration-ms` can coexist to time-scale spring settle duration while retaining physical bounce.
- **Wayland frame-callback leak protection**: Tracks all live `wl_surface`s and periodically reaps superseded pending `wl_callback`s (keeping the newest intact and shrinking oversized queues), even while surfaces are unmapped or outputs are powered off via DPMS. This prevents unbounded memory growth in both the compositor and clients that repeatedly submit `wl_surface.frame()` without waiting for `done` (such as native Wayland WeChat).

## About

Windows are arranged in columns on an infinite strip going to the right.
Opening a new window never causes existing windows to resize.

Every monitor has its own separate window strip.
Windows can never "overflow" onto an adjacent monitor.

Workspaces are dynamic and arranged vertically.
Every monitor has an independent set of workspaces, and there's always one empty workspace present all the way down.

The workspace arrangement is preserved across disconnecting and connecting monitors where it makes sense.
When a monitor disconnects, its workspaces will move to another monitor, but upon reconnection they will move back to the original monitor.

## Features

- Built from the ground up for scrollable tiling
- [Dynamic workspaces](https://niri-wm.github.io/niri/Workspaces.html) like in GNOME
- An [Overview](https://github.com/user-attachments/assets/379a5d1f-acdb-4c11-b36c-e85fd91f0995) that zooms out workspaces and windows
- Built-in screenshot UI
- Monitor and window screencasting through xdg-desktop-portal-gnome
  - You can [block out](https://niri-wm.github.io/niri/Configuration%3A-Window-Rules.html#block-out-from) sensitive windows from screencasts
  - [Dynamic cast target](https://niri-wm.github.io/niri/Screencasting.html#dynamic-screencast-target) that can change what it shows on the go
- [Touchpad](https://github.com/niri-wm/niri/assets/1794388/946a910e-9bec-4cd1-a923-4a9421707515) and [mouse](https://github.com/niri-wm/niri/assets/1794388/8464e65d-4bf2-44fa-8c8e-5883355bd000) gestures
- Group windows into [tabs](https://niri-wm.github.io/niri/Tabs.html)
- Configurable layout: gaps, borders, struts, window sizes
- [Gradient borders](https://niri-wm.github.io/niri/Configuration%3A-Layout.html#gradients) with Oklab and Oklch support
- [Background blur](https://niri-wm.github.io/niri/Window-Effects.html) for windows and layer-shell surfaces
- [Animations](https://github.com/niri-wm/niri/assets/1794388/ce178da2-af9e-4c51-876f-8709c241d95e) with support for [custom shaders](https://github.com/niri-wm/niri/assets/1794388/27a238d6-0a22-4692-b794-30dc7a626fad)
- Live-reloading config
- Works with [screen readers](https://niri-wm.github.io/niri/Accessibility.html)

## Video Demo

https://github.com/niri-wm/niri/assets/1794388/bce834b0-f205-434e-a027-b373495f9729

Also check out these videos that showcase a lot of the niri functionality:

- [Niri Is My New Favorite Wayland Compositor](https://www.youtube.com/watch?v=DeYx2exm04M) by Brodie Robertson
- [How Is niri This Good? Live Demo + Config](https://www.youtube.com/watch?v=7XmD5UyyhZQ) by Nick Janetakis

## Status

Niri is stable for day-to-day use and does most things expected of a Wayland compositor.
Many people are daily-driving niri, and are happy to help in our [Matrix channel].

Give it a try!
Follow the instructions on the [Getting Started](https://niri-wm.github.io/niri/Getting-Started.html) page.
Grab a desktop shell like [Dux Modular Shell] or [Noctalia] (or build a more traditional setup): niri by itself is not a complete desktop environment.
Also check out [awesome-niri], a list of niri-related links and projects.

Here are some points you may have questions about:

- **Multi-monitor**: yes, a core part of the design from the very start. Mixed DPI works.
- **Fractional scaling**: yes, plus all niri UI stays pixel-perfect.
- **NVIDIA**: seems to work fine.
- **Floating windows**: yes, starting from niri 25.01.
- **Input devices**: niri supports tablets, touchpads, and touchscreens.
  You can map the tablet to a specific monitor, or use [OpenTabletDriver].
  We have touchpad gestures, but no touchscreen gestures yet.
- **Wlr protocols**: yes, we have most of the important ones like layer-shell, gamma-control, screencopy.
  You can check on [wayland.app](https://wayland.app) at the bottom of each protocol's page.
- **Performance**: while I run niri on beefy machines, I try to stay conscious of performance.
  I've seen someone use it fine on an Eee PC 900 from 2008, of all things.
- **Xwayland**: [integrated](https://niri-wm.github.io/niri/Xwayland.html#using-xwayland-satellite) via xwayland-satellite starting from niri 25.08.

## Media

[niri: Making a Wayland compositor in Rust](https://youtu.be/Kmz8ODolnDg?list=PLRdS-n5seLRqrmWDQY4KDqtRMfIwU0U3T) · _December 2024_

My talk from the 2024 Moscow RustCon about niri, and how I do randomized property testing and profiling, and measure input latency.
The talk is in Russian, but I prepared full English subtitles that you can find in YouTube's subtitle language selector.

[An interview with Ivan, the developer behind Niri](https://www.trommelspeicher.de/podcast/special_the_developer_behind_niri) · _June 2025_

An interview by a German tech podcast Das Triumvirat (in English).
We talk about niri development and history, and my experience building and maintaining niri.

[A tour of the niri scrolling-tiling Wayland compositor](https://lwn.net/Articles/1025866/) · _July 2025_

An LWN article with a nice overview and introduction to niri.

[How to test a Wayland compositor?](https://youtu.be/w44fYK5z418?list=PLK4NE4dSsLlw) · *October 2026*

My talk about some testing techniques used in niri: property-based tests, snapshot tests, client-server tests.
The first half overlaps with my RustCon talk, the second half is new.
The talk is in Russian, but I prepared full English subtitles that you can find in YouTube's subtitle language selector.

## Contributing

If you'd like to help with niri, there are plenty of both coding- and non-coding-related ways to do so.
See [CONTRIBUTING.md](https://github.com/niri-wm/niri/blob/main/CONTRIBUTING.md) for an overview.

## Inspiration

Niri is heavily inspired by [PaperWM] which implements scrollable tiling on top of GNOME Shell.

One of the reasons that prompted me to try writing my own compositor is being able to properly separate the monitors.
Being a GNOME Shell extension, PaperWM has to work against Shell's global window coordinate space to prevent windows from overflowing.

## Tile Scrollably Elsewhere

Here are some other projects which implement a similar workflow:

- [PaperWM]: scrollable tiling on top of GNOME Shell.
- [karousel]: scrollable tiling on top of KDE.
- [scroll](https://github.com/dawsers/scroll) and [papersway]: scrollable tiling on top of sway/i3.
- [Hyprland](https://wiki.hypr.land/Configuring/Layouts/Scrolling-Layout/), [mango](https://mangowm.github.io/docs/wm/window-management/layouts#scroller-layout), [Umbriel](https://docs.noctalia.dev/umbriel/layout-scrolling/) have built-in scrolling layouts.
- [Paneru] and [PaperWM.spoon]: scrollable tiling on top of macOS.

## Contact

Our main communication channel is a Matrix chat, feel free to join and ask a question: https://matrix.to/#/#niri:matrix.org

We also have a community Discord server: https://discord.gg/vT8Sfjy7sx

[PaperWM]: https://github.com/paperwm/PaperWM
[waybar]: https://github.com/Alexays/Waybar
[fuzzel]: https://codeberg.org/dnkl/fuzzel
[awesome-niri]: https://github.com/niri-wm/awesome-niri
[karousel]: https://github.com/peterfajdiga/karousel
[papersway]: https://spwhitton.name/tech/code/papersway/
[Paneru]: https://github.com/karinushka/paneru
[PaperWM.spoon]: https://github.com/mogenson/PaperWM.spoon
[Matrix channel]: https://matrix.to/#/#niri:matrix.org
[OpenTabletDriver]: https://opentabletdriver.net/
[Dux Modular Shell]: https://duxlabs.dev/
[Noctalia]: https://noctalia.dev/
