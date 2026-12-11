//! The text seam: which field has the caret. Shared by every Woodshed host.
//!
//! The host owns the caret, the selection overlay, IME, drag selection, and
//! visual (layout-aware) caret movement — but it cannot know where an
//! application keeps its text. This is woodshed's half of that seam: recognize
//! the focused `div[role=textbox]` by the class of its wrapper, and hand back borrows of
//! the matching [`TextInput`].

use cambium_rootstock::{FocusedTextSlot, Runner};
use layout_dom_api::{LayoutDom as _, LocalName, Namespace};

use crate::stage::{UiChild, UiState};

/// Woodshed's editable fields.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Search,
    CardRename,
    RelationshipLabel,
}

/// Which field the focused node is, if it is one.
/// Generic over the root closure, so the desktop and browser hosts share it.
pub fn focused_text<Logic>(
    runner: &Runner<UiState, Logic, UiChild>,
) -> Option<FocusedTextSlot<UiState>>
where
    Logic: FnMut(&UiState) -> UiChild,
{
    let node = runner.focus()?;
    {
        let key = {
            let dom = runner.dom();
            let dom = dom.borrow();
            let ns = Namespace::from("");
            let attr = LocalName::from("data-arrangement-field");
            dom.attribute(node, &ns, &attr)
                .or_else(|| dom.parent(node).and_then(|p| dom.attribute(p, &ns, &attr)))
                .map(str::to_owned)
        };
        if let Some(key) = key {
            let owner = runner.state().working_sets.active_id;
            runner.state().arrangement_editor.field(owner, &key)?;
            let key_mut = key.clone();
            return Some(FocusedTextSlot {
                node,
                get: Box::new(move |ui| {
                    ui.arrangement_editor.field(owner, &key).expect("mounted arrangement field")
                }),
                get_mut: Box::new(move |ui| {
                    ui.arrangement_editor.field_mut(owner, &key_mut).expect("mounted arrangement field")
                }),
            });
        }
    }
    // The Guitar section's drafts, keyed by their wrapper's attribute.
    let guitar_key = {
        let dom = runner.dom();
        let dom = dom.borrow();
        let ns = Namespace::from("");
        let attr = LocalName::from("data-ringdown-field");
        dom.attribute(node, &ns, &attr)
            .or_else(|| dom.parent(node).and_then(|p| dom.attribute(p, &ns, &attr)))
            .map(str::to_owned)
    };
    if let Some(key) = guitar_key {
        runner.state().guitar.view.text_field(&key)?;
        let key_mut = key.clone();
        return Some(FocusedTextSlot {
            node,
            get: Box::new(move |ui| {
                ui.guitar
                    .view
                    .text_field(&key)
                    .expect("mounted guitar field")
            }),
            get_mut: Box::new(move |ui| {
                ui.guitar
                    .view
                    .text_field_mut(&key_mut)
                    .expect("mounted guitar field")
            }),
        });
    }
    if runner.state().appearance.workshop_open {
        let dom = runner.dom();
        let dom = dom.borrow();
        if let Some(field) =
            dom.attribute(node, &Namespace::from(""), &LocalName::from("data-field"))
        {
            let field = field.to_string();
            runner.state().appearance.workshop.text_field(&field)?;
            let field_mut = field.clone();
            return Some(FocusedTextSlot {
                node,
                get: Box::new(move |ui| {
                    ui.appearance
                        .workshop
                        .text_field(&field)
                        .expect("mounted workshop field")
                }),
                get_mut: Box::new(move |ui| {
                    ui.appearance
                        .workshop
                        .text_field_mut(&field_mut)
                        .expect("mounted workshop field")
                }),
            });
        }
    }
    if let Some(field) = tabard_workshop::fonts::focused_font_field(&runner.dom(), node) {
        return Some(FocusedTextSlot {
            node,
            get: Box::new(move |ui| ui.appearance.font_editor.text_field(field)),
            get_mut: Box::new(move |ui| ui.appearance.font_editor.text_field_mut(field)),
        });
    }
    let field = {
        let dom = runner.dom();
        let dom = dom.borrow();
        // Cambium's single-line fields are `div[role=textbox]` since mere r44.
        let attr = |name: &str| dom.attribute(node, &Namespace::from(""), &LocalName::from(name));
        if attr("role") != Some("textbox") || attr("aria-multiline") == Some("true") {
            return None;
        }
        let parent = dom.parent(node)?;
        match dom.attribute(parent, &Namespace::from(""), &LocalName::from("class"))? {
            "search-wrap" => Field::Search,
            "card-rename" => Field::CardRename,
            "relationship-label" => Field::RelationshipLabel,
            _ => return None,
        }
    };
    Some(match field {
        Field::Search => FocusedTextSlot {
            node,
            get: Box::new(|ui: &UiState| &ui.search),
            get_mut: Box::new(|ui: &mut UiState| &mut ui.search),
        },
        Field::RelationshipLabel => FocusedTextSlot {
            node,
            get: Box::new(|ui: &UiState| &ui.relationship_label),
            get_mut: Box::new(|ui: &mut UiState| &mut ui.relationship_label),
        },
        Field::CardRename => FocusedTextSlot {
            node,
            get: Box::new(|ui: &UiState| &ui.card_rename),
            get_mut: Box::new(|ui: &mut UiState| &mut ui.card_rename),
        },
    })
}
