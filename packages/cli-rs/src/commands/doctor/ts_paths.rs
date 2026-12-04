//! The tsconfig `paths` and `baseUrl` a project maps imports with, by
//! TypeScript's rules (port of `foundation/render/ts-paths.mjs`, the parts
//! doctor reads).
// TEMP: replace with the render lane's port of foundation/render/ts-paths.mjs
// when it covers `configFor`.

use crate::discovery::nodepath as np;
use crate::json::Value;

const EXTENSIONS: &[&str] = &[".tsx", ".ts", ".jsx", ".js", ".mjs", ".cjs", ".mts", ".cts", ".json"];
const CONFIG_NAMES: &[&str] = &["tsconfig.json", "jsconfig.json"];
const DEFAULT_EXCLUDE: &[&str] = &["node_modules", "bower_components", "jspm_packages"];
const CONFIG_CONDITIONS: &[&str] = &["require", "types", "node"];

#[derive(Debug, Clone)]
pub struct PathPattern {
    pub key: String,
    pub prefix: String,
    pub suffix: String,
    pub wildcard: bool,
    pub targets: Vec<String>,
}

fn is_file(f: &str) -> bool {
    std::fs::metadata(f).map(|m| m.is_file()).unwrap_or(false)
}

/// `readJsonc(file)`: comments and trailing commas allowed; objects only.
fn read_jsonc(file: &str) -> Option<crate::json::Map<String, Value>> {
    let text = std::fs::read_to_string(file).ok()?;
    let mut out = String::with_capacity(text.len());
    let re = crate::doctor_re!(r#"("(?:[^"\\]|\\.)*")|\/\/[^\n]*|\/\*[\s\S]*?\*\/"#);
    let mut last = 0;
    for m in re.find_iter(&text) {
        out.push_str(&text[last..m.start()]);
        if let Some(r) = m.group(1) {
            out.push_str(&text[r]);
        }
        last = m.end();
    }
    out.push_str(&text[last..]);
    let re2 = crate::doctor_re!(r",(\s*[}\]])");
    let mut cleaned = String::with_capacity(out.len());
    let mut last = 0;
    for m in re2.find_iter(&out) {
        cleaned.push_str(&out[last..m.start()]);
        cleaned.push_str(&out[m.group(1).unwrap()]);
        last = m.end();
    }
    cleaned.push_str(&out[last..]);
    match serde_json::from_str::<Value>(&cleaned).ok()? {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

fn json_file(file: &str) -> Option<String> {
    if is_file(file) {
        Some(file.to_string())
    } else if is_file(&format!("{file}.json")) {
        Some(format!("{file}.json"))
    } else {
        None
    }
}

fn package_config(package_dir: &str, sub: &str) -> Option<String> {
    let pkg = read_jsonc(&np::join2(package_dir, "package.json")).unwrap_or_default();
    if let Some(exports) = pkg.get("exports").filter(|v| !v.is_null()) {
        let subpath = if sub.is_empty() { ".".to_string() } else { format!("./{sub}") };
        let target = crate::discovery::package_exports::conditional_export_target(Some(exports), &subpath, CONFIG_CONDITIONS)?;
        return json_file(&np::join2(package_dir, &target));
    }
    if !sub.is_empty() {
        return json_file(&np::join2(package_dir, sub));
    }
    let name = match pkg.get("tsconfig") {
        Some(Value::String(s)) => s.clone(),
        _ => "tsconfig.json".into(),
    };
    json_file(&np::join2(package_dir, &name))
}

fn extended_file(spec: &Value, from_dir: &str) -> Option<String> {
    let Value::String(spec) = spec else { return None };
    if spec.is_empty() {
        return None;
    }
    if spec.starts_with('.') || np::is_absolute(spec) {
        return json_file(&np::resolve(&[from_dir, spec]));
    }
    let parts: Vec<&str> = spec.split('/').collect();
    let n = if spec.starts_with('@') { 2 } else { 1 };
    let name = parts[..n.min(parts.len())].join("/");
    let sub = if parts.len() > n { parts[n..].join("/") } else { String::new() };
    let mut from = from_dir.to_string();
    loop {
        let (package_dir, host_dir) = crate::discovery::paths::find_node_modules_package(&from, &name)?;
        if let Some(file) = package_config(&package_dir, &sub) {
            return Some(np::realpath(&file).unwrap_or(file));
        }
        let above = np::dirname(&host_dir);
        if above == host_dir {
            return None;
        }
        from = above;
    }
}

#[derive(Debug, Clone)]
struct ListAt {
    list: Vec<Value>,
    dir: String,
}

#[derive(Debug, Clone)]
struct ReadConfig {
    options: crate::json::Map<String, Value>,
    base_url_dir: String,
    paths_dir: String,
    type_roots_dir: String,
    files: Option<ListAt>,
    include: Option<ListAt>,
    exclude: Option<ListAt>,
    references: Vec<Value>,
}

fn read_config(file: &str, seen: &[String]) -> Option<ReadConfig> {
    if seen.iter().any(|s| s == file) {
        return None;
    }
    let json = read_jsonc(file)?;
    let dir = np::dirname(file);
    let mut options = crate::json::Map::new();
    if np::basename(file) == "jsconfig.json" {
        options.insert("allowJs".into(), Value::Bool(true));
    }
    let mut config = ReadConfig {
        options,
        base_url_dir: dir.clone(),
        paths_dir: dir.clone(),
        type_roots_dir: dir.clone(),
        files: None,
        include: None,
        exclude: None,
        references: vec![],
    };
    let bases: Vec<Value> = match json.get("extends") {
        None => vec![],
        Some(Value::Array(a)) => a.clone(),
        Some(v) => vec![v.clone()],
    };
    for spec in &bases {
        let Some(base_file) = extended_file(spec, &dir) else { continue };
        let mut next_seen = seen.to_vec();
        next_seen.push(file.to_string());
        let Some(base) = read_config(&base_file, &next_seen) else { continue };
        for (k, v) in &base.options {
            config.options.insert(k.clone(), v.clone());
        }
        if base.options.contains_key("baseUrl") {
            config.base_url_dir = base.base_url_dir.clone();
        }
        if base.options.contains_key("typeRoots") {
            config.type_roots_dir = base.type_roots_dir.clone();
        }
        if base.options.contains_key("paths") {
            config.paths_dir = base.paths_dir.clone();
        }
        config.files = base.files.clone().or(config.files);
        config.include = base.include.clone().or(config.include);
        config.exclude = base.exclude.clone().or(config.exclude);
    }
    if let Some(Value::Object(own)) = json.get("compilerOptions") {
        for (k, v) in own {
            config.options.insert(k.clone(), v.clone());
            if k == "baseUrl" {
                config.base_url_dir = dir.clone();
            }
            if k == "typeRoots" {
                config.type_roots_dir = dir.clone();
            }
            if k == "paths" {
                config.paths_dir = dir.clone();
            }
        }
    }
    for key in ["files", "include", "exclude"] {
        if let Some(Value::Array(a)) = json.get(key) {
            let l = Some(ListAt { list: a.clone(), dir: dir.clone() });
            match key {
                "files" => config.files = l,
                "include" => config.include = l,
                _ => config.exclude = l,
            }
        }
    }
    config.references = match json.get("references") {
        Some(Value::Array(a)) => a.iter().filter(|r| r.is_object()).cloned().collect(),
        _ => vec![],
    };
    Some(config)
}

fn config_path(value: &str, from: &str, config_dir: &str) -> String {
    np::resolve(&[from, &value.split("${configDir}").collect::<Vec<_>>().join(config_dir)])
}

fn pattern_regexp(pattern: &str) -> Option<regress::Regex> {
    let segments: Vec<&str> = pattern.split('/').collect();
    let mut body = String::new();
    for (i, seg) in segments.iter().enumerate() {
        if *seg == "**" {
            body.push_str("(?:/[^/]+)*");
            continue;
        }
        if i != 0 {
            body.push('/');
        }
        for c in seg.chars() {
            match c {
                '*' => body.push_str("[^/]*"),
                '?' => body.push_str("[^/]"),
                '.' | '+' | '^' | '$' | '{' | '}' | '(' | ')' | '|' | '[' | ']' | '\\' => {
                    body.push('\\');
                    body.push(c);
                }
                _ => body.push(c),
            }
        }
    }
    regress::Regex::new(&format!("^{body}$")).ok()
}

fn test(re: Option<regress::Regex>, s: &str) -> bool {
    re.map(|r| r.find(s).is_some()).unwrap_or(false)
}

fn includes_file(config: &ReadConfig, config_dir: &str, file: &str) -> bool {
    if let Some(files) = &config.files {
        if files.list.iter().any(|f| matches!(f, Value::String(s) if config_path(s, &files.dir, config_dir) == file)) {
            return true;
        }
    }
    let default_include;
    let include = match (&config.include, &config.files) {
        (Some(i), _) => i,
        (None, Some(_)) => return false,
        (None, None) => {
            default_include = ListAt { list: vec![Value::String("**/*".into())], dir: config_dir.to_string() };
            &default_include
        }
    };
    let allow_js = config.options.get("allowJs") == Some(&Value::Bool(true));
    let lower = file.to_lowercase();
    let typed = [".ts", ".tsx", ".mts", ".cts"].iter().any(|e| lower.ends_with(e))
        || (allow_js && [".js", ".jsx", ".mjs", ".cjs"].iter().any(|e| lower.ends_with(e)));
    let included = include.list.iter().any(|spec| {
        let Value::String(spec) = spec else { return false };
        let absolute = config_path(spec, &include.dir, config_dir);
        let last = np::basename(&absolute);
        if last.contains(['*', '?']) {
            return typed && test(pattern_regexp(&absolute), file);
        }
        if !np::extname(&last).is_empty() {
            return test(pattern_regexp(&absolute), file);
        }
        typed && test(pattern_regexp(&np::join(&[&absolute, "**", "*"])), file)
    });
    if !included {
        return false;
    }
    let default_exclude;
    let exclude = match &config.exclude {
        Some(e) => e,
        None => {
            default_exclude = ListAt { list: DEFAULT_EXCLUDE.iter().map(|s| Value::String(s.to_string())).collect(), dir: config_dir.to_string() };
            &default_exclude
        }
    };
    !exclude.list.iter().any(|spec| {
        let Value::String(spec) = spec else { return false };
        let Some(re) = pattern_regexp(&config_path(spec, &exclude.dir, config_dir)) else { return false };
        let mut d = file.to_string();
        while d.contains('/') {
            if re.find(&d).is_some() {
                return true;
            }
            d.truncate(d.rfind('/').unwrap());
        }
        false
    })
}

fn patterns_of(config: &ReadConfig, config_dir: &str) -> Vec<PathPattern> {
    let Some(Value::Object(paths)) = config.options.get("paths") else { return vec![] };
    let base = match config.options.get("baseUrl") {
        Some(Value::String(b)) => config_path(b, &config.base_url_dir, config_dir),
        _ => config.paths_dir.clone(),
    };
    let mut out = Vec::new();
    for (key, targets) in paths {
        let Value::Array(targets) = targets else { continue };
        let star = key.find('*');
        if star != key.rfind('*') {
            continue;
        }
        out.push(PathPattern {
            key: key.clone(),
            prefix: star.map(|s| key[..s].to_string()).unwrap_or_else(|| key.clone()),
            suffix: star.map(|s| key[s + 1..].to_string()).unwrap_or_default(),
            wildcard: star.is_some(),
            targets: targets
                .iter()
                .filter_map(|t| t.as_str())
                .filter(|t| t.find('*') == t.rfind('*'))
                .map(|t| config_path(t, &base, config_dir))
                .collect(),
        });
    }
    out
}

/// `configFor(file)`: the config TypeScript reads for a file.
fn config_for(file: &str) -> Option<(String, ReadConfig)> {
    let mut nearest: Option<String> = None;
    let mut d = np::dirname(file);
    loop {
        nearest = CONFIG_NAMES.iter().map(|n| np::join2(&d, n)).find(|f| is_file(f));
        if nearest.is_some() {
            break;
        }
        let parent = np::dirname(&d);
        if parent == d {
            break;
        }
        d = parent;
    }
    let nearest = nearest?;
    let mut visited: Vec<String> = Vec::new();
    fn owning(config_file: &str, file: &str, visited: &mut Vec<String>) -> Option<(String, ReadConfig)> {
        if visited.iter().any(|v| v == config_file) {
            return None;
        }
        visited.push(config_file.to_string());
        let config = read_config(config_file, &[])?;
        let dir = np::dirname(config_file);
        if includes_file(&config, &dir, file) {
            return Some((config_file.to_string(), config));
        }
        for r in &config.references {
            let Some(Value::String(p)) = r.get("path") else { continue };
            let target = np::resolve(&[&dir, p]);
            let next = if is_file(&target) { target } else { np::join2(&target, "tsconfig.json") };
            if is_file(&next) {
                if let Some(hit) = owning(&next, file, visited) {
                    return Some(hit);
                }
            }
        }
        None
    }
    if let Some(found) = owning(&nearest, file, &mut visited) {
        return Some(found);
    }
    let config = read_config(&nearest, &[])?;
    Some((nearest, config))
}

/// The default `include` of a config that writes neither `files` nor
/// `include`: everything under its folder.
fn include_of(config: &ReadConfig, config_dir: &str) -> Option<ListAt> {
    match (&config.include, &config.files) {
        (Some(i), _) => Some(i.clone()),
        (None, Some(_)) => None,
        (None, None) => Some(ListAt { list: vec![Value::String("**/*".into())], dir: config_dir.to_string() }),
    }
}

/// `programRootsFor(file)`: the folders and files a file's program reads
/// besides what it imports (each `files` entry, each `include` pattern up to
/// its first wildcard part, each `typeRoots` folder). None with no config.
pub fn program_roots_for(file: &str) -> Option<Vec<String>> {
    let (found, config) = config_for(file)?;
    let config_dir = np::dirname(&found);
    let mut roots = Vec::new();
    if let Some(files) = &config.files {
        for entry in &files.list {
            if let Value::String(e) = entry {
                roots.push(config_path(e, &files.dir, &config_dir));
            }
        }
    }
    if let Some(include) = include_of(&config, &config_dir) {
        for spec in &include.list {
            let Value::String(spec) = spec else { continue };
            let parts: Vec<String> = config_path(spec, &include.dir, &config_dir).split('/').map(String::from).collect();
            match parts.iter().position(|p| p.contains('*') || p.contains('?')) {
                None => roots.push(parts.join("/")),
                Some(wild) => {
                    let head = parts[..wild].join("/");
                    roots.push(if head.is_empty() { "/".to_string() } else { head });
                }
            }
        }
    }
    if let Some(Value::Array(type_roots)) = config.options.get("typeRoots") {
        for root in type_roots {
            if let Value::String(r) = root {
                roots.push(config_path(r, &config.type_roots_dir, &config_dir));
            }
        }
    }
    Some(roots)
}

/// `compilerOptionsFor(file)`: the compiler options of the config TypeScript
/// reads for a file, through its `extends`, with `typeRoots` absolute, and
/// that config's path. None with no config.
pub fn compiler_options_for(file: &str) -> Option<(String, crate::json::Map<String, Value>)> {
    let (found, config) = config_for(file)?;
    let config_dir = np::dirname(&found);
    let mut options = config.options.clone();
    if let Some(Value::Array(type_roots)) = options.get("typeRoots") {
        let resolved: Vec<Value> = type_roots
            .iter()
            .filter_map(|r| r.as_str())
            .map(|r| Value::String(config_path(r, &config.type_roots_dir, &config_dir)))
            .collect();
        options.insert("typeRoots".into(), Value::Array(resolved));
    }
    Some((found, options))
}

/// `pathsFor(file)`.
pub fn paths_for(file: &str) -> Vec<PathPattern> {
    match config_for(file) {
        Some((f, c)) => patterns_of(&c, &np::dirname(&f)),
        None => vec![],
    }
}

fn is_relative_or_root(spec: &str) -> bool {
    spec == "." || spec == ".." || spec.starts_with("./") || spec.starts_with("../") || spec.starts_with('/')
}

/// `matchPath(patterns, spec)`: the pattern and what its `*` matched.
pub fn match_path<'a>(patterns: &'a [PathPattern], spec: &str) -> Option<(&'a PathPattern, String)> {
    if is_relative_or_root(spec) {
        return None;
    }
    if let Some(p) = patterns.iter().find(|p| !p.wildcard && p.key == spec) {
        return Some((p, String::new()));
    }
    let len = |s: &str| s.encode_utf16().count();
    let mut best: Option<(&PathPattern, String)> = None;
    for p in patterns.iter().filter(|p| p.wildcard) {
        if len(spec) < len(&p.prefix) + len(&p.suffix) || !spec.starts_with(&p.prefix) || !spec.ends_with(&p.suffix) {
            continue;
        }
        if let Some((b, _)) = &best {
            if len(&b.prefix) >= len(&p.prefix) {
                continue;
            }
        }
        best = Some((p, spec[p.prefix.len()..spec.len() - p.suffix.len()].to_string()));
    }
    best
}

fn type_script_sources_of(file: &str) -> Vec<String> {
    let ext = np::extname(file);
    let stem = &file[..file.len() - ext.len()];
    let xs: &[&str] = match ext.as_str() {
        ".js" => &[".ts", ".tsx"],
        ".jsx" => &[".tsx", ".ts"],
        ".mjs" => &[".mts"],
        ".cjs" => &[".cts"],
        _ => &[],
    };
    xs.iter().map(|x| format!("{stem}{x}")).collect()
}

/// `existingFile(candidate)`.
pub fn existing_file(candidate: &str) -> Option<String> {
    if is_file(candidate) {
        return Some(candidate.to_string());
    }
    if let Some(s) = type_script_sources_of(candidate).into_iter().find(|s| is_file(s)) {
        return Some(s);
    }
    for ext in EXTENSIONS {
        let f = format!("{candidate}{ext}");
        if is_file(&f) {
            return Some(f);
        }
    }
    for ext in EXTENSIONS {
        let f = np::join2(candidate, &format!("index{ext}"));
        if is_file(&f) {
            return Some(f);
        }
    }
    None
}

/// `resolvePath(patterns, spec)`.
pub fn resolve_path(patterns: &[PathPattern], spec: &str) -> Option<String> {
    let (p, capture) = match_path(patterns, spec)?;
    p.targets.iter().find_map(|t| existing_file(&t.replacen('*', &capture, 1)))
}

/// `projectMapsImport(specifier, from)`.
pub fn project_maps_import(specifier: &str, from: &str) -> bool {
    let Some((file, config)) = config_for(from) else { return false };
    let config_dir = np::dirname(&file);
    if match_path(&patterns_of(&config, &config_dir), specifier).is_some() {
        return true;
    }
    let Some(Value::String(base_url)) = config.options.get("baseUrl") else { return false };
    if is_relative_or_root(specifier) {
        return false;
    }
    let base = config_path(base_url, &config.base_url_dir, &config_dir);
    existing_file(&np::join2(&base, specifier)).is_some()
}

/// `pathsHomeFor(file, fallbackDir)`: where the `paths` for a file belong:
/// the config TypeScript reads for it, the folder its targets resolve from,
/// and the patterns it has now; with no config, a new tsconfig.json in
/// `fallback_dir`.
pub fn paths_home_for(file: &str, fallback_dir: &str) -> (String, String, Vec<PathPattern>) {
    let Some((found, config)) = config_for(file) else {
        return (np::join2(fallback_dir, "tsconfig.json"), fallback_dir.to_string(), vec![]);
    };
    let config_dir = np::dirname(&found);
    let base = match config.options.get("baseUrl") {
        Some(Value::String(b)) => config_path(b, &config.base_url_dir, &config_dir),
        _ => config_dir.clone(),
    };
    let current = patterns_of(&config, &config_dir);
    (found, base, current)
}
