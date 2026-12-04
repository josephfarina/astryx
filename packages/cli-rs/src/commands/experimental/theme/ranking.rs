//! Which page templates `preview add` takes: ports of `pageTemplates`,
//! `pageNeeds`, `skipReason`, `showablePages`, `rankedPages`, `APP_PAGES`
//! and `namedTemplate` in api/theme-edit/_preview-app.mjs, over the build
//! ranking, the template search and the template list.

use super::context::{package_manager_add_line, refuse, Extra};
use super::normal::typo_near;
use super::preview::PREVIEW;
use crate::commands::template::ApiError;
use crate::discovery::nodepath as np;
use crate::json::Value;
use std::path::Path;

/// `CLEAR_FIT` (api/build/kit/start.mjs): the least fit a closest start
/// needs to be a clear one.
const CLEAR_FIT: f64 = 0.4;

/// A page a description or `--template` picked.
pub struct Pick {
    pub name: String,
    pub display_name: String,
    pub why: String,
}

/// One entry of the page template list.
pub struct Listed {
    pub id: String,
    pub name: Option<String>,
    pub category: String,
    pub description: String,
}

/// `pageTemplates(cwd)`: the page templates this project has.
pub fn page_templates(cwd: &str) -> Result<Vec<Listed>, ApiError> {
    let list = crate::commands::template::cmd::api_list(&crate::cli::env::cli_root(), cwd, Some("page"))?;
    Ok(list
        .iter()
        .map(|t| Listed {
            id: t["id"].as_str().unwrap_or("").to_string(),
            name: t.get("name").and_then(|n| n.as_str()).map(String::from),
            category: t.get("category").and_then(|c| c.as_str()).unwrap_or("").to_string(),
            description: t.get("description").and_then(|d| d.as_str()).unwrap_or("").to_string(),
        })
        .collect())
}

/// `template(id, {cwd, type: 'page'}).data.source`.
pub fn template_source(cwd: &str, id: &str) -> Result<String, ApiError> {
    crate::commands::template::cmd::api_source(&crate::cli::env::cli_root(), cwd, id, Some("page"))
}

/// `installDependenciesCommand(dir)`: the project's install of what its
/// package.json names.
fn install_dependencies_command(dir: &str) -> &'static str {
    match crate::discovery::package_manager::detect_package_manager(Some(dir)).as_str() {
        "pnpm" => "pnpm install",
        "yarn" => "yarn install",
        "bun" => "bun install",
        _ => "npm install",
    }
}

/// What a template page needs that the app lacks (`pageNeeds`).
pub struct PageNeeds {
    pub missing_packages: Vec<String>,
    pub not_installed: Vec<String>,
    pub install_command: Option<String>,
    pub install_guidance: Option<String>,
    pub no_command: bool,
    pub stylex_compiler: bool,
}

impl PageNeeds {
    /// The page can be shown here as it is.
    pub fn none(&self) -> bool {
        self.missing_packages.is_empty() && self.not_installed.is_empty() && !self.stylex_compiler
    }
}

/// `pageNeeds(cwd, source)`.
pub fn page_needs(cwd: &str, source: &str) -> PageNeeds {
    let pkgs = crate::commands::template::needs::imported_packages(source);
    let needs = crate::commands::template::needs::analyze(source, cwd);
    let mut declared: Vec<String> = Vec::new();
    if let Some(Value::Object(pkg)) = np::read_json(&np::join2(cwd, "package.json")) {
        for k in ["optionalDependencies", "peerDependencies", "dependencies", "devDependencies"] {
            if let Some(Value::Object(d)) = pkg.get(k) {
                declared.extend(d.keys().cloned());
            }
        }
    }
    let absent: Vec<String> = pkgs
        .iter()
        .filter(|p| {
            !needs.missing.contains(p)
                && !matches!(p.as_str(), "react" | "react-dom" | "next")
                && !p.starts_with("@astryxdesign/")
                && crate::discovery::paths::find_node_modules_package(cwd, p).is_none()
        })
        .cloned()
        .collect();
    let not_installed: Vec<String> = absent.iter().filter(|p| declared.contains(p)).cloned().collect();
    let undeclared: Vec<String> = absent.iter().filter(|p| !declared.contains(p)).cloned().collect();
    let mut missing_packages = needs.missing.clone();
    missing_packages.extend(undeclared.iter().cloned());
    let install_deps: Vec<String> = if not_installed.is_empty() { vec![] } else { vec![install_dependencies_command(cwd).to_string()] };
    let mut commands: Vec<String> = Vec::new();
    if let Some(c) = &needs.install_command {
        let mut parts = vec![c.clone()];
        parts.extend(undeclared.iter().cloned());
        commands.push(parts.join(" "));
    } else if !undeclared.is_empty() {
        commands.push(package_manager_add_line(cwd, &undeclared));
    }
    commands.extend(install_deps.iter().cloned());
    let guidance = if missing_packages.is_empty() { None } else { crate::discovery::package_manager::install_guidance_for(&missing_packages, cwd) };
    PageNeeds {
        install_guidance: guidance.map(|g| {
            let mut parts = vec![g];
            parts.extend(install_deps.iter().cloned());
            parts.join("; then ")
        }),
        no_command: !needs.missing.is_empty() && needs.install_command.is_none() && needs.install_guidance.is_none(),
        stylex_compiler: pkgs.iter().any(|p| p == "@stylexjs/stylex") && crate::commands::init::agent_docs::detect_styling_system(cwd) != "stylex",
        install_command: if commands.is_empty() { None } else { Some(commands.join(" && ")) },
        missing_packages,
        not_installed,
    }
}

/// `skipReason(s)`: why a template page was skipped.
pub fn skip_reason(n: &PageNeeds) -> String {
    let mut out = Vec::new();
    if !n.missing_packages.is_empty() {
        out.push(format!("needs {}", n.missing_packages.join(", ")));
    }
    if !n.not_installed.is_empty() {
        out.push(format!("needs {}, which the app's package.json names but is not installed", n.not_installed.join(", ")));
    }
    if n.stylex_compiler {
        out.push("uses StyleX, and this app has no StyleX compiler (astryx docs styling-overview)".into());
    }
    out.join(" and ")
}

/// `showablePages(cwd, appRoot, ids, n)`: up to `n` of these page templates
/// this app can show.
pub fn showable_pages(cwd: &str, app_root: &str, ids: &[String], n: usize) -> Vec<String> {
    let mut out = Vec::new();
    for id in ids {
        if out.len() >= n {
            break;
        }
        if let Ok(source) = template_source(cwd, id) {
            if page_needs(app_root, &source).none() {
                out.push(id.clone());
            }
        }
    }
    out
}

/// `APP_PAGES`: app pages for the apps a description names, best first.
const APP_PAGES: [(&str, &[&str]); 11] = [
    (r"\b(issue|ticket|bug|task|work[- ]item) (detail|details|view|page)\b", &["work-item-detail", "detail-page"]),
    (
        r"\b(issue[- ]?tracker|bug[- ]tracker|issue (list|table|queue|board)|ticket(ing)? (system|queue|tracker)|backlog)\b",
        &["table-grouped", "table"],
    ),
    (r"\b(kanban|task board|project board)\b", &["kanban-board"]),
    (r"\b(analytics )?dashboard\b|\banalytics (app|page|view)\b", &["dashboard"]),
    (r"\b(email|mail) (inbox|client|app)\b|\binbox (app|view|page)\b", &["table-inbox"]),
    (r"\b(chat (app|interface|ui|window|screen|view)|chatbot|ai (chat|assistant) (app|interface|ui))\b", &["ai-chat"]),
    (r"\b(settings|preferences) (page|screen|panel|view)\b", &["settings"]),
    (r"\b(docs|documentation) (site|page|portal)\b", &["documentation"]),
    (r"\b(data ?table|spreadsheet|data grid)\b", &["table"]),
    (r"\b(blog( post)?|article|news (story|article|page)|essay|long[- ]read)\b", &["documentation-design", "course-detail"]),
    (r"\b(app|product) (screenshot|window|preview|ui)\b", &["table-grouped", "dashboard", "table"]),
];

fn re(pattern: &str) -> regress::Regex {
    regress::Regex::new(pattern).expect("pattern")
}

/// `plain(x)`: lowercase words apart by single spaces.
fn plain(x: &str) -> String {
    let lower = x.to_lowercase();
    let mut out = String::new();
    let mut gap = false;
    for c in lower.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.push(c);
        } else {
            gap = true;
        }
    }
    out
}

/// `String(r.reason ?? '').replace(/^matches \d+\/\d+ terms: /, '')`.
fn covered_words(reason: &str) -> String {
    match re(r"^matches \d+\/\d+ terms: ").find(reason) {
        Some(m) => reason[m.end()..].to_string(),
        None => reason.to_string(),
    }
}

/// A cut description: as typed, and the sentence saying so.
pub struct Cut {
    pub typed: String,
    pub why: String,
}

/// `rankedPages(words, cwd, notes, flags, appRoot, cut)`: the page
/// templates for a description, best first, each with why.
pub fn ranked_pages(inv: &crate::cli::command::Invocation, words: &str, cwd: &str, notes: &mut Vec<String>, flags: &str, app_root: Option<&str>, cut: Option<&Cut>) -> Result<Vec<Pick>, ApiError> {
    let env = crate::commands::build::env::RealEnv { cwd: std::path::PathBuf::from(cwd), cli_root: crate::cli::env::cli_root(), inv };
    let kit = crate::commands::build::build_kit(words, None, 60.0, &env).map_err(|e| ApiError::with(&e.message, e.suggestions, &e.code))?;
    let start = kit["data"].get("start").filter(|s| !s.is_null()).cloned();
    let listed = page_templates(cwd)?;
    let shell = re(r"^Shell\b");
    let frames: Vec<String> = listed.iter().filter(|t| shell.find(&t.category).is_some()).map(|t| t.id.clone()).collect();
    let is_frame = |n: &str| frames.iter().any(|f| f == n);
    let found_resp = crate::commands::search::api::search(words, Path::new(cwd), Some("template"), Some(20.0), &crate::cli::env::cli_root())
        .map_err(|e| ApiError::with(&e.message, e.suggestions.iter().map(|(n, r)| crate::cli::command::Suggestion::new(n.clone(), r.clone())).collect(), &e.code))?;
    let found: Vec<Value> = found_resp["data"]["results"].as_array().map(|a| a.iter().filter(|r| r["kind"].as_str() == Some("page")).cloned().collect()).unwrap_or_default();
    let reason_of = |r: &Value| match r.get("reason") {
        None | Some(Value::Null) => String::new(),
        Some(x) => crate::cli::format::js_string(x),
    };
    let mut matched_words: Vec<(String, String)> = Vec::new();
    for r in &found {
        let name = r["name"].as_str().unwrap_or("").to_string();
        let w = covered_words(&reason_of(r));
        match matched_words.iter_mut().find(|(n, _)| *n == name) {
            Some(e) => e.1 = w,
            None => matched_words.push((name, w)),
        }
    }
    let plain_words = plain(words);
    let exact = listed.iter().find(|t| plain(&t.id) == plain_words || plain(t.name.as_deref().unwrap_or("")) == plain_words).map(|t| t.id.clone());
    if let Some(e) = exact.as_deref().filter(|e| is_frame(e)) {
        return Err(refuse(
            "ERR_INVALID_ARGUMENT",
            &format!("{e} is an app frame, not a page, so a description does not add it; name it with --template to add it as a page anyway."),
            Extra::run([format!("{PREVIEW} add --template {e}{flags}")]),
        ));
    }
    let said: Vec<&str> = plain_words.split(' ').filter(|w| w.encode_utf16().count() > 2).collect();
    let by_id = |id: &str| if said.iter().any(|w| id.split('-').any(|part| part == *w)) { 1 } else { 0 };
    let start_name = start.as_ref().and_then(|s| s["name"].as_str()).map(String::from);
    let basis = start.as_ref().and_then(|s| s["basis"].as_str()).unwrap_or("").to_string();
    let fell_back = start.is_none() || (basis == "fallback" && start_name.as_deref().map_or(false, |n| is_frame(n)));
    let kit_pages: Vec<Value> = kit["data"].get("pages").and_then(|p| p.as_array()).cloned().unwrap_or_default();
    let named_reason = re(r"^(exact name|name|keyword|docs mention|description mentions)\b");
    struct Ranked {
        name: String,
        score: f64,
        reason: String,
        i: usize,
    }
    let mut by_build: Vec<Ranked> = if fell_back {
        kit_pages
            .iter()
            .enumerate()
            .map(|(i, r)| Ranked {
                name: r["name"].as_str().unwrap_or("").to_string(),
                score: r.get("score").and_then(|s| s.as_f64()).filter(|s| !s.is_nan()).unwrap_or(0.0),
                reason: reason_of(r),
                i,
            })
            .filter(|r| listed.iter().any(|t| t.id == r.name) && (named_reason.find(&r.reason).is_some() || r.score >= 100.0 || by_id(&r.name) == 1))
            .collect()
    } else {
        Vec::new()
    };
    by_build.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal).then(by_id(&b.name).cmp(&by_id(&a.name))).then(a.i.cmp(&b.i)));
    let ranked: Vec<String> = by_build.iter().map(|r| r.name.clone()).collect();
    let name_or_keyword = re(r"^(exact name|name|keyword)\b");
    let terms = re(r"^matches (\d+)\/(\d+) terms");
    let named_by_build: Vec<String> = by_build
        .iter()
        .filter(|r| {
            if name_or_keyword.find(&r.reason).is_some() {
                return true;
            }
            match terms.find(&r.reason) {
                Some(m) => {
                    let a: f64 = r.reason[m.group(1).unwrap()].parse().unwrap_or(0.0);
                    let b: f64 = r.reason[m.group(2).unwrap()].parse().unwrap_or(0.0);
                    a / b >= 0.4
                }
                None => false,
            }
        })
        .map(|r| r.name.clone())
        .collect();
    for r in &kit_pages {
        let name = r["name"].as_str().unwrap_or("").to_string();
        if !matched_words.iter().any(|(n, _)| *n == name) {
            matched_words.push((name, covered_words(&reason_of(r))));
        }
    }
    let mut names: Vec<String> = Vec::new();
    let mut push = |n: String, names: &mut Vec<String>| {
        if !names.contains(&n) {
            names.push(n);
        }
    };
    if let Some(e) = &exact {
        push(e.clone(), &mut names);
    }
    for n in &ranked {
        push(n.clone(), &mut names);
    }
    if let Some(s) = &start {
        push(start_name.clone().unwrap_or_default(), &mut names);
        for a in s.get("alternatives").and_then(|a| a.as_array()).into_iter().flatten() {
            push(a["name"].as_str().unwrap_or("").to_string(), &mut names);
        }
    }
    for r in &found {
        push(r["name"].as_str().unwrap_or("").to_string(), &mut names);
    }
    let skipped_frames: Vec<String> = names.iter().filter(|n| is_frame(n)).cloned().collect();
    let mut pages: Vec<String> = names.iter().filter(|n| !is_frame(n)).cloned().collect();
    let label = |name: &str| listed.iter().find(|t| t.id == name).and_then(|t| t.name.clone()).unwrap_or_else(|| name.to_string());
    let suggest = |list: &[String]| -> Vec<String> { list.iter().take(3).map(|n| format!("{PREVIEW} add --template {n}{flags}")).collect() };
    let showable_of = |ids: &[String]| showable_pages(cwd, app_root.unwrap_or(cwd), ids, 3);
    let text = words.to_lowercase();
    let named = APP_PAGES.iter().any(|(r, _)| re(r).find(&text).is_some());
    let fit = start.as_ref().and_then(|s| s.get("fit")).and_then(|f| f.as_f64());
    let loose = start.is_some() && basis == "closest" && fit.map_or(false, |f| f < CLEAR_FIT);
    let unrelated = !named && exact.is_none() && !named_by_build.iter().any(|n| !is_frame(n)) && (pages.is_empty() || start.is_none() || basis == "fallback" || loose);
    if unrelated {
        let mut fallbacks: Vec<String> = Vec::new();
        for id in ["dashboard", "settings", "login"].iter().map(|s| s.to_string()).chain(listed.iter().map(|t| t.id.clone())) {
            if !fallbacks.contains(&id) && listed.iter().any(|t| t.id == id) && !is_frame(&id) {
                fallbacks.push(id);
            }
        }
        let nearest = if pages.is_empty() { Vec::new() } else { showable_of(&pages) };
        let offered = if nearest.is_empty() { showable_of(&fallbacks) } else { nearest };
        let message = if let Some(c) = cut {
            format!("No page template relates to \"{}\". {}: put the words that name the page first, or name a page to add it anyway.", c.typed, c.why)
        } else if loose {
            format!("No page template is a clear fit for \"{words}\": build's closest, {}, is a loose fit. Name a page to add it anyway.", start_name.clone().unwrap_or_default())
        } else if start.is_some() && basis == "fallback" && !pages.is_empty() {
            format!("No page template is a clear fit for \"{words}\": build starts this idea from the app shell. Name a page to add it anyway.")
        } else {
            format!("No page template relates to \"{words}\". Name a page to add it anyway.")
        };
        let mut run = suggest(&offered);
        run.push(crate::cli::env::format_cli_command_at(Path::new(cwd), "template --list --type page"));
        return Err(refuse("ERR_NOT_FOUND", &message, Extra::run(run)));
    }
    if !skipped_frames.is_empty() {
        notes.push(format!("left out {}: app frames, not pages (add one with --template <id>)", skipped_frames.join(", ")));
    }
    let closest = basis == "closest";
    let exists = |id: &str| listed.iter().any(|t| t.id == id) && !is_frame(id);
    let app = APP_PAGES.iter().find(|(r, ids)| re(r).find(&text).is_some() && ids.iter().any(|i| exists(i)));
    let side = re(r"\bleft[- ]aligned\b|\bsplit\b|\bside[- ]by[- ]side\b|\basymmetric").find(&text).is_some()
        && pages.first().map(|p| p.as_str()) != Some("side-gallery")
        && re("hero|landing").find(&text).is_some();
    let mut reasons: Vec<(String, String)> = Vec::new();
    if let Some((r, app_ids)) = app {
        let m = re(r).find(&text).expect("matched");
        let named_app = text[m.range()].to_string();
        let keep = pages.first().filter(|p| app_ids.contains(&p.as_str())).cloned();
        let ids: Vec<String> = app_ids.iter().filter(|id| exists(id) && Some(id.to_string()) != keep).map(|s| s.to_string()).collect();
        for id in ids.iter().rev() {
            if let Some(i) = pages.iter().position(|p| p == id) {
                pages.remove(i);
            }
            pages.insert(if keep.is_some() { 1 } else { 0 }, id.clone());
        }
        if let Some(k) = &keep {
            reasons.push((k.clone(), format!("the description names {named_app}, and this page is that app")));
        }
        for (k, id) in ids.iter().enumerate() {
            reasons.push((
                id.clone(),
                if k == 0 && keep.is_none() {
                    format!("the description names {named_app}, and this page is made for that")
                } else {
                    format!("the next page for {named_app}")
                },
            ));
        }
    } else if side && listed.iter().any(|t| t.id == "side-gallery") {
        if let Some(i) = pages.iter().position(|p| p == "side-gallery") {
            pages.remove(i);
        }
        pages.insert(0, "side-gallery".into());
        reasons.push(("side-gallery".into(), "the description asks for a left-aligned or split hero, and this hero puts the copy beside the picture".into()));
    }
    if re(r"\btop[- ]?nav|\bnav ?bar|\bnavigation bar|\bheader nav").find(&text).is_some() {
        notes.push("no page has a top nav of its own: the preview frame has one, and your app keeps its own".into());
    }
    let first_sentence = re(r"(?<=\.)\s");
    Ok(pages
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let words_covered = matched_words.iter().find(|(n, _)| n == name).map(|(_, w)| w.clone()).filter(|w| !w.is_empty());
            let doc = listed.iter().find(|t| t.id == *name).map(|t| t.description.clone()).unwrap_or_default();
            let shape = match first_sentence.find(&doc) {
                Some(m) => doc[..m.start()].to_string(),
                None => doc.clone(),
            };
            let reason = reasons.iter().find(|(n, _)| n == name).map(|(_, r)| r.clone());
            let why = match reason {
                Some(r) => format!("{r}{}. {shape}", words_covered.as_ref().map(|w| format!("; it covers {w}")).unwrap_or_default()),
                None if i == 0 && closest && Some(name) != exact.as_ref() => format!(
                    "the closest page, not exactly the one described{}; the rest of the description is not on it. {shape}",
                    words_covered.as_ref().map(|w| format!(": it covers {w}")).unwrap_or_default()
                ),
                None => format!("{}{}. {shape}", if i == 0 { "the best match" } else { "the next match" }, words_covered.as_ref().map(|w| format!(": it covers {w}")).unwrap_or_default()),
            };
            Pick { name: name.clone(), display_name: label(name), why }
        })
        .collect())
}

/// `namedTemplate(cwd, id, flags, defaults, appRoot)`: the page template
/// `--template` names, or a refusal naming the pages near it.
pub fn named_template(cwd: &str, id: &str, flags: &str, defaults: &dyn Fn() -> Vec<String>, app_root: Option<&str>) -> Result<Pick, ApiError> {
    let pages = page_templates(cwd)?;
    let hit = pages.iter().find(|t| t.id == id).or_else(|| pages.iter().find(|t| t.id == id.to_lowercase()));
    if let Some(h) = hit {
        return Ok(Pick { name: h.id.clone(), display_name: h.name.clone().unwrap_or_else(|| h.id.clone()), why: "named with --template".into() });
    }
    let templates = crate::commands::template::discovery::discover_all(&crate::cli::env::cli_root(), cwd);
    match crate::commands::template::cmd::api_resolve(&templates, id, Some("page"), cwd) {
        Ok(name) => {
            return Ok(Pick {
                display_name: pages.iter().find(|t| t.id == name).and_then(|t| t.name.clone()).unwrap_or_else(|| name.clone()),
                name,
                why: "named with --template".into(),
            })
        }
        Err(e) if e.code != "ERR_UNKNOWN_TEMPLATE" => return Err(e),
        Err(_) => {}
    }
    let all = crate::commands::template::cmd::api_list(&crate::cli::env::cli_root(), cwd, None)?;
    let other = all.iter().find(|t| t["id"].as_str() == Some(id));
    let near_pages: Vec<String> = pages.iter().map(|t| t.id.clone()).filter(|n| typo_near(id, n)).collect();
    let mut near: Vec<String> = defaults().into_iter().filter(|n| typo_near(id, n)).collect();
    near.extend(showable_pages(cwd, app_root.unwrap_or(cwd), &near_pages, near_pages.len()));
    let message = match other {
        Some(o) => format!("{id} is a {} template, not a page; preview add takes page templates.", o["type"].as_str().unwrap_or("")),
        None => format!("There is no page template \"{id}\"."),
    };
    let mut run: Vec<String> = near.iter().map(|n| format!("{PREVIEW} add --template {n}{flags}")).collect();
    run.push(crate::cli::env::format_cli_command_at(Path::new(cwd), "template --list --type page"));
    Err(refuse("ERR_UNKNOWN_TEMPLATE", &message, Extra::run(run)))
}
