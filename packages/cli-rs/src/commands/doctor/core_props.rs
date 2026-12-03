//! The props the project's own source gives Core components that they do not
//! take (`findUnknownCoreProps` in `api/doctor/_adapter.mjs` and
//! `checkCoreProps` in `api/doctor/doctor.mjs`).

use super::source_files::{list_project_source_files, ListOptions, SOURCE_FILE_LIMIT};
use super::{Check, Status};

/// One prop a Core component does not take.
#[derive(Debug, Clone)]
pub struct UnknownCoreProp {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub component: String,
    pub prop: String,
    pub suggestion: Option<String>,
}

/// The scan's result: what it found, how many props it read, or why it
/// checked none.
#[derive(Debug, Clone)]
pub struct CorePropsScan {
    pub found: Vec<UnknownCoreProp>,
    pub uses: usize,
    pub skipped: Option<String>,
}

fn not_checked(reason: &str) -> CorePropsScan {
    CorePropsScan { found: vec![], uses: 0, skipped: Some(format!("{reason}, so the props were not checked.")) }
}

/// `findUnknownCoreProps(projectDir)`: None when the scan could not run.
pub fn find_unknown_core_props(project_dir: &str) -> Option<CorePropsScan> {
    let files = list_project_source_files(project_dir, "", ListOptions::default());
    if files.len() >= SOURCE_FILE_LIMIT {
        return Some(not_checked("the project has more source files than doctor reads"));
    }
    match super::ts::find_typescript(&[project_dir]) {
        None => Some(CorePropsScan {
            found: vec![],
            uses: 0,
            skipped: Some(format!(
                "TypeScript is not installed in this project, so the props were not checked. {}",
                super::ts::TYPESCRIPT_FIX
            )),
        }),
        Some(super::ts::Found::Unusable(version)) => Some(CorePropsScan {
            found: vec![],
            uses: 0,
            skipped: Some(super::ts::unusable_reason(&version, "the props were not checked")),
        }),
        // TEMP: the judge (`judgeCoreProps`) is not ported yet; a scan that
        // cannot run leaves the check out.
        Some(super::ts::Found::Module { .. }) => None,
    }
}

/// How many props the warning names before it counts the rest.
const PROPS_NAMED: usize = 8;

/// `checkCoreProps(ctx)`.
pub fn check_core_props(scan: &CorePropsScan) -> Check {
    let id = "core-props";
    let label = "Core props";
    if let Some(skipped) = &scan.skipped {
        return Check::new(id, label, Status::Info, format!("Not checked: {skipped}"));
    }
    let count = scan.found.len();
    if count == 0 {
        return Check::new(
            id,
            label,
            Status::Pass,
            format!("No prop was found that a Core component does not take ({} prop{} read).", scan.uses, if scan.uses == 1 { "" } else { "s" }),
        );
    }
    let named: Vec<String> = scan
        .found
        .iter()
        .take(PROPS_NAMED)
        .map(|u| {
            format!(
                "{}:{} {} has no `{}`{}",
                u.file,
                u.line,
                u.component,
                u.prop,
                u.suggestion.as_ref().map(|s| format!(" (did you mean `{s}`?)")).unwrap_or_default()
            )
        })
        .collect();
    let rest = count - named.len();
    Check::new(
        id,
        label,
        Status::Warn,
        format!(
            "{count} prop{} a Core component does not take: {}{}.",
            if count == 1 { "" } else { "s" },
            named.join(", "),
            if rest > 0 { format!(", and {rest} more") } else { String::new() }
        ),
    )
    .fix("Give each component a prop it takes: `astryx component <Name>` lists them. A prop the component does not take does nothing.")
}
