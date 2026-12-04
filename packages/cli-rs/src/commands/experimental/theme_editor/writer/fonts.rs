//! The fonts a theme loads (`themeImports`, `copyFontsCss`, `baseFontsCss`,
//! `baseFontsSheet`, `fontPackageSheets`, `fontPackageWeights`,
//! `shownWeight` in `_preview.mjs`; `fontPackages`, `builtFontFamilies`,
//! `builtFontStacks`, `builtFontWeights`, `builtItalic` in `_settings.mjs`;
//! `packageInstalled` in `_project.mjs`; the stylesheet readers of
//! `foundation/fonts/font-stylesheet.mjs`).

use super::super::context::Ctx;
use super::super::err::R;
use super::super::jsr;
use super::super::settings::theme_files;
use super::super::types::{Setting, ThemeData};
use crate::commands::doctor::css::{parse, Decl, Node};
use crate::commands::doctor::fonts::{css_unescape, decode_uri_component, font_key};
use crate::commands::theme_build::fonts::{expand_font_vars, font_shorthand_family_list, font_shorthand_style, font_shorthand_weight, named_font_families};
use indexmap::IndexMap;
use std::path::{Path, PathBuf};

/// `req.resolve(spec)` of `createRequire(<cwd>/noop.js)`.
pub fn req_resolve(cwd: &Path, spec: &str) -> Option<PathBuf> {
    match crate::js::resolve::resolve(spec, &cwd.join("noop.js"), crate::js::resolve::Mode::Cjs) {
        Ok(crate::js::resolve::Resolved::File(f)) => Some(f),
        _ => None,
    }
}

/// `packageInstalled(dir, pkg)`: the package's package.json resolves from
/// the app, and is there.
pub fn package_installed(dir: &Path, pkg: &str) -> bool {
    req_resolve(dir, &format!("{pkg}/package.json")).is_some_and(|f| f.exists())
}

fn walk_decls<'a>(nodes: &'a [Node], out: &mut Vec<&'a Decl>) {
    crate::commands::doctor::css::walk_decls(nodes, out)
}

/// `declarationValues(css, property)`: the values of the declarations whose
/// property matches, in source order.
pub fn declaration_values(css: &str, property: &str) -> Vec<String> {
    let Ok(nodes) = parse(css) else { return vec![] };
    let mut decls = vec![];
    walk_decls(&nodes, &mut decls);
    decls.into_iter().filter(|d| jsr::test(property, "", &d.prop)).map(|d| d.value.clone()).collect()
}

/// `customPropertyValues(css)`: every custom property set, with each value
/// it is given, in source order.
pub fn custom_property_values(css: &str) -> IndexMap<String, Vec<String>> {
    let mut out: IndexMap<String, Vec<String>> = IndexMap::new();
    let Ok(nodes) = parse(css) else { return out };
    let mut decls = vec![];
    walk_decls(&nodes, &mut decls);
    for d in decls.into_iter().filter(|d| d.prop.starts_with("--")) {
        out.entry(d.prop.clone()).or_default().push(d.value.clone());
    }
    out
}

/// One rule that names a font, a weight or a style (`fontRules`).
#[derive(Debug, Default)]
pub struct FontRule {
    pub families: Vec<String>,
    pub fonts: Vec<String>,
    pub weights: Vec<String>,
    pub styles: Vec<String>,
}

/// `fontRules(css)`: each rule's own font declarations, in source order.
pub fn font_rules(css: &str) -> Vec<FontRule> {
    let mut out = vec![];
    let Ok(nodes) = parse(css) else { return out };
    fn walk(nodes: &[Node], out: &mut Vec<FontRule>) {
        for n in nodes {
            match n {
                Node::Rule { children, .. } => {
                    let mut one = FontRule::default();
                    for c in children {
                        if let Node::Decl(d) = c {
                            match d.prop.to_lowercase().as_str() {
                                "font-family" => one.families.push(d.value.clone()),
                                "font" => one.fonts.push(d.value.clone()),
                                "font-weight" => one.weights.push(d.value.clone()),
                                "font-style" => one.styles.push(d.value.clone()),
                                _ => {}
                            }
                        }
                    }
                    if !(one.families.is_empty() && one.fonts.is_empty() && one.weights.is_empty() && one.styles.is_empty()) {
                        out.push(one);
                    }
                    walk(children, out);
                }
                Node::AtRule { children, .. } => walk(children, out),
                Node::Decl(_) => {}
            }
        }
    }
    walk(&nodes, &mut out);
    out
}

/// One `@font-face` rule (`faceOf`): its family as written, as a key, and
/// its weights as a span.
#[derive(Debug, Clone)]
pub struct Face {
    pub family: String,
    pub key: String,
    pub weights: Option<(f64, f64)>,
}

/// `Number(word)` for a word with no whitespace in it.
fn js_number(word: &str) -> f64 {
    if word.is_empty() {
        return 0.0;
    }
    let lower = word.to_ascii_lowercase();
    for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            return u64::from_str_radix(rest, radix).map(|n| n as f64).unwrap_or(f64::NAN);
        }
    }
    if jsr::test(r"^[+-]?(\d+\.?\d*|\.\d+)(e[+-]?\d+)?$", "i", word) {
        return word.parse().unwrap_or(f64::NAN);
    }
    match word {
        "Infinity" | "+Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        _ => f64::NAN,
    }
}

/// `faceOf(rule)` for an `@font-face` rule's children.
pub fn face_of_rule(children: &[Node]) -> Option<Face> {
    let mut decls = vec![];
    walk_decls(children, &mut decls);
    let mut family: Option<String> = None;
    let mut weight = "400".to_string();
    for d in decls {
        match d.prop.to_lowercase().as_str() {
            "font-family" => family = Some(d.value.clone()),
            "font-weight" => weight = d.value.clone(),
            _ => {}
        }
    }
    let family = family?;
    let w = jsr::replace(r"\bnormal\b", "gi", weight.trim_matches(crate::cli::format::js_ws), "400");
    let w = jsr::replace(r"\bbold\b", "gi", &w, "700");
    let nums: Vec<f64> = jsr::split(r"\s+", "", &w).iter().map(|x| js_number(x)).collect();
    let known = !nums.is_empty() && nums.iter().all(|n| n.is_finite());
    Some(Face {
        family: css_unescape(&family.replace(['"', '\''], "")).trim_matches(crate::cli::format::js_ws).to_string(),
        key: font_key(&family),
        weights: known.then(|| (nums[0], *nums.get(1).unwrap_or(&nums[0]))),
    })
}

/// `fontFaces(css)`: each `@font-face` rule, in source order.
pub fn font_faces(css: &str) -> Vec<Face> {
    let mut out = vec![];
    let Ok(nodes) = parse(css) else { return out };
    fn walk(nodes: &[Node], out: &mut Vec<Face>) {
        for n in nodes {
            match n {
                Node::AtRule { name, children, .. } => {
                    if name.eq_ignore_ascii_case("font-face") {
                        if let Some(f) = face_of_rule(children) {
                            out.push(f);
                        }
                    }
                    walk(children, out);
                }
                Node::Rule { children, .. } => walk(children, out),
                Node::Decl(_) => {}
            }
        }
    }
    walk(&nodes, &mut out);
    out
}

fn built_css(cwd: &Path, slug: &str) -> Option<String> {
    std::fs::read(theme_files(cwd, slug).css).ok().map(|b| String::from_utf8_lossy(&b).to_string())
}

/// `builtFontStacks(ctx, slug)`: each font stack the theme's build writes,
/// as the families it names in order; none before a build.
pub fn built_font_stacks(cwd: &Path, slug: &str) -> Option<Vec<Vec<String>>> {
    let css = built_css(cwd, slug)?;
    let own = custom_property_values(&css);
    let lookup = |name: &str| own.get(name).cloned().unwrap_or_default();
    let mut lists = declaration_values(&css, r"^(--font-family-.*|font-family)$");
    lists.extend(declaration_values(&css, r"^font$").iter().map(|v| font_shorthand_family_list(v)));
    Some(lists.iter().flat_map(|v| expand_font_vars(v, &lookup)).map(|v| named_font_families(&v)).collect())
}

/// `builtFontFamilies(ctx, slug)`: the families the build names, by
/// lowercase name.
pub fn built_font_families(cwd: &Path, slug: &str) -> Option<IndexMap<String, String>> {
    let mut out = IndexMap::new();
    for stack in built_font_stacks(cwd, slug)? {
        for family in stack {
            out.entry(family.to_lowercase()).or_insert(family);
        }
    }
    Some(out)
}

/// `builtFontWeights(ctx, slug, family)`: the font weights the app's text
/// takes with the theme (in one family, when named); none before a build.
pub fn built_font_weights(cwd: &Path, slug: &str, family: Option<&str>) -> Option<Vec<i64>> {
    let css = built_css(cwd, slug)?;
    let own = custom_property_values(&css);
    let core = req_resolve(cwd, "@astryxdesign/core/astryx.css").and_then(|f| std::fs::read(f).ok()).map(|b| custom_property_values(&String::from_utf8_lossy(&b))).unwrap_or_default();
    let lookup = |name: &str| own.get(name).or_else(|| core.get(name)).cloned().unwrap_or_default();
    let mut weights: std::collections::BTreeSet<i64> = [400].into_iter().collect();
    let add = |values: &[String], weights: &mut std::collections::BTreeSet<i64>| {
        for value in values.iter().flat_map(|v| expand_font_vars(v, &lookup)) {
            for word in jsr::split(r"[\s,]+", "", &value) {
                let n = match word.to_lowercase().as_str() {
                    "normal" => 400.0,
                    "bold" => 700.0,
                    _ => js_number(&word),
                };
                if n.fract() == 0.0 && (1.0..=1000.0).contains(&n) {
                    weights.insert(n as i64);
                }
            }
        }
    };
    let mut first: Vec<String> = core.keys().filter(|k| k.starts_with("--font-weight-")).flat_map(|k| lookup(k)).collect();
    first.extend(declaration_values(&css, r"^--.*-weight(-[a-z0-9]+)?$"));
    add(&first, &mut weights);
    let families_of = |rule: &FontRule| -> Vec<String> {
        rule.families
            .iter()
            .cloned()
            .chain(rule.fonts.iter().map(|f| font_shorthand_family_list(f)))
            .flat_map(|v| expand_font_vars(&v, &lookup))
            .flat_map(|v| named_font_families(&v))
            .map(|x| x.to_lowercase())
            .collect()
    };
    let token_families: std::collections::HashSet<String> = declaration_values(&css, r"^--font-family-")
        .iter()
        .flat_map(|v| expand_font_vars(v, &lookup))
        .flat_map(|v| named_font_families(&v))
        .map(|x| x.to_lowercase())
        .collect();
    let want = family.map(|f| f.to_lowercase());
    for rule in font_rules(&css) {
        let fams = families_of(&rule);
        let applies = match &want {
            None => true,
            Some(w) => fams.contains(w) || (fams.is_empty() && (token_families.contains(w) || token_families.is_empty())),
        };
        if applies {
            let mut ws = rule.weights.clone();
            ws.extend(rule.fonts.iter().map(|f| font_shorthand_weight(f).unwrap_or_else(|| "normal".into())));
            add(&ws, &mut weights);
        }
    }
    Some(weights.into_iter().collect())
}

/// `builtItalic(ctx, slug)`: whether the build sets italic text anywhere.
pub fn built_italic(cwd: &Path, slug: &str) -> bool {
    let Some(css) = built_css(cwd, slug) else { return false };
    let own = custom_property_values(&css);
    let lookup = |name: &str| own.get(name).cloned().unwrap_or_default();
    font_rules(&css).iter().any(|rule| {
        rule.styles
            .iter()
            .flat_map(|v| expand_font_vars(v, &lookup))
            .chain(rule.fonts.iter().flat_map(|v| expand_font_vars(v, &lookup)).map(|f| font_shorthand_style(&f).unwrap_or("").to_string()))
            .any(|v| jsr::test(r"^\s*(italic|oblique)\b", "i", &v))
    })
}

/// One font package that loads a family the theme builds (`fontPackages`).
#[derive(Debug, Clone)]
pub struct FontPackage {
    pub pkg: String,
    pub family: String,
    pub installed: bool,
    pub of: Option<Setting>,
    /// Which of the data's settings `of` is (the JS compares the object).
    pub of_index: Option<usize>,
}

/// `fontPackages(ctx, data, {forNewApp})`.
pub fn font_packages(ctx: &Ctx, data: &ThemeData, for_new_app: bool) -> R<Vec<FontPackage>> {
    font_packages_at(&ctx.project.cwd, data, for_new_app)
}

/// [`font_packages`] for a project folder.
pub fn font_packages_at(cwd: &Path, data: &ThemeData, for_new_app: bool) -> R<Vec<FontPackage>> {
    let mut out: Vec<FontPackage> = vec![];
    let is_installed = |pkg: &str| package_installed(cwd, pkg);
    let loads = |pkg: &str| -> R<bool> { Ok(is_installed(pkg) || (for_new_app && readers::is_open_font_package(pkg)?)) };
    let built = built_font_families(cwd, &data.name);
    for (i, s) in data.settings.iter().enumerate() {
        if s.str("thing") != Some("font") {
            continue;
        }
        let (known, family) = readers::font_of(&super::super::jsv::string(s.fields.get("value")))?;
        let name = family.replace(['"', '\''], "");
        if built.as_ref().is_some_and(|b| !b.contains_key(&name.to_lowercase())) {
            continue;
        }
        let own = readers::fontsource_package_of(&name)?;
        let pkg = match known {
            Some(k) => Some(k),
            None => match own {
                Some(o) if loads(&o)? => Some(o),
                _ => None,
            },
        };
        let Some(pkg) = pkg else { continue };
        if out.iter().any(|x| x.pkg == pkg) {
            continue;
        }
        let installed = is_installed(&pkg);
        out.push(FontPackage { pkg, family: name, installed, of: Some(s.clone()), of_index: Some(i) });
    }
    let families: Vec<String> = if for_new_app {
        built_font_stacks(cwd, &data.name).unwrap_or_default().into_iter().filter_map(|s| s.into_iter().next()).collect()
    } else {
        built.map(|b| b.into_values().collect()).unwrap_or_default()
    };
    for family in families {
        let Some(pkg) = readers::fontsource_package_of(&family)? else { continue };
        if out.iter().any(|x| x.pkg == pkg) || !loads(&pkg)? {
            continue;
        }
        let installed = is_installed(&pkg);
        out.push(FontPackage { pkg, family, installed, of: None, of_index: None });
    }
    Ok(out)
}

/// `fontPackageWeights(ctx, pkg)`: the weights a package has a stylesheet of
/// its own for; none for a variable package or one with none.
pub fn font_package_weights(cwd: &Path, pkg: &str) -> Option<Vec<i64>> {
    if pkg.starts_with("@fontsource-variable/") {
        return None;
    }
    let faces: Vec<i64> = [100, 200, 300, 400, 500, 600, 700, 800, 900].into_iter().filter(|w| req_resolve(cwd, &format!("{pkg}/{w}.css")).is_some()).collect();
    (!faces.is_empty()).then_some(faces)
}

/// `shownWeight(weight, faces)`: the face CSS font matching shows for a
/// weight among the weights a family loads.
pub fn shown_weight(weight: i64, faces: &[i64]) -> i64 {
    if faces.contains(&weight) {
        return weight;
    }
    let mut up: Vec<i64> = faces.iter().copied().filter(|w| *w > weight).collect();
    up.sort();
    let mut down: Vec<i64> = faces.iter().copied().filter(|w| *w < weight).collect();
    down.sort_by(|a, b| b.cmp(a));
    let order: Vec<i64> = if (400..=500).contains(&weight) {
        up.iter().copied().filter(|w| *w <= 500).chain(down.iter().copied()).chain(up.iter().copied().filter(|w| *w > 500)).collect()
    } else if weight < 400 {
        down.into_iter().chain(up).collect()
    } else {
        up.into_iter().chain(down).collect()
    };
    order.first().copied().unwrap_or(weight)
}

/// `fontPackageSheets(ctx, slug, pkg)`: the stylesheets of an installed font
/// package that load the theme's fonts in every weight it uses.
pub fn font_package_sheets(cwd: &Path, slug: &str, pkg: &str) -> Vec<String> {
    let has = |sheet: &str| req_resolve(cwd, sheet).is_some();
    let italic = built_italic(cwd, slug);
    let with_italic = |upright: String, slanted: String| -> Vec<String> {
        let mut v = vec![upright];
        if italic && has(&slanted) {
            v.push(slanted);
        }
        v
    };
    let Some(faces) = font_package_weights(cwd, pkg) else {
        return with_italic(format!("{pkg}/index.css"), format!("{pkg}/wght-italic.css"));
    };
    let shown: std::collections::HashSet<i64> = built_font_weights(cwd, slug, None).unwrap_or_else(|| vec![400]).into_iter().map(|w| shown_weight(w, &faces)).collect();
    faces.into_iter().filter(|w| shown.contains(w)).flat_map(|w| with_italic(format!("{pkg}/{w}.css"), format!("{pkg}/{w}-italic.css"))).collect()
}

/// The base theme's fonts stylesheet (`baseFontsSheet`).
#[derive(Debug, Clone)]
pub struct BaseSheet {
    pub spec: String,
    pub families: Vec<String>,
    pub remote: Vec<String>,
    /// family -> the weights it loads (none for a family whose weights the
    /// sheet does not say).
    pub weights: IndexMap<String, Vec<i64>>,
}

/// `decodeURIComponent(s.replace(/\+/g, ' '))`, the text kept where it does
/// not decode.
fn decoded(s: &str) -> String {
    let spaced = s.replace('+', " ");
    decode_uri_component(&spaced).unwrap_or(spaced)
}

/// `baseFontsSheet(ctx, data)`: the fonts stylesheet of the theme a theme is
/// built on, while the theme's build still names one of its families.
pub fn base_fonts_sheet(cwd: &Path, data: &ThemeData) -> Option<BaseSheet> {
    let like = data.like.as_deref().filter(|l| !l.is_empty())?;
    let pkg = format!("@astryxdesign/theme-{like}");
    let spec = format!("{pkg}/fonts.css");
    let (package_dir, _) = crate::discovery::paths::find_node_modules_package(&cwd.to_string_lossy(), &pkg)?;
    let package_dir = PathBuf::from(package_dir);
    let manifest: crate::json::Value = serde_json::from_str(&std::fs::read_to_string(package_dir.join("package.json")).ok()?).ok()?;
    let exports = manifest.get("exports")?.as_object()?;
    if !exports.contains_key("./fonts.css") {
        return None;
    }
    let text = String::from_utf8_lossy(&std::fs::read(package_dir.join("fonts.css")).ok()?).to_string();
    let faces = font_faces(&text);
    let mut families: Vec<String> = vec![];
    for name in jsr::match_all(r#"family=([^:&'")]+)"#, "g", &text).into_iter().map(|g| decoded(g[1].as_deref().unwrap_or(""))).chain(faces.iter().map(|f| f.family.clone())) {
        if !families.contains(&name) {
            families.push(name);
        }
    }
    if let Some(css) = built_css(cwd, &data.name) {
        if !families.is_empty() && !families.iter().any(|f| css.contains(f.as_str())) {
            return None;
        }
    }
    let remote: Vec<String> = jsr::match_all(r#"@import\s+(?:url\(\s*)?["']?((?:[a-z]+:)?\/\/[^"')\s]+)"#, "gi", &text).into_iter().filter_map(|g| g[1].clone()).collect();
    let mut weights: IndexMap<String, Vec<i64>> = IndexMap::new();
    for g in jsr::match_all(r#"family=([^:&'")]+):([a-z,]+)@([0-9;,.]+)"#, "gi", &text) {
        let family = decoded(g[1].as_deref().unwrap_or(""));
        let axes = g[2].as_deref().unwrap_or("").to_lowercase();
        let Some(at) = axes.split(',').position(|a| a == "wght") else { continue };
        let values: Vec<String> = g[3].as_deref().unwrap_or("").split(';').map(|t| t.split(',').nth(at).unwrap_or("").to_string()).collect();
        if values.iter().any(|v| v.contains("..")) {
            continue;
        }
        let mut list: Vec<i64> = values.iter().map(|v| js_number(v)).filter(|n| n.fract() == 0.0 && n.is_finite()).map(|n| n as i64).collect();
        list.sort();
        list.dedup();
        if !list.is_empty() {
            weights.insert(family, list);
        }
    }
    let mut seen: Vec<String> = vec![];
    for f in &faces {
        if !seen.contains(&f.family) {
            seen.push(f.family.clone());
        }
    }
    for family in seen {
        let own: Vec<Option<(f64, f64)>> = faces.iter().filter(|f| f.family == family).map(|f| f.weights).collect();
        if own.iter().any(|w| w.map_or(true, |(a, b)| a != b)) {
            continue;
        }
        let list: Vec<i64> = own.iter().flatten().map(|(a, _)| *a as i64).collect();
        if !list.is_empty() {
            let mut all = weights.get(&family).cloned().unwrap_or_default();
            all.extend(list);
            all.sort();
            all.dedup();
            weights.insert(family, all);
        }
    }
    Some(BaseSheet { spec, families, remote, weights })
}

/// `baseFontsCss(ctx, data)`.
pub fn base_fonts_css(cwd: &Path, data: &ThemeData) -> Vec<String> {
    base_fonts_sheet(cwd, data).map(|s| vec![s.spec]).unwrap_or_default()
}

/// `themeImports(ctx, slug, data, fromDir)`: how a generated page imports
/// the theme: its built module, its stylesheet and the stylesheets of open
/// fonts the project has installed.
pub fn theme_imports(ctx: &Ctx, slug: &str, data: &ThemeData, from_dir: &Path) -> R<super::super::catalog::PageTheme> {
    theme_imports_at(&ctx.project.cwd, slug, data, from_dir)
}

/// [`theme_imports`] for a project folder.
pub fn theme_imports_at(cwd: &Path, slug: &str, data: &ThemeData, from_dir: &Path) -> R<super::super::catalog::PageTheme> {
    let f = theme_files(cwd, slug);
    let rel = |file: &Path| {
        let r = crate::discovery::nodepath::relative(&from_dir.to_string_lossy(), &file.to_string_lossy()).replace('\\', "/");
        if r.starts_with('.') {
            r
        } else {
            format!("./{r}")
        }
    };
    let modes = data.modes();
    let mut css = vec![rel(&f.css)];
    css.extend(base_fonts_css(cwd, data));
    for x in font_packages_at(cwd, data, false)?.into_iter().filter(|x| x.installed) {
        css.extend(font_package_sheets(cwd, slug, &x.pkg));
    }
    Ok(super::super::catalog::PageTheme { module: rel(&f.js), css, mode: if modes.len() > 1 { "system".into() } else { modes[0].to_string() } })
}

/// `copyFontsCss(ctx, slug, data)`: the font stylesheets the app copy
/// imports (the theme's imports from src/themes/<theme>/, less its own
/// stylesheet).
pub fn copy_fonts_css(ctx: &Ctx, slug: &str, data: &ThemeData) -> R<Vec<String>> {
    copy_fonts_css_at(&ctx.project.cwd, slug, data)
}

/// [`copy_fonts_css`] for a project folder.
pub fn copy_fonts_css_at(cwd: &Path, slug: &str, data: &ThemeData) -> R<Vec<String>> {
    let from = cwd.join("src").join("themes").join(slug);
    Ok(theme_imports_at(cwd, slug, data, &from)?.css.into_iter().skip(1).collect())
}

/// The compile lane's font readers, as fontPackages reads them: a font
/// value's package and family (`fontOf`), a family's Fontsource package
/// (`fontsourcePackageOf`), and whether a package is an open font's
/// (`OPEN_FONTS`).
mod readers {
    use super::super::super::compile::fonts;
    use super::super::super::err::R;
    pub fn font_of(value: &str) -> R<(Option<String>, String)> {
        let f = fonts::font_of(value);
        Ok((f.pkg, f.family))
    }
    pub fn fontsource_package_of(family: &str) -> R<Option<String>> {
        Ok(fonts::fontsource_package_of(family))
    }
    pub fn is_open_font_package(pkg: &str) -> R<bool> {
        Ok(fonts::open_fonts().iter().any(|f| f.pkg.as_deref() == Some(pkg)))
    }
}
