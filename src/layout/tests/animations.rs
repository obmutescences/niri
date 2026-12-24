use std::fmt::Write as _;

use approx::assert_abs_diff_eq;
use insta::assert_snapshot;
use niri_config::animations::{Curve, EasingParams, Kind};

use super::*;

fn format_tiles(layout: &Layout<TestWindow>) -> String {
    let mut buf = String::new();
    let ws = layout.active_workspace().unwrap();
    let mut tiles: Vec<_> = ws.tiles_with_render_positions().collect();

    // We sort by id since that gives us a consistent order (from first opened to last), but we
    // don't print the id since it's nondeterministic (the id is a global counter across all
    // running tests in the same binary).
    tiles.sort_by_key(|(tile, _, _)| tile.window().id());
    for (tile, pos, _visible) in tiles {
        let Size { w, h, .. } = tile.animated_tile_size();
        let Point { x, y, .. } = pos;
        writeln!(&mut buf, "{w:>3.0} × {h:>3.0} at x:{x:>3.0} y:{y:>3.0}").unwrap();
    }
    buf
}

fn make_options() -> Options {
    const LINEAR: Kind = Kind::Easing(EasingParams {
        duration_ms: 1000,
        curve: Curve::Linear,
    });

    let mut options = Options {
        layout: niri_config::Layout {
            gaps: 0.0,
            ..Default::default()
        },
        ..Options::default()
    };
    options.animations.window_resize.anim.kind = LINEAR;
    options.animations.window_movement.0.kind = LINEAR;

    options
}

#[test]
fn workspace_dip_independent_duration_is_honored() {
    let mut options = Options {
        layout: niri_config::Layout {
            gaps: 0.,
            workspace_dip: niri_config::WorkspaceDip {
                enabled: true,
                strength: 0.5,
                anim: Some(niri_config::Animation {
                    off: false,
                    kind: Kind::Easing(EasingParams {
                        duration_ms: 1000,
                        curve: Curve::Linear,
                    }),
                }),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Options::default()
    };
    // Keep the switch itself running for the whole test.
    options.animations.workspace_switch.0.kind = Kind::Easing(EasingParams {
        duration_ms: 5000,
        curve: Curve::Linear,
    });

    let ops = [
        Op::AddOutput(1),
        Op::AddWindow {
            params: TestWindowParams::new(1),
        },
        Op::MoveWindowToWorkspaceDown(false),
        Op::CompleteAnimations,
    ];
    let mut layout = check_ops_with_options(options, ops);

    let zoom_at = |layout: &Layout<TestWindow>| match &layout.monitor_set {
        MonitorSet::Normal { monitors, .. } => monitors[0].overview_zoom(),
        MonitorSet::NoOutputs { .. } => unreachable!(),
    };

    // Switch to the other workspace; both switch and dip start at t=0.
    layout.switch_workspace_down(true);

    {
        let mon = match &layout.monitor_set {
            MonitorSet::Normal { monitors, .. } => &monitors[0],
            MonitorSet::NoOutputs { .. } => unreachable!(),
        };
        assert!(mon.workspace_switch.is_some(), "switch must be animating");
    }

    // t=0: no dip yet.
    assert_abs_diff_eq!(zoom_at(&layout), 1., epsilon = 1e-6);

    // Total dip duration 1000 ms = 500 ms shrink + 500 ms expand (linear).
    // At t=250 ms shrink progress = 0.5 -> depth 0.5 -> zoom 0.75.
    advance_animations(&mut layout, 250);
    assert_abs_diff_eq!(zoom_at(&layout), 0.75, epsilon = 2e-2);

    // Advance to exactly the shrink end; the state machine flips to Expanding here.
    advance_animations(&mut layout, 750);

    // At t=1125 ms expand progress = 0.25 -> depth 0.75 -> zoom 0.625.
    advance_animations(&mut layout, 125);
    assert_abs_diff_eq!(zoom_at(&layout), 0.625, epsilon = 2e-2);
}

#[test]
fn workspace_dip_velocity_mode_tracks_and_settles_to_idle() {
    let mut options = Options {
        layout: niri_config::Layout {
            gaps: 0.,
            workspace_dip: niri_config::WorkspaceDip {
                enabled: true,
                mode: niri_config::WorkspaceDipMode::Velocity,
                strength: 0.2,
                cruise_hold: true,
                ..Default::default()
            },
            ..Default::default()
        },
        ..Options::default()
    };
    options.animations.workspace_switch.0.kind = Kind::Easing(EasingParams {
        duration_ms: 400,
        curve: Curve::EaseOutCubic,
    });

    let ops = [
        Op::AddOutput(1),
        Op::AddWindow {
            params: TestWindowParams::new(1),
        },
        Op::MoveWindowToWorkspaceDown(false),
        Op::CompleteAnimations,
    ];
    let mut layout = check_ops_with_options(options, ops);

    layout.switch_workspace_down(true);

    // Advance in 16ms frames while switching; zoom must dip visibly below 1.0.
    let mut min_zoom = 1.0f64;
    for _ in 0..25 {
        advance_animations(&mut layout, 16);
        let z = match &layout.monitor_set {
            MonitorSet::Normal { monitors, .. } => monitors[0].overview_zoom(),
            MonitorSet::NoOutputs { .. } => unreachable!(),
        };
        min_zoom = min_zoom.min(z);
    }
    assert!(
        min_zoom < 0.96,
        "expected velocity dip below 0.96, got {min_zoom}"
    );

    // Advance until fully settled; must reach exact 1.0 and 0-FPS idle.
    for _ in 0..120 {
        advance_animations(&mut layout, 16);
    }
    let mon = match &layout.monitor_set {
        MonitorSet::Normal { monitors, .. } => &monitors[0],
        MonitorSet::NoOutputs { .. } => unreachable!(),
    };
    assert_abs_diff_eq!(mon.overview_zoom(), 1.0, epsilon = 1e-3);
    assert!(
        !mon.are_animations_ongoing(),
        "velocity dip must settle to 0 FPS idle"
    );
}

#[test]
fn workspace_dip_velocity_mode_honors_duration_ms() {
    let run_settle_frames = |duration_ms: u32, with_spring: bool| -> usize {
        let mut options = Options {
            layout: niri_config::Layout {
                gaps: 0.,
                workspace_dip: niri_config::WorkspaceDip {
                    enabled: true,
                    mode: niri_config::WorkspaceDipMode::Velocity,
                    strength: 0.25,
                    anim: Some(niri_config::Animation {
                        off: false,
                        kind: if with_spring {
                            Kind::Spring(niri_config::animations::SpringParams {
                                damping_ratio: 0.85,
                                stiffness: 400,
                                epsilon: 0.0001,
                            })
                        } else {
                            Kind::Easing(EasingParams {
                                duration_ms,
                                curve: Curve::EaseOutCubic,
                            })
                        },
                    }),
                    duration_ms: if with_spring { Some(duration_ms) } else { None },
                    cruise_hold: false,
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Options::default()
        };
        options.animations.workspace_switch.0.kind = Kind::Easing(EasingParams {
            duration_ms: 150,
            curve: Curve::Linear,
        });

        let ops = [
            Op::AddOutput(1),
            Op::AddWindow {
                params: TestWindowParams::new(1),
            },
            Op::MoveWindowToWorkspaceDown(false),
            Op::CompleteAnimations,
        ];
        let mut layout = check_ops_with_options(options, ops);
        layout.switch_workspace_down(true);

        for frame in 1..=250 {
            advance_animations(&mut layout, 16);
            let mon = match &layout.monitor_set {
                MonitorSet::Normal { monitors, .. } => &monitors[0],
                MonitorSet::NoOutputs { .. } => unreachable!(),
            };
            if !mon.are_animations_ongoing() {
                return frame;
            }
        }
        250
    };

    let fast_easing = run_settle_frames(120, false);
    let slow_easing = run_settle_frames(900, false);
    assert!(
        fast_easing + 15 < slow_easing,
        "velocity mode must honor easing duration-ms (fast={fast_easing} frames, slow={slow_easing} frames)"
    );

    let fast_spring = run_settle_frames(120, true);
    let slow_spring = run_settle_frames(900, true);
    assert!(
        fast_spring + 15 < slow_spring,
        "velocity mode must honor spring duration-ms override (fast={fast_spring} frames, slow={slow_spring} frames)"
    );
}

#[test]
fn workspace_dip_guards_fullscreen_layer_until_complete() {
    let mut options = Options {
        layout: niri_config::Layout {
            gaps: 0.,
            workspace_dip: niri_config::WorkspaceDip {
                enabled: true,
                mode: niri_config::WorkspaceDipMode::Velocity,
                strength: 0.15,
                duration_ms: Some(900),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Options::default()
    };
    options.animations.workspace_switch.0.kind = Kind::Easing(EasingParams {
        duration_ms: 150,
        curve: Curve::Linear,
    });

    let ops = [
        Op::AddOutput(1),
        Op::AddWindow {
            params: TestWindowParams::new(1),
        },
        Op::MoveWindowToWorkspaceDown(false),
        Op::CompleteAnimations,
    ];
    let mut layout = check_ops_with_options(options, ops);
    layout.switch_workspace_down(true);

    // Advance in 16ms frames past switch completion (150ms): dip is still running -> monitor must
    // keep animating and guard fullscreen layer without blocking pointer focus transitions.
    for _ in 0..13 {
        advance_animations(&mut layout, 16);
    }
    let mon = match &layout.monitor_set {
        MonitorSet::Normal { monitors, .. } => &monitors[0],
        MonitorSet::NoOutputs { .. } => unreachable!(),
    };
    assert!(mon.workspace_switch.is_none());
    assert!(mon.are_animations_ongoing());
    assert!(!mon.are_transitions_ongoing());
    assert!(mon.fullscreen_window_above_top_layer().is_none());

    // Advance until velocity dip settles cleanly to 0-FPS idle.
    for _ in 0..120 {
        advance_animations(&mut layout, 16);
    }
    let mon = match &layout.monitor_set {
        MonitorSet::Normal { monitors, .. } => &monitors[0],
        MonitorSet::NoOutputs { .. } => unreachable!(),
    };
    assert!(!mon.are_animations_ongoing());
}

#[test]
fn workspace_dip_velocity_mode_no_double_dip_on_spring_overshoot() {
    let mut options = Options {
        layout: niri_config::Layout {
            gaps: 0.,
            workspace_dip: niri_config::WorkspaceDip {
                enabled: true,
                mode: niri_config::WorkspaceDipMode::Velocity,
                strength: 0.65,
                anim: Some(niri_config::Animation {
                    off: false,
                    kind: Kind::Easing(EasingParams {
                        duration_ms: 200,
                        curve: Curve::EaseOutCubic,
                    }),
                }),
                cruise_hold: true,
                peak_position: 0.5,
                ..Default::default()
            },
            ..Default::default()
        },
        ..Options::default()
    };
    // Underdamped workspace-switch spring matching user config (`damping-ratio=0.70 stiffness=650`).
    options.animations.workspace_switch.0.kind = Kind::Spring(niri_config::animations::SpringParams {
        damping_ratio: 0.70,
        stiffness: 650,
        epsilon: 0.0001,
    });

    let ops = [
        Op::AddOutput(1),
        Op::AddWindow {
            params: TestWindowParams::new(1),
        },
        Op::MoveWindowToWorkspaceDown(false),
        Op::CompleteAnimations,
    ];
    let mut layout = check_ops_with_options(options, ops);
    layout.switch_workspace_down(true);

    // Sample zoom every 16ms: after reaching its single deepest valley, zoom must rise
    // monotonically back to 1.0 without ever re-dipping during `workspace-switch`'s overshoot tail!
    let mut zooms = Vec::new();
    for _ in 0..40 {
        advance_animations(&mut layout, 16);
        let z = match &layout.monitor_set {
            MonitorSet::Normal { monitors, .. } => monitors[0].overview_zoom(),
            MonitorSet::NoOutputs { .. } => unreachable!(),
        };
        zooms.push(z);
    }

    let (min_idx, &min_zoom) = zooms
        .iter()
        .enumerate()
        .min_by(|a, b| a.1.total_cmp(b.1))
        .unwrap();
    assert!(min_zoom < 0.55, "expected deep dip, got {min_zoom}");
    for pair in zooms[min_idx..].windows(2) {
        assert!(
            pair[1] + 1e-4 >= pair[0],
            "velocity dip re-dipped during rebound tail: {} -> {} (all={zooms:?})",
            pair[0],
            pair[1]
        );
    }
    // By ~256ms (frame 16), dip should already be back near 1.0 while `workspace-switch` finishes
    // its elastic style rebound at full scale.
    assert!(
        zooms[16] > 0.96,
        "expected zoom back near 1.0 for final rebound tail, got {}",
        zooms[16]
    );
}

#[test]
fn workspace_3d_poses_all_five_styles_cleanly() {
    use crate::render_helpers::workspace_3d::compute_workspace_3d_pose;

    let cfg = niri_config::WorkspaceSwitch3D {
        enabled: true,
        style: niri_config::WorkspaceSwitch3DStyle::Cube,
        depth: 0.6,
        dim: 0.3,
        angle: 35.0,
        ..Default::default()
    };

    for style in [
        niri_config::WorkspaceSwitch3DStyle::Cube,
        niri_config::WorkspaceSwitch3DStyle::TiltSlide,
        niri_config::WorkspaceSwitch3DStyle::Fold,
        niri_config::WorkspaceSwitch3DStyle::Fan,
        niri_config::WorkspaceSwitch3DStyle::Swivel,
    ] {
        let mut c3d = cfg;
        c3d.style = style;
        let pose = compute_workspace_3d_pose(
            1,
            0.4,
            2.0,
            0.95,
            0.0,
            0.0,
            Size::from((1920., 1080.)),
            c3d,
            18.0,
            1.0,
        )
        .expect("visible workspace should have a 3D pose");
        assert!(pose.center_x.is_finite());
        assert!(pose.center_y.is_finite());
        assert!(pose.rotate_x.is_finite());
        assert!(pose.rotate_y.is_finite());
        assert!(pose.rotate_z.is_finite());
        assert!(pose.focal > 100.0);
    }

    // Fan: sweeps along a diagonal arc with non-zero Z-axis roll and 3D pitch/yaw.
    let fan_cfg = niri_config::WorkspaceSwitch3D {
        style: niri_config::WorkspaceSwitch3DStyle::Fan,
        ..cfg
    };
    let fan = compute_workspace_3d_pose(
        1,
        0.4,
        2.0,
        1.0,
        0.0,
        0.0,
        Size::from((1920., 1080.)),
        fan_cfg,
        18.0,
        1.0,
    )
    .unwrap();
    assert!(fan.rotate_z > 0.1);
    assert!(fan.center_x > 100.0);
    assert!(fan.center_y > 50.0);

    // Swivel: rotates around the vertical Y axis and shifts horizontally along the panoramic arc.
    let swivel_cfg = niri_config::WorkspaceSwitch3D {
        style: niri_config::WorkspaceSwitch3DStyle::Swivel,
        ..cfg
    };
    let sw = compute_workspace_3d_pose(
        1,
        0.4,
        2.0,
        1.0,
        0.0,
        0.0,
        Size::from((1920., 1080.)),
        swivel_cfg,
        18.0,
        1.0,
    )
    .unwrap();
    assert!(sw.center_x > 100.0);
    assert!(sw.rotate_y > 0.1);

    // Near rest / underdamped overshoot tail (e.g. render_idx = 1.046 switching 0 -> 1):
    // both outgoing WS 0 (diff = -1.046) and unvisited WS 2 (diff = +0.954) must be culled
    // completely (`None`) across all styles so no ghost shadows linger after landing!
    for style in [
        niri_config::WorkspaceSwitch3DStyle::Cube,
        niri_config::WorkspaceSwitch3DStyle::TiltSlide,
        niri_config::WorkspaceSwitch3DStyle::Fold,
        niri_config::WorkspaceSwitch3DStyle::Fan,
        niri_config::WorkspaceSwitch3DStyle::Swivel,
    ] {
        let c3d = niri_config::WorkspaceSwitch3D {
            style,
            fade: 1.0,
            dim: 1.0,
            ..cfg
        };
        assert!(
            compute_workspace_3d_pose(
                0,
                1.046,
                -0.5,
                1.0,
                0.0,
                0.0,
                Size::from((1920., 1080.)),
                c3d,
                0.0,
                1.0,
            )
            .is_none(),
            "outgoing workspace should be fully gone in overshoot tail for {style:?}"
        );
        assert!(
            compute_workspace_3d_pose(
                2,
                1.046,
                -0.5,
                1.0,
                0.0,
                0.0,
                Size::from((1920., 1080.)),
                c3d,
                0.0,
                1.0,
            )
            .is_none(),
            "unvisited neighbor should not peek in during overshoot for {style:?}"
        );
        assert!(
            compute_workspace_3d_pose(
                1,
                1.046,
                -0.5,
                1.0,
                0.0,
                0.0,
                Size::from((1920., 1080.)),
                c3d,
                0.0,
                1.0,
            )
            .is_some(),
            "active workspace must stay visible for {style:?}"
        );
    }
}

fn advance_animations(layout: &mut Layout<TestWindow>, msec: u64) {
    let now = layout.clock.now_unadjusted() + Duration::from_millis(msec);
    layout.clock.set_unadjusted(now);
    layout.advance_animations();
}

fn set_up_two_in_column() -> Layout<TestWindow> {
    let ops = [
        Op::AddOutput(1),
        Op::AddWindow {
            params: TestWindowParams::new(1),
        },
        Op::AddWindow {
            params: TestWindowParams::new(2),
        },
        Op::FocusColumnLeft,
        Op::ConsumeWindowIntoColumn,
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 100)),
        },
        Op::SetForcedSize {
            id: 2,
            size: Some(Size::new(200, 200)),
        },
        Op::Communicate(1),
        Op::Communicate(2),
        Op::CompleteAnimations,
    ];

    check_ops_with_options(make_options(), ops)
}

#[test]
fn height_resize_animates_next_y() {
    let mut layout = set_up_two_in_column();

    let ops = [
        // Issue a resize.
        Op::SetWindowHeight {
            id: None,
            change: SizeChange::AdjustFixed(-50),
        },
        // The top window shrinks in response, the bottom remains as is.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 50)),
        },
        Op::Communicate(1),
        Op::Communicate(2),
    ];
    check_ops_on_layout(&mut layout, ops);

    // No time had passed yet, so we're at the initial state.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:  0 y:100
    ");

    // Advance the time halfway.
    Op::AdvanceAnimations { msec_delta: 500 }.apply(&mut layout);

    // Top window is half-resized at 75 px tall, bottom window is at y=75 matching it.
    assert_snapshot!(format_tiles(&layout), @r"
    100 ×  75 at x:  0 y:  0
    200 × 200 at x:  0 y: 75
    ");

    // Advance the time to completion.
    Op::AdvanceAnimations { msec_delta: 500 }.apply(&mut layout);

    // Final state at 50 px.
    assert_snapshot!(format_tiles(&layout), @r"
    100 ×  50 at x:  0 y:  0
    200 × 200 at x:  0 y: 50
    ");
}

#[test]
fn clientside_height_change_doesnt_animate() {
    let mut layout = set_up_two_in_column();

    // The initial state.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:  0 y:100
    ");

    let ops = [
        // The top window shrinks by itself, without a niri-issued resize.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 50)),
        },
        // This does not start any animations.
        Op::Communicate(1),
        Op::Communicate(2),
    ];
    check_ops_on_layout(&mut layout, ops);

    // No time had passed yet, but we are at the final state right away.
    assert_snapshot!(format_tiles(&layout), @r"
    100 ×  50 at x:  0 y:  0
    200 × 200 at x:  0 y: 50
    ");
}

#[test]
fn height_resize_and_back() {
    let mut layout = set_up_two_in_column();

    // The initial state.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:  0 y:100
    ");

    let ops = [
        // Issue a resize.
        Op::SetWindowHeight {
            id: None,
            change: SizeChange::SetFixed(200),
        },
        // The top window grows in response, the bottom remains as is.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 200)),
        },
        // This starts the resize animation.
        Op::Communicate(1),
        Op::Communicate(2),
        // Advance the time halfway.
        Op::AdvanceAnimations { msec_delta: 500 },
    ];
    check_ops_on_layout(&mut layout, ops);

    // Top window is half-resized at 150 px tall, bottom window is at y=150 matching it.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 150 at x:  0 y:  0
    200 × 200 at x:  0 y:150
    ");

    let ops = [
        // Issue a resize back.
        Op::SetWindowHeight {
            id: None,
            change: SizeChange::SetFixed(100),
        },
        // The top window shrinks in response, the bottom remains as is.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 100)),
        },
        // This starts a new resize animation.
        Op::Communicate(1),
        Op::Communicate(2),
    ];
    check_ops_on_layout(&mut layout, ops);

    // No time had passed yet, and we expect no animation jumps, so this state matches the last.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 150 at x:  0 y:  0
    200 × 200 at x:  0 y:150
    ");

    // Advance the time halfway.
    Op::AdvanceAnimations { msec_delta: 500 }.apply(&mut layout);

    // Halfway through at 125px.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 125 at x:  0 y:  0
    200 × 200 at x:  0 y:125
    ");

    // Advance the time to completion.
    Op::AdvanceAnimations { msec_delta: 500 }.apply(&mut layout);

    // Final state back at 100px.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:  0 y:100
    ");
}

#[test]
fn height_resize_and_cancel() {
    let mut layout = set_up_two_in_column();

    // The initial state.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:  0 y:100
    ");

    let ops = [
        // Issue a resize.
        Op::SetWindowHeight {
            id: None,
            change: SizeChange::SetFixed(200),
        },
        // The top window grows in response, the bottom remains as is.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 200)),
        },
        // This starts the resize animation.
        Op::Communicate(1),
        Op::Communicate(2),
        // Advance the time slightly.
        Op::AdvanceAnimations { msec_delta: 50 },
    ];
    check_ops_on_layout(&mut layout, ops);

    // Top window is half-resized at 105 px tall, bottom window is at y=105 matching it.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 105 at x:  0 y:  0
    200 × 200 at x:  0 y:105
    ");

    let ops = [
        // Issue a resize back.
        Op::SetWindowHeight {
            id: None,
            change: SizeChange::SetFixed(100),
        },
        // The top window shrinks in response, the bottom remains as is.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 100)),
        },
        // This cancels the resize animation since the change of 5 px is less than the resize
        // animation threshold.
        Op::Communicate(1),
        Op::Communicate(2),
    ];
    check_ops_on_layout(&mut layout, ops);

    // Since the resize animation is cancelled, the height goes to the new value immediately. The Y
    // position doesn't jump, instead the animation is offset to preserve the current position.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:  0 y:105
    ");

    // Advance to the end of the move animation.
    Op::AdvanceAnimations { msec_delta: 950 }.apply(&mut layout);

    // Final state.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:  0 y:100
    ");
}

#[test]
fn height_resize_and_back_during_another_y_anim() {
    let ops = [
        Op::AddOutput(1),
        Op::AddWindow {
            params: TestWindowParams::new(1),
        },
        Op::AddWindow {
            params: TestWindowParams::new(2),
        },
        Op::FocusColumnLeft,
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 100)),
        },
        Op::SetForcedSize {
            id: 2,
            size: Some(Size::new(200, 200)),
        },
        Op::Communicate(1),
        Op::Communicate(2),
        Op::CompleteAnimations,
    ];
    let mut layout = check_ops_with_options(make_options(), ops);

    // The initial state.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:100 y:  0
    ");

    // Consume second window into column, starting the X/Y move anim down.
    Op::ConsumeWindowIntoColumn.apply(&mut layout);

    // No time had passed, so no change in coordinates yet.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:100 y:  0
    ");

    // Advance the time halfway.
    Op::AdvanceAnimations { msec_delta: 500 }.apply(&mut layout);

    // Second window halfway to the bottom.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x: 50 y: 50
    ");

    let ops = [
        // Issue a resize.
        Op::SetWindowHeight {
            id: None,
            change: SizeChange::SetFixed(200),
        },
        // The top window grows in response, the bottom remains as is.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 200)),
        },
        // This starts the resize animation.
        Op::Communicate(1),
        Op::Communicate(2),
    ];
    check_ops_on_layout(&mut layout, ops);

    // No time had passed, so no change in state yet.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x: 50 y: 50
    ");

    // Advance the time a bit.
    Op::AdvanceAnimations { msec_delta: 200 }.apply(&mut layout);

    // X changed by 20, but y changed by 30 since the Y movement from the resize compounds with the
    // Y movement from consume-into-column.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 120 at x:  0 y:  0
    200 × 200 at x: 30 y: 80
    ");

    let ops = [
        // Issue a resize back.
        Op::SetWindowHeight {
            id: None,
            change: SizeChange::SetFixed(100),
        },
        // The top window shrinks in response, the bottom remains as is.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 100)),
        },
        // This starts the resize animation.
        Op::Communicate(1),
        Op::Communicate(2),
    ];
    check_ops_on_layout(&mut layout, ops);

    // No time had passed, so no change in state yet.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 120 at x:  0 y:  0
    200 × 200 at x: 30 y: 80
    ");

    // Advance the time a bit. Both resize and consume movement are still ongoing.
    Op::AdvanceAnimations { msec_delta: 200 }.apply(&mut layout);

    assert_snapshot!(format_tiles(&layout), @r"
    100 × 116 at x:  0 y:  0
    200 × 200 at x: 10 y: 84
    ");

    // Advance the time to complete the consume movement.
    Op::AdvanceAnimations { msec_delta: 100 }.apply(&mut layout);

    // The Y position is still lower than the height since the window started the resize-induced Y
    // movement high up.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 114 at x:  0 y:  0
    200 × 200 at x:  0 y: 86
    ");

    // Advance the time to complete the resize.
    Op::AdvanceAnimations { msec_delta: 700 }.apply(&mut layout);

    // Final state.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:  0 y:100
    ");
}

#[test]
fn height_resize_and_cancel_during_another_y_anim() {
    let ops = [
        Op::AddOutput(1),
        Op::AddWindow {
            params: TestWindowParams::new(1),
        },
        Op::AddWindow {
            params: TestWindowParams::new(2),
        },
        Op::FocusColumnLeft,
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 100)),
        },
        Op::SetForcedSize {
            id: 2,
            size: Some(Size::new(200, 200)),
        },
        Op::Communicate(1),
        Op::Communicate(2),
        Op::CompleteAnimations,
    ];
    let mut layout = check_ops_with_options(make_options(), ops);

    // The initial state.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:100 y:  0
    ");

    // Consume second window into column, starting the X/Y move anim down.
    Op::ConsumeWindowIntoColumn.apply(&mut layout);

    // No time had passed, so no change in coordinates yet.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:100 y:  0
    ");

    // Advance the time halfway.
    Op::AdvanceAnimations { msec_delta: 500 }.apply(&mut layout);

    // Second window halfway to the bottom.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x: 50 y: 50
    ");

    let ops = [
        // Issue a resize.
        Op::SetWindowHeight {
            id: None,
            change: SizeChange::SetFixed(200),
        },
        // The top window grows in response, the bottom remains as is.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 200)),
        },
        // This starts the resize animation.
        Op::Communicate(1),
        Op::Communicate(2),
        // Advance the time slightly.
        Op::AdvanceAnimations { msec_delta: 50 },
    ];
    check_ops_on_layout(&mut layout, ops);

    // X changed by 5, but y changed by 8 since the Y movement from the resize compounds with the Y
    // movement from consume-into-column.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 105 at x:  0 y:  0
    200 × 200 at x: 45 y: 58
    ");

    let ops = [
        // Issue a resize back.
        Op::SetWindowHeight {
            id: None,
            change: SizeChange::SetFixed(100),
        },
        // The top window shrinks in response, the bottom remains as is.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 100)),
        },
        // This cancels the resize animation since the change of 5 px is less than the resize
        // animation threshold.
        Op::Communicate(1),
        Op::Communicate(2),
    ];
    check_ops_on_layout(&mut layout, ops);

    // Since the resize anim was cancelled, second window's Y anim is adjusted to preserve the
    // current position while targeting the new final position.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x: 45 y: 58
    ");

    // Advance the time to complete the consume movement.
    Op::AdvanceAnimations { msec_delta: 450 }.apply(&mut layout);

    // Since we don't cancel the resize-induced part of the anim (in fact the move Y anim isn't
    // split into parts, so there's no way to tell), it keeps going still.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:  0 y: 78
    ");

    // Advance the time to complete the resize-induced anim.
    Op::AdvanceAnimations { msec_delta: 550 }.apply(&mut layout);

    // Final state.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:  0 y:100
    ");
}

#[test]
fn height_resize_before_another_y_anim_then_back() {
    let ops = [
        Op::AddOutput(1),
        Op::AddWindow {
            params: TestWindowParams::new(1),
        },
        Op::AddWindow {
            params: TestWindowParams::new(2),
        },
        Op::FocusColumnLeft,
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 100)),
        },
        Op::SetForcedSize {
            id: 2,
            size: Some(Size::new(200, 200)),
        },
        Op::Communicate(1),
        Op::Communicate(2),
        Op::CompleteAnimations,
        // Issue a resize.
        Op::SetWindowHeight {
            id: None,
            change: SizeChange::SetFixed(200),
        },
        // The top window grows in response, the bottom remains as is.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 200)),
        },
        // This starts the resize animation.
        Op::Communicate(1),
        Op::Communicate(2),
        // Advance the time a bit.
        Op::AdvanceAnimations { msec_delta: 200 },
    ];
    let mut layout = check_ops_with_options(make_options(), ops);

    // The resize is in progress.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 120 at x:  0 y:  0
    200 × 200 at x:100 y:  0
    ");

    // Consume second window into column, starting the X/Y move anim down.
    Op::ConsumeWindowIntoColumn.apply(&mut layout);

    // No time had passed, so no change in coordinates yet.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 120 at x:  0 y:  0
    200 × 200 at x:100 y:  0
    ");

    // Advance the time halfway.
    Op::AdvanceAnimations { msec_delta: 600 }.apply(&mut layout);

    // Second window halfway to the bottom. Since consume happened after the start of the first
    // window's resize, the second window's Y is unaffected by it and is animating towards the
    // final position right away.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 180 at x:  0 y:  0
    200 × 200 at x: 40 y:120
    ");

    let ops = [
        // Issue a resize back.
        Op::SetWindowHeight {
            id: None,
            change: SizeChange::SetFixed(100),
        },
        // The top window shrinks in response, the bottom remains as is.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 100)),
        },
        // This starts the resize animation.
        Op::Communicate(1),
        Op::Communicate(2),
    ];
    check_ops_on_layout(&mut layout, ops);

    // No time had passed, so no change in state yet.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 180 at x:  0 y:  0
    200 × 200 at x: 40 y:120
    ");

    // Advance the time a bit. Both resize and consume movement are still ongoing.
    Op::AdvanceAnimations { msec_delta: 200 }.apply(&mut layout);

    assert_snapshot!(format_tiles(&layout), @r"
    100 × 164 at x:  0 y:  0
    200 × 200 at x: 20 y:116
    ");

    // Advance the time to complete the consume movement.
    Op::AdvanceAnimations { msec_delta: 200 }.apply(&mut layout);

    assert_snapshot!(format_tiles(&layout), @r"
    100 × 148 at x:  0 y:  0
    200 × 200 at x:  0 y:112
    ");

    // Advance the time to complete the resize.
    Op::AdvanceAnimations { msec_delta: 600 }.apply(&mut layout);

    // Final state.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:  0 y:100
    ");
}

#[test]
fn height_resize_before_another_y_anim_then_cancel() {
    let ops = [
        Op::AddOutput(1),
        Op::AddWindow {
            params: TestWindowParams::new(1),
        },
        Op::AddWindow {
            params: TestWindowParams::new(2),
        },
        Op::FocusColumnLeft,
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 100)),
        },
        Op::SetForcedSize {
            id: 2,
            size: Some(Size::new(200, 200)),
        },
        Op::Communicate(1),
        Op::Communicate(2),
        Op::CompleteAnimations,
        // Issue a resize.
        Op::SetWindowHeight {
            id: None,
            change: SizeChange::SetFixed(200),
        },
        // The top window grows in response, the bottom remains as is.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 200)),
        },
        // This starts the resize animation.
        Op::Communicate(1),
        Op::Communicate(2),
        // Advance the time a bit.
        Op::AdvanceAnimations { msec_delta: 20 },
    ];
    let mut layout = check_ops_with_options(make_options(), ops);

    // The resize is in progress.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 102 at x:  0 y:  0
    200 × 200 at x:100 y:  0
    ");

    // Consume second window into column, starting the X/Y move anim down.
    Op::ConsumeWindowIntoColumn.apply(&mut layout);

    // No time had passed, so no change in coordinates yet.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 102 at x:  0 y:  0
    200 × 200 at x:100 y:  0
    ");

    // Advance the time a little.
    Op::AdvanceAnimations { msec_delta: 20 }.apply(&mut layout);

    // Second window on its way to the bottom.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 104 at x:  0 y:  0
    200 × 200 at x: 98 y:  4
    ");

    let ops = [
        // Issue a resize back.
        Op::SetWindowHeight {
            id: None,
            change: SizeChange::SetFixed(100),
        },
        // The top window shrinks in response, the bottom remains as is.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 100)),
        },
        // This cancels the resize animation since the change of 4 px is less than the resize
        // animation threshold.
        Op::Communicate(1),
        Op::Communicate(2),
    ];
    check_ops_on_layout(&mut layout, ops);

    // The second window's trajectory readjusts to the new final position at 100 px, without jumps.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x: 98 y:  4
    ");

    // Advance the time to complete the consume movement.
    Op::AdvanceAnimations { msec_delta: 980 }.apply(&mut layout);

    // Final state.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:  0 y:100
    ");
}

#[test]
fn clientside_height_change_during_another_y_anim() {
    let ops = [
        Op::AddOutput(1),
        Op::AddWindow {
            params: TestWindowParams::new(1),
        },
        Op::AddWindow {
            params: TestWindowParams::new(2),
        },
        Op::FocusColumnLeft,
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 100)),
        },
        Op::SetForcedSize {
            id: 2,
            size: Some(Size::new(200, 200)),
        },
        Op::Communicate(1),
        Op::Communicate(2),
        Op::CompleteAnimations,
        Op::ConsumeWindowIntoColumn,
        // Clear the animate next configure flag.
        Op::Communicate(1),
        Op::Communicate(2),
        // Advance the time a bit.
        Op::AdvanceAnimations { msec_delta: 200 },
    ];
    let mut layout = check_ops_with_options(make_options(), ops);

    // Second window on its way to the bottom.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x: 80 y: 20
    ");

    let ops = [
        // The top window suddenly grows.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 200)),
        },
        Op::Communicate(1),
        Op::Communicate(2),
    ];
    check_ops_on_layout(&mut layout, ops);

    // The second window's trajectory readjusts to the new final position at 200 px, without jumps.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 200 at x:  0 y:  0
    200 × 200 at x: 80 y: 20
    ");

    // Advance the time to complete the consume movement.
    Op::AdvanceAnimations { msec_delta: 800 }.apply(&mut layout);

    // Final state.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 200 at x:  0 y:  0
    200 × 200 at x:  0 y:200
    ");
}

#[test]
fn height_resize_cancel_with_stationary_second_window() {
    let ops = [
        Op::AddOutput(1),
        Op::AddWindow {
            params: TestWindowParams::new(1),
        },
        Op::AddWindow {
            params: TestWindowParams::new(2),
        },
        Op::FocusColumnLeft,
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 100)),
        },
        Op::SetForcedSize {
            id: 2,
            size: Some(Size::new(200, 200)),
        },
        Op::Communicate(1),
        Op::Communicate(2),
        Op::CompleteAnimations,
        // Issue a resize.
        Op::SetWindowHeight {
            id: None,
            change: SizeChange::SetFixed(200),
        },
        // The top window grows in response, the bottom remains as is.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 200)),
        },
        // This starts the resize animation.
        Op::Communicate(1),
        Op::Communicate(2),
        // Advance the time a bit.
        Op::AdvanceAnimations { msec_delta: 20 },
    ];
    let mut options = make_options();
    // Window movement will happen instantly.
    options.animations.window_movement.0.off = true;
    let mut layout = check_ops_with_options(options, ops);

    // The resize is in progress.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 102 at x:  0 y:  0
    200 × 200 at x:100 y:  0
    ");

    // Consume second window into column, starting the X/Y move anim down.
    Op::ConsumeWindowIntoColumn.apply(&mut layout);

    // No time had passed, so no change in coordinates yet.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 102 at x:  0 y:  0
    200 × 200 at x:100 y:  0
    ");

    // Advance the time a little.
    Op::AdvanceAnimations { msec_delta: 20 }.apply(&mut layout);

    // The window movement anim is off, so the second window is already at the bottom. Since
    // consume started after the resize, the second window is unaffected by the resize-induced Y
    // movement, and sits at the final position at 200 px.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 104 at x:  0 y:  0
    200 × 200 at x:  0 y:200
    ");

    let ops = [
        // Issue a resize back.
        Op::SetWindowHeight {
            id: None,
            change: SizeChange::SetFixed(100),
        },
        // The top window shrinks in response, the bottom remains as is.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 100)),
        },
        // This cancels the resize animation since the change of 4 px is less than the resize
        // animation threshold.
        Op::Communicate(1),
        Op::Communicate(2),
    ];
    check_ops_on_layout(&mut layout, ops);

    // This causes the second window to jump down, which is correct because it hadn't been in an
    // animation, and as far as it's concerned, this is the same case as a window just deciding to
    // do a clientside resize on its own, which is not animated.
    //
    // Since the resize is also cancelled, this is the final state.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:  0 y:100
    ");
}

#[test]
fn width_resize_and_cancel() {
    let ops = [
        Op::AddOutput(1),
        Op::AddWindow {
            params: TestWindowParams::new(1),
        },
        Op::AddWindow {
            params: TestWindowParams::new(2),
        },
        Op::FocusColumnLeft,
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 100)),
        },
        Op::SetForcedSize {
            id: 2,
            size: Some(Size::new(200, 200)),
        },
        Op::Communicate(1),
        Op::Communicate(2),
        Op::CompleteAnimations,
    ];
    let mut layout = check_ops_with_options(make_options(), ops);

    // The initial state.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:100 y:  0
    ");

    let ops = [
        // Issue a resize.
        Op::SetWindowWidth {
            id: None,
            change: SizeChange::SetFixed(200),
        },
        // The left window grows in response.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(200, 100)),
        },
        // This starts the resize animation.
        Op::Communicate(1),
        Op::Communicate(2),
        // Advance the time slightly.
        Op::AdvanceAnimations { msec_delta: 50 },
    ];
    check_ops_on_layout(&mut layout, ops);

    // Left window is half-resized at 105 px wide, right window is at x=105 matching it.
    assert_snapshot!(format_tiles(&layout), @r"
    105 × 100 at x:  0 y:  0
    200 × 200 at x:105 y:  0
    ");

    let ops = [
        // Issue a resize back.
        Op::SetWindowWidth {
            id: None,
            change: SizeChange::SetFixed(100),
        },
        // The top window shrinks in response.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 100)),
        },
        // This cancels the resize animation since the change of 5 px is less than the resize
        // animation threshold.
        Op::Communicate(1),
        Op::Communicate(2),
    ];
    check_ops_on_layout(&mut layout, ops);

    // Since the resize animation is cancelled, the width goes to the new value immediately. The X
    // position doesn't jump, instead the animation is restarted to preserve the current position.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:105 y:  0
    ");

    // Advance to the end of the move animation.
    Op::AdvanceAnimations { msec_delta: 1000 }.apply(&mut layout);

    // Final state.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:100 y:  0
    ");
}

#[test]
fn width_resize_and_cancel_of_column_to_the_left() {
    let ops = [
        Op::AddOutput(1),
        Op::AddWindow {
            params: TestWindowParams::new(1),
        },
        Op::AddWindow {
            params: TestWindowParams::new(2),
        },
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 100)),
        },
        Op::SetForcedSize {
            id: 2,
            size: Some(Size::new(200, 200)),
        },
        Op::Communicate(1),
        Op::Communicate(2),
        Op::CompleteAnimations,
    ];
    let mut layout = check_ops_with_options(make_options(), ops);

    // The initial state.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:100 y:  0
    ");

    let ops = [
        // Issue a resize.
        Op::SetWindowWidth {
            id: Some(1),
            change: SizeChange::SetFixed(200),
        },
        // The left window grows in response.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(200, 100)),
        },
        // This starts the resize animation.
        Op::Communicate(1),
        Op::Communicate(2),
        // Advance the time slightly.
        Op::AdvanceAnimations { msec_delta: 50 },
    ];
    check_ops_on_layout(&mut layout, ops);

    // Left window is half-resized at 105 px wide, it's at x=-5 matching the right edge position.
    assert_snapshot!(format_tiles(&layout), @r"
    105 × 100 at x: -5 y:  0
    200 × 200 at x:100 y:  0
    ");

    let ops = [
        // Issue a resize back.
        Op::SetWindowWidth {
            id: Some(1),
            change: SizeChange::SetFixed(100),
        },
        // The top window shrinks in response.
        Op::SetForcedSize {
            id: 1,
            size: Some(Size::new(100, 100)),
        },
        // This cancels the resize animation since the change of 5 px is less than the resize
        // animation threshold.
        Op::Communicate(1),
        Op::Communicate(2),
    ];
    check_ops_on_layout(&mut layout, ops);

    // Since the resize animation is cancelled, the width goes to the new value immediately. The X
    // position doesn't jump, instead the animation is restarted to preserve the current position.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x: -5 y:  0
    200 × 200 at x:100 y:  0
    ");

    // Advance to the end of the move animation.
    Op::AdvanceAnimations { msec_delta: 1000 }.apply(&mut layout);

    // Final state.
    assert_snapshot!(format_tiles(&layout), @r"
    100 × 100 at x:  0 y:  0
    200 × 200 at x:100 y:  0
    ");
}

fn format_monitor_tiles(layout: &Layout<TestWindow>) -> String {
    let mut buf = String::new();
    let mon = layout.active_monitor_ref().unwrap();
    let mut tiles = Vec::new();
    // Don't cull, like the rendering of windows moving between workspaces.
    for (idx, (ws, geo)) in mon.workspaces_with_render_geo_cull(false).enumerate() {
        for (tile, pos, _visible) in ws.tiles_with_render_positions() {
            tiles.push((*tile.window().id(), idx, geo.loc + pos));
        }
    }

    tiles.sort_by_key(|(id, _, _)| *id);
    for (id, ws_idx, pos) in tiles {
        let Point { x, y, .. } = pos;
        writeln!(&mut buf, "{id} on ws{ws_idx} at x:{x:>4.0} y:{y:>4.0}").unwrap();
    }
    buf
}

// Leaves workspaces [[1, 2], [3], []] with window 2 focused.
fn set_up_for_new_workspace() -> Layout<TestWindow> {
    const LINEAR: Kind = Kind::Easing(EasingParams {
        duration_ms: 1000,
        curve: Curve::Linear,
    });

    let mut options = make_options();
    options.animations.workspace_switch.0.kind = LINEAR;

    let ops = [
        Op::AddOutput(1),
        Op::AddWindow {
            params: TestWindowParams::new(1),
        },
        Op::AddWindow {
            params: TestWindowParams::new(3),
        },
        Op::MoveWindowToWorkspaceDown(false),
        Op::AddWindow {
            params: TestWindowParams::new(2),
        },
        Op::Communicate(1),
        Op::Communicate(2),
        Op::Communicate(3),
        Op::CompleteAnimations,
    ];

    check_ops_with_options(options, ops)
}

#[test]
fn move_window_to_new_workspace_below_follows_view() {
    // The view slides down to the new workspace together with the window, so the window stays at
    // the same y on screen.
    let mut layout = set_up_for_new_workspace();
    assert_snapshot!(format_monitor_tiles(&layout), @r"
    1 on ws0 at x:-540 y:   0
    2 on ws0 at x: 100 y:   0
    3 on ws1 at x:   0 y: 792
    ");

    Op::MoveWindowToNewWorkspace {
        ws_name: None,
        ws_idx: None,
        below: true,
        focus: true,
    }
    .apply(&mut layout);
    assert_snapshot!(format_monitor_tiles(&layout), @r"
    1 on ws0 at x:-540 y:   0
    2 on ws1 at x: 100 y:   0
    3 on ws2 at x:   0 y:1584
    ");

    Op::AdvanceAnimations { msec_delta: 500 }.apply(&mut layout);
    assert_snapshot!(format_monitor_tiles(&layout), @r"
    1 on ws0 at x:   0 y:-396
    2 on ws1 at x:  50 y:   0
    3 on ws2 at x:   0 y:1188
    ");

    Op::AdvanceAnimations { msec_delta: 500 }.apply(&mut layout);
    assert_snapshot!(format_monitor_tiles(&layout), @r"
    1 on ws0 at x:   0 y:-792
    2 on ws1 at x:   0 y:   0
    3 on ws2 at x:   0 y: 792
    ");
}

#[test]
fn move_window_to_new_workspace_above_follows_view() {
    // The view slides up to the new workspace together with the window, so the window stays at
    // the same y on screen.
    let mut layout = set_up_for_new_workspace();

    Op::MoveWindowToNewWorkspace {
        ws_name: None,
        ws_idx: None,
        below: false,
        focus: true,
    }
    .apply(&mut layout);
    assert_snapshot!(format_monitor_tiles(&layout), @r"
    1 on ws1 at x:-540 y:   0
    2 on ws0 at x: 100 y:   0
    3 on ws2 at x:   0 y: 792
    ");

    Op::AdvanceAnimations { msec_delta: 500 }.apply(&mut layout);
    assert_snapshot!(format_monitor_tiles(&layout), @r"
    1 on ws1 at x:   0 y: 396
    2 on ws0 at x:  50 y:   0
    3 on ws2 at x:   0 y:1188
    ");

    Op::AdvanceAnimations { msec_delta: 500 }.apply(&mut layout);
    assert_snapshot!(format_monitor_tiles(&layout), @r"
    1 on ws1 at x:   0 y: 792
    2 on ws0 at x:   0 y:   0
    3 on ws2 at x:   0 y:1584
    ");
}

#[test]
fn move_window_to_new_workspace_below_without_focus() {
    // The view stays, and the window slides down into the new workspace.
    let mut layout = set_up_for_new_workspace();

    Op::MoveWindowToNewWorkspace {
        ws_name: None,
        ws_idx: None,
        below: true,
        focus: false,
    }
    .apply(&mut layout);
    assert_snapshot!(format_monitor_tiles(&layout), @r"
    1 on ws0 at x:-540 y:   0
    2 on ws1 at x: 100 y:   0
    3 on ws2 at x:   0 y:1584
    ");

    Op::AdvanceAnimations { msec_delta: 500 }.apply(&mut layout);
    assert_snapshot!(format_monitor_tiles(&layout), @r"
    1 on ws0 at x:   0 y:   0
    2 on ws1 at x:  50 y: 396
    3 on ws2 at x:   0 y:1584
    ");

    Op::AdvanceAnimations { msec_delta: 500 }.apply(&mut layout);
    assert_snapshot!(format_monitor_tiles(&layout), @r"
    1 on ws0 at x:   0 y:   0
    2 on ws1 at x:   0 y: 792
    3 on ws2 at x:   0 y:1584
    ");
}

#[test]
fn unfocused_first_column_skips_view_anim() {
    let mut options = make_options();
    options.layout.center_focused_column = CenterFocusedColumn::Always;
    let mut layout = check_ops_with_options(options, [Op::AddOutput(1)]);

    layout.add_window(
        TestWindow::new(TestWindowParams::new(1)),
        AddWindowTarget::Auto,
        None,
        None,
        false,
        false,
        ActivateWindow::No, // activate=false
    );

    // x should not be 0.
    assert_snapshot!(format_monitor_tiles(&layout), @"1 on ws0 at x: 590 y:   0");
}
