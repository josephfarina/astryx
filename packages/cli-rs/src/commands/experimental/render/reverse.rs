//! Port of `reverseToFile` (api/render/_adapter.mjs) for a file that carries
//! its source, with `readSourceBlock` (source-block.mjs) and
//! `reachableFiles` (embedded-imports.mjs, relative imports and assets).

use super::page::{is_asset_bytes, is_asset_path, sha256_hex};
use super::{confined, embedded_path_problem, err, shown, RenderError};
use crate::discovery::nodepath as np;
use crate::json::{Map, Value};

pub enum Block {
    None,
    Damaged(String),
    /// A file in a render format newer than this CLI reads.
    Newer { format: i64, cli: Option<String> },
    Source { entry: String, files: Vec<(String, Vec<u8>, String)>, payload: Value },
}

pub fn base64_decode(s: &str) -> Vec<u8> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a' + 26) as u32,
            b'0'..=b'9' => (c - b'0' + 52) as u32,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        })
    };
    let mut out = vec![];
    let mut buf = 0u32;
    let mut bits = 0;
    for &c in s.as_bytes() {
        if c == b'=' {
            break;
        }
        let Some(v) = val(c) else { continue };
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    out
}

/// The render format this CLI writes and reads (`RENDER_FORMAT`).
pub const RENDER_FORMAT: i64 = 3;

/// `readSourceBlock(html)`: the last embedded source block, checked.
pub fn read_source_block(html: &str) -> Block {
    let Some(block) = super::share_checks::blocks_in(html).pop() else { return Block::None };
    if !block.closed {
        return Block::Damaged("its embedded source is cut short: the file ends inside it".into());
    }
    let Ok(payload) = serde_json::from_str::<Value>(&block.json) else {
        return Block::Damaged("its embedded source is not valid JSON".into());
    };
    let semver = |v: &Value| v.as_str().map_or(false, crate::discovery::semver::is_valid_semver);
    if let Some(cli) = payload.get("cli") {
        if !semver(cli) {
            return Block::Damaged("its embedded source names a CLI version that is not a release version".into());
        }
    }
    let version = payload.get("version").and_then(|v| v.as_f64()).filter(|v| v.fract() == 0.0);
    if let Some(v) = version {
        if v as i64 > RENDER_FORMAT {
            return Block::Newer {
                format: v as i64,
                cli: payload.get("cli").filter(|c| semver(c)).and_then(|c| c.as_str()).map(String::from),
            };
        }
    }
    let files = payload.get("files").and_then(|f| f.as_array()).cloned().unwrap_or_default();
    if !version.map_or(false, |v| v >= 1.0) || !payload.get("entry").is_some_and(|e| e.is_string()) || !payload.get("files").is_some_and(|f| f.is_array()) || files.is_empty() {
        return Block::Damaged("its embedded source has an unknown shape".into());
    }
    let mut out = vec![];
    for f in &files {
        let (Some(p), Some(b64), Some(sha)) = (
            f.get("path").and_then(|v| v.as_str()),
            f.get("base64").and_then(|v| v.as_str()),
            f.get("sha256").and_then(|v| v.as_str()),
        ) else {
            let name = f.get("path").map(crate::cli::format::js_string).unwrap_or_else(|| "a file".into());
            return Block::Damaged(format!("its embedded copy of {name} does not match its checksum"));
        };
        let bytes = base64_decode(b64);
        if sha256_hex(&bytes) != sha {
            return Block::Damaged(format!("its embedded copy of {p} does not match its checksum"));
        }
        out.push((p.to_string(), bytes, b64.to_string()));
    }
    Block::Source { entry: payload["entry"].as_str().unwrap().to_string(), files: out, payload }
}

/// `renderedByOf(source, html)`: the CLI version that rendered a file.
fn rendered_by_of(source: &Value, html: &str) -> Option<String> {
    let named = source.get("cli").and_then(|v| v.as_str()).map(String::from).or_else(|| {
        let head = crate::text::js_slice(html, 0, 4096);
        regress::Regex::new(r#"<meta name="generator" content="Astryx ([^"<>]+)">"#).unwrap().find(&head).map(|m| head[m.group(1).unwrap()].to_string())
    })?;
    crate::discovery::semver::is_valid_semver(&named).then_some(named)
}

/// `packagesOf(source)`: the packages a file says its page rendered with.
fn packages_of(source: &Value) -> Option<Vec<String>> {
    let recorded = source.get("packages")?.as_object()?;
    let name_re = regress::Regex::with_flags(r"^(?:@[a-z0-9][a-z0-9._~!*'()-]*\/)?[a-z0-9][a-z0-9._~!*'()-]*$", "u").unwrap();
    Some(
        recorded
            .iter()
            .filter(|(n, v)| name_re.find(n).is_some() && v.as_str().map_or(false, crate::discovery::semver::is_valid_semver))
            .map(|(n, v)| format!("{n}@{}", v.as_str().unwrap()))
            .collect(),
    )
}

/// The most edits a reverse lists (`MAX_EDITS`).
const MAX_EDITS: usize = 50;
const MAX_TEXT: usize = 300;
const MAX_CELLS: usize = 4_000_000;

/// `clip(text)`.
fn clip(text: &str) -> String {
    if crate::text::js_len(text) > MAX_TEXT {
        format!("{}...", crate::text::js_slice(text, 0, MAX_TEXT - 3))
    } else {
        text.to_string()
    }
}

/// `textEdits(before, after)`: the runs of text that changed, in order.
fn text_edits(before: &[String], after: &[String]) -> (Vec<(Option<String>, Option<String>)>, usize) {
    let mut start = 0;
    while start < before.len() && start < after.len() && before[start] == after[start] {
        start += 1;
    }
    let (mut eb, mut ea) = (before.len(), after.len());
    while eb > start && ea > start && before[eb - 1] == after[ea - 1] {
        eb -= 1;
        ea -= 1;
    }
    let a = &before[start..eb];
    let b = &after[start..ea];
    let mut hunks: Vec<(Vec<String>, Vec<String>)> = vec![];
    if a.len() * b.len() > MAX_CELLS {
        hunks.push((a.to_vec(), b.to_vec()));
    } else {
        let width = b.len() + 1;
        let mut table = vec![0u32; (a.len() + 1) * width];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                table[i * width + j] = if a[i] == b[j] { table[(i + 1) * width + j + 1] + 1 } else { table[(i + 1) * width + j].max(table[i * width + j + 1]) };
            }
        }
        let mut hunk: (Vec<String>, Vec<String>) = (vec![], vec![]);
        let (mut i, mut j) = (0, 0);
        while i < a.len() || j < b.len() {
            if i < a.len() && j < b.len() && a[i] == b[j] {
                if !hunk.0.is_empty() || !hunk.1.is_empty() {
                    hunks.push(std::mem::take(&mut hunk));
                }
                i += 1;
                j += 1;
            } else if j < b.len() && (i == a.len() || table[i * width + j + 1] >= table[(i + 1) * width + j]) {
                hunk.1.push(b[j].clone());
                j += 1;
            } else {
                hunk.0.push(a[i].clone());
                i += 1;
            }
        }
        if !hunk.0.is_empty() || !hunk.1.is_empty() {
            hunks.push(hunk);
        }
    }
    let mut all = vec![];
    for (removed, added) in hunks {
        for k in 0..removed.len().max(added.len()) {
            all.push((removed.get(k).cloned(), added.get(k).cloned()));
        }
    }
    let more = all.len().saturating_sub(MAX_EDITS);
    all.truncate(MAX_EDITS);
    (all, more)
}

/// `locate(text, files)`: the file and line where a run of text starts, when
/// it appears exactly once across the files.
fn locate(text: &str, files: &[(String, String)]) -> Option<(String, usize)> {
    if text.is_empty() {
        return None;
    }
    let mut found = None;
    for (file, source) in files {
        // The module's text with its white space collapsed, and each
        // character's line.
        let mut collapsed: Vec<u16> = vec![];
        let mut lines: Vec<usize> = vec![];
        let mut line = 1;
        let mut part = String::new();
        let mut flush = |part: &mut String, collapsed: &mut Vec<u16>, lines: &mut Vec<usize>, line: &mut usize| {
            if part.is_empty() {
                return;
            }
            let space = part.starts_with(super::html_reader::js_space);
            if space {
                collapsed.push(b' ' as u16);
                lines.push(*line);
            } else {
                for u in part.encode_utf16() {
                    collapsed.push(u);
                    lines.push(*line);
                }
            }
            *line += part.matches('\n').count();
            part.clear();
        };
        let mut in_space: Option<bool> = None;
        for c in source.chars() {
            let sp = super::html_reader::js_space(c);
            if in_space.is_some() && in_space != Some(sp) {
                flush(&mut part, &mut collapsed, &mut lines, &mut line);
            }
            in_space = Some(sp);
            part.push(c);
        }
        flush(&mut part, &mut collapsed, &mut lines, &mut line);
        let needle: Vec<u16> = text.encode_utf16().collect();
        if needle.len() > collapsed.len() {
            continue;
        }
        for at in 0..=collapsed.len() - needle.len() {
            if collapsed[at..at + needle.len()] == needle[..] {
                if found.is_some() {
                    return None;
                }
                found = Some((file.clone(), lines[at]));
            }
        }
    }
    found
}

/// `pageChanges(source, html, texts)`.
fn page_changes(source: &Value, html: &str, texts: &[(String, String)], m: &mut Map<String, Value>) {
    let Some(recorded) = source.get("markup").filter(|r| r.get("sha256").is_some_and(|v| v.is_string())) else { return };
    let parsed = |t: &str| t.replace("\r\n", "\n").replace('\r', "\n");
    let markup_now = super::share_checks::rendered_markup_of(html);
    let now = markup_now.as_deref().map(parsed);
    let (title, style) = super::share_checks::rendered_head_of(html);
    let text: Option<(Option<String>, Vec<String>)> = recorded.get("text").and_then(|t| t.as_str()).and_then(|t| {
        let parsed: Value = serde_json::from_slice(&base64_decode(t)).ok()?;
        Some((
            parsed.get("title").and_then(|v| v.as_str()).map(String::from),
            parsed.get("runs").and_then(|r| r.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
        ))
    });
    let title_now = title.map(|t| parsed(&super::html_reader::decode(&t)));
    let recorded_title = text.as_ref().and_then(|t| t.0.clone());
    let title_edited = recorded_title.as_ref().map_or(false, |t| title_now.as_deref() != Some(parsed(t).as_str()));
    let styles_edited = recorded.get("style").and_then(|v| v.as_str()).map(|sha| style.as_ref().map_or(true, |s| sha256_hex(parsed(s).as_bytes()) != sha));
    let markup_edited = now.as_ref().map_or(true, |n| Some(sha256_hex(n.as_bytes()).as_str()) != recorded["sha256"].as_str());
    let edited = markup_edited || title_edited || styles_edited == Some(true);
    m.insert("edited".into(), Value::Bool(edited));
    if let Some(se) = styles_edited {
        m.insert("stylesEdited".into(), Value::Bool(se));
    }
    if !edited {
        return;
    }
    let (edits, more) = if markup_edited {
        text_edits(&text.as_ref().map(|t| t.1.clone()).unwrap_or_default(), &super::html_reader::text_runs(now.as_deref().unwrap_or("")))
    } else {
        (vec![], 0)
    };
    let title_edit = (recorded_title.clone(), title_now.clone());
    let title_again = edits.iter().any(|e| *e == title_edit);
    let mut all = vec![];
    if title_edited && !title_again {
        all.push(title_edit);
    }
    all.extend(edits);
    let list: Vec<Value> = all
        .iter()
        .map(|(was, now)| {
            let mut e = Map::new();
            e.insert("was".into(), was.as_deref().map(|w| Value::String(clip(w))).unwrap_or(Value::Null));
            e.insert("now".into(), now.as_deref().map(|w| Value::String(clip(w))).unwrap_or(Value::Null));
            if let Some((file, line)) = was.as_deref().filter(|w| !w.is_empty()).and_then(|w| locate(w, texts)) {
                e.insert("file".into(), Value::String(file));
                e.insert("line".into(), Value::from(line));
            }
            Value::Object(e)
        })
        .collect();
    m.insert("edits".into(), Value::Array(list));
    if more > 0 {
        m.insert("moreEdits".into(), Value::from(more));
    }
}

const RESOLVE_EXTENSIONS: [&str; 6] = [".tsx", ".ts", ".jsx", ".js", ".mjs", ".json"];

fn asset_refs_in(text: &str, out: &mut Vec<String>) {
    let re = regress::Regex::with_flags(r#"(?:^|url\(\s*['"]?)(\.\.?\/[^'")\s]+)"#, "g").unwrap();
    for m in re.find_iter(text) {
        let r = &text[m.group(1).unwrap()];
        let r = r.split(['?', '#']).next().unwrap_or("");
        if is_asset_path(r) {
            out.push(r.to_string());
        }
    }
}

/// `scanModule(source, file)`: (imports, asset refs).
pub(crate) fn scan_module(source: &str, file: &str) -> (Vec<String>, Vec<String>) {
    use oxc::allocator::Allocator;
    use oxc::ast::ast::{Argument, CallExpression, Expression, ImportExpression, StringLiteral, TemplateElement};
    use oxc::ast_visit::{walk, Visit};
    use oxc::parser::{ParseOptions, Parser};
    use oxc::span::SourceType;
    struct S {
        imports: Vec<String>,
        assets: Vec<String>,
    }
    impl<'a> Visit<'a> for S {
        fn visit_string_literal(&mut self, s: &StringLiteral<'a>) {
            asset_refs_in(s.value.as_str().unwrap_or(""), &mut self.assets);
        }
        fn visit_template_element(&mut self, t: &TemplateElement<'a>) {
            if let Some(c) = &t.value.cooked {
                asset_refs_in(c.as_str().unwrap_or(""), &mut self.assets);
            }
        }
        fn visit_import_declaration(&mut self, d: &oxc::ast::ast::ImportDeclaration<'a>) {
            self.imports.push(d.source.value.as_str().unwrap_or("").to_string());
            walk::walk_import_declaration(self, d);
        }
        fn visit_export_all_declaration(&mut self, d: &oxc::ast::ast::ExportAllDeclaration<'a>) {
            self.imports.push(d.source.value.as_str().unwrap_or("").to_string());
            walk::walk_export_all_declaration(self, d);
        }
        fn visit_export_from_declaration(&mut self, d: &oxc::ast::ast::ExportFromDeclaration<'a>) {
            self.imports.push(d.source.value.as_str().unwrap_or("").to_string());
            walk::walk_export_from_declaration(self, d);
        }
        fn visit_import_expression(&mut self, e: &ImportExpression<'a>) {
            if let Expression::StringLiteral(s) = &e.source {
                self.imports.push(s.value.as_str().unwrap_or("").to_string());
            }
            walk::walk_import_expression(self, e);
        }
        fn visit_call_expression(&mut self, c: &CallExpression<'a>) {
            if let (Expression::Identifier(id), Some(Argument::StringLiteral(s))) = (&c.callee, c.arguments.first()) {
                if id.name == "require" {
                    self.imports.push(s.value.as_str().unwrap_or("").to_string());
                }
            }
            walk::walk_call_expression(self, c);
        }
    }
    let alloc = Allocator::default();
    let ts = [".ts", ".tsx", ".mts", ".cts"].iter().any(|e| file.ends_with(e));
    let st = if ts { SourceType::tsx() } else { SourceType::jsx() }.with_module(true);
    let ret = Parser::new(&alloc, source, st).with_options(ParseOptions { allow_return_outside_function: true, ..Default::default() }).parse();
    let mut s = S { imports: vec![], assets: vec![] };
    s.visit_program(&ret.program);
    (s.imports, s.assets)
}

pub fn posix_normalize(p: &str) -> String {
    let mut out: Vec<&str> = vec![];
    let abs = p.starts_with('/');
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if out.last().is_some_and(|l| *l != "..") {
                    out.pop();
                } else if !abs {
                    out.push("..");
                }
            }
            s => out.push(s),
        }
    }
    let j = out.join("/");
    if abs {
        format!("/{j}")
    } else if j.is_empty() {
        ".".into()
    } else {
        j
    }
}

fn posix_dirname(p: &str) -> String {
    match p.rfind('/') {
        Some(0) => "/".into(),
        Some(i) => p[..i].into(),
        None => ".".into(),
    }
}

fn css_imports(css: &str) -> Vec<String> {
    let Ok(tree) = super::css::parse(css) else { return vec![] };
    let mut out = vec![];
    let re = regress::Regex::new(r#"^\s*(?:url\(\s*(['"]?)([\s\S]*?)\1\s*\)|(['"])([\s\S]*?)\3)"#).unwrap();
    for id in tree.walk() {
        if let super::css::Kind::AtRule { name, params, .. } = &tree.nodes[id].kind {
            if name.to_lowercase() == "import" {
                if let Some(m) = re.find(params) {
                    let url = m.group(2).or(m.group(4)).map(|r| params[r].to_string()).unwrap_or_default();
                    if !url.is_empty() {
                        out.push(url);
                    }
                }
            }
        }
    }
    out
}

pub struct Reach {
    pub path: String,
    pub relative: bool,
    pub aliased: Vec<String>,
    /// Alias imports no receiving alias names: the file comes back in the
    /// page's own layout, and the page needs the alias.
    pub unaliased: Vec<String>,
    /// For each path in `aliased`, the alias imports that name it there.
    pub via: indexmap::IndexMap<String, Vec<String>>,
    /// For each of those alias imports, the tree paths of the files that make it.
    pub by: indexmap::IndexMap<String, Vec<String>>,
}

/// `resolutionCandidates(spec)`: the tree paths a relative import may name,
/// in the order a reverse resolves it.
fn resolution_candidates(spec: &str) -> Vec<String> {
    let mut out = vec![spec.to_string()];
    out.extend(super::ts_paths::typescript_sources_of(spec));
    out.extend(RESOLVE_EXTENSIONS.iter().map(|x| format!("{spec}{x}")));
    out.extend(RESOLVE_EXTENSIONS.iter().map(|x| format!("{spec}/index{x}")));
    out
}

/// `relativeSpecifierBetween(fromFile, toFile)`: the relative import from
/// one file to another, without a module extension.
fn relative_specifier_between(from_file: &str, to_file: &str) -> String {
    let rel = np::relative(&np::dirname(from_file), to_file);
    let dts = regress::Regex::new(r"\.d\.[cm]?ts$").unwrap();
    let ext = regress::Regex::new(r"\.(?:[cm]?[jt]sx?)$").unwrap();
    let re = if dts.find(to_file).is_some() { dts } else { ext };
    let rel = match re.find(&rel) {
        Some(m) => format!("{}{}", &rel[..m.start()], &rel[m.end()..]),
        None => rel,
    };
    if rel.starts_with('.') { rel } else { format!("./{rel}") }
}

/// `aliasEntry(spec, file, base)`: the `paths` entry that lets an alias
/// import find the file it came back as.
fn alias_entry(spec: &str, file: &str, base: &str) -> (String, String) {
    let from_base = |p: &str| {
        let rel = np::relative(base, p);
        if rel == ".." || rel.starts_with("../") { rel } else { format!("./{rel}") }
    };
    let named: Vec<&str> = spec.split('/').collect();
    let rel = np::relative(base, file);
    let stripped = regress::Regex::new(r"\.[^./]+$").unwrap().find(&rel).map(|m| rel[..m.start()].to_string()).unwrap_or(rel.clone());
    let mut held: Vec<String> = stripped.split('/').map(String::from).collect();
    if held.last().map(|s| s.as_str()) == Some("index") && named.last() != Some(&"index") {
        held.pop();
    }
    let mut same = 0;
    while same < named.len() - 1 && same < held.len() && named[named.len() - 1 - same] == held[held.len() - 1 - same] {
        same += 1;
    }
    if same == 0 {
        return (spec.to_string(), from_base(file));
    }
    let folder = from_base(&np::join(&std::iter::once(base).chain(held[..held.len() - same].iter().map(|s| s.as_str())).collect::<Vec<_>>()));
    (format!("{}/*", named[..named.len() - same].join("/")), if folder == "./" { "./*".to_string() } else { format!("{folder}/*") })
}

/// `aliasedResult(unaliased, page, cwd)`.
fn aliased_result(unaliased: &[(String, String)], page: &str, cwd: &str) -> Value {
    let fallback = crate::discovery::paths::find_package_root(&np::dirname(page)).unwrap_or_else(|| cwd.to_string());
    let (config, base, current) = crate::commands::doctor::ts_paths::paths_home_for(page, &fallback);
    let from_base = |p: &str| {
        let rel = np::relative(&base, p);
        if rel == ".." || rel.starts_with("../") { rel } else { format!("./{rel}") }
    };
    let mut paths: indexmap::IndexMap<String, Vec<String>> = indexmap::IndexMap::new();
    for pattern in &current {
        paths.insert(pattern.key.clone(), pattern.targets.iter().map(|t| from_base(t)).collect());
    }
    let entries: Vec<(String, String)> = unaliased.iter().map(|(spec, file)| alias_entry(spec, file, &base)).collect();
    for (key, target) in &entries {
        let list = paths.entry(key.clone()).or_default();
        if !list.contains(target) {
            list.push(target.clone());
        }
    }
    for (i, (spec, file)) in unaliased.iter().enumerate() {
        let key = &entries[i].0;
        if key != spec && paths.get(key).map_or(0, |l| l.len()) > 1 {
            paths.insert(spec.clone(), vec![from_base(file)]);
        }
    }
    let mut m = Map::new();
    m.insert("config".into(), Value::String(shown(cwd, &config)));
    let mut pm = Map::new();
    for (k, v) in paths {
        pm.insert(k, Value::Array(v.into_iter().map(Value::String).collect()));
    }
    m.insert("paths".into(), Value::Object(crate::json::js_key_order(pm)));
    m.insert(
        "imports".into(),
        Value::Array(
            unaliased
                .iter()
                .map(|(spec, file)| {
                    let mut e = Map::new();
                    e.insert("import".into(), Value::String(spec.clone()));
                    e.insert("file".into(), Value::String(shown(cwd, file)));
                    Value::Object(e)
                })
                .collect(),
        ),
    );
    Value::Object(m)
}

/// `aliasOnly(spec)`: whether only a path alias can resolve an import.
pub fn alias_only(spec: &str) -> bool {
    if spec.starts_with("node:") || spec.starts_with('#') {
        return false;
    }
    let segments: Vec<&str> = spec.split('/').collect();
    let name = if spec.starts_with('@') { segments.iter().take(2).cloned().collect::<Vec<_>>().join("/") } else { segments[0].to_string() };
    let package = regress::Regex::with_flags(r"^(?:@[a-z0-9][\w.-]*\/)?[a-z0-9-][\w.-]*$", "i").unwrap();
    package.find(&name).is_none() && !super::script::BUILTIN_MODULES.contains(&name.as_str())
}

/// `receivingAliases(dir)`.
fn receiving_aliases(dir: &str) -> Vec<super::ts_paths::PathPattern> {
    let mut d = dir.to_string();
    while !np::exists(&d) && np::dirname(&d) != d {
        d = np::dirname(&d);
    }
    loop {
        if let Some(found) = super::ts_paths::read_paths_in(&d) {
            return found;
        }
        if np::exists(&np::join2(&d, "package.json")) {
            return vec![];
        }
        let up = np::dirname(&d);
        if up == d {
            return vec![];
        }
        d = up;
    }
}

/// `reachableFiles(files, {aliases})`: the reached files, and the missing
/// ones (sorted).
fn reachable(files: &[(String, Vec<u8>, String)], aliases: &[super::ts_paths::PathPattern], recorded: Option<&Value>, public_dir: Option<&str>, reused: &[String]) -> (Vec<Reach>, Vec<String>) {
    let has = |p: &str| files.iter().any(|f| f.0 == p);
    let resolve_in = |c: &str| -> Option<String> { resolution_candidates(c).into_iter().find(|p| has(p)) };
    // Where a path from the site's root lies in the tree: under the
    // `public/` folder the render recorded, else the nearest one at or above
    // the page's folder (`publicPath`).
    let holds = |dir: &str| files.iter().any(|f| f.0.starts_with(&format!("{dir}/")));
    let public_path = |r: &str| -> Option<String> {
        let under = |dir: &str| -> Option<String> {
            let joined = posix_normalize(&format!("{dir}/{}", &r[1..]));
            joined.starts_with(&format!("{dir}/")).then_some(joined)
        };
        if let Some(pd) = public_dir {
            if !pd.is_empty() && !pd.starts_with('/') && posix_normalize(pd) == pd && !(pd == ".." || pd.starts_with("../")) && holds(pd) {
                return under(pd);
            }
        }
        let page = files.first().map(|f| f.0.clone()).unwrap_or_default();
        let mut d = posix_dirname(&page);
        loop {
            let dir = if d == "." { "public".to_string() } else { format!("{d}/public") };
            if holds(&dir) {
                return under(&dir);
            }
            if d == "." || d == "/" || d.is_empty() {
                return None;
            }
            d = posix_dirname(&d);
        }
    };
    let mut queued: Vec<String> = vec![];
    let by_suffix = |rest: &str| -> Option<(String, String)> {
        let mut hits: Vec<(String, String)> = vec![];
        for f in files {
            let p = &f.0;
            let mut tails = vec![rest.to_string()];
            tails.extend(RESOLVE_EXTENSIONS.iter().map(|e| format!("{rest}{e}")));
            tails.extend(RESOLVE_EXTENSIONS.iter().map(|e| format!("{rest}/index{e}")));
            for t in tails {
                if *p == t || p.ends_with(&format!("/{t}")) {
                    hits.push((p.clone(), t));
                    break;
                }
            }
        }
        if hits.len() == 1 { hits.pop() } else { None }
    };
    let mut reached: Vec<Reach> = vec![];
    let mut missing: Vec<String> = vec![];
    let mut queue: Vec<String> = vec![];
    fn reach<'a>(reached: &'a mut Vec<Reach>, p: &str) -> (&'a mut Reach, bool) {
        if let Some(i) = reached.iter().position(|r| r.path == p) {
            return (&mut reached[i], false);
        }
        reached.push(Reach { path: p.to_string(), relative: false, aliased: vec![], unaliased: vec![], via: Default::default(), by: Default::default() });
        let n = reached.len() - 1;
        (&mut reached[n], true)
    }
    if let Some(f) = files.first() {
        reach(&mut reached, &f.0).0.relative = true;
        queued.push(f.0.clone());
        queue.push(f.0.clone());
    }
    let mut follow = |p: &str, queue: &mut Vec<String>| {
        if !queued.iter().any(|q| q == p) {
            queued.push(p.to_string());
            queue.push(p.to_string());
        }
    };
    while !queue.is_empty() {
        let current = queue.remove(0);
        let ext = np::extname(&current).to_lowercase();
        let is_module = super::PAGE_EXTENSIONS.contains(&ext.as_str());
        if !is_module && ext != ".css" {
            continue;
        }
        let Some(entry) = files.iter().find(|f| f.0 == current) else { continue };
        let source = String::from_utf8_lossy(&entry.1).to_string();
        let dir = posix_dirname(&current);
        let (imports, assets) = if is_module {
            scan_module(&source, &current)
        } else {
            let imports = css_imports(&source)
                .into_iter()
                .filter(|r| regress::Regex::with_flags(r"^([a-z]+:)?\/\/", "i").unwrap().find(r).is_none() && !r.starts_with('@') && !r.starts_with('~'))
                .filter(|r| r.starts_with('.') || has(&posix_normalize(&format!("{dir}/{r}"))))
                .map(|r| if r.starts_with('.') { r } else { format!("./{r}") })
                .collect();
            let mut a = vec![];
            asset_refs_in(&source, &mut a);
            (imports, a)
        };
        for r in assets {
            let joined = if r.starts_with('/') {
                match public_path(&r) {
                    Some(j) => j,
                    None => continue,
                }
            } else {
                posix_normalize(&format!("{dir}/{r}"))
            };
            if joined == ".." || joined.starts_with("../") {
                continue;
            }
            if !has(&joined) {
                if !missing.contains(&joined) {
                    missing.push(joined);
                }
                continue;
            }
            reach(&mut reached, &joined).0.relative = true;
        }
        for spec in imports {
            let bare = spec.split('?').next().unwrap_or("").to_string();
            if bare.starts_with("./") || bare.starts_with("../") {
                let joined = posix_normalize(&format!("{dir}/{bare}"));
                let target = if joined.starts_with("..") { None } else { resolve_in(&joined) };
                match target {
                    None => {
                        if !missing.contains(&joined) {
                            missing.push(joined);
                        }
                    }
                    Some(t) => {
                        reach(&mut reached, &t).0.relative = true;
                        follow(&t, &mut queue);
                    }
                }
                continue;
            }
            let Some(m) = super::ts_paths::match_path(aliases, &bare) else {
                // No alias here names it, but the render recorded the carried
                // file it named, or the file has no record and one carried
                // file fits: that file comes back in the page's own layout.
                let listed = if alias_only(&bare) { recorded.and_then(|r| r.get(&bare)).and_then(|v| v.as_str()).map(String::from) } else { None };
                let sent = match listed {
                    Some(l) => Some(l),
                    None if alias_only(&bare) && recorded.is_none() => {
                        let segments: Vec<&str> = bare.split('/').collect();
                        (1..segments.len()).find_map(|drop| by_suffix(&segments[drop..].join("/")).map(|h| h.0))
                    }
                    None => None,
                };
                if let Some(sent) = sent.filter(|s| has(s)) {
                    let r = reach(&mut reached, &sent).0;
                    r.relative = true;
                    if !r.unaliased.contains(&bare) {
                        r.unaliased.push(bare.clone());
                    }
                    follow(&sent, &mut queue);
                }
                continue;
            };
            let mut options: Vec<(String, (String, String), usize)> = vec![];
            for target in &m.pattern.targets {
                let named = target.replacen('*', &m.capture, 1);
                let ext = np::extname(&named);
                let star = target.find('*');
                let cut = star.map(|st| target[..st].rfind('/').map(|i| i + 1).unwrap_or(0));
                let rest_raw = match (star, cut) {
                    (Some(_), Some(c)) => target[c..].replacen('*', &m.capture, 1),
                    _ => {
                        let b = np::basename(&named);
                        b.strip_suffix(&ext).unwrap_or(&b).to_string()
                    }
                };
                let rest = rest_raw.trim_start_matches('/').to_string();
                let Some(hit) = (if rest.is_empty() { None } else { by_suffix(&rest) }) else { continue };
                let abs = match (star, cut) {
                    (Some(_), Some(c)) => format!("{}{}", &target[..c], hit.1),
                    _ => {
                        if !ext.is_empty() {
                            named.clone()
                        } else {
                            format!("{named}{}", &hit.1[rest.len()..])
                        }
                    }
                };
                let target_folders: Vec<String> = match (star, cut) {
                    (Some(_), Some(c)) => target[..c].split('/').filter(|x| !x.is_empty()).map(String::from).collect(),
                    _ => np::dirname(&named).split('/').filter(|x| !x.is_empty()).map(String::from).collect(),
                };
                let sent_folders: Vec<String> = hit.0[..hit.0.len() - hit.1.len()].split('/').filter(|x| !x.is_empty()).map(String::from).collect();
                let mut score = 0;
                while score < sent_folders.len() && score < target_folders.len() && sent_folders[sent_folders.len() - 1 - score] == target_folders[target_folders.len() - 1 - score] {
                    score += 1;
                }
                options.push((abs, hit, score));
            }
            let mut chosen: Option<(String, (String, String), usize)> = None;
            for o in options {
                if chosen.as_ref().is_none_or(|c| o.2 > c.2) {
                    chosen = Some(o);
                }
            }
            if let Some((abs, hit, _)) = chosen {
                let r = reach(&mut reached, &hit.0).0;
                if !r.aliased.contains(&abs) {
                    r.aliased.push(abs.clone());
                }
                let names = r.via.entry(abs.clone()).or_default();
                if !names.contains(&bare) {
                    names.push(bare.clone());
                }
                let importers = r.by.entry(bare.clone()).or_default();
                if !importers.contains(&current) {
                    importers.push(current.clone());
                }
                if !reused.contains(&abs) {
                    follow(&hit.0, &mut queue);
                }
            }
        }
    }
    missing.sort_by(|a, b| crate::discovery::jsort::cmp_utf16(a, b));
    (reached, missing)
}

fn restore_folder(input: &str) -> String {
    let base = np::basename(input);
    let stem = match base.rfind('.') {
        Some(i) if i > 0 => base[..i].to_string(),
        _ => base.clone(),
    };
    let dir = np::dirname(input);
    let mut folder = np::join2(&dir, &format!("{stem}-restored"));
    let mut n = 2;
    while np::exists(&folder) {
        folder = np::join2(&dir, &format!("{stem}-restored-{n}"));
        n += 1;
    }
    folder
}

fn refuse_runnable(files: &[String], cwd: &str, input: &str) -> Result<(), RenderError> {
    let nearest = |marker: &str| -> Option<String> {
        let mut d = cwd.to_string();
        loop {
            if np::exists(&np::join2(&d, marker)) {
                return Some(d);
            }
            let up = np::dirname(&d);
            if up == d {
                return None;
            }
            d = up;
        }
    };
    let mut top = None;
    let mut d = cwd.to_string();
    loop {
        if np::exists(&np::join2(&d, "package.json")) {
            top = Some(d.clone());
        }
        let up = np::dirname(&d);
        if up == d {
            break;
        }
        d = up;
    }
    let root = nearest(".git").or(top).unwrap_or_else(|| cwd.to_string());
    let runnable: Vec<String> = files
        .iter()
        .map(|f| np::relative(&root, f))
        .filter(|r| {
            let segs: Vec<&str> = r.split('/').collect();
            super::runner_picks_up_pub(&segs)
        })
        .collect();
    if !runnable.is_empty() {
        return Err(err(
            format!(
                "{} would write {} (from the project root), where a test, story or benchmark runner would run it; nothing was written. Restore it somewhere else with --out.",
                shown(cwd, input),
                runnable.join(", ")
            ),
            vec![],
            "ERR_INVALID_ARGUMENT",
        ));
    }
    Ok(())
}

fn code_of(reason: &str) -> &'static str {
    if reason.starts_with("an absolute path") || reason.starts_with("a path outside") {
        "ERR_PATH_TRAVERSAL"
    } else {
        "ERR_RENDER_SOURCE_DAMAGED"
    }
}

/// `reverseToFile({cwd, input, output, overwrite})`.
pub fn reverse_to_file(cwd: &str, input: &str, output: Option<&str>, overwrite: bool) -> Result<Value, RenderError> {
    let bytes = super::read_input(input, cwd)?;
    let html = String::from_utf8_lossy(&bytes).to_string();
    let block = read_source_block(&html);
    let refuse_existing = |files: &[String]| -> Result<(), RenderError> {
        if overwrite {
            return Ok(());
        }
        let existing: Vec<&String> = files.iter().filter(|f| np::exists(f)).collect();
        if !existing.is_empty() {
            let one = existing.len() == 1;
            return Err(err(
                format!(
                    "{} already exist{}; nothing was written. Pass --overwrite to replace {}.",
                    existing.iter().map(|f| shown(cwd, f)).collect::<Vec<_>>().join(", "),
                    if one { "s" } else { "" },
                    if one { "it" } else { "them" }
                ),
                vec![],
                "ERR_FILE_EXISTS",
            ));
        }
        Ok(())
    };
    let refuse_config_target = |file: &str| -> Result<(), RenderError> {
        let rel = np::relative(cwd, file);
        let where_ = if rel.starts_with("..") || np::is_absolute(&rel) { np::basename(file) } else { rel };
        if let Some(problem) = embedded_path_problem(&where_, true).or_else(|| embedded_path_problem(&where_, false)) {
            return Err(err(
                format!("{} is not a page module file name a reverse writes ({problem}); nothing was written.", shown(cwd, file)),
                vec![],
                "ERR_INVALID_ARGUMENT",
            ));
        }
        Ok(())
    };
    let rendered = regress::Regex::new(r#"<meta name="generator" content="Astryx[ "]"#).unwrap().find(&html).is_some();
    let found = !matches!(block, Block::None);
    if (found || rendered || super::html_reader::is_astryx_markup(&html))
        && regress::Regex::with_flags(r"^<{7}(?: |$)", "m").unwrap().find(&html).is_some()
        && regress::Regex::with_flags(r"^>{7}(?: |$)", "m").unwrap().find(&html).is_some()
    {
        return Err(err(
            format!("{} holds unresolved merge conflict markers (<<<<<<< and >>>>>>>), so it holds two versions at once; nothing was written. Keep the whole file from one side, or render the merged page again, then run this again.", shown(cwd, input)),
            vec![],
            "ERR_RENDER_SOURCE_DAMAGED",
        ));
    }
    match block {
        Block::Newer { format, cli } => {
            let shown_input = shown(cwd, input);
            let command = format!(
                "{} experimental import {}",
                super::file_header::cli_command(Some(cli.as_deref().unwrap_or("latest"))),
                crate::text::shell_arg::shell_arg(&shown_input)
            );
            Err(err(
                format!(
                    "{shown_input} is in render format {format}{}, which is newer than this CLI reads (render format {RENDER_FORMAT}, @astryxdesign/cli {}); nothing was written. Give it back with {}: {command}",
                    cli.as_deref().map(|c| format!(", written by @astryxdesign/cli {c}")).unwrap_or_default(),
                    crate::cli::env::cli_version(),
                    if cli.is_some() { "the CLI that wrote it" } else { "the latest CLI" }
                ),
                vec![crate::cli::command::Suggestion::new(
                    command.clone(),
                    if cli.is_some() { "give it back with the CLI version that wrote the file" } else { "give it back with the latest CLI" },
                )],
                "ERR_RENDER_NEWER_FORMAT",
            ))
        }
        Block::Damaged(d) => Err(err(
            format!("{} carries an Astryx page source, but {d}, so it cannot be given back exactly.", shown(cwd, input)),
            vec![],
            "ERR_RENDER_SOURCE_DAMAGED",
        )),
        Block::Source { files, payload, .. } => {
            for (i, f) in files.iter().enumerate() {
                if let Some(problem) = embedded_path_problem(&f.0, i == 0) {
                    return Err(err(
                        format!("{} carries {problem}, which a render never embeds; nothing was written.", shown(cwd, input)),
                        vec![],
                        code_of(&problem),
                    ));
                }
            }
            let requested = match output {
                Some(o) => o.to_string(),
                None => {
                    let mut p = restore_folder(input);
                    for seg in files[0].0.split('/') {
                        p = np::join2(&p, seg);
                    }
                    p
                }
            };
            refuse_config_target(&requested)?;
            let mut seen: Vec<String> = vec![];
            for f in &files {
                let k = f.0.to_lowercase();
                if seen.contains(&k) {
                    return Err(err(
                        format!("{} lists {} more than once, which a render never does; nothing was written.", shown(cwd, input), f.0),
                        vec![],
                        "ERR_RENDER_SOURCE_DAMAGED",
                    ));
                }
                seen.push(k);
            }
            let aliases = receiving_aliases(&np::dirname(&requested));
            let recorded = payload.get("aliases").filter(|a| a.is_object());
            let public_dir = payload.get("publicDir").and_then(|p| p.as_str());
            let (mut reached, unreached) = reachable(&files, &aliases, recorded, public_dir, &[]);
            // A file the render could not carry is missing too.
            let recorded_out: Vec<String> = payload
                .get("notCarried")
                .and_then(|n| n.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str()).filter(|x| !x.is_empty()).map(String::from).collect())
                .unwrap_or_default();
            let covered: Vec<String> = unreached
                .iter()
                .filter_map(|spec| resolution_candidates(spec).into_iter().find(|c| recorded_out.contains(c)))
                .collect();
            let mut missing = unreached.clone();
            for f in &recorded_out {
                if covered.contains(f) || missing.contains(f) {
                    continue;
                }
                missing.push(f.clone());
            }
            for f in &files {
                if reached.iter().any(|r| r.path == f.0) || !is_asset_path(&f.0) {
                    continue;
                }
                if is_asset_bytes(&f.1) {
                    reached.push(Reach { path: f.0.clone(), relative: true, aliased: vec![], unaliased: vec![], via: Default::default(), by: Default::default() });
                }
            }
            let stray: Vec<String> = files.iter().filter(|f| !reached.iter().any(|r| r.path == f.0)).map(|f| f.0.clone()).collect();
            if !stray.is_empty() {
                return Err(err(
                    format!(
                        "{} carries {} the page does not reach through its imports here, or that is not the image, font or media file its name says ({}), which a render never embeds; nothing was written. A file the page imports through a path alias comes back where this project's tsconfig.json or jsconfig.json has that alias, and anywhere when the import cannot be a package name (`@/…`, `~/…`) and the CLI that rendered the file recorded it (as this one does).",
                        shown(cwd, input),
                        if stray.len() == 1 { "a file" } else { "files" },
                        stray.join(", ")
                    ),
                    vec![],
                    "ERR_RENDER_SOURCE_DAMAGED",
                ));
            }
            let entry_dir = posix_dirname(&files[0].0);
            let anchor = np::dirname(&requested);
            let place_from = |p: &str| -> String {
                let rel = super::super::render::reverse::posix_relative(&entry_dir, p);
                np::resolve(&[&anchor, &rel])
            };
            let mut home: Option<String> = None;
            let mut d = anchor.clone();
            while !np::exists(&d) && np::dirname(&d) != d {
                home = Some(d.clone());
                d = np::dirname(&d);
            }
            let within = |file: &str| -> bool {
                match &home {
                    None => false,
                    Some(h) => {
                        let rel = np::relative(h, file);
                        !rel.is_empty() && !rel.starts_with("..") && !np::is_absolute(&rel)
                    }
                }
            };
            let target = np::join2(&anchor, &np::basename(&requested));
            let carried = |p: &str| -> Vec<u8> { files.iter().find(|f| f.0 == p).map(|f| f.1.clone()).unwrap_or_default() };
            let same_file = |file: &str, bytes: &[u8]| -> bool { std::fs::metadata(file).map_or(false, |m| m.is_file()) && std::fs::read(file).map_or(false, |b| b == bytes) };
            // A file an alias leads to outside the new folder is used as the
            // project has it only when it and every carried file it reaches,
            // where the project would find each one, are byte for byte the
            // page's copies.
            let mut reused: Vec<String> = vec![];
            let mut changed_below: indexmap::IndexMap<String, Vec<String>> = indexmap::IndexMap::new();
            let empty_record = Value::Object(Map::new());
            for r in &reached {
                for abs in &r.aliased {
                    if *abs == target || within(abs) || reused.contains(abs) || changed_below.contains_key(abs) || !same_file(abs, &carried(&r.path)) {
                        continue;
                    }
                    let mut sub_files: Vec<(String, Vec<u8>, String)> = files.iter().filter(|f| f.0 == r.path).cloned().collect();
                    sub_files.extend(files.iter().filter(|f| f.0 != r.path).cloned());
                    let (sub, _) = reachable(&sub_files, &aliases, Some(&empty_record), public_dir, &[]);
                    let mut changed: Vec<String> = vec![];
                    for below in &sub {
                        if below.path == r.path {
                            continue;
                        }
                        let mut where_: Vec<String> = vec![];
                        if below.relative {
                            where_.push(np::resolve(&[&np::dirname(abs), &posix_relative(&posix_dirname(&r.path), &below.path)]));
                        }
                        where_.extend(below.aliased.iter().cloned());
                        for file in where_ {
                            if !same_file(&file, &carried(&below.path)) && !changed.contains(&file) {
                                changed.push(file);
                            }
                        }
                    }
                    if changed.is_empty() {
                        reused.push(abs.clone());
                    } else {
                        let mut shown_changed: Vec<String> = changed.iter().map(|f| shown(cwd, f)).collect();
                        shown_changed.sort_by(|a, b| crate::text::code_unit_cmp(a, b));
                        changed_below.insert(abs.clone(), shown_changed);
                    }
                }
            }
            // What the page reaches when those files are the project's: what
            // they import is the project's too, so its copies are not written.
            if !reused.is_empty() {
                reached = reachable(&files, &aliases, recorded, public_dir, &reused).0;
                for f in &files {
                    if reached.iter().any(|r| r.path == f.0) || !is_asset_path(&f.0) {
                        continue;
                    }
                    if is_asset_bytes(&f.1) {
                        reached.push(Reach { path: f.0.clone(), relative: true, aliased: vec![], unaliased: vec![], via: Default::default(), by: Default::default() });
                    }
                }
            }
            let mut writes: Vec<(String, Vec<u8>)> = vec![];
            let mut outside: Vec<String> = vec![];
            let mut unaliased: Vec<(String, String)> = reached.iter().flat_map(|r| r.unaliased.iter().map(|spec| (spec.clone(), place_from(&r.path)))).collect();
            let mut same_as_project: Vec<(String, String)> = vec![];
            // Each differing alias import: its entry, the files that import
            // it, and where the page's copy lands.
            let mut differs: Vec<(Map<String, Value>, Vec<String>, String)> = vec![];
            for (i, f) in files.iter().enumerate() {
                let Some(r) = reached.iter().find(|r| r.path == f.0) else { continue };
                let own = if i == 0 { target.clone() } else { place_from(&f.0) };
                let mut place = |file: &str, writes: &mut Vec<(String, Vec<u8>)>, outside: &mut Vec<String>| {
                    if writes.iter().any(|w| w.0 == file) {
                        return;
                    }
                    if file != target && !within(file) {
                        outside.push(file.to_string());
                    }
                    writes.push((file.to_string(), f.1.clone()));
                };
                if i == 0 || r.relative {
                    place(&own, &mut writes, &mut outside);
                }
                for file in &r.aliased {
                    let names = r.via.get(file).cloned().unwrap_or_default();
                    if *file == target || within(file) {
                        place(file, &mut writes, &mut outside);
                        continue;
                    }
                    if reused.contains(file) {
                        for name in &names {
                            same_as_project.push((name.clone(), shown(cwd, file)));
                        }
                        continue;
                    }
                    let exists = std::fs::metadata(file).map_or(false, |m| m.is_file());
                    let changed = changed_below.get(file).cloned();
                    place(&own, &mut writes, &mut outside);
                    for name in &names {
                        unaliased.push((name.clone(), own.clone()));
                        let mut entry = Map::new();
                        entry.insert("import".into(), Value::String(name.clone()));
                        entry.insert("project".into(), Value::String(shown(cwd, file)));
                        entry.insert("exists".into(), Value::Bool(exists));
                        entry.insert("file".into(), Value::String(shown(cwd, &own)));
                        if let Some(c) = &changed {
                            entry.insert("changed".into(), Value::Array(c.iter().cloned().map(Value::String).collect()));
                        }
                        entry.insert("projectWide".into(), Value::Bool(true));
                        differs.push((entry, r.by.get(name).cloned().unwrap_or_default(), own.clone()));
                    }
                }
            }
            // The narrower fix than a `paths` entry: each restored file that
            // makes the import imports the copy by a relative path.
            let placed: Vec<String> = writes.iter().map(|w| w.0.clone()).collect();
            let restored_at = |q: &str| -> Vec<String> {
                if q == files[0].0 {
                    return vec![target.clone()].into_iter().filter(|f| placed.contains(f)).collect();
                }
                let mut at = vec![place_from(q)];
                at.extend(reached.iter().find(|r| r.path == q).map(|r| r.aliased.clone()).unwrap_or_default());
                at.into_iter().filter(|f| placed.contains(f)).collect()
            };
            let mut differ_entries: Vec<Map<String, Value>> = vec![];
            for (mut entry, importers, copy) in differs {
                let mut froms: Vec<String> = vec![];
                for q in &importers {
                    for f in restored_at(q) {
                        if !froms.contains(&f) {
                            froms.push(f);
                        }
                    }
                }
                froms.sort_by(|a, b| crate::text::code_unit_cmp(a, b));
                let instead: Vec<Value> = froms
                    .iter()
                    .map(|from| {
                        let mut x = Map::new();
                        x.insert("file".into(), Value::String(shown(cwd, from)));
                        x.insert("import".into(), Value::String(relative_specifier_between(from, &copy)));
                        Value::Object(x)
                    })
                    .collect();
                entry.insert("instead".into(), Value::Array(instead));
                differ_entries.push(entry);
            }
            if !outside.is_empty() {
                let top = if entry_dir == "." { String::new() } else { format!("{entry_dir}/") };
                let mut fresh = "restored".to_string();
                let mut n = 2;
                while np::exists(&np::join2(cwd, &fresh)) {
                    fresh = format!("restored-{n}");
                    n += 1;
                }
                let suggestion = format!("--out {fresh}/{top}{}", np::basename(&requested));
                return Err(err(
                    format!(
                        "{} would add {} outside the folder the restore creates; nothing was written. A received page writes the files it imports only inside one new folder: restore it into one, such as {suggestion}.",
                        shown(cwd, input),
                        outside.iter().map(|f| shown(cwd, f)).collect::<Vec<_>>().join(", ")
                    ),
                    vec![crate::cli::command::Suggestion::new(suggestion, "restore the page and the files it imports into a new folder, keeping their layout")],
                    "ERR_PATH_TRAVERSAL",
                ));
            }
            for (i, w) in writes.iter().enumerate() {
                confined(&w.0, cwd, if i == 0 { "The page" } else { "The embedded file" })?;
            }
            let names: Vec<String> = writes.iter().map(|w| w.0.clone()).collect();
            refuse_runnable(&names, cwd, input)?;
            refuse_existing(&names.iter().filter(|n| !within(n)).cloned().collect::<Vec<_>>())?;
            super::refuse_protected(&names, cwd)?;
            write_all(&writes, cwd)?;
            let mut m = Map::new();
            m.insert("input".into(), Value::String(shown(cwd, input)));
            m.insert("mode".into(), Value::String("embedded".into()));
            m.insert("output".into(), Value::String(shown(cwd, &target)));
            m.insert("files".into(), Value::Array(names.iter().map(|n| Value::String(shown(cwd, n))).collect()));
            m.insert("exact".into(), Value::Bool(missing.is_empty()));
            if !missing.is_empty() {
                m.insert("missing".into(), Value::Array(missing.into_iter().map(Value::String).collect()));
            }
            unaliased.sort_by(|a, b| crate::text::code_unit_cmp(&a.0, &b.0));
            if !unaliased.is_empty() || !same_as_project.is_empty() {
                let mut a = if unaliased.is_empty() {
                    let mut e = Map::new();
                    e.insert("imports".into(), Value::Array(vec![]));
                    e
                } else {
                    match aliased_result(&unaliased, &requested, cwd) {
                        Value::Object(o) => o,
                        _ => Map::new(),
                    }
                };
                if !same_as_project.is_empty() {
                    same_as_project.sort_by(|x, y| crate::text::code_unit_cmp(&x.0, &y.0));
                    a.insert(
                        "sameAsProject".into(),
                        Value::Array(
                            same_as_project
                                .iter()
                                .map(|(i, f)| {
                                    let mut e = Map::new();
                                    e.insert("import".into(), Value::String(i.clone()));
                                    e.insert("file".into(), Value::String(f.clone()));
                                    Value::Object(e)
                                })
                                .collect(),
                        ),
                    );
                }
                if !differ_entries.is_empty() {
                    differ_entries.sort_by(|x, y| crate::text::code_unit_cmp(x["import"].as_str().unwrap_or(""), y["import"].as_str().unwrap_or("")));
                    a.insert("differs".into(), Value::Array(differ_entries.into_iter().map(Value::Object).collect()));
                }
                m.insert("aliased".into(), Value::Object(a));
            }
            m.insert("format".into(), payload["version"].clone());
            if let Some(by) = rendered_by_of(&payload, &html) {
                m.insert("renderedBy".into(), Value::String(by));
            }
            if let Some(p) = packages_of(&payload) {
                m.insert("packages".into(), Value::Array(p.into_iter().map(Value::String).collect()));
            }
            if let Some(t) = payload.get("title").filter(|t| t.is_string()) {
                m.insert("title".into(), t.clone());
            }
            let texts: Vec<(String, String)> = writes
                .iter()
                .filter(|w| [".tsx", ".jsx", ".ts", ".js", ".mjs", ".mts", ".cts", ".cjs", ".json"].contains(&np::extname(&w.0).to_lowercase().as_str()))
                .map(|w| (shown(cwd, &w.0), String::from_utf8_lossy(&w.1).into_owned()))
                .collect();
            page_changes(&payload, &html, &texts, &mut m);
            Ok(Value::Object(m))
        }
        Block::None => {
            if rendered && regress::Regex::with_flags(r"<\/html>", "i").unwrap().find(&html).is_none() {
                return Err(err(
                    format!("{} is cut short: it ends before its embedded source, so the page cannot be given back; nothing was written. Get the whole file again.", shown(cwd, input)),
                    vec![],
                    "ERR_RENDER_SOURCE_DAMAGED",
                ));
            }
            let astryx = regress::Regex::new(r#"\sclass="(?:[^"]*\s)?astryx-[a-z0-9]"#).unwrap().find(&html).is_some();
            let generated = regress::Regex::new(r#"<meta name="generator" content="Astryx[ "]"#).unwrap().find(&html).is_some();
            if !astryx && generated {
                return Err(err(
                    format!("{} was rendered by Astryx, but its embedded source was removed (a sanitizer or an editor strips <script> blocks) and it has no Astryx components to rebuild from; nothing was written. Render the page again from its source and send the new file as is.", shown(cwd, input)),
                    vec![],
                    "ERR_RENDER_SOURCE_DAMAGED",
                ));
            }
            if !astryx {
                return Err(err(
                    format!("{} is not an Astryx page: it has no embedded source and no Astryx components to rebuild from. To start an Astryx page like it, run astryx build \"<what the page is>\".", shown(cwd, input)),
                    vec![crate::cli::command::Suggestion::new("astryx build \"<what the page is>\"", "start an Astryx page from a description of it instead")],
                    "ERR_RENDER_NOT_ASTRYX",
                ));
            }
            let target = output.map(String::from).unwrap_or_else(|| np::join2(&restore_folder(input), "page.tsx"));
            refuse_config_target(&target)?;
            confined(&target, cwd, "The page")?;
            refuse_runnable(&[target.clone()], cwd, input)?;
            refuse_existing(&[target.clone()])?;
            let resolves_core = |dir: &str| -> bool {
                let mut d = dir.to_string();
                while !np::exists(&d) && np::dirname(&d) != d {
                    d = np::dirname(&d);
                }
                matches!(
                    crate::js::resolve::resolve("@astryxdesign/core", std::path::Path::new(&np::join2(&d, "noop.js")), crate::js::resolve::Mode::Cjs),
                    Ok(crate::js::resolve::Resolved::File(_))
                )
            };
            let candidates = [np::dirname(&target), np::dirname(input), cwd.to_string()];
            let from = candidates.iter().find(|d| resolves_core(d)).cloned().unwrap_or_else(|| cwd.to_string());
            let rebuilt = super::rebuild::rebuild_page(&html, &from);
            super::refuse_protected(&[target.clone()], cwd)?;
            if let Some(parent) = std::path::Path::new(&target).parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(&target, &rebuilt.source).map_err(|e| err(format!("Could not write {}: {e}", shown(cwd, &target)), vec![], "ERR_WRITE_FAILED"))?;
            let strs = |v: &[String]| Value::Array(v.iter().cloned().map(Value::String).collect());
            let mut m = Map::new();
            m.insert("input".into(), Value::String(shown(cwd, input)));
            m.insert("mode".into(), Value::String("rebuilt".into()));
            m.insert("output".into(), Value::String(shown(cwd, &target)));
            m.insert("files".into(), Value::Array(vec![Value::String(shown(cwd, &target))]));
            m.insert("exact".into(), Value::Bool(false));
            m.insert("components".into(), strs(&rebuilt.components));
            m.insert("elements".into(), Value::from(rebuilt.elements));
            m.insert("unknown".into(), strs(&rebuilt.unknown));
            m.insert("omitted".into(), strs(&rebuilt.omitted));
            Ok(Value::Object(m))
        }
    }
}

pub fn posix_relative(from: &str, to: &str) -> String {
    let fs: Vec<String> = posix_normalize(from).split('/').filter(|s| !s.is_empty() && *s != ".").map(String::from).collect();
    let ts: Vec<String> = posix_normalize(to).split('/').filter(|s| !s.is_empty() && *s != ".").map(String::from).collect();
    let mut i = 0;
    while i < fs.len() && i < ts.len() && fs[i] == ts[i] {
        i += 1;
    }
    let mut parts: Vec<String> = vec!["..".to_string(); fs.len() - i];
    parts.extend(ts[i..].iter().cloned());
    parts.join("/")
}

fn write_all(writes: &[(String, Vec<u8>)], cwd: &str) -> Result<(), RenderError> {
    let mut made: Vec<String> = vec![];
    let mut staged: Vec<(String, String)> = vec![];
    let undo = |staged: &Vec<(String, String)>, made: &Vec<String>| {
        for (t, _) in staged {
            let _ = std::fs::remove_file(t);
        }
        for d in made.iter().rev() {
            let _ = std::fs::remove_dir(d);
        }
    };
    let mut current = String::new();
    let r = (|| -> std::io::Result<()> {
        for (file, bytes) in writes {
            current = file.clone();
            let mut missing = vec![];
            let mut d = np::dirname(file);
            while !np::exists(&d) {
                missing.insert(0, d.clone());
                d = np::dirname(&d);
            }
            for d in missing {
                std::fs::create_dir(&d)?;
                made.push(d);
            }
            let temp = format!("{file}.astryx-{}.tmp", crate::host::process::id());
            std::fs::OpenOptions::new().write(true).create_new(true).open(&temp).and_then(|mut f| std::io::Write::write_all(&mut f, bytes))?;
            staged.push((temp, file.clone()));
        }
        for (temp, file) in &staged {
            current = file.clone();
            std::fs::rename(temp, file)?;
        }
        Ok(())
    })();
    if let Err(e) = r {
        undo(&staged, &made);
        return Err(err(format!("Could not write {}: {e}; nothing was written.", shown(cwd, &current)), vec![], "ERR_WRITE_FAILED"));
    }
    Ok(())
}
