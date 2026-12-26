#![cfg(target_arch = "wasm32")]

mod audio;

use std::cell::RefCell;
use std::rc::Rc;

use audio::WebAudio;
use cambium_genet_web_host::mount;
use cambium_rootstock::{AppCtx, CloseDisposition, HostFont, HostHooks, HostOptions, Init};
use wasm_bindgen::prelude::*;
use woodshed_views::appearance::{appearance_stylesheet, follow_preferences};
use woodshed_views::leaf_sync::{self, LeafSync};
use woodshed_views::stage::{UiChild, UiState, ViewportClass, stage_root};

const DEFAULT_CANVAS_ID: &str = "woodshed";

type Logic = fn(&UiState) -> UiChild;

fn browser_time_ms() -> Option<u64> {
    Some(js_sys::Date::now() as u64)
}

const PLEX_SANS: &[u8] =
    include_bytes!("../../../assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf");

fn browser_fonts() -> Vec<HostFont> {
    let [mono, _, _, _, serif, _] = woodshed_views::fonts::bundled_font_bytes();
    let named = woodshed_views::fonts::bundled_font_bytes()
        .into_iter()
        .map(|bytes| (None, bytes));
    let generics = [
        ("sans-serif", PLEX_SANS),
        ("system-ui", PLEX_SANS),
        ("monospace", mono),
        ("serif", serif),
    ]
    .into_iter()
    .map(|(family, bytes)| (Some(family.to_string()), bytes));
    named
        .chain(generics)
        .map(|(family, bytes)| HostFont {
            family,
            bytes: bytes.to_vec(),
        })
        .collect()
}

#[derive(Default)]
struct WebShared {
    leaf_sync: LeafSync,
    sheet: String,
}

impl WebShared {
    fn reskin(&mut self, ctx: &mut AppCtx<'_, UiState, Logic, UiChild>) {
        let sheet = appearance_stylesheet(ctx.runner.state());
        if sheet != self.sheet {
            self.sheet = sheet.clone();
            *ctx.set_sheet = Some(sheet);
        }
    }
}

#[wasm_bindgen]
pub async fn start(canvas_id: Option<String>) -> Result<(), JsValue> {
    console_error_panic_hook::set_once();

    let id = canvas_id.unwrap_or_else(|| DEFAULT_CANVAS_ID.to_string());
    let canvas = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id(&id))
        .ok_or_else(|| JsValue::from_str(&format!("no element with id {id:?}")))?
        .dyn_into::<web_sys::HtmlCanvasElement>()
        .map_err(|_| JsValue::from_str(&format!("element {id:?} is not a canvas")))?;

    let options = HostOptions {
        title: "Woodshed".into(),
        decorations: true,
        ..Default::default()
    };

    let shared = Rc::new(RefCell::new(WebShared::default()));
    let boot = shared.clone();
    let frame = shared.clone();
    let dispatch = shared.clone();
    let audio = Rc::new(RefCell::new(WebAudio::default()));
    let (boot_audio, frame_audio, dispatch_audio) = (audio.clone(), audio.clone(), audio);

    let hooks: HostHooks<UiState, Logic, UiChild> = HostHooks {
        frame: Box::new(move |ctx| {
            let (width, height) = ctx.logical_size;
            let resized = {
                let ui = ctx.runner.state();
                ui.viewport != ViewportClass::for_width(width)
                    || (ui.viewport_width - width).abs() >= 16.0
                    || (ui.viewport_h - height).abs() >= 16.0
            };
            let mut animating = false;
            ctx.runner.update(|ui| {
                if resized {
                    let _ = ui.set_viewport_width(width) | ui.set_viewport_height(height);
                }
                ui.now_ms = browser_time_ms();
                let sounding = frame_audio.borrow_mut().frame(ui);
                ui.sync_neck();
                ui.sync_card_rename();
                ui.sync_arrangement_scene();
                animating = ui.tick_overview_dynamics() | ui.tick_overview_atmosphere() | sounding;
            });
            let mut shared = frame.borrow_mut();
            if follow_preferences(ctx) {
                shared.reskin(ctx);
            }
            leaf_sync::sync_all(&mut shared.leaf_sync, ctx.runner.state(), ctx.leaves);
            animating
        }),
        after_dispatch: Box::new(move |ctx| {
            ctx.runner.update(|ui| dispatch_audio.borrow_mut().push(ui));
            follow_preferences(ctx);
            dispatch.borrow_mut().reskin(ctx);
        }),
        after_frame: Box::new(|_ctx| {}),
        prepare_presentation: Box::new(|_, _| None),
        after_wake: Box::new(|_ctx| {}),
        close_request: Box::new(|_ctx, _request| CloseDisposition::KeepVisible),
        focused_text: Box::new(woodshed_views::text_fields::focused_text),
        key_intercept: Box::new(woodshed_views::host_keys::policy),
    };

    mount(
        canvas,
        options,
        move |window, _commands, wake| {
            WebAudio::open_on_gesture(&boot_audio, wake);
            let mut ui = UiState::new();
            ui.enable_practice_clock();
            ui.event_clock = Some(browser_time_ms);
            let (w, h) = window.inner_size();
            let scale = window.scale_factor() as f32;
            ui.set_viewport_width(w as f32 / scale);
            ui.set_viewport_height(h as f32 / scale);
            let sheet = appearance_stylesheet(&ui);
            boot.borrow_mut().sheet = sheet.clone();
            Init {
                state: ui,
                logic: stage_root as Logic,
                sheet,
                fonts: browser_fonts(),
                images: Vec::new(),
            }
        },
        hooks,
    )
    .await
    .map_err(|e: String| JsValue::from_str(&e))?;

    Ok(())
}
