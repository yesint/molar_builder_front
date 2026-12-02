use super::*;
use components::{Model, Source};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize, Deserialize)]
struct Project {
    format_version: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    token: String,
    #[serde(default)]
    components: Inputs,
    protein: Option<Protein>,
    membrane: Option<Composition>,
    assembly: Assembly,
    workspace: Option<WorkspaceState>,
}

#[derive(Default, Serialize, Deserialize)]
struct Inputs {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    selections: Vec<FileSelection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    edited_ligands: Vec<Edit>,
}

#[derive(Serialize, Deserialize)]
struct FileSelection {
    file: String,
    models: Vec<usize>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    protein_selection: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    ligand_selection: String,
}

#[derive(Serialize, Deserialize)]
struct Edit {
    ligand: usize,
    #[serde(flatten)]
    content: EditContent,
}
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum EditContent {
    Inline { cif: String },
    External { file: String },
}

#[derive(Serialize, Deserialize)]
struct Composition {
    #[serde(alias = "lipids")]
    lipid_weights: Vec<Row>,
    normalization: String,
    size_nm: f64,
    #[serde(default)]
    xy_margin_nm: f64,
    balancing_lipid: Option<String>,
}
#[derive(Serialize, Deserialize)]
struct Assembly {
    #[serde(default = "enabled")]
    add_solvent: bool,
    waters_per_lipid: Option<f64>,
    water_clearance_nm: Option<f64>,
    salt: Option<String>,
    concentration_molar: Option<f64>,
    neutralize: Option<bool>,
}
fn enabled() -> bool {
    true
}

#[derive(Serialize, Deserialize)]
struct WorkspaceState {
    page: String,
    confirmed: [bool; 6],
    #[serde(default)]
    retained_protein: bool,
    active_ligand: usize,
    files: Vec<FileState>,
    disabled_membrane: Option<Membrane>,
    disabled_solvent: Option<Solvent>,
}
#[derive(Serialize, Deserialize)]
struct FileState {
    file: String,
    extra: bool,
    active_model: [usize; 2],
    models: Vec<ModelState>,
}
#[derive(Serialize, Deserialize)]
struct ModelState {
    selected: [BTreeSet<String>; 2],
    custom: [Vec<String>; 2],
    draft: [String; 2],
}

// Give identically named files separate relative paths without changing their basenames.
fn open_sources(ui: Ui) -> Vec<(String, Source)> {
    let mut used = BTreeSet::new();
    ui.files
        .get_untracked()
        .into_iter()
        .map(|source| {
            let mut reference = source.name.clone();
            let mut n = 2;
            while !used.insert(reference.clone()) {
                reference = format!("{n}/{}", source.name);
                n += 1;
            }
            (reference, source)
        })
        .collect()
}

async fn save_project(ui: Ui) -> Result<(), String> {
    if ui.has_editable_ligands() {
        ui.viewer.save().await?;
    }
    let plan = ui.plan.get_untracked();
    let mut selections: Vec<FileSelection> = Vec::new();
    let mut files = Vec::new();
    for (reference, src) in open_sources(ui) {
        let mut models = Vec::new();
        for (i, model) in src.models.iter().enumerate() {
            let protein = model.expression(0);
            let ligand = model.expression(1);
            if let Some(last) = selections.last_mut()
                && last.file == reference
                && last.protein_selection == protein
                && last.ligand_selection == ligand
            {
                last.models.push(i + 1);
            } else {
                selections.push(FileSelection {
                    file: reference.clone(),
                    models: vec![i + 1],
                    protein_selection: protein,
                    ligand_selection: ligand,
                });
            }
            models.push(ModelState {
                selected: model.selected.map(|s| s.get_untracked()),
                custom: model.custom.map(|s| s.get_untracked()),
                draft: model.draft.map(|s| s.get_untracked()),
            });
        }
        files.push(FileState {
            file: reference,
            extra: src.extra,
            active_model: src.active_model.map(|s| s.get_untracked()),
            models,
        });
    }
    let s = plan.solvent.as_ref();
    let mut confirmed = ui.confirmed.get_untracked();
    confirmed[Page::Submit as usize] = false;
    let project = Project {
        format_version: 3,
        token: ui.token.get_untracked(),
        workspace: Some(WorkspaceState {
            page: ui.stage.get_untracked().slug().into(),
            confirmed,
            retained_protein: !confirmed[Page::Components as usize] && untrack(|| ui.has_protein()),
            active_ligand: ui.ligand.get_untracked(),
            files,
            disabled_membrane: plan
                .membrane
                .is_none()
                .then(|| ui.saved_membrane.get_value()),
            disabled_solvent: s.is_none().then(|| ui.solvent_draft.get_untracked()),
        }),
        components: Inputs {
            selections,
            edited_ligands: plan
                .edits
                .into_iter()
                .map(|(i, cif)| Edit {
                    ligand: i + 1,
                    content: EditContent::Inline { cif },
                })
                .collect(),
        },
        protein: Some(plan.protein),
        membrane: plan.membrane.map(|m| Composition {
            lipid_weights: m.rows,
            normalization: if m.per_leaflet { "leaflet" } else { "total" }.into(),
            size_nm: m.size_nm,
            xy_margin_nm: m.margin_nm,
            balancing_lipid: m.balancing_lipid,
        }),
        assembly: Assembly {
            add_solvent: s.is_some(),
            waters_per_lipid: s.map(|s| s.waters_per_lipid),
            water_clearance_nm: s.map(|s| s.clearance_nm),
            salt: s.map(|s| s.salt.clone()),
            concentration_molar: s.map(|s| s.concentration),
            neutralize: s.map(|s| s.neutralize),
        },
    };
    let text = toml::to_string_pretty(&project).map_err(|e| e.to_string())?;
    checkout::save_file(
        &format!("{}.toml", plan.project.trim_end_matches(".toml")),
        text.as_bytes(),
    )
    .await
}

async fn read_text(file: &web_sys::File) -> Result<String, String> {
    wasm_bindgen_futures::JsFuture::from(file.text())
        .await
        .ok()
        .and_then(|v| v.as_string())
        .ok_or_else(|| format!("Could not read {}.", file.name()))
}

// Import the older explicit component paths as selections on their original files.
fn parse(text: &str) -> Result<Project, String> {
    let doc: toml::Table =
        toml::from_str(text).map_err(|e: toml::de::Error| e.message().to_owned())?;
    let mut p: Project = toml::Value::Table(doc.clone())
        .try_into()
        .map_err(|e: toml::de::Error| e.message().to_owned())?;
    match p.format_version {
        3 => return Ok(p),
        1 | 2 => (),
        v => return Err(format!("Unsupported project format {v}.")),
    }
    let mut add = |file: &str, protein: &str, ligand: &str| {
        p.components.selections.push(FileSelection {
            file: file.into(),
            models: vec![1],
            protein_selection: protein.into(),
            ligand_selection: ligand.into(),
        })
    };
    let c = doc.get("components");
    let string = |key: &str| c.and_then(|c| c.get(key)).and_then(|v| v.as_str());
    let old_protein = doc
        .get("protein")
        .and_then(|v| v.get("structure"))
        .and_then(|v| v.as_str());
    if let Some(file) = string("source_structure") {
        let ids = c
            .and_then(|v| v.get("ligands"))
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.get("resindex")?.as_integer())
            .map(|i| i.to_string())
            .collect::<Vec<_>>();
        let sel = if ids.is_empty() {
            String::new()
        } else {
            format!(
                "({}) and (resindex {})",
                string("ligand_selection").unwrap_or("all"),
                ids.join(" ")
            )
        };
        add(file, string("protein_selection").unwrap_or(""), &sel);
    }
    if let Some(file) = string("protein") {
        add(file, "all", "");
    }
    if let Some(file) = string("structure").or(old_protein) {
        add(file, "protein", "");
    }
    if let Some(items) = c
        .and_then(|v| v.get("ligands"))
        .or(doc.get("ligands"))
        .and_then(|v| v.as_array())
    {
        for item in items {
            if let Some(file) = item.as_str().or_else(|| {
                ["residue_file", "file", "cif"]
                    .iter()
                    .find_map(|k| item.get(*k)?.as_str())
            }) {
                add(file, "", "all");
            }
        }
    }
    Ok(p)
}

/// Import a CLI count declaration as an editable composition for the web cell.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CountDeclaration {
    membrane: CountMembrane,
    solvation: Option<CountSolvation>,
    #[serde(rename = "builder")]
    _builder: Option<toml::Table>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CountMembrane {
    geometry: String,
    lipid_count: String,
    lipids: BTreeMap<String, CountRow>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CountRow {
    upper: u32,
    lower: u32,
    area: Option<f64>,
    #[serde(rename = "anchor_z")]
    _anchor_z: Option<f64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CountSolvation {
    waters_per_lipid: Option<f64>,
    salt: Option<(String, f64)>,
    neutralize: Option<bool>,
}

fn import_counts(text: &str, catalogue: &[Lipid]) -> Result<(Project, String), String> {
    let source: CountDeclaration = toml::from_str(text).map_err(|e| e.message().to_owned())?;
    if source.membrane.lipid_count != "Number"
        || !["Square", "Hexagonal"].contains(&source.membrane.geometry.as_str())
    {
        return Err("The web composition import needs a membrane declaration with lipid_count = \"Number\".".into());
    }
    let mut surface = 0.;
    let mut rows = Vec::new();
    let mut total = 0_u64;
    for (id, lipid) in source.membrane.lipids {
        let entry = catalogue
            .iter()
            .find(|l| l.id == id)
            .ok_or_else(|| format!("Unknown lipid {id}."))?;
        let area = lipid.area.unwrap_or(entry.area_nm2);
        if !area.is_finite() || area <= 0. {
            return Err(format!("Invalid area for {id}."));
        }
        let count = u64::from(lipid.upper) + u64::from(lipid.lower);
        total += count;
        surface += count as f64 * area * 0.5;
        rows.push(Row {
            id,
            lower: f64::from(lipid.lower),
            upper: f64::from(lipid.upper),
        });
    }
    let size = ((surface / 120_f64.to_radians().sin()).sqrt() * 10.).round() / 10.;
    let size = size.clamp(3., 12.);
    let weights = Membrane {
        rows,
        size_nm: size,
        margin_nm: 0.,
        per_leaflet: false,
        balancing_lipid: None,
    }
    .normalized(catalogue)?;
    let solvent = source.solvation;
    let salt = solvent.as_ref().and_then(|s| s.salt.as_ref());
    let message = format!(
        "Imported the {total}-lipid composition into a {size:.1} nm hexagonal web cell. Review the estimated counts on the Membrane page. Run the TOML locally for the original counts, geometry and packing settings."
    );
    Ok((
        Project {
            format_version: 3,
            token: String::new(),
            components: Inputs::default(),
            protein: None,
            membrane: Some(Composition {
                lipid_weights: weights,
                normalization: "total".into(),
                size_nm: size,
                xy_margin_nm: 0.,
                balancing_lipid: None,
            }),
            assembly: Assembly {
                add_solvent: solvent.is_some(),
                waters_per_lipid: solvent.as_ref().and_then(|s| s.waters_per_lipid),
                water_clearance_nm: None,
                salt: salt.map(|s| s.0.clone()),
                concentration_molar: salt.map(|s| s.1),
                neutralize: solvent.as_ref().and_then(|s| s.neutralize),
            },
            workspace: Some(WorkspaceState {
                page: "membrane".into(),
                confirmed: [true, false, false, false, false, false],
                retained_protein: false,
                active_ligand: 0,
                files: vec![],
                disabled_membrane: None,
                disabled_solvent: None,
            }),
        },
        message,
    ))
}

type LocalFiles = BTreeMap<String, web_sys::File>;

struct Pending {
    name: String,
    project: Project,
    files: LocalFiles,
}

impl Pending {
    async fn restore(self, ui: Ui) -> Result<(), String> {
        let p = self.project;
        let memo = p.workspace.as_ref();
        let mut sources: Vec<Source> = Vec::new();
        let mut choices = Vec::new();
        let mut selected_models = BTreeSet::new();
        let mut defaults = BTreeMap::new();
        for selection in &p.components.selections {
            let index = if let Some(index) = sources.iter().position(|s| s.name == selection.file) {
                index
            } else {
                let file = self
                    .files
                    .get(&selection.file)
                    .ok_or("Missing molecular input")?;
                let uploads = api::upload(file).await?;
                let state = memo.and_then(|w| w.files.iter().find(|f| f.file == selection.file));
                let extra = state.map_or(!sources.is_empty(), |s| s.extra);
                let mut models = Vec::new();
                for (i, u) in uploads.into_iter().enumerate() {
                    let m = Model::new(u, i, extra);
                    defaults.insert(m.upload.id.clone(), m.selected.map(|s| s.get_untracked()));
                    for role in 0..2 {
                        m.selected[role].set(BTreeSet::new());
                    }
                    models.push(m);
                }
                if models.is_empty() {
                    return Err(format!("{} contains no models.", selection.file));
                }
                let active = state
                    .map_or([0; 2], |s| s.active_model)
                    .map(|i| RwSignal::new(i.min(models.len() - 1)));
                sources.push(Source {
                    name: selection.file.clone(),
                    extra,
                    models,
                    active_model: active,
                });
                sources.len() - 1
            };
            let src = &sources[index];
            for &number in &selection.models {
                let i = number
                    .checked_sub(1)
                    .ok_or("Model numbering starts at 1.")?;
                let m = src
                    .models
                    .get(i)
                    .ok_or_else(|| format!("Model {number} is missing from {}.", src.name))?;
                if !selected_models.insert((index, i)) {
                    return Err(format!("Model {number} occurs twice in {}.", src.name));
                }
                let state = memo
                    .and_then(|w| w.files.iter().find(|f| f.file == src.name))
                    .and_then(|f| f.models.get(i));
                for (role, expr) in [&selection.protein_selection, &selection.ligand_selection]
                    .into_iter()
                    .enumerate()
                {
                    if let Some(saved) = state {
                        m.selected[role].set(saved.selected[role].clone());
                        m.custom[role].set(saved.custom[role].clone());
                        m.draft[role].set(saved.draft[role].clone());
                    } else {
                        if let Some(selected) = defaults.get(&m.upload.id) {
                            m.selected[role].set(selected[role].clone());
                        }
                    }
                    if m.expression(role) != *expr {
                        m.selected[role].set(BTreeSet::new());
                        m.custom[role].set(if expr.is_empty() {
                            vec![]
                        } else {
                            vec![expr.clone()]
                        });
                    }
                }
                choices.push(Selection {
                    id: m.upload.id.clone(),
                    protein_selection: selection.protein_selection.clone(),
                    ligand_selection: selection.ligand_selection.clone(),
                });
            }
        }
        let mut confirmed = memo.map_or([true; 6], |w| w.confirmed);
        confirmed[Page::Submit as usize] = false;
        let components_confirmed = confirmed[Page::Components as usize];
        let retain_protein = memo.is_some_and(|w| w.retained_protein) && !components_confirmed;
        if retain_protein {
            choices.retain(|s| !s.protein_selection.is_empty());
            for s in &mut choices {
                s.ligand_selection.clear();
            }
        }
        let part = if (components_confirmed || retain_protein)
            && choices
                .iter()
                .any(|s| !s.protein_selection.is_empty() || !s.ligand_selection.is_empty())
        {
            let mut part: Partition = api::post("/api/partition", &choices, None).await?;
            if let Some(protein) = &mut part.protein {
                protein.mark_duplicate_numbers();
            }
            Some(part)
        } else {
            None
        };
        if memo.is_none() {
            confirmed[Page::Protein as usize] = part.as_ref().is_some_and(|p| p.protein.is_some());
            confirmed[Page::Ligands as usize] =
                part.as_ref().is_some_and(|p| !p.ligands.is_empty());
        }
        let mut edits = BTreeMap::new();
        for edit in p.components.edited_ligands {
            if edit.ligand == 0 || edit.ligand > part.as_ref().map_or(0, |p| p.ligands.len()) {
                return Err("Unknown edited ligand in project.".into());
            }
            let cif = match edit.content {
                EditContent::Inline { cif } => cif,
                EditContent::External { file } => {
                    read_text(self.files.get(&file).ok_or("Missing edited ligand")?).await?
                }
            };
            if edits.insert(edit.ligand - 1, cif).is_some() {
                return Err("Duplicate edited ligand.".into());
            }
        }
        let membrane = if let Some(m) = p.membrane {
            if !["leaflet", "total"].contains(&m.normalization.as_str()) {
                return Err("Unknown membrane normalization.".into());
            }
            for row in &m.lipid_weights {
                if !ui
                    .catalog
                    .with_untracked(|c| c.iter().any(|l| l.id == row.id))
                {
                    return Err(format!("Unknown lipid {}.", row.id));
                }
            }
            Some(Membrane {
                rows: m.lipid_weights,
                per_leaflet: m.normalization == "leaflet",
                size_nm: m.size_nm,
                margin_nm: m.xy_margin_nm,
                balancing_lipid: m.balancing_lipid,
            })
        } else {
            None
        };
        let a = p.assembly;
        let solvent = a.add_solvent.then(|| Solvent {
            waters_per_lipid: a.waters_per_lipid.unwrap_or(50.),
            clearance_nm: a.water_clearance_nm.unwrap_or(1.),
            concentration: a.concentration_molar.unwrap_or(0.15),
            salt: a.salt.unwrap_or_else(|| "NaCl".into()),
            neutralize: a.neutralize.unwrap_or(true),
        });
        let name = self.name.trim_end_matches(".toml").to_string();
        let plan = Plan {
            project: name,
            protein: p.protein.unwrap_or_default(),
            partition: part
                .as_ref()
                .filter(|_| components_confirmed)
                .map(|p| p.id.clone()),
            edits,
            solvent,
            membrane,
        };
        let page = memo
            .and_then(|w| Page::ALL.into_iter().find(|p| p.slug() == w.page))
            .unwrap_or(Page::Submit);
        let active = memo.map_or(0, |w| w.active_ligand).min(
            part.as_ref()
                .map_or(0, |p| p.ligands.len().saturating_sub(1)),
        );
        ui.solvent_draft.set(
            plan.solvent
                .clone()
                .or_else(|| memo?.disabled_solvent.clone())
                .unwrap_or_else(|| Plan::default().solvent.unwrap()),
        );
        ui.saved_membrane.set_value(
            plan.membrane
                .clone()
                .or_else(|| memo?.disabled_membrane.clone())
                .unwrap_or_else(|| Plan::default().membrane.unwrap()),
        );
        ui.files.set(sources);
        ui.part.set(part);
        ui.plan.set(plan);
        ui.ligand.set(active);
        ui.project_revision.update(|v| *v = v.wrapping_add(1));
        ui.confirmed.set(confirmed);
        ui.token.set(p.token.trim().into());
        ui.logs.set(vec![]);
        ui.result.set(None);
        for e in ui.errors {
            e.set(String::new());
        }
        let href = format!("/#{}", page.slug());
        window()
            .history()
            .and_then(|h| h.push_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&href)))
            .map_err(|_| "Could not open project page.")?;
        route(ui);
        if page == Page::Ligands {
            ui.show_ligand(active);
        }
        Ok(())
    }
}

// Browser directory uploads supply paths relative to the selected directory.
fn input_path(document: &str, reference: &str) -> Result<String, String> {
    let reference_path = reference.replace('\\', "/");
    if reference_path.starts_with('/') || reference_path.as_bytes().get(1) == Some(&b':') {
        return Err(format!(
            "The browser cannot resolve the absolute path {reference}. Use a path relative to the project TOML."
        ));
    }
    let mut parts: Vec<_> = document.split('/').collect();
    parts.pop();
    for part in reference_path.split('/') {
        match part {
            "" | "." => (),
            ".." => {
                if parts.pop().is_none() {
                    return Err(format!("{reference} is outside the selected directory."));
                }
            }
            name => parts.push(name),
        }
    }
    Ok(parts.join("/"))
}

use wasm_bindgen::prelude::{JsValue, wasm_bindgen};

#[wasm_bindgen(module = "/src/project_directory.js")]
extern "C" {
    #[wasm_bindgen(js_name = supportsDirectoryPicker)]
    fn supports_directory_picker() -> bool;
    #[wasm_bindgen(catch, js_name = pickProjectDirectory)]
    async fn pick_directory() -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = listProjectDocuments)]
    async fn list_documents(root: &JsValue) -> Result<js_sys::Array, JsValue>;
    #[wasm_bindgen(catch, js_name = openProjectFile)]
    async fn open_file(root: &JsValue, path: &str) -> Result<JsValue, JsValue>;
}

#[derive(Clone)]
enum ProjectDirectory {
    Handle(JsValue),
    Files(LocalFiles),
}
impl ProjectDirectory {
    async fn file(&self, path: &str) -> Result<Option<web_sys::File>, String> {
        match self {
            Self::Files(files) => Ok(files.get(path).cloned()),
            Self::Handle(root) => Ok(open_file(root, path)
                .await
                .map_err(|_| format!("Could not read {path} in the selected folder."))?
                .dyn_into::<web_sys::File>()
                .ok()),
        }
    }
}

async fn load_project(
    ui: Ui,
    document: String,
    directory: &ProjectDirectory,
) -> Result<Option<String>, String> {
    let doc = directory
        .file(&document)
        .await?
        .ok_or("Project TOML is missing.")?;
    let text = read_text(&doc).await?;
    let header: toml::Table =
        toml::from_str(&text).map_err(|e: toml::de::Error| e.message().to_owned())?;
    if header.contains_key("membrane") {
        load_catalog(ui).await?;
    }
    let (project, warning) =
        if header.get("format_version").is_none() && header.contains_key("membrane") {
            let (project, warning) = ui.catalog.with_untracked(|c| import_counts(&text, c))?;
            (project, Some(warning))
        } else {
            (parse(&text)?, None)
        };
    let references: BTreeSet<_> = project
        .components
        .selections
        .iter()
        .map(|s| s.file.as_str())
        .chain(
            project
                .components
                .edited_ligands
                .iter()
                .filter_map(|e| match &e.content {
                    EditContent::External { file } => Some(file.as_str()),
                    EditContent::Inline { .. } => None,
                }),
        )
        .collect();
    let mut files = LocalFiles::new();
    let mut errors = Vec::new();
    for name in references {
        match input_path(&document, name) {
            Ok(path) => match directory.file(&path).await? {
                Some(file) => {
                    files.insert(name.to_owned(), file);
                }
                None => errors.push(format!("File not found: {name}")),
            },
            Err(error) => errors.push(error),
        }
    }
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    Pending {
        name: doc.name(),
        project,
        files,
    }
    .restore(ui)
    .await?;
    Ok(warning)
}

#[component]
pub(super) fn ProjectFiles(ui: Ui) -> impl IntoView {
    let picker = NodeRef::<leptos::html::Input>::new();
    picker.on_load(|input| {
        let _ = input.set_attribute("webkitdirectory", "");
    });
    let directory = StoredValue::new_local(ProjectDirectory::Files(LocalFiles::new()));
    let native = RwSignal::new(supports_directory_picker());
    let choosing = RwSignal::new(false);
    let documents = RwSignal::new(Vec::<String>::new());
    let message = RwSignal::new(String::new());
    let failed = RwSignal::new(false);
    let import_dialog = Modal::new();
    let import_warning = RwSignal::new(String::new());
    let load = move |path: String| {
        if path.is_empty() {
            return;
        }
        ui.task(async move {
            let files = directory.get_value();
            match load_project(ui, path.clone(), &files).await {
                Ok(warning) => {
                    failed.set(false);
                    if let Some(warning) = warning {
                        message.set(String::new());
                        import_warning.set(warning);
                        import_dialog.open();
                    } else {
                        message.set(format!("Loaded {path}."));
                    }
                }
                Err(e) => {
                    failed.set(true);
                    message.set(e);
                }
            }
            Ok(())
        });
    };
    let selected = move |source: ProjectDirectory, tomls: Vec<String>| {
        directory.set_value(source);
        documents.set(tomls.clone());
        message.set(String::new());
        failed.set(tomls.is_empty());
        match tomls.as_slice() {
            [] => message.set("No project TOML was found in the selected directory.".into()),
            [path] => load(path.clone()),
            _ => (),
        }
    };
    let picked = move |e: leptos::ev::Event| {
        let input = event_target::<HtmlInputElement>(&e);
        let Some(list) = input.files() else { return };
        if list.length() == 0 {
            return;
        }
        let mut files = LocalFiles::new();
        for file in (0..list.length()).filter_map(|i| list.item(i)) {
            let relative = js_sys::Reflect::get(&file, &"webkitRelativePath".into())
                .ok()
                .and_then(|v| v.as_string())
                .unwrap_or_default();
            if let Some((_, path)) = relative.split_once('/') {
                files.insert(path.to_owned(), file);
            }
        }
        input.set_value("");
        let mut tomls: Vec<_> = files
            .keys()
            .filter(|path| path.to_ascii_lowercase().ends_with(".toml"))
            .cloned()
            .collect();
        if tomls.iter().any(|name| !name.contains('/')) {
            tomls.retain(|name| !name.contains('/'));
        }
        selected(ProjectDirectory::Files(files), tomls);
    };
    let choose = move |_| {
        if !native.get_untracked() {
            if let Some(input) = picker.get_untracked() {
                input.click();
            }
            return;
        }
        choosing.set(true);
        spawn_local(async move {
            match pick_directory().await {
                Ok(root) => match list_documents(&root).await {
                    Ok(paths) => selected(
                        ProjectDirectory::Handle(root),
                        paths.iter().filter_map(|v| v.as_string()).collect(),
                    ),
                    Err(_) => {
                        failed.set(true);
                        message.set("Could not read the selected folder.".into());
                    }
                },
                Err(error) => {
                    let kind = js_sys::Reflect::get(&error, &"name".into())
                        .ok()
                        .and_then(|v| v.as_string());
                    if kind.as_deref() == Some("SecurityError") {
                        native.set(false);
                        failed.set(true);
                        message.set("Use Load again to open the browser’s folder picker.".into());
                    } else if kind.as_deref() != Some("AbortError") {
                        failed.set(true);
                        message.set("Could not open the selected folder.".into());
                    }
                }
            }
            choosing.set(false);
        });
    };
    let save = move |_| {
        ui.task(async move {
            match save_project(ui).await {
                Ok(()) => {
                    failed.set(false);
                    message.set("Project TOML saved.".into());
                }
                Err(e) => {
                    failed.set(true);
                    message.set(e);
                }
            }
            Ok(())
        })
    };
    let busy = move || ui.busy.get() || choosing.get();
    let tooltip_dismissed = RwSignal::new(false);
    view! {
        <span class="project-file-tools">
            <button
                type="button"
                class="secondary project-icon"
                title=move || native.get().then_some("Load project")
                aria-label="Load project"
                disabled=busy
                aria-describedby=move || (!native.get()).then_some("folder-upload-note")
                on:focus=move |_| tooltip_dismissed.set(false)
                on:pointerenter=move |_| tooltip_dismissed.set(false)
                on:keydown=move |ev| {
                    if ev.key() == "Escape" {
                        tooltip_dismissed.set(true);
                    }
                }
                on:click=choose
            >
                <svg viewBox="0 0 24 24" aria-hidden="true">
                    <path d="M3 19V5h7l2 3h8v3M3 19l3-8h16l-3 8H3z" />
                </svg>
            </button>
            <span
                id="folder-upload-note"
                role="tooltip"
                hidden=move || native.get() || tooltip_dismissed.get()
            >
                "Your browser asks about the whole folder. The builder uploads only the molecular inputs listed in the project TOML."
            </span>
            <button
                type="button"
                class="secondary project-icon"
                title="Save project"
                aria-label="Save project"
                disabled=busy
                on:click=save
            >
                <svg viewBox="0 0 24 24" aria-hidden="true">
                    <path d="M4 3h13l4 4v14H3V3h1zm3 0v6h9V3M7 21v-8h10v8" />
                </svg>
            </button>
            <input
                node_ref=picker
                id="load-project-file"
                type="file"
                multiple
                hidden
                on:change=picked
            />
        </span>
        <label class="project-document" hidden=move || documents.with(|v| v.len() < 2)>
            "Project file"
            {move || {
                let paths = documents.get();
                view! {
                    <select disabled=busy on:change=move |e| load(event_target_value(&e))>
                        <option value="">"Select a TOML file…"</option>
                        {paths
                            .into_iter()
                            .map(|path| {
                                view! { <option value=path.clone()>{path.clone()}</option> }
                            })
                            .collect_view()}
                    </select>
                }
            }}
        </label>
        <span
            class="project-file-status"
            class:error=move || failed.get()
            role="status"
            hidden=move || message.with(String::is_empty)
        >
            {move || message.get()}
        </span>
        <dialog
            id="import-warning"
            role="alertdialog"
            aria-labelledby="import-warning-title"
            aria-describedby="import-warning-text"
            node_ref=import_dialog.0
        >
            <h2 id="import-warning-title">"Membrane import warning"</h2>
            <p id="import-warning-text">{move || import_warning.get()}</p>
            <form method="dialog">
                <button type="submit" autofocus>
                    "OK"
                </button>
            </form>
        </dialog>
    }
}
