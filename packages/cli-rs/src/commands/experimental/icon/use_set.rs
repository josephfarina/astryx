//! Port of `api/icon/use/use.mjs` (`icon.use`) and its receipt.

use super::api::{self, ierr, IconError, IconSet};
use crate::cli::command::{Out, Suggestion};
use crate::cli::format::text;
use crate::discovery::icon_set_discovery::{self as isd, WithdrawnIconSet};
use crate::discovery::nodepath as np;
use crate::json::{Map, Value};

/// `oneSet(sets, withdrawn, selector)`: the one installed set a selector
/// names, or the error that says why not.
fn one_set<'a>(sets: &'a [IconSet], withdrawn: &[WithdrawnIconSet], selector: &str) -> Result<&'a IconSet, IconError> {
    let named = api::sets_named(sets, selector);
    if named.is_empty() {
        return Err(api::unusable_set(sets, withdrawn, selector));
    }
    if named.len() > 1 {
        return Err(ierr(
            format!("Two installed packages ship an icon set named \"{selector}\"; name it with its package."),
            named.iter().map(|s| Suggestion::new(api::icon_set_key(s), format!("the set in {}", s.package))).collect(),
            "ERR_INVALID_ARGUMENT",
        ));
    }
    Ok(named[0])
}

fn default_variant(set: &IconSet) -> Option<String> {
    set.data.get("default").and_then(|d| d.get("variant")).and_then(|v| v.as_str()).map(String::from)
}

fn declared_variants(set: &IconSet) -> Vec<String> {
    set.data.get("variants").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// `checkVariant(main, selector, backups, variant)`: refuse a variant the
/// main set does not declare.
fn check_variant(main: &IconSet, selector: &str, backups: &[String], variant: &str) -> Result<(), IconError> {
    if crate::commands::gap_report::api::js_trim(variant).is_empty() {
        return Err(ierr(
            "Name the variant every icon draws, or leave out --variant",
            vec![Suggestion::new("astryx experimental icon --list", "each installed set's variants")],
            "ERR_INVALID_ARGUMENT",
        ));
    }
    let declared = declared_variants(main);
    if declared.iter().any(|d| d == variant) {
        return Ok(());
    }
    let fallback = default_variant(main);
    let key = api::icon_set_key(main);
    if declared.is_empty() {
        return Err(ierr(
            format!("Icon set \"{key}\" declares no variants: it draws one look, so it takes no --variant."),
            vec![Suggestion::new(isd::icon_use_command(selector, backups, None), "use it in its one look")],
            "ERR_INVALID_ARGUMENT",
        ));
    }
    Err(ierr(
        format!("Icon set \"{key}\" declares no \"{variant}\" variant. Its variants: {}.", declared.join(", ")),
        declared
            .iter()
            .map(|each| {
                Suggestion::new(
                    isd::icon_use_command(selector, backups, Some(each)),
                    if Some(each) == fallback.as_ref() { format!("its default look, {each}") } else { format!("its {each} look") },
                )
            })
            .collect(),
        "ERR_INVALID_ARGUMENT",
    ))
}

/// `iconUse(selector, {cwd, backups, variant})`.
pub fn icon_use(selector: Option<&str>, cwd: &str, backups: &[String], variant: Option<&str>) -> Result<Value, IconError> {
    let selector = selector.unwrap_or("");
    if crate::commands::gap_report::api::js_trim(selector).is_empty() {
        return Err(ierr(
            "Name the icon set to use",
            vec![
                Suggestion::new("astryx experimental icon --list", "list the installed sets"),
                Suggestion::new(isd::ICON_USE_ORDER_COMMAND, "choose a main set and backup sets, in order"),
            ],
            "ERR_MISSING_ARGUMENT",
        ));
    }
    api::refuse_outside_project(cwd, "experimental icon use", "the app project")?;
    let project = crate::discovery::project::Project::load(&np::resolve1(cwd)).map_err(|m| ierr(m, vec![], "ERR_UNKNOWN"))?;
    let (sets, withdrawn, _) = isd::project_icon_sets(&project);
    let configured = project.config.get("experimental").and_then(|e| e.get("iconVariant")).filter(|v| !v.is_null()).cloned();
    let project_dir = api::find_project_dir(cwd);
    let main = one_set(&sets, &withdrawn, selector)?;
    let mut backup_sets: Vec<&IconSet> = Vec::new();
    for each in backups {
        backup_sets.push(one_set(&sets, &withdrawn, each)?);
    }
    let mut listed: Vec<&IconSet> = vec![main];
    listed.extend(backup_sets.iter().copied());
    let same = |a: &IconSet, b: &IconSet| a.key() == b.key();
    let repeated = listed.iter().enumerate().find(|(index, set)| listed.iter().position(|o| same(o, set)) != Some(*index)).map(|(_, s)| *s);
    if let Some(r) = repeated {
        return Err(ierr(
            format!("\"{}\" is in the list twice; name each set once, the main set first.", api::icon_set_key(r)),
            vec![Suggestion::new(isd::ICON_USE_ORDER_COMMAND, "each set once, in order")],
            "ERR_INVALID_ARGUMENT",
        ));
    }
    if let Some(v) = variant {
        check_variant(main, selector, backups, v)?;
    }
    let value = if !backups.is_empty() {
        Value::Array(std::iter::once(selector.to_string()).chain(backups.iter().cloned()).map(Value::String).collect())
    } else {
        Value::String(selector.to_string())
    };
    // One write: the sets, and the look, which is removed when none is named.
    let mut fields: Vec<(String, Option<Value>)> = vec![("experimental.iconSet".into(), Some(value.clone()))];
    if let Some(v) = variant {
        fields.push(("experimental.iconVariant".into(), Some(Value::String(v.to_string()))));
    } else if configured.is_some() {
        fields.push(("experimental.iconVariant".into(), None));
    }
    let written = crate::discovery::config_writer::set_config_values(&project_dir, &fields, false).map_err(|e| {
        // A protected config, or an unreadable protection source, keeps the
        // stable code every consumer-file writer uses.
        let code = match e.code.as_deref() {
            Some(c @ ("ERR_CODEMOD_PROTECTED" | "ERR_CODEMOD_PROTECTION_SOURCE")) => c.to_string(),
            _ => "ERR_WRITE_FAILED".to_string(),
        };
        ierr(e.message, vec![], &code)
    })?;
    let previous_variant = written.previous.get(1).cloned().flatten();
    // An older CLI the project may still run refuses the value just written.
    let warning = np::read_json(&np::join2(&project_dir, "package.json"))
        .and_then(|pkg| crate::discovery::cli_requirement::project_icon_set_cli_warning(&pkg, value.is_array(), variant.is_some()));
    // Doctor fails a project that installs several sets and leaves one out.
    let unlisted_sets: Vec<&IconSet> = sets.iter().filter(|s| !listed.iter().any(|l| same(l, s))).collect();
    let left = if unlisted_sets.is_empty() { None } else { Some(isd::unlisted_icon_sets(&sets, main, &backup_sets, &unlisted_sets, variant)) };
    let theme_map = variant.and_then(|v| crate::discovery::icon_set_theme_maps::look_theme_map(&main.data, Some(v)));
    let mut d = Map::new();
    d.insert("iconSet".into(), Value::String(selector.to_string()));
    d.insert("set".into(), Value::String(api::icon_set_key(main)));
    d.insert(
        "backups".into(),
        Value::Array(
            backups
                .iter()
                .enumerate()
                .map(|(i, each)| {
                    let mut m = Map::new();
                    m.insert("iconSet".into(), Value::String(each.clone()));
                    m.insert("set".into(), Value::String(api::icon_set_key(backup_sets[i])));
                    Value::Object(m)
                })
                .collect(),
        ),
    );
    d.insert("variant".into(), variant.map(|v| Value::String(v.into())).unwrap_or(Value::Null));
    d.insert("config".into(), Value::String(np::relative(&project_dir, &written.file).replace('\\', "/")));
    d.insert("created".into(), Value::Bool(written.created));
    d.insert("previous".into(), written.previous.first().cloned().flatten().unwrap_or(Value::Null));
    d.insert("previousVariant".into(), previous_variant.filter(|v| v.is_string()).unwrap_or(Value::Null));
    d.insert("changed".into(), Value::Bool(written.changed));
    d.insert("unlisted".into(), Value::Array(unlisted_sets.iter().map(|s| Value::String(api::icon_set_key(s))).collect()));
    if let Some(v) = variant {
        d.insert(
            "looks".into(),
            Value::Array(
                listed
                    .iter()
                    .map(|set| {
                        let mut m = Map::new();
                        m.insert("set".into(), Value::String(api::icon_set_key(set)));
                        m.insert("variant".into(), isd::icon_set_look(set, v).map(Value::String).unwrap_or(Value::Null));
                        Value::Object(m)
                    })
                    .collect(),
            ),
        );
    }
    if let Some(t) = theme_map {
        let mut m = Map::new();
        m.insert("module".into(), main.data.get("module").cloned().unwrap_or(Value::Null));
        m.insert("export".into(), Value::String(t));
        d.insert("themeMap".into(), Value::Object(m));
    }
    if let Some((problem, _, fix)) = left {
        d.insert("next".into(), Value::String(format!("{problem}. {fix}")));
    }
    if let Some(w) = warning {
        d.insert("warning".into(), Value::String(w));
    }
    Ok(Value::Object(d))
}

fn st(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

/// The `experimental icon use` receipt.
pub fn print_use(_cwd: &std::path::Path, out: &mut Out, data: &Value) {
    let backups = data.get("backups").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let shown = |v: &Value| -> String {
        match v {
            Value::Array(_) => crate::json::stringify(v, 0),
            other => format!("\"{}\"", crate::cli::format::js_string(other)),
        }
    };
    let main = format!("\"{}\" ({})", st(data, "iconSet"), st(data, "set"));
    let order = if !backups.is_empty() {
        format!("main set {main}, then {}", backups.iter().map(|b| format!("\"{}\" ({})", st(b, "iconSet"), st(b, "set"))).collect::<Vec<_>>().join(", then "))
    } else {
        main
    };
    let written = if !backups.is_empty() {
        Value::Array(std::iter::once(data["iconSet"].clone()).chain(backups.iter().map(|b| b["iconSet"].clone())).collect())
    } else {
        data["iconSet"].clone()
    };
    let previous = data.get("previous").cloned().unwrap_or(Value::Null);
    let set_changed = crate::json::stringify(&previous, 0) != crate::json::stringify(&written, 0);
    let variant = data.get("variant").and_then(|v| v.as_str()).map(String::from);
    let previous_variant = data.get("previousVariant").and_then(|v| v.as_str()).map(String::from);
    let variant_changed = data.get("previousVariant") != data.get("variant");
    let config = st(data, "config");
    let mut blocks = vec![text(&if set_changed {
        format!(
            "[ok] experimental.iconSet is now {order} in {config}{}.",
            if data.get("created") == Some(&Value::Bool(true)) { ", created" } else { "" }
        )
    } else {
        format!("[ok] experimental.iconSet already names {order} in {config}.")
    })];
    if !backups.is_empty() {
        blocks.push(text("A copied template takes each icon from the first set in this order that has its meaning."));
    }
    if crate::discovery::paths::js_truthy(Some(&previous)) && set_changed {
        blocks.push(text(&format!("It was {}.", shown(&previous))));
    }
    if let Some(v) = variant.as_deref().filter(|v| !v.is_empty()) {
        blocks.push(text(&if variant_changed {
            format!(
                "[ok] experimental.iconVariant is now \"{v}\"{}: every icon draws its {v} look where its set has one.",
                previous_variant.as_deref().filter(|p| !p.is_empty()).map(|p| format!(" (it was \"{p}\")")).unwrap_or_default()
            )
        } else {
            format!("[ok] experimental.iconVariant already names \"{v}\".")
        }));
    } else if let Some(p) = previous_variant.as_deref().filter(|p| !p.is_empty()) {
        blocks.push(text(&format!("[ok] Removed experimental.iconVariant (it was \"{p}\"): each set draws its default look.")));
    }
    for look in data.get("looks").and_then(|v| v.as_array()).into_iter().flatten() {
        if look.get("variant") == data.get("variant") {
            continue;
        }
        blocks.push(text(&match look.get("variant").and_then(|v| v.as_str()).filter(|v| !v.is_empty()) {
            Some(used) => format!(
                "[note] {} declares no \"{}\" variant: its icons draw its default look, {used}.",
                st(look, "set"),
                variant.clone().unwrap_or_default()
            ),
            None => format!("[note] {} declares no variants: its icons draw its one look.", st(look, "set")),
        }));
    }
    if let Some(t) = data.get("themeMap").filter(|v| v.is_object()) {
        blocks.push(text(&format!(
            "A theme draws the built-in icons in this look with `icons: {}` (import {{{}}} from '{}').",
            st(t, "export"),
            st(t, "export"),
            st(t, "module")
        )));
    }
    if let Some(n) = data.get("next").and_then(|v| v.as_str()) {
        blocks.push(text(&format!("[warn] {n}")));
    }
    if let Some(w) = data.get("warning").and_then(|v| v.as_str()) {
        blocks.push(text(&format!("[warn] {w}")));
    }
    out.emit(&blocks);
}
