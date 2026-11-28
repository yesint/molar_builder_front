#[cfg(target_arch = "wasm32")]
mod api;
#[cfg(target_arch = "wasm32")]
mod app;
mod model;
#[cfg(target_arch = "wasm32")]
mod viewer;
#[cfg(target_arch = "wasm32")]
fn main() {
    if leptos::prelude::window().location().pathname().as_deref() == Ok("/credits") {
        leptos::mount::mount_to_body(app::Credits);
    } else {
        leptos::mount::mount_to_body(app::Builder);
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn main() {}
