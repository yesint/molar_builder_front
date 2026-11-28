#[cfg(target_arch = "wasm32")]
mod api;
#[cfg(target_arch = "wasm32")]
mod app;
mod model;
#[cfg(target_arch = "wasm32")]
mod viewer;
#[cfg(target_arch = "wasm32")]
fn main() {
    use leptos::prelude::ElementChild;
    if app::finish_paypal_tab() {
        leptos::mount::mount_to_body(|| {
            leptos::view! {
                <main>
                    <p>"Return to your MolAR builder tab to finish checkout."</p>
                </main>
            }
        });
    } else {
        leptos::mount::mount_to_body(app::Builder);
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn main() {}
