//! Which base a run reads, and which integrations build on it
//! (foundation/bases/resolve.mjs).

use super::{core_base, state, steps, CORE_BASE_NAME};
use crate::discovery::integrations::{has, s, Record};
use crate::discovery::nodepath as np;
use crate::json::Value;
use std::collections::HashMap;
use std::sync::Mutex;

/// The one base a run reads (`ActiveBase`).
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveBase {
    /// The package name.
    pub name: String,
    /// True for Core.
    pub core: bool,
    /// The package folder; None for Core, whose steps the CLI performs itself.
    pub dir: Option<String>,
    /// The package version, when known.
    pub version: Option<String>,
    /// Capability to module path, relative to `dir`, for the capabilities
    /// this CLI knows, in manifest order.
    pub adapters: Vec<(String, String)>,
    /// The steps the base serves.
    pub steps: Vec<String>,
}

/// `BaseResolution`: the base, or why none resolves.
#[derive(Debug, Clone, PartialEq)]
pub enum BaseResolution {
    Found(ActiveBase),
    Failed { code: &'static str, message: String },
}

impl BaseResolution {
    pub fn ok(&self) -> bool {
        matches!(self, BaseResolution::Found(_))
    }
    pub fn base(&self) -> Option<&ActiveBase> {
        match self {
            BaseResolution::Found(b) => Some(b),
            BaseResolution::Failed { .. } => None,
        }
    }
}

/// A package that failed to load, by a name it is known by, with its error.
pub type FailedToLoad = Vec<(String, String)>;

static CANDIDATES: Mutex<Option<HashMap<String, (Vec<Record>, FailedToLoad)>>> = Mutex::new(None);

/// `recordBaseCandidates(cwd, integrations, failedToLoad)`: keep the
/// integrations a project load found, before the base filter, so the run's
/// base resolves without loading the project again.
pub fn record_base_candidates(cwd: &str, integrations: &[Record], failed_to_load: FailedToLoad) {
    CANDIDATES.lock().unwrap().get_or_insert_with(HashMap::new).insert(np::resolve1(cwd), (integrations.to_vec(), failed_to_load));
}

/// `runBase(cwd)`: the base the run in `cwd` (the process's folder when
/// None) reads, from the integrations its last project load found.
pub fn run_base(cwd: Option<&str>) -> BaseResolution {
    let cwd = cwd.map(String::from).unwrap_or_else(|| std::env::current_dir().unwrap_or_default().to_string_lossy().into_owned());
    let recorded = CANDIDATES.lock().unwrap().as_ref().and_then(|m| m.get(&np::resolve1(&cwd)).cloned());
    let (integrations, failed) = recorded.unwrap_or_default();
    resolve_base(&cwd, &integrations, state::requested_base().as_deref(), &failed, &|| {
        crate::discovery::paths::installed_project_core_dir(&cwd).is_some()
    })
}

/// `isBaseIntegration(integration)`: does it declare `base`?
pub fn is_base_integration(r: &Record) -> bool {
    has(r, "base") && !has(r, "__loadError")
}

/// `baseOf(integration)`: a base integration as the run's base.
pub fn base_of(r: &Record) -> ActiveBase {
    let known = steps::base_capabilities();
    let adapters = match r.get("base").and_then(|b| b.get("adapters")) {
        Some(Value::Object(m)) => m
            .iter()
            .filter(|(k, _)| known.contains(&k.as_str()))
            .filter_map(|(k, v)| v.as_str().map(|f| (k.clone(), f.to_string())))
            .collect(),
        _ => Vec::new(),
    };
    ActiveBase {
        name: s(r, "name").unwrap_or("").to_string(),
        core: false,
        dir: s(r, "__packageDir").map(String::from),
        version: s(r, "version").map(String::from),
        adapters,
        // No command calls an adapter step, so a base other than Core serves
        // no step, whatever its adapters declare.
        steps: Vec::new(),
    }
}

/// `buildsOn(integration, baseNames)`: each base its package.json lists in
/// `peerDependencies`; with none, a base builds on no base and any other
/// integration builds on Core.
pub fn builds_on(r: &Record, base_names: &[String]) -> Vec<String> {
    let name = s(r, "name").unwrap_or("");
    let peers = s(r, "__packageDir")
        .and_then(|d| np::read_text(&np::join2(d, "package.json")))
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|p| p.get("peerDependencies").cloned());
    let on: Vec<String> = match peers {
        Some(Value::Object(m)) => m.keys().filter(|k| base_names.contains(k) && k.as_str() != name).cloned().collect(),
        _ => Vec::new(),
    };
    if !on.is_empty() {
        return on;
    }
    if is_base_integration(r) {
        Vec::new()
    } else {
        vec![CORE_BASE_NAME.to_string()]
    }
}

fn failed(code: &'static str, message: String) -> BaseResolution {
    BaseResolution::Failed { code, message }
}

fn ambiguous(names: &[String]) -> BaseResolution {
    failed(
        "ERR_BASE_AMBIGUOUS",
        format!(
            "This project installs more than one base and no Core: {}. Pick one with {}.",
            names.join(", "),
            names.iter().map(|n| format!("--base {n}")).collect::<Vec<_>>().join(" or ")
        ),
    )
}

fn is_bare_package_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('/') && !name.starts_with("@/") && !name.split('/').any(|s| s == "." || s == "..")
}

/// `resolveBase(...)`: `--base`, then the base an integration package builds
/// on, then the project's Core, then the project's one installed base, then
/// Core.
pub fn resolve_base(cwd: &str, integrations: &[Record], requested: Option<&str>, failed_to_load: &FailedToLoad, project_has_core: &dyn Fn() -> bool) -> BaseResolution {
    let bases: Vec<&Record> = integrations.iter().filter(|r| is_base_integration(r)).collect();
    if let Some(name) = requested {
        if name == CORE_BASE_NAME {
            return BaseResolution::Found(core_base());
        }
        if let Some(hit) = bases.iter().find(|r| s(r, "name") == Some(name)) {
            return BaseResolution::Found(base_of(hit));
        }
        let broken = integrations
            .iter()
            .find(|r| s(r, "name") == Some(name) && has(r, "__loadError"))
            .and_then(|r| r.get("__loadError").map(crate::cli::format::js_string))
            .or_else(|| failed_to_load.iter().find(|(n, _)| n == name).map(|(_, e)| e.clone()));
        if let Some(broken) = broken {
            return failed("ERR_BASE_NOT_FOUND", format!("--base {name}: its integration manifest does not load: {broken}"));
        }
        let installed = integrations.iter().any(|r| s(r, "name") == Some(name))
            || (is_bare_package_name(name) && crate::discovery::paths::find_node_modules_package(cwd, name).is_some());
        return failed(
            "ERR_BASE_NOT_FOUND",
            if installed {
                format!("--base {name}: the package is installed, but its integration manifest does not declare base.")
            } else {
                format!("--base {name}: the package is not installed in this project, in the package set that serves this run, or for this computer.")
            },
        );
    }
    if bases.is_empty() {
        return BaseResolution::Found(core_base());
    }
    let base_names = base_names(&bases);
    if let Some(local) = integrations.iter().find(|r| has(r, "__local") && !has(r, "__loadError")) {
        if is_base_integration(local) {
            return BaseResolution::Found(base_of(local));
        }
        let on = builds_on(local, &base_names);
        if on.iter().any(|n| n == CORE_BASE_NAME) {
            return BaseResolution::Found(core_base());
        }
        if on.len() == 1 {
            if let Some(hit) = bases.iter().find(|r| s(r, "name") == Some(on[0].as_str())) {
                return BaseResolution::Found(base_of(hit));
            }
        }
        if on.len() > 1 {
            return ambiguous(&on);
        }
    }
    if project_has_core() {
        return BaseResolution::Found(core_base());
    }
    let project_bases: Vec<&&Record> = bases.iter().filter(|r| !has(r, "__computer")).collect();
    match project_bases.len() {
        0 => BaseResolution::Found(core_base()),
        1 => BaseResolution::Found(base_of(project_bases[0])),
        _ => ambiguous(&project_bases.iter().map(|r| s(r, "name").unwrap_or("").to_string()).collect::<Vec<_>>()),
    }
}

fn base_names(bases: &[&Record]) -> Vec<String> {
    let mut names = vec![CORE_BASE_NAME.to_string()];
    names.extend(bases.iter().map(|r| s(r, "name").unwrap_or("").to_string()));
    names
}

/// One integration left out of a run, with the bases it builds on.
#[derive(Debug, Clone)]
pub struct LeftOut {
    pub integration: Record,
    pub builds_on: Vec<String>,
}

/// `splitForBase(integrations, base, bases)`: the integrations that are
/// `base` or build on it, and the ones left out. `bases` defaults to the
/// bases among `integrations`.
pub fn split_for_base(integrations: &[Record], base: &ActiveBase, bases: Option<&[Record]>) -> (Vec<Record>, Vec<LeftOut>) {
    let own: Vec<&Record> = match bases {
        Some(b) => b.iter().collect(),
        None => integrations.iter().filter(|r| is_base_integration(r)).collect(),
    };
    if own.is_empty() && base.core {
        return (integrations.to_vec(), Vec::new());
    }
    let names = base_names(&own);
    let mut kept = Vec::new();
    let mut left_out = Vec::new();
    for r in integrations {
        if s(r, "name") == Some(base.name.as_str()) {
            kept.push(r.clone());
            continue;
        }
        let on = builds_on(r, &names);
        if on.contains(&base.name) {
            kept.push(r.clone());
        } else {
            left_out.push(LeftOut { integration: r.clone(), builds_on: on });
        }
    }
    (kept, left_out)
}
