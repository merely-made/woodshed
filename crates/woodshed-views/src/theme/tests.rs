use cambium::preferences::{Motion, Preferences};
use cambium::{AnyView, GenetCtx, GenetElement, el, text};
use cambium_genet_winit_host::Harness;
use taproot::Selector;

type Child = Box<dyn AnyView<(), (), GenetCtx, GenetElement>>;

const CONTROLS: [&str; 12] = [
    "t-btn",
    "chrome-btn",
    "side-item",
    "select-box",
    "select-option",
    "search-item",
    "prog-card",
    "pill",
    "lens",
    "film-card",
    "recipe-tile",
    "bar-chip",
];

fn page(_: &()) -> Child {
    let children: Vec<Child> = CONTROLS
        .iter()
        .map(|class| Box::new(el("div", text(*class)).attr("class", *class)) as Child)
        .collect();
    Box::new(el("div", children))
}

fn wants(motion: Motion) -> Preferences {
    Preferences {
        motion,
        ..Preferences::default()
    }
}

fn moving(motion: Motion) -> Vec<&'static str> {
    let transitions = format!(".{} {{ transition: color 120ms; }}", CONTROLS.join(", ."));
    let sheets = [&super::slate_stage_css(), super::LESS_MOTION_CSS, &transitions];
    let mut host = Harness::new(sheets.join("\n"), (), page as fn(&()) -> Child);
    host.set_system_preferences(wants(motion));
    host.layout_at(800.0, 2000.0);
    CONTROLS
        .into_iter()
        .filter(|class| {
            let selector = Selector::class(*class);
            let node = host.with_dom(|dom| taproot::matching_classes(dom, &selector)[0]);
            let durations = host.computed_value(node, "transition-duration").unwrap();
            durations.split(',').any(|it| {
                let number = it.trim().trim_end_matches(char::is_alphabetic);
                number.parse::<f32>().unwrap() > 0.0
            })
        })
        .collect()
}

#[test]
fn less_motion_stops_the_transition_of_every_control() {
    assert_eq!(moving(Motion::Full), CONTROLS);
    assert_eq!(moving(Motion::Reduced), Vec::<&str>::new());
}

#[test]
fn keyboard_highlight_moves_before_a_tuning_is_selected() {
    use cambium::SelectState;
    use cambium_genet_winit_host::{KeyPress, NamedKey};

    for mode in super::ThemeMode::ALL {
        let mut host = Harness::new(
            mode.css() + super::LESS_MOTION_CSS,
            SelectState::new(0),
            |state: &SelectState| cambium::select(state, &["Standard", "Drop D"]),
        );
        host.set_system_preferences(wants(Motion::Reduced));
        host.layout_at(400.0, 200.0);
        assert!(host.click_on(&Selector::class("select-box")));
        host.press_key(&KeyPress::named(NamedKey::ArrowDown));
        assert_eq!(host.state().selected, 0);
        assert_eq!(host.state().highlighted(), Some(1));
        let rows =
            host.with_dom(|dom| taproot::matching_classes(dom, &Selector::class("select-option")));
        let background = |i: usize| host.computed_value(rows[i], "background-color").unwrap();
        assert_ne!(background(0), background(1), "{mode:?}");
        host.press_key(&KeyPress::named(NamedKey::Escape));
        assert_eq!(host.state().selected, 0);
    }
}
