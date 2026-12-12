use super::*;
use serde::{Deserialize, Serialize};

const PENDING: &str = "molar-credit-purchase";
const PAYPAL_TAB: &str = "molar-paypal-tab";
const OUTCOME_PREFIX: &str = "molar-paypal-outcome-";

pub fn paypal_return() -> Option<(String, String)> {
    let url = web_sys::Url::new(&window().location().href().ok()?).ok()?;
    if url.pathname() != "/credits" {
        return None;
    }
    let id = url.search_params().get("purchase")?;
    let outcome = url.search_params().get("checkout")?;
    if matches!(outcome.as_str(), "return" | "cancel")
        && storage().ok()?.get_item(PAYPAL_TAB).ok().flatten().as_ref() == Some(&id)
    {
        Some((id, outcome))
    } else {
        None
    }
}

#[component]
pub fn PayPalReturn(id: String, outcome: String) -> impl IntoView {
    let key = format!("{OUTCOME_PREFIX}{id}");
    let expected = key.clone();
    let listener = window_event_listener(leptos::ev::storage, move |event| {
        // The builder removes this purchase's outcome after requesting focus.
        if event.key().as_ref() == Some(&expected) && event.new_value().is_none() {
            let _ = window().close();
        }
    });
    on_cleanup(move || listener.remove());
    if let Ok(Some(local)) = window().local_storage() {
        let _ = local.set_item(&key, &outcome);
    }
    view! {
        <main>
            <p>"Your MolAR builder tab shows the payment status."</p>
            <button on:click=move |_| {
                let _ = window().close();
            }>"Return to builder"</button>
        </main>
    }
}

// Open from the click handler while the browser still allows a new tab.
fn paypal_tab() -> Option<web_sys::Window> {
    let tab = window()
        .open_with_url_and_target_and_features(
            "about:blank",
            "_blank",
            "popup=yes,width=540,height=740",
        )
        .ok()??;
    if tab.set_opener(&wasm_bindgen::JsValue::NULL).is_err() {
        let _ = tab.close();
        return None;
    }
    Some(tab)
}
fn open_order(tab: Option<web_sys::Window>, order: &Checkout) -> Result<(), String> {
    let tab = tab.ok_or("Allow the PayPal tab, then select Continue with PayPal.")?;
    let result = (|| {
        let session = tab
            .session_storage()
            .ok()
            .flatten()
            .ok_or("Session storage is unavailable.")?;
        session
            .set_item(PAYPAL_TAB, &order.purchase)
            .map_err(|_| "Cannot open the PayPal tab.")?;
        session
            .remove_item(PENDING)
            .map_err(|_| "Cannot open the PayPal tab.")?;
        tab.location()
            .replace(&order.url)
            .map_err(|_| "Cannot open PayPal.".into())
    })();
    if result.is_err() {
        let _ = tab.close();
    }
    result
}

#[derive(Clone, Serialize, Deserialize)]
struct Checkout {
    key: String,
    url: String,
    purchase: String,
}

fn storage() -> Result<web_sys::Storage, String> {
    window()
        .session_storage()
        .ok()
        .flatten()
        .ok_or("Session storage is unavailable.".into())
}
fn usd_value(cents: i64) -> String {
    format!("{}.{:02}", cents / 100, cents % 100)
}
pub(super) fn dollars(cents: i64) -> String {
    format!("USD {}", usd_value(cents))
}

#[derive(Clone, Copy)]
struct CreditPage {
    busy: RwSignal<bool>,
    message: RwSignal<String>,
    pending: RwSignal<Option<Checkout>>,
    issued: RwSignal<String>,
    confirming: RwSignal<bool>,
    dialog: Modal,
    token: RwSignal<String>,
    balance: RwSignal<Option<Option<i64>>>,
}

impl CreditPage {
    fn task(self, work: impl Future<Output = Result<(), String>> + 'static) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.message.set(String::new());
        spawn_local(async move {
            if let Err(error) = work.await {
                self.message.set(error);
            }
            self.confirming.set(false);
            self.busy.set(false);
        });
    }
    fn clear(self) {
        if let Ok(s) = storage() {
            let _ = s.remove_item(PENDING);
        }
        self.pending.set(None);
    }
    fn buy(self, credits: i64, token: Option<String>) {
        let tab = paypal_tab();
        self.task(async move {
            let order = match Self::create_order(credits, token).await {
                Ok(order) => order,
                Err(error) => {
                    if let Some(tab) = tab {
                        let _ = tab.close();
                    }
                    return Err(error);
                }
            };
            self.pending.set(Some(order.clone()));
            open_order(tab, &order)
        });
    }
    async fn create_order(credits: i64, token: Option<String>) -> Result<Checkout, String> {
        let store = storage()?;
        let key = checkout::random_key()?;
        let response: Value = api::post(
            "/api/credits/buy",
            &json!({"credits":credits,"token":token}),
            Some(&key),
        )
        .await?;
        if response["amount"] != json!({"currency_code":"USD","value":usd_value(credits * 50)}) {
            return Err("The PayPal amount differs from the selected purchase.".into());
        }
        let url = response["url"]
            .as_str()
            .ok_or("Missing PayPal approval link.")?;
        let target = web_sys::Url::new(url).map_err(|_| "Invalid PayPal approval link.")?;
        if !matches!(
            target.origin().as_str(),
            "https://www.paypal.com" | "https://www.sandbox.paypal.com"
        ) {
            return Err("Unexpected PayPal approval link.".into());
        }
        let purchase = response["purchase"]
            .as_str()
            .ok_or("Missing PayPal order.")?
            .to_string();
        let order = Checkout {
            key,
            url: url.into(),
            purchase,
        };
        store
            .set_item(
                PENDING,
                &serde_json::to_string(&order).map_err(|e| e.to_string())?,
            )
            .map_err(|_| "Cannot save the pending purchase in this tab.")?;
        Ok(order)
    }
    fn cancel(self) {
        let Some(order) = self.pending.get_untracked() else {
            return;
        };
        self.task(async move {
            let result: Value =
                api::post("/api/credits/cancel", &json!({}), Some(&order.key)).await?;
            if result["cancelled"] == true {
                self.clear();
                self.message
                    .set("You cancelled the PayPal purchase.".into());
            } else {
                self.message
                    .set("This payment is being processed. Check payment to finish.".into());
            }
            Ok(())
        });
    }
    fn confirm(self) {
        let Some(order) = self.pending.get_untracked() else {
            return;
        };
        self.confirming.set(true);
        self.task(async move {
            for _ in 0..24 {
                let result: Value =
                    api::post("/api/credits/confirm", &json!({}), Some(&order.key)).await?;
                if result["cancelled"] == true {
                    self.clear();
                    return Err("This purchase was cancelled. You can start a new purchase.".into());
                }
                if result["paid"] == true {
                    let cents = result["cents"]
                        .as_i64()
                        .ok_or("Missing purchase balance.")?;
                    self.message.set(format!(
                        "Payment received. Current balance: {}",
                        dollars(cents)
                    ));
                    if let Some(token) = result["token"].as_str() {
                        self.issued.set(token.into());
                    } else {
                        if !self.token.with_untracked(|token| token.trim().is_empty()) {
                            self.balance.set(Some(Some(cents)));
                        }
                        self.clear();
                    }
                    return Ok(());
                }
                gloo_timers::future::TimeoutFuture::new(2500).await;
            }
            Err("Confirmation is still pending. Check payment again in this tab.".into())
        });
    }
}

#[component]
fn CreditAmount(label: &'static str, value: RwSignal<i64>, maximum: Signal<i64>) -> impl IntoView {
    view! {
        <label>
            {label} " "
            <select on:change=move |ev| {
                value.set(event_target_value(&ev).parse().unwrap_or(1))
            }>
                {move || {
                    (1..=maximum.get())
                        .map(|n| {
                            view! {
                                <option value=n selected=move || value.get() == n>
                                    {format!(
                                        "{} ({} {})",
                                        dollars(n * 50),
                                        n,
                                        if n == 1 { "build" } else { "builds" },
                                    )}
                                </option>
                            }
                        })
                        .collect_view()
                }}
            </select>
        </label>
    }
}

#[component]
pub(super) fn Credits(ui: Ui) -> impl IntoView {
    let page = CreditPage {
        busy: RwSignal::new(false),
        message: RwSignal::new(String::new()),
        pending: RwSignal::new(None),
        issued: RwSignal::new(String::new()),
        confirming: RwSignal::new(false),
        dialog: Modal::new(),
        token: RwSignal::new(String::new()),
        balance: RwSignal::new(None),
    };
    let new_amount = RwSignal::new(1);
    let top_up = RwSignal::new(1);
    let room = Signal::derive(move || {
        page.balance
            .get()
            .flatten()
            .map_or(0, |cents| (1000 - cents) / 50)
    });
    let unavailable = move || page.busy.get() || page.pending.with(Option::is_some);
    let balance_error = RwSignal::new(String::new());
    let check = move |_| {
        balance_error.set(String::new());
        let token = page.token.get_untracked();
        page.balance.set(None);
        top_up.set(1);
        page.task(async move {
            #[derive(Deserialize)]
            struct Balance {
                cents: Option<i64>,
            }
            match api::balance::<Balance>(token.trim()).await {
                Ok(result) => page.balance.set(Some(result.cents)),
                Err(error) => balance_error.set(error),
            }
            Ok(())
        });
    };
    let purchases = move || {
        ui.health
            .with(|health| matches!(health["mode"].as_str(), Some("sandbox" | "production")))
    };
    let notifications = RwSignal::new(0_u32);
    let events = window_event_listener(leptos::ev::storage, move |event| {
        if event
            .key()
            .is_some_and(|key| key.starts_with(OUTCOME_PREFIX))
        {
            notifications.update(|n| *n = n.wrapping_add(1));
        }
    });
    on_cleanup(move || events.remove());
    Effect::new(move |_| {
        notifications.track();
        if page.busy.get() {
            return;
        }
        let Some(order) = page.pending.get() else {
            return;
        };
        let Ok(Some(local)) = window().local_storage() else {
            return;
        };
        let key = format!("{OUTCOME_PREFIX}{}", order.purchase);
        if let Ok(Some(outcome)) = local.get_item(&key) {
            let _ = window().focus();
            let _ = local.remove_item(&key);
            match outcome.as_str() {
                "return" => page.confirm(),
                "cancel" => page.cancel(),
                _ => (),
            }
        }
    });
    Effect::new(move |_| {
        if page.confirming.get() || !page.issued.with(String::is_empty) {
            page.dialog.open();
        } else {
            page.dialog.close();
        }
    });
    {
        let pending = storage()
            .ok()
            .and_then(|s| s.get_item(PENDING).ok().flatten())
            .and_then(|s| serde_json::from_str::<Checkout>(&s).ok());
        if let Some(order) = pending {
            let url = web_sys::Url::new(&window().location().href().unwrap_or_default()).ok();
            let param = |name| url.as_ref().and_then(|url| url.search_params().get(name));
            let outcome = param("checkout");
            let matches = param("purchase").as_deref() == Some(order.purchase.as_str());
            page.pending.set(Some(order));
            if matches && outcome.as_deref() == Some("cancel") {
                page.cancel();
            } else if matches && outcome.as_deref() == Some("return") {
                page.confirm();
            } else {
                page.message
                    .set("You have a pending purchase in this tab.".into());
            }
        }
    }
    let confirm_saved = RwSignal::new(false);
    let save_status = RwSignal::new(String::new());
    let copy = move |_| {
        let clipboard = window().navigator().clipboard();
        if clipboard.is_undefined() {
            save_status.set("Select the token and copy it manually, or save it to a file.".into());
            return;
        }
        let write = clipboard.write_text(&page.issued.get_untracked());
        spawn_local(async move {
            let message = match write.await {
                Ok(_) => "Token copied to clipboard.",
                Err(_) => {
                    "Copy failed. Select the token and copy it manually, or save it to a file."
                }
            };
            save_status.set(message.into());
        });
    };
    let download = move |_| {
        let token = page.issued.get_untracked();
        spawn_local(async move {
            if let Err(error) =
                checkout::save_file("molar-builder-credit-token.txt", token.as_bytes()).await
            {
                save_status.set(error);
            }
        });
    };
    let saved = move |_| {
        if !confirm_saved.get_untracked() {
            confirm_saved.set(true);
            return;
        }
        confirm_saved.set(false);
        save_status.set(String::new());
        page.issued.set(String::new());
        page.clear();
    };
    view! {
        <div class="project-content credits-page" hidden=move || !ui.credits.get()>
            <h2 id="credits-heading" tabindex="-1">
                "Credits"
            </h2>
            <p>
                "Each build costs USD 0.50. Buy credits with PayPal, then enter your token when you submit a job. You can top up the same token."
            </p>
            <p class="notice">
                <strong>
                    "Save your token securely immediately after purchase. If you lose it, it cannot be restored."
                </strong>
            </p>
            <p>
                "Your token contains no personal information and is not linked to your IP address. During the beta, each token can hold up to USD 10.00."
            </p>
            <section>
                <h2>"Buy new token"</h2>
                <CreditAmount
                    label="Purchase amount"
                    value=new_amount
                    maximum=Signal::derive(|| 20)
                />
                <button
                    disabled=move || unavailable() || !purchases()
                    on:click=move |_| page.buy(new_amount.get_untracked(), None)
                >
                    "Buy with PayPal"
                </button>
            </section>
            <section>
                <h2>"Check balance of existing token"</h2>
                <label>
                    "Token "
                    <input
                        type="text"
                        autocomplete="off"
                        spellcheck="false"
                        disabled=unavailable
                        on:input=move |ev| {
                            balance_error.set(String::new());
                            page.token.set(event_target_value(&ev));
                            page.balance.set(None);
                        }
                    />
                </label>
                <button
                    disabled=move || unavailable() || page.token.with(|s| s.trim().is_empty())
                    on:click=check
                >
                    "Check"
                </button>
                <p role="alert" class="error" hidden=move || balance_error.with(String::is_empty)>
                    {move || balance_error.get()}
                </p>
                {move || {
                    page.balance
                        .get()
                        .map(|cents| {
                            view! {
                                <p role="status">
                                    {format!(
                                        "Current balance: {}",
                                        cents.map_or_else(|| "Unlimited".into(), dollars),
                                    )}
                                </p>
                            }
                        })
                }}
                <div hidden=move || room.get() == 0 || !purchases()>
                    <CreditAmount label="Top up amount" value=top_up maximum=room />
                    <button
                        disabled=unavailable
                        on:click=move |_| {
                            let amount = top_up.get_untracked();
                            top_up.set(1);
                            page.buy(amount, Some(page.token.get_untracked()))
                        }
                    >
                        "Top up"
                    </button>
                </div>
            </section>
            <p role="status">
                {move || {
                    let message = page.message.get();
                    if message.is_empty() && ui.health.with(|health| health["mode"] == "local") {
                        "This local server accepts testing tokens. PayPal purchases are disabled."
                            .into()
                    } else {
                        message
                    }
                }}
            </p>
            {move || {
                page.pending
                    .get()
                    .map(|order| {
                        view! {
                            <div class="actions">
                                <button
                                    class="secondary"
                                    disabled=move || page.busy.get()
                                    on:click=move |_| {
                                        if let Err(error) = open_order(paypal_tab(), &order) {
                                            page.message.set(error);
                                        }
                                    }
                                >
                                    "Continue with PayPal"
                                </button>
                                <button
                                    disabled=move || page.busy.get()
                                    on:click=move |_| page.confirm()
                                >
                                    "Check payment"
                                </button>
                                <button
                                    class="secondary"
                                    disabled=move || page.busy.get()
                                    on:click=move |_| page.cancel()
                                >
                                    "Cancel purchase"
                                </button>
                            </div>
                        }
                    })
            }}
        </div>
        <dialog
            id="credit-token-dialog"
            node_ref=page.dialog.0
            aria-labelledby="token-heading"
            on:cancel=move |ev: web_sys::Event| ev.prevent_default()
        >
            <h2 id="token-heading" aria-live="polite">
                {move || {
                    if page.issued.with(String::is_empty) {
                        "Waiting for payment to be processed…"
                    } else {
                        "Your credit token"
                    }
                }}
            </h2>
            <p hidden=move || {
                !page.issued.with(String::is_empty)
            }>"This may take a couple of minutes."</p>
            <div hidden=move || page.issued.with(String::is_empty)>
                <p>
                    <strong>
                        "Save this token securely now. If you lose it, it cannot be restored."
                    </strong>
                </p>
                <label>"Token " <input readonly prop:value=move || page.issued.get() /></label>
                <div class="actions">
                    <button class="secondary" on:click=copy>
                        "Copy to clipboard"
                    </button>
                    <button class="secondary" on:click=download>
                        "Save to file"
                    </button>
                </div>
                <p role="status">{move || save_status.get()}</p>
                <p role="status" hidden=move || !confirm_saved.get()>
                    "Are you sure you saved your token? Click “I saved my token” again to close."
                </p>
                <button on:click=saved>"I saved my token"</button>
            </div>
        </dialog>
    }
}
