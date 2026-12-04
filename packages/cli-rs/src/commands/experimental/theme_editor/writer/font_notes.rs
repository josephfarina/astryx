//! The font notes of a change's answer (`fontNotes`, `familiesNothingLoads`,
//! `baseWeightNotes`, `loneFamilyNotes` in `_context.mjs`;
//! `fontsourceSuggestion` in `_settings.mjs`; `isDesktopFamily`,
//! `SYSTEM_FONTS`, `CLOSEST_OPEN_FONT` in `_tables.mjs`;
//! `importedFontFamilies` and `stylesheetFontFamilies` in
//! `foundation/fonts/font-stylesheet.mjs`).

use super::super::compile::fonts::{font_of, open_fonts};
use super::super::context::Ctx;
use super::super::err::R;
use super::super::font::{is_system_family, one_system_of};
use super::super::jsr;
use super::super::jsv;
use super::super::project::install_line;
use super::super::settings::theme_files;
use super::super::tables::P;
use super::super::types::ThemeData;
use super::fonts::{base_fonts_sheet, built_font_families, built_font_weights, copy_fonts_css_at, custom_property_values, font_package_sheets, font_package_weights, font_packages_at, req_resolve, shown_weight, FontPackage};
use crate::commands::doctor::css::{parse, Node};
use crate::commands::doctor::fonts::{font_key, font_service_families};
use crate::commands::theme_build::fonts::{apple_face_generic, has_generic_family, named_font_families};
use crate::discovery::package_manager::quote_command_argument;
use indexmap::IndexSet;
use std::path::{Path, PathBuf};

fn unquoted(s: &str) -> String {
    s.replace(['"', '\''], "")
}

/// `isDesktopFamily(family)`: a family every desktop has.
pub fn is_desktop_family(family: &str) -> bool {
    is_system_family(family) && one_system_of(family).is_none() && apple_face_generic(family).is_none()
}

fn presets() -> Vec<(String, String, String)> {
    super::super::tables::data()["fonts"]
        .as_object()
        .map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.get(0)?.as_str()?.to_string(), v.get(1)?.as_str()?.to_string()))).collect())
        .unwrap_or_default()
}

/// `SYSTEM_FONTS`: the presets that show a font every desktop has.
pub fn system_fonts() -> Vec<String> {
    presets()
        .into_iter()
        .filter(|(_, family, fallbacks)| [family.clone(), unquoted(fallbacks.split(',').next().unwrap_or(""))].iter().any(|f| is_desktop_family(f)))
        .map(|(k, _, _)| k)
        .collect()
}

/// `CLOSEST_OPEN_FONT[family]`: the open font nearest a family no package
/// loads.
pub fn closest_open_font(family: &str) -> Option<&'static str> {
    const TABLE: [(&str, &str); 22] = [
        ("sf pro", "inter"),
        ("sf pro text", "inter"),
        ("sf pro display", "inter"),
        ("san francisco", "inter"),
        ("-apple-system", "inter"),
        ("söhne", "inter"),
        ("sohne", "inter"),
        ("cereal", "manrope"),
        ("airbnb cereal", "manrope"),
        ("circular", "dm-sans"),
        ("gt walsheim", "dm-sans"),
        ("helvetica neue", "inter"),
        ("segoe ui variable", "inter"),
        ("gg sans", "nunito"),
        ("whitney", "nunito"),
        ("graphik", "inter"),
        ("proxima nova", "figtree"),
        ("avenir", "nunito"),
        ("avenir next", "nunito"),
        ("futura", "poppins"),
        ("menlo", "jetbrains-mono"),
        ("sf mono", "jetbrains-mono"),
    ];
    TABLE.iter().find(|(k, _)| *k == family).map(|(_, v)| *v)
}

/// `fontsourceSuggestion(family)`: the Fontsource package to suggest for a
/// family, and whether the editor knows it is published.
pub fn fontsource_suggestion(family: &str) -> Option<(String, bool)> {
    let name = jsr::trim(&crate::commands::doctor::fonts::css_unescape(&unquoted(family))).to_string();
    if let Some(f) = open_fonts().into_iter().find(|f| jsr::trim(&unquoted(&f.family)).to_lowercase() == name.to_lowercase()) {
        return f.pkg.map(|p| (p, true));
    }
    if is_system_family(&name) {
        return None;
    }
    super::super::compile::fonts::fontsource_package_of(&name).map(|p| (p, false))
}

/// `stylesheetFontFamilies(file, seen)`: the families a stylesheet file
/// loads, its own `@font-face` rules and what each `@import` loads.
pub fn stylesheet_font_families(file: &Path, seen: &mut Vec<PathBuf>) -> IndexSet<String> {
    let mut out = IndexSet::new();
    if seen.iter().any(|f| f == file) {
        return out;
    }
    seen.push(file.to_path_buf());
    let Some(text) = std::fs::read(file).ok().map(|b| String::from_utf8_lossy(&b).to_string()) else { return out };
    let Ok(nodes) = parse(&text) else { return out };
    fn walk(nodes: &[Node], dir: &Path, seen: &mut Vec<PathBuf>, out: &mut IndexSet<String>) {
        for n in nodes {
            match n {
                Node::AtRule { name, params, children } => {
                    let lower = name.to_lowercase();
                    if lower == "import" {
                        if let Some(spec) = jsr::group(r#"^(?:url\(\s*)?["']?([^"')\s]+)"#, "", jsr::trim(params), 1) {
                            out.extend(imported_font_families(&spec, dir, seen));
                        }
                    } else if lower == "font-face" {
                        if let Some(face) = super::fonts::face_of_rule(children) {
                            out.insert(face.key);
                        }
                    }
                    walk(children, dir, seen, out);
                }
                Node::Rule { children, .. } => walk(children, dir, seen, out),
                Node::Decl(_) => {}
            }
        }
    }
    let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
    walk(&nodes, &dir, seen, &mut out);
    out
}

/// `importedFontFamilies(spec, fromDir, seen)`: the families a stylesheet
/// `@import` specifier loads.
pub fn imported_font_families(spec: &str, from_dir: &Path, seen: &mut Vec<PathBuf>) -> IndexSet<String> {
    let mut out = IndexSet::new();
    if let Some(g) = jsr::exec(r"^@fontsource(-variable)?\/([^/]+)", "", spec) {
        out.insert(font_key(&format!("{}{}", g[2].as_deref().unwrap_or("").replace('-', " "), if g[1].is_some() { " Variable" } else { "" })));
    }
    if jsr::test(r"^(?:[a-z][a-z0-9+.-]*:|\/\/)", "i", spec) {
        out.extend(font_service_families(spec));
        return out;
    }
    let beside = PathBuf::from(crate::discovery::nodepath::resolve(&[&from_dir.to_string_lossy(), spec]));
    let file = if beside.exists() {
        Some(beside)
    } else if !jsr::test(r"^\.{1,2}\/", "", spec) {
        req_resolve(from_dir, spec)
    } else {
        None
    };
    if let Some(f) = file {
        out.extend(stylesheet_font_families(&f, seen));
    }
    out
}

/// `familiesNothingLoads(ctx, data, packages)`: the families the build
/// names that no stylesheet the theme imports, no font package and no
/// system loads.
pub fn families_nothing_loads(cwd: &Path, data: &ThemeData, packages: &[FontPackage]) -> R<Vec<String>> {
    let built = built_font_families(cwd, &data.name);
    let mut loaded: IndexSet<String> = IndexSet::new();
    for spec in copy_fonts_css_at(cwd, &data.name, data)? {
        loaded.extend(imported_font_families(&spec, cwd, &mut vec![]));
    }
    Ok(built
        .map(|b| b.into_values().collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .filter(|family| {
            let key = font_key(family);
            !(loaded.contains(&key) || packages.iter().any(|x| font_key(&x.family) == key) || is_desktop_family(family) || one_system_of(family).is_some() || apple_face_generic(family).is_some())
        })
        .collect())
}

/// `baseWeightNotes(ctx, data)`: a note for each weight the theme uses that
/// a stylesheet loading one of its families has no face for.
pub fn base_weight_notes(cwd: &Path, data: &ThemeData) -> R<Vec<String>> {
    let mut notes = vec![];
    let built = built_font_families(cwd, &data.name);
    let packages = font_packages_at(cwd, data, false)?;
    let mut gap = |family: &str, by: &str, faces: &[i64], fix: &str| {
        let used = built_font_weights(cwd, &data.name, Some(family)).unwrap_or_default();
        let missing: Vec<i64> = used.into_iter().filter(|w| !faces.contains(w)).collect();
        if !missing.is_empty() {
            notes.push(format!(
                "{family} is loaded by {by} at {} only, so {}{fix}",
                faces.iter().map(|w| w.to_string()).collect::<Vec<_>>().join(", "),
                missing.iter().map(|w| format!("{w} shows as {}", shown_weight(*w, faces))).collect::<Vec<_>>().join(", ")
            ));
        }
    };
    if let Some(base) = base_fonts_sheet(cwd, data) {
        for (family, faces) in &base.weights {
            if built.as_ref().is_some_and(|b| !b.contains_key(&family.to_lowercase())) {
                continue;
            }
            if packages.iter().any(|x| x.installed && font_key(&x.family) == font_key(family)) {
                continue;
            }
            let fix = fontsource_suggestion(family).map(|(pkg, _)| format!("; {} loads every weight of it", install_line(cwd, &[pkg]))).unwrap_or_default();
            gap(family, &base.spec, faces, &fix);
        }
    }
    for p in &packages {
        if !p.installed || built.as_ref().is_some_and(|b| !b.contains_key(&p.family.to_lowercase())) {
            continue;
        }
        if let Some(faces) = font_package_weights(cwd, &p.pkg) {
            gap(&p.family, &p.pkg, &faces, "");
        }
    }
    Ok(notes)
}

/// What each font role's family token sets, for a note (`ROLE_TEXT`).
const ROLE_TEXT: [(&str, &str); 3] = [("body", "body text uses"), ("heading", "headings use"), ("code", "code uses")];

/// `loneFamilyNotes(ctx, data)`: a note for each font role the build gives
/// one family and no fallback at all.
pub fn lone_family_notes(cwd: &Path, data: &ThemeData) -> R<Vec<String>> {
    let Ok(bytes) = std::fs::read(theme_files(cwd, &data.name).css) else { return Ok(vec![]) };
    let css = String::from_utf8_lossy(&bytes).to_string();
    let own = custom_property_values(&css);
    let mut notes = vec![];
    for (role, text) in ROLE_TEXT {
        let token = format!("--font-family-{role}");
        let Some(value) = own.get(&token).and_then(|v| v.last()).filter(|v| !v.is_empty()) else { continue };
        if jsr::test(r"var\(", "i", value) || has_generic_family(value) {
            continue;
        }
        let named = named_font_families(value);
        if named.len() != 1 {
            continue;
        }
        let family = jsr::replace(r#"^["']|["']$"#, "g", &named[0], "");
        let fallbacks = open_fonts().into_iter().find(|f| font_key(&f.family) == font_key(&family)).map(|f| f.fallbacks).unwrap_or_else(|| font_of(&family).fallbacks);
        let list = format!("{}, {fallbacks}", jsr::trim(value));
        let setting = data.settings.iter().find(|s| s.str("source") == Some("token") && s.str("thing") == Some(token.as_str()) && !jsv::truthy(s.fields.get("on")) && !jsv::truthy(s.fields.get("when")));
        let slug = &data.name;
        let fix = if setting.is_some() {
            format!("give a list: {P} set {slug} {token} {}", quote_command_argument(&list))
        } else if own_sets_typography_family(cwd, slug, role)? {
            format!("give typography.{role} its fallbacks in themes/{slug}/{slug}.theme.ts (such as fallbacks: '{fallbacks}')")
        } else {
            format!("give {token} a list in themes/{slug}/{slug}.theme.ts (such as '{list}')")
        };
        notes.push(format!("{text} only {family}, with no fallback while it loads or if it is missing; to fall back, {fix}"));
    }
    Ok(notes)
}

/// Whether the theme's own source gives `typography.<role>.family`
/// (`ownTokenEntries`' typography entries).
fn own_sets_typography_family(cwd: &Path, slug: &str, role: &str) -> R<bool> {
    let key = format!("{role}.family");
    Ok(super::super::compile::own_source::own_typography_entries(cwd, slug).iter().any(|e| e.key == key))
}

/// The host of a remote stylesheet URL, as `new URL(url, 'https://x').host`
/// gives it.
fn url_host(url: &str) -> String {
    let (scheme, rest) = match jsr::exec(r"^([a-z][a-z0-9+.-]*):", "i", url) {
        Some(g) => (g[1].clone().unwrap_or_default().to_lowercase(), url[g[0].as_ref().unwrap().len()..].to_string()),
        None => ("https".to_string(), url.to_string()),
    };
    let rest = rest.trim_start_matches(['/', '\\']);
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("").to_lowercase();
    let default_port = match scheme.as_str() {
        "https" | "wss" => ":443",
        "http" | "ws" => ":80",
        "ftp" => ":21",
        _ => "",
    };
    match host.strip_suffix(default_port) {
        Some(h) if !default_port.is_empty() => h.to_string(),
        _ => host,
    }
}

/// `fontNotes(ctx, data)`: the import line for an open font, the install
/// line when its package is missing, and a note for a family nothing loads.
pub fn font_notes(ctx: &Ctx, data: &ThemeData) -> R<Vec<String>> {
    font_notes_at(&ctx.project.cwd, data)
}

/// [`font_notes`] for a project folder.
pub fn font_notes_at(cwd: &Path, data: &ThemeData) -> R<Vec<String>> {
    let mut notes: Vec<String> = vec![];
    let slug = &data.name;
    let packages = font_packages_at(cwd, data, false)?;
    let unloaded_note = |family: &str| -> String {
        let s = fontsource_suggestion(family);
        format!(
            "\"{family}\" is not a system font and no package loads it: the app must load it, or it falls back.{}",
            s.map(|(pkg, known)| format!(" {}{} installs its package, which the previews and the app copy then load.", if known { "" } else { "If Fontsource publishes it, " }, install_line(cwd, &[pkg]))).unwrap_or_default()
        )
    };
    let opens = open_fonts();
    for p in &packages {
        let fallbacks = opens.iter().find(|f| f.pkg.as_deref() == Some(p.pkg.as_str())).map(|f| f.fallbacks.clone()).unwrap_or_default();
        let near = if fallbacks.contains("monospace") {
            "mono"
        } else if fallbacks.replacen("sans-serif", "", 1).contains("serif") {
            "serif"
        } else {
            "system"
        };
        notes.push(if p.installed {
            format!(
                "{} is installed ({}), so the previews and the app copy load it, a stylesheet for each face the theme's weights show: {}",
                p.family,
                p.pkg,
                font_package_sheets(cwd, slug, &p.pkg).iter().map(|x| format!("import '{x}';")).collect::<Vec<_>>().join(" ")
            )
        } else {
            format!(
                "{} is not installed, so it does not load: the previews and the app show the next font in the stack. Install it: {}. Then the preview imports it on the next set or show, and the app imports it once: import '{}'; Until then, the closest font that needs no install is {near}: {P} set {slug} font {near}",
                p.family,
                install_line(cwd, &[p.pkg.clone()]),
                p.pkg
            )
        });
    }
    let system = system_fonts();
    let preset_family = |family: &str| -> bool {
        let f = jsr::trim(&unquoted(family)).to_lowercase();
        if one_system_of(jsr::trim(&unquoted(family))).is_some() {
            return false;
        }
        presets().iter().any(|(k, first, _)| (system.contains(k) || k == "comic" || k == "rounded") && jsr::trim(&unquoted(first)).to_lowercase() == f)
    };
    let built = built_font_families(cwd, slug);
    let base = base_fonts_sheet(cwd, data);
    let base_loads: IndexSet<String> = match &base {
        Some(b) if !b.remote.is_empty() => b.families.iter().map(|f| font_key(f)).collect(),
        _ => IndexSet::new(),
    };
    for (i, s) in data.settings.iter().enumerate() {
        if s.str("thing") != Some("font") {
            continue;
        }
        let value = jsv::string(s.fields.get("value"));
        let font = font_of(&value);
        if built.as_ref().is_some_and(|b| !b.contains_key(&jsr::trim(&unquoted(&font.family)).to_lowercase()))
            || system.contains(&value)
            || is_desktop_family(&unquoted(&font.family))
            || super::super::compile::fonts::open_font(&value).is_some()
            || font.pkg.is_some()
            || packages.iter().any(|x| x.of_index == Some(i))
            || value == "rounded"
            || value == "comic"
            || preset_family(&font.family)
            || base_loads.contains(&font_key(&font.family))
        {
            continue;
        }
        let family = unquoted(&font.family).to_lowercase();
        let near = closest_open_font(&family);
        let named = jsr::replace(r#"^["']|["']$"#, "g", &font.family, "");
        let one_system = one_system_of(&named);
        let on = if jsv::truthy(s.fields.get("on")) { format!(" --on {}", jsv::string(s.fields.get("on"))) } else { String::new() };
        let next = font.fallbacks.split(',').next().map(|x| jsr::trim(x).to_string()).filter(|x| !x.is_empty()).unwrap_or_else(|| "system-ui".into());
        if let Some(generic) = apple_face_generic(&named) {
            let mut stack: IndexSet<String> = IndexSet::new();
            for f in std::iter::once(generic.to_string()).chain(font.fallbacks.split(',').map(String::from)) {
                let t = jsr::trim(&f).to_string();
                if !t.is_empty() {
                    stack.insert(t);
                }
            }
            let value = stack.into_iter().collect::<Vec<_>>().join(", ");
            notes.push(format!(
                "\"{named}\" is an Apple interface face, which browsers do not reach by its name, so every system shows the next font in the stack ({next}). Apple systems show it for {generic}: {P} set {slug} font {}{on}",
                quote_command_argument(&value)
            ));
            continue;
        }
        if let Some(system) = one_system {
            notes.push(if jsr::test(r"^(-apple-system|blinkmacsystemfont)$", "", &family) {
                format!("\"{named}\" names the interface font of {system}, and only there: other systems show the next font in the stack ({next}). The system preset gives each system its own interface font: {P} set {slug} font system{on}")
            } else {
                format!(
                    "\"{named}\" ships only on {system}: other systems show the next font in the stack ({next}).{}",
                    near.map(|n| format!(" The closest open font, which loads everywhere, is {n}: {P} set {slug} font {n}{on}")).unwrap_or_default()
                )
            });
            continue;
        }
        notes.push(format!("{}{}", unloaded_note(&named), near.map(|n| format!(" The closest open font is {n}: {P} set {slug} font {n}{on}")).unwrap_or_default()));
    }
    let dial_families: IndexSet<String> = data.settings.iter().filter(|s| s.str("thing") == Some("font")).map(|s| font_key(&font_of(&jsv::string(s.fields.get("value"))).family)).collect();
    if let Some(base) = base.as_ref().filter(|b| !b.remote.is_empty()) {
        for family in &base.families {
            if built.as_ref().is_some_and(|b| !b.contains_key(&family.to_lowercase())) {
                continue;
            }
            if packages.iter().any(|x| x.installed && font_key(&x.family) == font_key(family)) {
                continue;
            }
            notes.push(format!(
                "\"{family}\" comes from {}, which loads it from {}: the app shows it, but the previews (preview.html, sheet.html and their pictures) cannot load a remote stylesheet and show the next font in the stack.{}",
                base.spec,
                url_host(&base.remote[0]),
                fontsource_suggestion(family).map(|(pkg, _)| format!(" {} installs a copy the previews load too.", install_line(cwd, &[pkg]))).unwrap_or_default()
            ));
        }
    }
    notes.extend(base_weight_notes(cwd, data)?);
    for family in families_nothing_loads(cwd, data, &packages)? {
        if dial_families.contains(&font_key(&family)) || base_loads.contains(&font_key(&family)) {
            continue;
        }
        notes.push(unloaded_note(&family));
    }
    notes.extend(lone_family_notes(cwd, data)?);
    Ok(notes)
}
