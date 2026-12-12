use super::*;

#[derive(Clone)]
pub(super) struct Download {
    name: String,
    storage_key: String,
    layers: Vec<crate::viewer::Layer>,
    pub(super) geometry: Value,
    pub(super) prepared: Option<std::sync::Arc<Vec<u8>>>,
    pub(super) key: String,
    elapsed: f64,
    archive: std::sync::Arc<Vec<u8>>,
    coordinates: std::sync::Arc<Vec<u8>>,
    ligand_files: Vec<crate::viewer::LigandFile>,
    ligands: Vec<std::sync::Arc<Vec<u8>>>,
}

impl Download {
    pub(super) fn has_ligand(&self, index: usize) -> bool {
        index < self.ligands.len()
    }
    pub(super) fn ligand_bytes(&self, index: usize) -> Option<std::sync::Arc<Vec<u8>>> {
        self.ligands.get(index).cloned()
    }

    pub(super) fn preview(&self, viewer: Viewer) {
        if !self.ligand_files.is_empty() {
            viewer.send(Action::LigandResult(self.ligand_files.clone()));
            return;
        }
        viewer.send(Action::Show(Scene {
            path: String::new(),
            name: "system.cif".into(),
            selection: "all".into(),
            layers: self.layers.clone(),
            ligand: None,
            bytes: Some(self.coordinates.clone()),
        }));
    }
}

fn key_for(plan: &Plan, mode: &str, token: &str) -> Result<(String, String), String> {
    use sha2::{Digest, Sha256};
    let s = window()
        .session_storage()
        .map_err(|_| "Session storage unavailable")?
        .ok_or("Session storage unavailable")?;
    let hash = Sha256::digest(serde_json::to_vec(&(plan, token)).map_err(|e| e.to_string())?);
    let name = format!("molar-credits-job-{mode}-{hash:x}");
    if let Some(key) = s
        .get_item(&name)
        .map_err(|_| "Cannot read the submission key")?
    {
        return Ok((name, key));
    }
    let key = random_key()?;
    s.set_item(&name, &key)
        .map_err(|_| "Cannot save the submission key")?;
    Ok((name, key))
}
pub(super) fn random_key() -> Result<String, String> {
    let mut bytes = [0; 32];
    window()
        .crypto()
        .map_err(|_| "Browser crypto unavailable")?
        .get_random_values_with_u8_array(&mut bytes)
        .map_err(|_| "Cannot create job key")?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub(super) async fn save_file(name: &str, bytes: &[u8]) -> Result<(), String> {
    let array = js_sys::Uint8Array::from(bytes);
    let chunks = js_sys::Array::new();
    chunks.push(&array);
    let blob =
        web_sys::Blob::new_with_u8_array_sequence(&chunks).map_err(|_| "Cannot create download")?;
    let link: web_sys::HtmlAnchorElement = document()
        .create_element("a")
        .map_err(|_| "Cannot create download")?
        .unchecked_into();
    let url =
        web_sys::Url::create_object_url_with_blob(&blob).map_err(|_| "Cannot create download")?;
    link.set_href(&url);
    link.set_download(name);
    link.click();
    gloo_timers::future::TimeoutFuture::new(500).await;
    web_sys::Url::revoke_object_url(&url).map_err(|_| "Cannot release download URL".to_string())
}

async fn run_submission(
    ui: Ui,
    health: &Value,
    token: String,
    credit_notice: RwSignal<String>,
) -> Result<(), String> {
    let started = js_sys::Date::now();
    // The Ligands step saves edits before the project becomes ready to submit.
    let plan = ui.plan.get_untracked();
    plan.validate(&ui.catalog.get_untracked())?;
    let mode = health["mode"].as_str().ok_or("Server unavailable")?;
    let (storage_key, k) = key_for(&plan, mode, &token)?;
    ui.logs.set(vec![(
        js_sys::Date::now(),
        "Submitting build and checking credits…".into(),
    )]);
    let done = std::rc::Rc::new(std::cell::Cell::new(false));
    let stop = done.clone();
    let key = k.clone();
    spawn_local(async move {
        while !stop.get() {
            if let Some(entries) = progress(&key).await
                && !stop.get()
            {
                ui.logs.set(entries);
            }
            gloo_timers::future::TimeoutFuture::new(1200).await;
        }
    });
    let r = async {
        let response =
            api::post_response("/api/build", &json!({"plan":plan,"token":token}), Some(&k))
                .await
                .map_err(|e| e.to_string())?;
        if response.status() == 429 {
            return Err(api::SERVER_BUSY.into());
        }
        let body: Value = response
            .json()
            .await
            .map_err(|_| format!("Server returned HTTP {}", response.status()))?;
        if !response.ok() {
            if let Some(notice) = body["credit_notice"].as_str() {
                credit_notice.set(notice.into());
            }
            return Err(body["error"]
                .as_str()
                .unwrap_or("Build request failed.")
                .to_owned());
        }
        Ok(body)
    }
    .await;
    done.set(true);
    let result = r.inspect_err(|_| {
        ui.logs.update(|entries| {
            if entries.len() == 1 && entries[0].1 == "Submitting build and checking credits…" {
                entries.clear();
            }
        });
    })?;
    if let Some(entries) = progress(&k).await {
        ui.logs.set(entries);
    }
    if result["expired"] == true {
        if let Ok(Some(storage)) = window().session_storage() {
            let _ = storage.remove_item(&storage_key);
        }
        return Err(
            "The previous result has expired. Submit again to start a new build for USD 0.50."
                .into(),
        );
    }
    ui.logs
        .update(|v| v.push((js_sys::Date::now(), "Load final system".into())));
    let (archive, coordinates) = futures_util::try_join!(
        api::bytes("/api/result/assembly.zip", Some(&k)),
        api::bytes("/api/result/system.cif", Some(&k))
    )?;
    let count = ui
        .part
        .with_untracked(|part| part.as_ref().map_or(0, |p| p.ligands.len()));
    let mut ligands = Vec::with_capacity(count);
    for index in 0..count {
        let path = format!("/api/result/ligand-{index}.zip");
        ligands.push(api::bytes(&path, Some(&k)).await?.into());
    }
    let metadata: Value =
        serde_json::from_slice(&api::bytes("/api/result/viewer.json", Some(&k)).await?)
            .map_err(|e| e.to_string())?;
    let layers = assembly_layers(ui, &metadata);
    let prepared = if metadata["prepared"].is_object() {
        Some(
            api::bytes("/api/result/prepared.cif", Some(&k))
                .await?
                .into(),
        )
    } else {
        None
    };
    let ligand_files = if plan.membrane.is_none() && plan.solvent.is_none() {
        ui.part.with_untracked(|part| {
            part.as_ref()
                .filter(|p| p.protein.is_none())
                .map(|p| components::ligand_result_files(ui, p, &ligands))
                .unwrap_or_default()
        })
    } else {
        Vec::new()
    };
    let result = Download {
        ligand_files,
        storage_key,
        key: k.clone(),
        elapsed: js_sys::Date::now() - started,
        geometry: metadata,
        prepared,
        layers,
        name: "assembly.zip".into(),
        archive: archive.into(),
        ligands,
        coordinates: coordinates.into(),
    };
    ui.set_done(Page::Submit, true);
    if ui.stage.get_untracked() == Page::Submit {
        result.preview(ui.viewer);
    }
    ui.result.set(Some(result));
    Ok(())
}
fn assembly_layers(ui: Ui, metadata: &Value) -> Vec<crate::viewer::Layer> {
    use crate::viewer::{Layer, PALETTE};
    let mut out = vec![];
    if let Some(m) = ui.plan.get_untracked().membrane {
        for (i, row) in m
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.lower + r.upper > 0.)
        {
            let name = row.id.chars().take(5).collect::<String>();
            out.push(Layer::new(
                "lipid",
                format!("resname {name}"),
                "licorice",
                PALETTE[i % PALETTE.len()],
            ));
        }
    }
    if let Some(sel) = metadata["protein_selection"]
        .as_str()
        .filter(|s| !s.is_empty() && *s != "not all")
    {
        out.push(Layer::new("protein", sel.into(), "cartoon", "chain"));
        for mut detail in protein::details(ui, true) {
            detail.selection = format!("({sel}) and ({})", detail.selection);
            out.push(detail);
        }
    }
    if let Some(sel) = metadata["ligand_selection"].as_str() {
        out.push(Layer::new("ligands", sel.into(), "ballstick", "element"));
    }
    out.push(Layer::new(
        "water",
        "resname SOL".into(),
        "lines",
        "element",
    ));
    out.push(Layer::new(
        "ions",
        "resname SOD POT CAL MG CLA".into(),
        "vdw",
        "element",
    ));
    out
}
fn summary(ui: Ui) -> impl IntoView {
    move || {
        let p = ui.plan.get();
        let flags = ui.confirmed.get();
        let mut steps = vec![];
        let dry_ligands =
            ui.has_ligands() && !ui.has_protein() && p.membrane.is_none() && p.solvent.is_none();
        if ui.has_protein() && flags[Page::Protein as usize] {
            let mut details = vec![];
            if p.protein.orient && p.membrane.is_some() {
                details.push("orientation".to_string());
            }
            for m in p.protein.mutations {
                details.push(format!("resindex {} → {}", m.residue, m.target));
            }
            for m in p.protein.ptms {
                let name = match m.modification {
                    Modification::Glycosylation(_) => "glycan".into(),
                    other => other.key().replace('_', " "),
                };
                if !details.contains(&name) {
                    details.push(name);
                }
            }
            if !p.protein.ss_bonds.is_empty() {
                details.push("disulfide bonds".into());
            }
            steps.push(with_details("Prepare protein", &details));
        }
        if flags[Page::Ligands as usize]
            && let Some(part) = ui.part.get()
            && !part.ligands.is_empty()
        {
            let mut counts = indexmap::IndexMap::new();
            for (name, _, _) in ligands::descriptions(ui, &part) {
                *counts.entry(name).or_insert(0usize) += 1;
            }
            let names = counts
                .into_iter()
                .map(|(name, count)| {
                    if count == 1 {
                        name
                    } else {
                        format!("{name} ×{count}")
                    }
                })
                .collect::<Vec<_>>();
            steps.push(with_details("Parameterize ligands", &names));
        }
        if (flags[Page::Protein as usize] && ui.has_protein())
            || (flags[Page::Ligands as usize] && ui.has_ligands())
        {
            steps.push("Combine components".into());
        }
        if let Some(m) = p.membrane
            && flags[Page::Membrane as usize]
        {
            steps.push(with_details(
                "Build membrane",
                &m.rows.into_iter().map(|r| r.id).collect::<Vec<_>>(),
            ));
        }
        if let Some(s) = p.solvent {
            let mut details = vec![format!("{} mol/L {}", s.concentration, s.salt)];
            if s.neutralize {
                details.push("neutralize".into());
            }
            steps.push(with_details("Add solvent and ions", &details));
        }
        if !dry_ligands {
            steps.push("Minimize assembled system".into());
        }
        steps.push("Load final system".into());
        steps
            .into_iter()
            .map(|s| view! { <li>{s}</li> })
            .collect_view()
    }
}
#[component]
fn BuildLog(ui: Ui) -> impl IntoView {
    let log = NodeRef::<leptos::html::Ol>::new();
    // The server returns the full log, including on polls with no new entries.
    let entries = Memo::new(move |_| ui.logs.get());
    Effect::new(move |_| {
        if !ui.credits.get() && ui.stage.get() == Page::Submit && !entries.with(Vec::is_empty) {
            request_animation_frame(move || {
                if let Some(log) = log.get_untracked() {
                    log.set_scroll_top(log.scroll_height());
                }
            });
        }
    });
    let rows = move || {
        entries.with(|entries| {
            let finished = ui.confirmed.get()[Page::Submit as usize];
            let error = !ui.error(Page::Submit).get().is_empty() && !ui.busy.get();
            entries
                .iter()
                .enumerate()
                .map(|(i, (started, name))| {
                    let end = entries.get(i + 1).map(|r| r.0);
                    let (state, marker) = if end.is_some() || finished {
                        ("done", "✓")
                    } else if error {
                        ("failed", "×")
                    } else {
                        ("running", "…")
                    };
                    let duration = end
                        .filter(|next| {
                            next - started >= 1000.0
                                && !name.starts_with("Minimization reached its step limit")
                        })
                        .map(|next| elapsed(next - started));
                    view! {
                        <li data-state=state>
                            <div class="log-line">
                                <span class="stage-mark">{marker}</span>
                                <span>{name.clone()}</span>
                                {duration.map(|value| view! { <time>{value}</time> })}
                            </div>
                        </li>
                    }
                })
                .collect_view()
        })
    };
    view! {
        <ol
            id="assembly-log"
            node_ref=log
            class="build-log"
            tabindex="0"
            aria-label="Build stages"
            aria-live="polite"
            hidden=move || entries.with(Vec::is_empty)
        >
            {rows}
        </ol>
    }
}
#[component]
pub(super) fn SubmitPage(ui: Ui) -> impl IntoView {
    let credit_notice = RwSignal::new(String::new());
    let archive_notice = RwSignal::new(String::new());
    let token = ui.token;
    let token_status = RwSignal::new(String::new());
    let verified_token = RwSignal::new(None::<String>);
    let recheck = RwSignal::new(0_u32);
    let check_failed = RwSignal::new(false);
    let token_revision = StoredValue::new(0_u64);
    let done = move || ui.confirmed.get()[Page::Submit as usize];
    let active_token = Memo::new(move |_| {
        if ui.credits.get() || ui.stage.get() != Page::Submit || done() || ui.busy.get() {
            String::new()
        } else {
            token.get()
        }
    });
    Effect::new(move |_| {
        recheck.track();
        let value = active_token.get();
        verified_token.set(None);
        check_failed.set(false);
        token_revision.update_value(|n| *n += 1);
        if value.is_empty() {
            token_status.set(String::new());
        } else if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
            token_status.set("Enter the complete 64-character token.".into());
        } else {
            let revision = token_revision.get_value();
            token_status.set("Checking token balance…".into());
            spawn_local(async move {
                let result = api::balance::<Value>(&value).await;
                if token_revision.get_value() == revision {
                    if result.is_ok() {
                        verified_token.set(Some(value));
                    } else {
                        check_failed.set(true);
                    }
                    let message = match result {
                        Ok(balance) => match balance["cents"].as_i64() {
                            Some(cents) if cents < 50 => format!(
                                "Balance: {}. Top up to start a new build.",
                                credits::dollars(cents)
                            ),
                            Some(cents) => format!("Balance: {}.", credits::dollars(cents)),
                            None => "Unlimited testing token.".into(),
                        },
                        Err(error) if error == "Unknown credit token" => {
                            "This token was not found. Check the token and try again.".into()
                        }
                        Err(error) if error == api::SERVER_BUSY => error,
                        Err(error) => format!("Could not check balance: {error}"),
                    };
                    token_status.set(message);
                }
            });
        }
    });
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if !ui.ready() || !ui.confirmed.get_untracked()[Page::Solvent as usize] {
            return;
        }
        let h = ui.health.get_untracked();
        let payment_token = token.get_untracked().trim().to_owned();
        if verified_token.with_untracked(|v| v.as_ref() != Some(&payment_token)) {
            return;
        }
        credit_notice.set(String::new());
        archive_notice.set(String::new());
        ui.logs.set(vec![]);
        ui.task(async move { run_submission(ui, &h, payment_token, credit_notice).await });
    };
    let unsaved = RwSignal::new(false);
    Effect::new(move |_| {
        ui.project_revision.track();
        unsaved.set(false);
        archive_notice.set(String::new());
        credit_notice.set(String::new());
    });
    Effect::new(move |_| {
        if ui.result.get().is_some() {
            unsaved.set(true);
        }
    });
    let unload = window_event_listener(leptos::ev::beforeunload, move |event| {
        if unsaved.get_untracked() || ui.busy.get_untracked() {
            event.prevent_default();
        }
    });
    on_cleanup(move || unload.remove());
    let save = move |_| {
        if let Some(r) = ui.result.get_untracked() {
            spawn_local(async move {
                match save_file(&r.name, &r.archive).await {
                    Ok(()) => {
                        unsaved.set(false);
                        match api::post::<Value>("/api/received", &json!({}), Some(&r.key)).await {
                            Ok(_) => {
                                if let Ok(Some(storage)) = window().session_storage() {
                                    let _ = storage.remove_item(&r.storage_key);
                                }
                            }
                            Err(error) => archive_notice.set(format!(
                                "The ZIP was saved. The server could not release its copy: {error}"
                            )),
                        }
                    }
                    Err(e) => ui.error(Page::Submit).set(e),
                }
            });
        }
    };
    let retry = move |_| {
        if let Some(r) = ui.result.get_untracked() {
            r.preview(ui.viewer);
        }
    };
    view! {
        <StageHeading ui page=Page::Submit />
        <ol id="submit-summary" aria-label="Planned build steps">
            {summary(ui)}
        </ol>
        <div id="submission-fee" class="notice">
            <BetaTerms ui />
        </div>
        <form
            class="actions submit-token-row"
            autocomplete="on"
            method="post"
            hidden=done
            on:submit=submit
        >
            <label hidden=done>
                "Token "
                <input
                    id="build-token"
                    name="token"
                    type="password"
                    autocomplete="current-password"
                    prop:value=move || token.get()
                    spellcheck="false"
                    disabled=move || ui.busy.get()
                    aria-describedby="build-token-status"
                    on:input=move |ev| token.set(event_target_value(&ev).trim().to_owned())
                />
            </label>
            <button
                id="assemble-system"
                type="submit"
                disabled=move || {
                    !ui.ready() || !ui.confirmed.get()[Page::Solvent as usize] || ui.busy.get()
                        || verified_token.with(|v| v.as_ref() != Some(&token.get()))
                }
                hidden=done
            >
                "Submit"
            </button>
        </form>
        <p
            id="build-credit-notice"
            class="notice"
            role="status"
            hidden=move || credit_notice.with(String::is_empty)
        >
            <strong>{move || credit_notice.get()}</strong>
        </p>
        <p
            id="assembly-error"
            class="error"
            role="alert"
            hidden=move || ui.error(Page::Submit).with(String::is_empty)
        >
            {move || ui.error(Page::Submit).get()}
        </p>
        <p
            id="build-token-status"
            role="status"
            hidden=move || done() || ui.busy.get() || token_status.with(String::is_empty)
        >
            {move || token_status.get()}
            {move || {
                if !token.with(|s| s.is_empty())
                    && (!ui.ready() || !ui.confirmed.get()[Page::Solvent as usize])
                {
                    " Complete the project steps before submitting."
                } else {
                    ""
                }
            }}
        </p>
        <button
            class="secondary"
            hidden=move || !check_failed.get()
            on:click=move |_| recheck.update(|n| *n = n.wrapping_add(1))
        >
            "Check balance again"
        </button>
        <p hidden=done>
            "Don’t have a payment token? "
            <a href="/credits" on:click=move |ev| switch_mode(ui, ev, "/credits")>
                "Buy one"
            </a>
        </p>
        <div class="actions" hidden=move || ui.result.with(Option::is_none)>
            <p
                id="assembly-unsaved-warning"
                class="notice"
                role="status"
                hidden=move || !unsaved.get()
            >
                "If you reload or close this tab before saving the ZIP, you will lose the result."
            </p>
            <button
                id="assembly-download"
                type="button"
                aria-describedby="assembly-unsaved-warning"
                hidden=move || ui.result.with(Option::is_none)
                on:click=save
            >
                {move || if done() { "Save ZIP" } else { "Save previous ZIP" }}
            </button>
            <a id="assembly-archive" download="assembly.zip" hidden></a>
            <button
                id="retry-viewer"
                type="button"
                hidden=move || !done() || ui.error(Page::Submit).with(String::is_empty)
                on:click=retry
            >
                "Retry viewer"
            </button>
        </div>
        <p>
            <a id="force-field-download" href=api::url("/api/assembly/force-field.zip")>
                "Download CHARMM36 / CGenFF force field"
            </a>
        </p>
        <p id="archive-notice" role="status" hidden=move || archive_notice.with(String::is_empty)>
            {move || archive_notice.get()}
        </p>
        <p
            id="assembly-status"
            class="sr-only"
            role="status"
            hidden=move || ui.logs.with(Vec::is_empty)
        >
            {move || ui.logs.with(|v| v.last().map(|r| r.1.clone()))}
        </p>
        <BuildLog ui />
        <p id="build-total" hidden=move || !done()>
            "Total build time: "
            <time id="build-duration">
                {move || ui.result.with(|r| r.as_ref().map(|r| elapsed(r.elapsed)))}
            </time>
        </p>
        <progress
            id="assembly-progress"
            hidden=move || !ui.busy.get() || ui.stage.get() != Page::Submit
        ></progress>
        <ViewerSurface ui panel=Panel::Assembly />
    }
}
fn with_details(label: &str, details: &[String]) -> String {
    if details.is_empty() {
        label.into()
    } else {
        format!("{label} ({})", details.join(", "))
    }
}

async fn progress(key: &str) -> Option<Vec<(f64, String)>> {
    let bytes = api::bytes("/api/result/progress", Some(key)).await.ok()?;
    let entries: Vec<(f64, String)> = serde_json::from_slice(&bytes).ok()?;
    (!entries.is_empty()).then_some(entries)
}
fn elapsed(milliseconds: f64) -> String {
    let seconds = milliseconds.max(0.) / 1000.;
    if seconds < 60. {
        format!("{seconds:.2} s")
    } else {
        format!("{} min {} s", seconds as u64 / 60, seconds as u64 % 60)
    }
}
