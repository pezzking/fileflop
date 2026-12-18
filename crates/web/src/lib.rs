//! Fileflop's page: the screens, drawn with egui in the browser (WebAssembly). The files and
//! everything about them stay on the server; this asks it over `/api`. Outside the browser it is only
//! drawn to take pictures of it (`picture.rs`, the feature `picture`); without that feature there is
//! nothing here outside the browser.
#![cfg(any(target_arch = "wasm32", feature = "picture"))]

mod admin;
// Plan 052: every place has an address.
mod address;
mod app;
mod as_pdf;
mod brand;
mod charts;
mod collections;
mod columns;
mod compare;
mod comments;
mod editors;
mod fields;
mod find;
mod icons;
mod inside;
mod list_rows;
mod listcols;
// The page in five languages (plan 043).
pub mod lang;
mod markdown;
mod mdtools;
#[cfg(test)]
mod measure;
mod media;
mod net;
mod opens;
mod pad_paste;
mod pad_share;
mod pad_find;
mod pads;
mod pages;
mod pixels;
mod places;
mod room;
mod row_acts;
mod panel;
mod scene;
mod select;
// Plan 056: tables, trees, mail and archives shown in the viewer.
mod shaped;
mod side_rows;
mod starred;
mod syntax;
mod textedit;
#[cfg(not(target_arch = "wasm32"))]
pub mod picture;
mod theme;
mod tracked;
mod themes;
mod uploads;
mod view_mail;
mod view_table;
mod view_tree;
mod views;
mod widgets;

pub use fileflop_shared::{logo, model, stl};

#[cfg(target_arch = "wasm32")]
pub use in_the_browser::WebHandle;

#[cfg(target_arch = "wasm32")]
mod in_the_browser {
    use crate::app;
    use wasm_bindgen::prelude::*;

    /// What `start.js` holds on to: the running page.
    #[wasm_bindgen]
    pub struct WebHandle {
        runner: eframe::WebRunner,
    }

    #[wasm_bindgen]
    impl WebHandle {
        #[allow(clippy::new_without_default)]
        #[wasm_bindgen(constructor)]
        pub fn new() -> Self {
            Self { runner: eframe::WebRunner::new() }
        }

        /// Starts drawing into the canvas.
        pub async fn start(&self, canvas: web_sys::HtmlCanvasElement) -> Result<(), JsValue> {
            self.runner.start(canvas, eframe::WebOptions::default(), Box::new(|cc| Ok(Box::new(app::FileflopApp::new(&cc.egui_ctx))))).await
        }

        /// What went wrong, when the page stopped.
        pub fn panic_message(&self) -> Option<String> {
            self.runner.panic_summary().map(|s| s.message())
        }
    }
}
