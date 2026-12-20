use cambium::el;
use cambium_genet_winit_host::{FocusedTextSlot, Runner};
use layout_dom_api::{LayoutDom as _, LocalName, Namespace};

use crate::app::AppState;

pub type Child = ringdown_views::Child<AppState>;
pub type Logic = fn(&AppState) -> Child;

pub fn sheet() -> String {
    format!(
        "html, body {{ margin: 0; background-color: #17130e; }}\n\
         .rd-app {{ display: flex; flex-direction: column; min-height: 100%; }}\n{}",
        ringdown_views::theme::sheet()
    )
}

pub fn root(state: &AppState) -> Child {
    Box::new(
        el(
            "div",
            ringdown_views::surface(
                &state.snapshot,
                &state.view,
                |state: &mut AppState| &mut state.view,
                |state: &mut AppState, command| state.send(command),
            ),
        )
        .attr("class", "rd-app"),
    )
}

pub fn focused_text(runner: &Runner<AppState, Logic, Child>) -> Option<FocusedTextSlot<AppState>> {
    let node = runner.focus()?;
    let key = {
        let dom = runner.dom();
        let dom = dom.borrow();
        let ns = Namespace::from("");
        let attr = LocalName::from("data-ringdown-field");
        dom.attribute(node, &ns, &attr)
            .or_else(|| dom.parent(node).and_then(|p| dom.attribute(p, &ns, &attr)))
            .map(str::to_owned)
    }?;
    runner.state().view.text_field(&key)?;
    let key_mut = key.clone();
    Some(FocusedTextSlot {
        node,
        get: Box::new(move |state| state.view.text_field(&key).expect("mounted field")),
        get_mut: Box::new(move |state| state.view.text_field_mut(&key_mut).expect("mounted field")),
    })
}
