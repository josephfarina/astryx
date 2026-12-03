//! Build's environment access (`api/build/_adapter.mjs`): templates,
//! components, search, setup notes, and the checked-in weights.
//! `RealEnv` reads them from their owners (search, template discovery and
//! needs).

use super::blocks::BlockPickerWeights;
use super::shellcall::ShellWeights;
use super::signals::{BuildEnv, BuildError, Scored, SearchCore, Templates};
use super::weights::WeightsFile;
use super::words::{BlockTemplate, ComponentWords, NamedTemplate, PageTemplate};
use crate::json::Value;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// `loadWeights()`: kit/weights.json, null when absent or malformed.
pub fn load_weights(cli_root: &Path) -> Option<&'static WeightsFile> {
    static W: OnceLock<Option<WeightsFile>> = OnceLock::new();
    W.get_or_init(|| read_json(&cli_root.join("api/build/kit/weights.json")).and_then(|v| WeightsFile::from_json(&v)))
        .as_ref()
}

/// `loadBlockPicker()`: blocks/blocks.weights.json, null when absent or malformed.
pub fn load_block_picker(cli_root: &Path) -> Option<&'static BlockPickerWeights> {
    static W: OnceLock<Option<BlockPickerWeights>> = OnceLock::new();
    W.get_or_init(|| {
        read_json(&cli_root.join("api/build/blocks/blocks.weights.json")).and_then(|v| BlockPickerWeights::from_json(&v))
    })
    .as_ref()
}

/// `loadShellWeights()`: kit/shell.weights.json, null when absent or unreadable.
pub fn load_shell_weights(cli_root: &Path) -> Option<&'static ShellWeights> {
    static W: OnceLock<Option<ShellWeights>> = OnceLock::new();
    W.get_or_init(|| read_json(&cli_root.join("api/build/kit/shell.weights.json")).and_then(|v| ShellWeights::from_json(&v)))
        .as_ref()
}

pub struct RealEnv<'a> {
    pub cwd: PathBuf,
    pub cli_root: PathBuf,
    pub inv: &'a crate::cli::command::Invocation,
}

impl<'a> RealEnv<'a> {
    pub fn new(inv: &'a crate::cli::command::Invocation) -> RealEnv<'a> {
        RealEnv { cwd: inv.cwd.clone(), cli_root: inv.cli_root.clone(), inv }
    }
    fn cwd_str(&self) -> String {
        self.cwd.to_string_lossy().into_owned()
    }
}

impl RealEnv<'_> {
    /// Each description as `astryx docs` shows a doc's text: links and doc
    /// tokens rendered (`linkOwnedTexts`).
    fn link_owned_texts(&self, items: &[(String, String)]) -> Vec<String> {
        use crate::discovery::doc_compiler::links::{link_fields, render_tokens};
        if !items.iter().any(|(t, _)| t.contains("{@link")) {
            return items.iter().map(|(t, _)| render_tokens(t, None)).collect();
        }
        let cwd = self.cwd_str();
        let finder = crate::commands::docs::link_resolver(&cwd);
        let declared: Vec<(String, String)> = crate::commands::component::deps::load_integrations_safely(&self.cwd)
            .into_iter()
            .filter_map(|i| i.provider_id.clone().map(|p| (i.name.clone(), p)))
            .collect();
        items
            .iter()
            .map(|(text, package)| {
                if !text.contains("{@") {
                    return text.clone();
                }
                let pid = declared.iter().find(|(n, _)| n == package).map(|(_, p)| p.as_str());
                let provider = crate::commands::component::links::component_link_provider(package, pid);
                let mut f = |t: &str| finder.resolve(t, &provider);
                let mut doc = crate::json::Map::new();
                doc.insert("description".into(), Value::String(text.clone()));
                let linked = link_fields(&Value::Object(doc), &mut f).0;
                linked.get("description").and_then(|d| d.as_str()).unwrap_or("").to_string()
            })
            .collect()
    }
}

impl BuildEnv for RealEnv<'_> {
    fn on_core(&self) -> bool {
        // TEMP: replace with the discovery lane's `runBase(cwd)` once
        // foundation/bases lands: a run is on Core unless a loaded integration
        // declares a base.
        match crate::discovery::project::Project::load(&self.cwd_str()) {
            Ok(p) => !p
                .loaded_integrations
                .iter()
                .any(|r| crate::discovery::integrations::has(r, "base") && !crate::discovery::integrations::has(r, "__loadError")),
            Err(_) => true,
        }
    }
    fn require_core(&self) -> Result<(), BuildError> {
        crate::discovery::paths::require_core_dir(&self.cwd_str()).map(|_| ()).map_err(|e| BuildError {
            message: e.message,
            code: e.code.to_string(),
            suggestions: vec![],
        })
    }
    fn search_core(&self, query: &str, kind: Option<&str>, limit: f64, ready_only: bool) -> Result<SearchCore, BuildError> {
        let a = crate::commands::search::search_core_with(query, &self.cwd, kind, Some(limit), ready_only).map_err(|e| BuildError {
            message: e.message,
            code: e.code,
            suggestions: e
                .suggestions
                .into_iter()
                .map(|(n, r)| crate::cli::command::Suggestion { name: n, reason: Some(r) })
                .collect(),
        })?;
        Ok(SearchCore {
            query: a.query,
            match_count: a.match_count as f64,
            results: a
                .results
                .into_iter()
                .map(|(entry, c)| Scored { entry, coverage: c.map(|(m, t)| (m as f64, t as f64)) })
                .collect(),
            searched_components: a.searched_components.map(|v| {
                v.into_iter().map(|(name, keywords, category)| ComponentWords { name, keywords, category }).collect()
            }),
        })
    }
    fn load_templates(&self) -> Templates {
        use crate::commands::template::discovery as td;
        let all = td::discover_all(&self.cli_root, &self.cwd_str());
        let described = self.link_owned_texts(&all.iter().map(|t| (t.description.clone(), t.pkg().to_string())).collect::<Vec<_>>());
        let display = |t: &td::Template| t.display_name.clone().filter(|d| !d.is_empty()).unwrap_or_else(|| t.name.clone());
        let mut out = Templates::default();
        for (t, description) in all.iter().zip(described) {
            if t.kind == "page" && !t.is_ready {
                out.not_ready_pages.push(NamedTemplate {
                    name: t.dir_name.clone(),
                    display_name: display(t),
                    category: t.category.clone(),
                    keywords: t.keywords.clone(),
                    description: description.clone(),
                });
            }
            if t.kind == "page" && t.is_ready {
                out.pages.push(PageTemplate {
                    name: t.dir_name.clone(),
                    display_name: display(t),
                    description: description.clone(),
                    package: t.pkg().to_string(),
                    category: t.category.clone(),
                    keywords: t.keywords.clone(),
                    hidden: t.hidden,
                    is_ready: t.is_ready,
                    file_path: t.file_path.clone(),
                    command: format!("astryx template {} --type page", t.replaces.as_ref().unwrap_or(&t.dir_name)),
                    ..Default::default()
                });
            }
            if t.kind == "block" {
                out.blocks.push(BlockTemplate {
                    name: t.dir_name.clone(),
                    package: t.pkg().to_string(),
                    display_name: t.name.clone(),
                    description,
                    command: format!("astryx template {} --type block", t.replaces.as_ref().unwrap_or(&t.dir_name)),
                    is_ready: t.is_ready,
                });
            }
        }
        out
    }
    fn load_components(&self) -> Vec<ComponentWords> {
        let Some(core) = crate::discovery::paths::find_core_dir(&self.cwd_str()) else { return Vec::new() };
        crate::commands::search::component_keywords(Path::new(&core), &self.cwd)
            .into_iter()
            .map(|(name, keywords, category)| ComponentWords { name, keywords, category })
            .collect()
    }
    fn template_setup_notes(&self, t: &PageTemplate) -> Vec<String> {
        match std::fs::read_to_string(&t.file_path) {
            Ok(source) => {
                let filled = crate::commands::template::placeholders::fill_template_placeholders(&source);
                crate::commands::template::needs::analyze(self.inv, &filled, &self.cwd_str()).notes
            }
            Err(_) => Vec::new(),
        }
    }
    fn page_destination(&self, id: &str) -> Option<String> {
        if !self.cwd.join("package.json").exists() {
            return None;
        }
        Some(crate::discovery::package_manager::quote_command_argument(
            &crate::discovery::template_destination::template_destination(&self.cwd, "page", id),
        ))
    }
    fn weights(&self) -> Option<&WeightsFile> {
        load_weights(&self.cli_root)
    }
    fn shell_weights(&self) -> Option<&ShellWeights> {
        load_shell_weights(&self.cli_root)
    }
    fn block_picker(&self) -> Option<&BlockPickerWeights> {
        load_block_picker(&self.cli_root)
    }
}

fn strs(v: Option<&Value>) -> Vec<String> {
    v.and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

