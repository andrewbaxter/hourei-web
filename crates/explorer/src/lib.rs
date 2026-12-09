//! Entry point; pages live in `app.rs`.
mod app;
mod js;

use wasm_bindgen::prelude::*;

#[wasm_bindgen(start)]
pub fn start() {
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&JsValue::from_str(&info.to_string()));
    }));
    wasm_bindgen_futures::spawn_local(app::main());
}
