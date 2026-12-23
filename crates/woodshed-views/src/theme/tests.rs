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

fn moving(reduce_motion: bool) -> Vec<&'static str> {
    let transitions = format!(".{} {{ transition: color 120ms; }}", CONTROLS.join(", ."));
    let css = format!("{}\n{transitions}", super::slate_stage_css());
    let css = super::apply_accessibility(css, reduce_motion, 1.0);
    let mut host = Harness::new(css, (), page as fn(&()) -> Child);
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
fn reduce_motion_stops_the_transition_of_every_control() {
    assert_eq!(moving(false), CONTROLS);
    assert_eq!(moving(true), Vec::<&str>::new());
}
