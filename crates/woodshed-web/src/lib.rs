//! Woodshed in a browser.
//!
//! The views here are `woodshed-views`, the module the desktop binary draws:
//! the same `stage_root` over the same `UiState`, rendered by the same Cambium,
//! genet-layout and netrender onto a canvas instead of a window. The custom
//! paint leaves, the bundled faces, the text seam and the keyboard policy are
//! shared with the desktop host too. Nothing about the interface is
//! reimplemented in JavaScript.
//!
//! | | desktop | here |
//! |---|---|---|
//! | source | `cambium-genet-winit-host` | `cambium-genet-web-host` |
//! | entry | `run` owns the thread | `mount` returns, listeners keep it alive |
//! | state | `Shared::boot`: settings, MIDI, sealed store | a fresh `UiState` |
//!
//! Sound is `woodshed-playback`, the desktop's own audio backend, reaching Web
//! Audio through CPAL. See `audio`.
//!
//! ## What the browser build does not have yet
//!
//! The microphone (tuner, recording, latency calibration), MIDI and saving.
//! CPAL's Web Audio host has no input, Web MIDI is not behind the MIDI seam,
//! and muniment's IndexedDB backend is not behind the store. Until they land, a
//! session starts fresh on every load.
//!
//! ## Building it
//!
//! `scripts/build-web.sh` builds the `web-release` profile and runs wasm-bindgen. The
//! page needs a `<canvas>` sized by CSS; the host reads that box and sizes the
//! backing store to physical pixels itself.
#![cfg(target_arch = "wasm32")]

mod audio;

use std::cell::RefCell;
use std::rc::Rc;

use audio::WebAudio;
use cambium_genet_web_host::mount;
use cambium_rootstock::{CloseDisposition, HostFont, HostHooks, HostOptions, Init};
use wasm_bindgen::prelude::*;
use woodshed_views::appearance::appearance_stylesheet;
use woodshed_views::leaf_sync::{self, LeafSync};
use woodshed_views::stage::{UiChild, UiState, ViewportClass, stage_root};

/// The canvas this looks for when none is named.
const DEFAULT_CANVAS_ID: &str = "woodshed";

type Logic = fn(&UiState) -> UiChild;

/// Milliseconds since the epoch from the browser clock; `SystemTime` has no
/// source on `wasm32-unknown-unknown`.
fn browser_time_ms() -> Option<u64> {
    Some(js_sys::Date::now() as u64)
}

/// IBM Plex Sans, the face the CSS generics resolve to here.
const PLEX_SANS: &[u8] =
    include_bytes!("../../../assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf");

/// The bundled faces under their own names, plus a face for each CSS generic
/// the sheets name. A desktop resolves `sans-serif` from the system; a tab has
/// no system fonts, so without these bindings generic text has no glyphs.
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

/// What the hooks keep between frames.
#[derive(Default)]
struct WebShared {
    leaf_sync: LeafSync,
    sheet: String,
}

/// Mount Woodshed onto a canvas.
///
/// Returns once the application is up; the listeners and frame callback it
/// installed keep it running.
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
        // A tab has no frame to draw.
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
            leaf_sync::sync_all(&mut shared.leaf_sync, ctx.runner.state(), ctx.leaves);
            animating
        }),
        after_dispatch: Box::new(move |ctx| {
            ctx.runner.update(|ui| dispatch_audio.borrow_mut().push(ui));
            let sheet = appearance_stylesheet(ctx.runner.state());
            let mut shared = dispatch.borrow_mut();
            if sheet != shared.sheet {
                shared.sheet = sheet.clone();
                *ctx.set_sheet = Some(sheet);
            }
        }),
        after_frame: Box::new(|_ctx| {}),
        prepare_presentation: Box::new(|_, _| None),
        after_wake: Box::new(|_ctx| {}),
        // Nothing closes a tab from inside the application.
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
