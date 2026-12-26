// The desktop harness stays in the port. The application has no window dependency.
use cambium::{el, text};
use cambium_genet_winit_host::{Harness, HostHooks, Init, inert_hooks};
use hocket_app::{HocketApp, RecorderLeaves, RecorderMount, Services, Update};
use hocket_views::{Child, leaves::WaveformLeaf};
use taproot::Selector;

struct Pair {
    left: HocketApp,
    right: HocketApp,
}

fn root(state: &Pair) -> Child<Pair> {
    Box::new(
        el(
            "div",
            (
                el("div", text("host")).attr("class", "app top body rail peer chip transport"),
                hocket_app::surface(&state.left, |s: &mut Pair| &mut s.left),
                hocket_app::surface(&state.right, |s: &mut Pair| &mut s.right),
            ),
        )
        .attr("class", "container"),
    )
}

fn project(id: u64, track: hocket_model::TrackId, sample: f32, mix_export: bool) -> HocketApp {
    let mut app = HocketApp::new(
        RecorderMount::new(id),
        Services {
            mix_export,
            ..Services::files()
        },
    );
    app.recorder.session.tracks[0].id = track;
    app.recorder
        .append_imported_audio(track, &[sample; 4096], 48_000, 0)
        .unwrap();
    app
}

#[test]
fn two_apps_in_one_window_route_actions_replies_waveforms_and_colors_by_mount() {
    // Distinct sessions can share track ids after a project is copied.
    let track = hocket_model::TrackId::new();
    let left = project(31, track, 0.5, true);
    let right = project(32, track, -0.25, false);
    assert_ne!(left.project_scope().session, right.project_scope().session);
    let mut left_leaves = RecorderLeaves::new(left.mount());
    let mut right_leaves = RecorderLeaves::new(right.mount());
    let mut hooks: HostHooks<Pair, fn(&Pair) -> Child<Pair>, Child<Pair>> = inert_hooks();
    hooks.frame = Box::new(move |ctx| {
        let pair = ctx.runner.state();
        left_leaves.reconcile(ctx.leaves, &pair.left.recorder);
        right_leaves.reconcile(ctx.leaves, &pair.right.recorder);
        let a = pair
            .left
            .mount()
            .wave_key(pair.left.recorder.session.tracks[0].id);
        let b = pair
            .right
            .mount()
            .wave_key(pair.right.recorder.session.tracks[0].id);
        assert_ne!(a, b);
        assert!(ctx.leaves.get_mut_as::<WaveformLeaf>(&a).is_some());
        assert!(ctx.leaves.get_mut_as::<WaveformLeaf>(&b).is_some());
        left_leaves.unmount(ctx.leaves);
        assert!(ctx.leaves.get_mut_as::<WaveformLeaf>(&a).is_none());
        assert!(ctx.leaves.get_mut_as::<WaveformLeaf>(&b).is_some());
        left_leaves.reconcile(ctx.leaves, &pair.left.recorder);
        true
    });
    let sheet = format!(
        "{}\n{}",
        hocket_app::theme::sheet(),
        r#"
        .container { display:flex; width:100%; height:100%; }
        .app { width:72px; background-color:#102030; }
        .hocket-app { flex:1; width:auto; }
        .hocket-mount-31 { --record:#ff4400; --ground:#241302; }
        .hocket-mount-32 { --record:#0088ff; --ground:#021324; }
    "#
    );
    let mut host = Harness::with_hooks(
        Init {
            state: Pair { left, right },
            sheet,
            logic: root as fn(&Pair) -> Child<Pair>,
            fonts: vec![],
            images: vec![],
        },
        hooks,
    );
    host.layout_at(2050.0, 800.0);
    assert!(host.prepare_frame());
    host.relayout();
    let nodes =
        |class| host.with_dom(|dom| taproot::matching_classes(dom, &Selector::class(class)));
    assert_eq!(nodes("hocket-export-length").len(), 1);
    assert!(nodes("hocket-pack-panel").is_empty());
    assert!(nodes("hocket-rail").is_empty());
    let apps = nodes("hocket-app");
    let dots = nodes("hocket-recorder-record-core");
    assert_eq!(apps.len(), 2);
    assert_eq!(dots.len(), 2);
    for pair in [apps, dots] {
        let colors = pair
            .iter()
            .map(|node| host.computed_value(*node, "background-color").unwrap())
            .collect::<Vec<_>>();
        assert_ne!(colors[0], colors[1], "{colors:?}");
    }
    for class in ["app", "top", "body", "rail", "peer", "chip", "transport"] {
        assert_eq!(nodes(class).len(), 1, "host class {class}");
    }
    assert!(host.click_on(
        &Selector::role("button").with_attr("aria-label", "Export a selected number of bars")
    ));
    assert!(host.state().left.export_uses_bars());
    assert!(!host.state().right.export_uses_bars());
    let saves = host.with_dom(|dom| {
        taproot::matching_with_projection(
            dom,
            &Selector::role("button").with_attr("aria-label", "Save project"),
            &host.a11y_projection(),
        )
    });
    assert_eq!(saves.len(), 2);
    let mut centers = saves
        .into_iter()
        .map(|node| {
            let (x, y, w, h) = host.painted_rect(node).unwrap();
            (x + w / 2., y + h / 2.)
        })
        .collect::<Vec<_>>();
    centers.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (x, y) in centers {
        host.click_at(x, y);
    }
    host.update(|state| {
        let left = state.left.drain_requests().next().unwrap();
        let right = state.right.drain_requests().next().unwrap();
        assert!(
            !state
                .right
                .apply(left.ticket.reply(Update::Failed("wrong guest".into())))
        );
        assert!(state.right.is_project_io_active());
        for (app, ticket, name) in [
            (&mut state.right, right.ticket, "right"),
            (&mut state.left, left.ticket, "left"),
        ] {
            let saved_head = app.recorder.history.head;
            assert!(app.apply(ticket.reply(Update::Saved {
                path: format!("{name}.hock").into(),
                saved_head,
                incomplete: false
            })));
        }
    });
    assert_eq!(host.state().left.project_label(), "left");
    assert_eq!(host.state().right.project_label(), "right");
}
