use std::sync::atomic::Ordering;
use std::sync::Arc;

use smithay::wayland::compositor::{with_states, SurfaceAttributes};

use super::client::SyncData;
use super::*;

#[test]
fn reap_superseded_frame_callbacks_on_unmapped_surface() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));

    let id = f.add_client();
    let surface = f.client(id).state.create_surface();

    let mut callbacks = Vec::new();
    for _ in 0..20 {
        let data = Arc::new(SyncData::default());
        let qh = f.client(id).state.qh.clone();
        let _cb = surface.frame(&qh, data.clone());
        surface.commit();
        callbacks.push(data);
    }
    f.roundtrip(id);

    // Before reaping, all 20 callbacks accumulated on the unmapped surface.
    assert_eq!(f.niri().live_surfaces.len(), 1);
    let pending_before = f
        .niri()
        .live_surfaces
        .iter()
        .next()
        .map(|s| {
            with_states(s, |states| {
                states
                    .cached_state
                    .get::<SurfaceAttributes>()
                    .current()
                    .frame_callbacks
                    .len()
            })
        })
        .unwrap();
    assert_eq!(pending_before, 20);

    // Fallback timer skips unmapped surfaces, but reaping drains superseded callbacks.
    f.niri().send_frame_callbacks_on_fallback_timer();
    f.niri().reap_superseded_frame_callbacks();
    f.roundtrip(id);

    for (i, cb) in callbacks[..19].iter().enumerate() {
        assert!(cb.done.load(Ordering::Relaxed), "callback {i} should be reaped");
    }
    assert!(
        !callbacks[19].done.load(Ordering::Relaxed),
        "newest callback should stay pending"
    );

    let pending_after = f
        .niri()
        .live_surfaces
        .iter()
        .next()
        .map(|s| {
            with_states(s, |states| {
                states
                    .cached_state
                    .get::<SurfaceAttributes>()
                    .current()
                    .frame_callbacks
                    .len()
            })
        })
        .unwrap();
    assert_eq!(pending_after, 1);
}

#[test]
fn reap_superseded_frame_callbacks_while_monitors_off() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));

    let id = f.add_client();
    let good = f.client(id).create_window();
    let good_surface = good.surface.clone();
    good.commit();
    f.roundtrip(id);
    let good = f.client(id).window(&good_surface);
    good.ack_last_and_commit();
    f.roundtrip(id);
    let good = f.client(id).window(&good_surface);
    good.set_size(100, 100);
    good.commit();

    let spammy = f.client(id).create_window();
    let spammy_surface = spammy.surface.clone();
    spammy.commit();
    f.roundtrip(id);
    let spammy = f.client(id).window(&spammy_surface);
    spammy.ack_last_and_commit();
    f.roundtrip(id);
    let spammy = f.client(id).window(&spammy_surface);
    spammy.set_size(100, 100);
    spammy.commit();
    f.roundtrip(id);

    // Power off monitors (DPMS off).
    let state = f.niri_state();
    state.niri.deactivate_monitors(&mut state.backend);
    assert!(!f.niri().monitors_active);

    // Well-behaved client queues 1 callback and waits.
    let qh = f.client(id).state.qh.clone();
    let good_cb = Arc::new(SyncData::default());
    let _cb = good_surface.frame(&qh, good_cb.clone());
    good_surface.commit();

    // Misbehaving client spams 15 callbacks without waiting for `done`.
    let mut spammy_cbs = Vec::new();
    for _ in 0..15 {
        let data = Arc::new(SyncData::default());
        let _cb = spammy_surface.frame(&qh, data.clone());
        spammy_surface.commit();
        spammy_cbs.push(data);
    }
    f.roundtrip(id);

    f.niri().send_frame_callbacks_on_fallback_timer();
    f.niri().reap_superseded_frame_callbacks();
    f.roundtrip(id);

    // Well-behaved client must stay asleep while monitors are off.
    assert!(
        !good_cb.done.load(Ordering::Relaxed),
        "single callback on DPMS-off monitor must not be fired"
    );

    // Misbehaving client gets its 14 superseded callbacks reaped, keeping the newest 1 pending.
    for (i, cb) in spammy_cbs[..14].iter().enumerate() {
        assert!(cb.done.load(Ordering::Relaxed), "spammy callback {i} should be reaped");
    }
    assert!(
        !spammy_cbs[14].done.load(Ordering::Relaxed),
        "newest spammy callback should stay pending"
    );
}

#[test]
fn reap_superseded_pending_frame_callbacks_without_commit() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));

    let id = f.add_client();
    let surface = f.client(id).state.create_surface();
    let qh = f.client(id).state.qh.clone();

    let mut callbacks = Vec::new();
    for _ in 0..10 {
        let data = Arc::new(SyncData::default());
        let _cb = surface.frame(&qh, data.clone());
        callbacks.push(data);
    }
    f.roundtrip(id);

    f.niri().reap_superseded_frame_callbacks();
    f.roundtrip(id);

    for (i, cb) in callbacks[..9].iter().enumerate() {
        assert!(cb.done.load(Ordering::Relaxed), "pending callback {i} should be reaped");
    }
    assert!(
        !callbacks[9].done.load(Ordering::Relaxed),
        "newest pending callback should stay pending"
    );
}

#[test]
fn destroyed_surface_removed_from_live_surfaces() {
    let mut f = Fixture::new();
    f.add_output(1, (1920, 1080));

    let id = f.add_client();
    let surface = f.client(id).state.create_surface();
    f.roundtrip(id);
    assert_eq!(f.niri().live_surfaces.len(), 1);

    surface.destroy();
    f.roundtrip(id);
    assert_eq!(f.niri().live_surfaces.len(), 0);
}
