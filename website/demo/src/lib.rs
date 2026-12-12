use slint::ComponentHandle;
use wasm_bindgen::prelude::*;

slint::include_modules!();

#[wasm_bindgen(start)]
pub fn start() {
    let ui = Dashboard::new().unwrap();
    ui.set_library_ready(true);
    ui.run().unwrap();
}
