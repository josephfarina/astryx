//! `packageListingCheck` (`validate-contributions.mjs`): what a catalog
//! needs to list the package, as information-only notes: a logo the package
//! ships, and an example of its components.

use crate::discovery::nodepath as np;
use crate::json::{Map, Value};

/// The largest logo a catalog shows, in bytes.
const LOGO_MAX_BYTES: usize = 512 * 1024;

/// SVG elements a logo may use: shapes, groups, paint servers and text alternatives.
const SVG_ELEMENTS: &[&str] = &[
    "svg", "g", "defs", "symbol", "use", "path", "rect", "circle", "ellipse", "line", "polyline", "polygon", "lineargradient",
    "radialgradient", "stop", "clippath", "mask", "title", "desc",
];

/// SVG attributes a logo may use: geometry, paint and labels, no events or styles.
const SVG_ATTRIBUTES: &[&str] = &[
    "xmlns", "xmlns:xlink", "version", "id", "class", "role", "aria-label", "aria-hidden", "focusable", "viewbox",
    "preserveaspectratio", "width", "height", "x", "y", "x1", "y1", "x2", "y2", "cx", "cy", "r", "rx", "ry", "fx", "fy", "d",
    "points", "pathlength", "transform", "opacity", "color", "display", "visibility", "overflow", "fill", "fill-opacity",
    "fill-rule", "stroke", "stroke-width", "stroke-opacity", "stroke-linecap", "stroke-linejoin", "stroke-miterlimit",
    "stroke-dasharray", "stroke-dashoffset", "vector-effect", "shape-rendering", "clip-path", "clip-rule", "mask", "offset",
    "stop-color", "stop-opacity", "gradientunits", "gradienttransform", "spreadmethod", "clippathunits", "maskunits",
    "maskcontentunits", "href", "xlink:href",
];

fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}')
}

/// Whether an attribute value stays inside the image.
fn is_local_svg_value(name: &str, value: &str) -> bool {
    if crate::doctor_re!(r"[<>&\\]", "u").find(value).is_some() {
        return false;
    }
    match name {
        "xmlns" => value == "http://www.w3.org/2000/svg",
        "xmlns:xlink" => value == "http://www.w3.org/1999/xlink",
        "href" | "xlink:href" => crate::doctor_re!(r"^#[\w.-]+$", "u").find(js_trim(value)).is_some(),
        "mask" | "clip-path" => crate::doctor_re!(r#"^\s*(?:none|url\(\s*(["']?)#[\w.-]+\1\s*\))\s*$"#, "iu").find(value).is_some(),
        "fill" | "stroke" => {
            let re = crate::doctor_re!(r#"url\(\s*(["']?)#[\w.-]+\1\s*\)"#, "giu");
            let mut rest = String::new();
            let mut cursor = 0;
            for m in re.find_iter(value) {
                rest.push_str(&value[cursor..m.range().start]);
                cursor = m.range().end;
            }
            rest.push_str(&value[cursor..]);
            crate::doctor_re!(r"([\w-]*)\s*\(", "gu").find_iter(&rest).all(|m| {
                let f = m.group(1).map(|r| &rest[r]).unwrap_or("");
                crate::doctor_re!(r"^(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch|color|color-mix|light-dark)$", "iu").find(f).is_some()
            })
        }
        _ => true,
    }
}

/// Whether `source` is an SVG drawn only with shapes.
fn is_shapes_only_svg(source: &str) -> bool {
    let stripped = source.strip_prefix('\u{FEFF}').unwrap_or(source);
    let mut rest: String = js_trim(stripped).to_string();
    if rest.starts_with("<?") {
        let decl = crate::doctor_re!(r#"^<\?xml((?:\s+(?:version|encoding|standalone)\s*=\s*(?:"[\w.-]*"|'[\w.-]*'))*)\s*\?>"#, "u");
        let Some(m) = decl.find(&rest) else { return false };
        let attrs = m.group(1).map(|r| rest[r].to_string()).unwrap_or_default();
        if let Some(e) = crate::doctor_re!(r#"encoding\s*=\s*["']([^"']*)["']"#, "u").find(&attrs) {
            if attrs[e.group(1).unwrap()].to_lowercase() != "utf-8" {
                return false;
            }
        }
        rest = js_trim(&rest[m.range().end..]).to_string();
    }
    let mut open: Vec<String> = Vec::new();
    let mut root_closed = false;
    while !rest.is_empty() {
        let top = open.last().cloned();
        let in_text = matches!(top.as_deref(), Some("title" | "desc"));
        if in_text && rest.starts_with('<') && !rest.starts_with(&format!("</{}", top.as_deref().unwrap_or(""))) {
            return false;
        }
        if rest.starts_with("<!--") {
            let Some(end) = rest[4..].find("-->").map(|i| i + 4) else { return false };
            let body = &rest[4..end];
            if body.starts_with('>') || body.starts_with("->") || body.contains("--") {
                return false;
            }
            rest = rest[end + 3..].to_string();
            continue;
        }
        if rest.starts_with('<') {
            let tag_re = crate::doctor_re!(
                r#"^<(\/?)([A-Za-z][\w:.-]*)((?:\s+[^\s"'=<>/]+(?:\s*=\s*(?:"[^"]*"|'[^']*'))?)*)\s*(\/?)>"#,
                "u"
            );
            let Some(tag) = tag_re.find(&rest) else { return false };
            if root_closed {
                return false;
            }
            let g = |i: usize| tag.group(i).map(|r| rest[r].to_string()).unwrap_or_default();
            let (closing, raw, attributes, self_closing) = (g(1), g(2), g(3), g(4));
            let name = raw.to_lowercase();
            if !SVG_ELEMENTS.contains(&name.as_str()) {
                return false;
            }
            if !closing.is_empty() {
                if !js_trim(&attributes).is_empty() || open.pop().as_deref() != Some(name.as_str()) {
                    return false;
                }
                if open.is_empty() {
                    root_closed = true;
                }
            } else {
                if open.is_empty() && name != "svg" {
                    return false;
                }
                for m in crate::doctor_re!(r#"([^\s"'=<>/]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'))?"#, "gu").find_iter(&attributes) {
                    let attribute = attributes[m.group(1).unwrap()].to_lowercase();
                    if !SVG_ATTRIBUTES.contains(&attribute.as_str()) {
                        return false;
                    }
                    let value = m.group(2).or(m.group(3)).map(|r| &attributes[r]).unwrap_or("");
                    if !is_local_svg_value(&attribute, value) {
                        return false;
                    }
                }
                if !self_closing.is_empty() {
                    if open.is_empty() {
                        root_closed = true;
                    }
                } else {
                    open.push(name);
                }
            }
            rest = rest[tag.range().end..].to_string();
            continue;
        }
        let end = rest.find('<');
        let text = match end {
            Some(e) => &rest[..e],
            None => rest.as_str(),
        };
        let parent = open.last().map(String::as_str);
        if !js_trim(text).is_empty() && parent != Some("title") && parent != Some("desc") {
            return false;
        }
        rest = match end {
            Some(e) => rest[e..].to_string(),
            None => String::new(),
        };
    }
    root_closed && open.is_empty()
}

/// `isListingImage(bytes, file)`.
pub fn is_listing_image(bytes: &[u8], file: &str) -> bool {
    if bytes.is_empty() || bytes.len() > LOGO_MAX_BYTES {
        return false;
    }
    let png = bytes.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]);
    let jpeg = bytes.starts_with(&[255, 216, 255]);
    let webp = bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP";
    match np::extname(file).to_lowercase().as_str() {
        ".png" => png,
        ".jpg" | ".jpeg" => jpeg,
        ".webp" => webp,
        ".svg" => !png && !jpeg && !webp && is_shapes_only_svg(&String::from_utf8_lossy(bytes)),
        _ => false,
    }
}

fn note(code: &str, message: String) -> Value {
    let mut m = Map::new();
    m.insert("code".into(), Value::String(code.into()));
    m.insert("message".into(), Value::String(message));
    Value::Object(m)
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Some(Value::Object(m)) => m.get("__js").and_then(|v| v.as_str()) != Some("undefined"),
        _ => true,
    }
}

/// `packageListingCheck(integration, examples)`: (notes, unchecked).
pub fn package_listing_check(integration: &Map<String, Value>, examples: Option<(usize, bool)>) -> (Vec<Value>, Vec<Value>) {
    let mut notes = Vec::new();
    let unchecked = Vec::new();
    let Some(base) = integration.get("__packageDir").and_then(|v| v.as_str()) else { return (notes, unchecked) };
    let Some(pkg) = np::read_json(&np::join2(base, "package.json")) else { return (notes, unchecked) };
    let stable_roots = ["components", "templates", "themes", "docs", "codemods", "agentDocs"];
    if !stable_roots.iter().any(|k| truthy(integration.get(*k))) {
        return (notes, unchecked);
    }
    let manifest_file = integration
        .get("__manifestFile")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(np::basename)
        .unwrap_or_else(|| "astryx.integration.mjs".into());
    let is_object = |v: Option<&Value>| v.is_some_and(|v| v.is_object() && !v.as_object().unwrap().contains_key("__js"));
    let declared = integration.get("logo");
    let legacy = pkg.get("marketplace").and_then(|m| m.get("logo"));
    let (file, field, logo) = if is_object(declared) {
        (manifest_file.clone(), "logo", declared)
    } else if is_object(legacy) {
        ("package.json".to_string(), "marketplace.logo", legacy)
    } else {
        (manifest_file.clone(), "logo", None)
    };
    let light = logo.and_then(|l| l.get("light"));
    let dark = logo.and_then(|l| l.get("dark"));
    let fix = format!(
        "Fix: add a square logo inside the package, such as `marketplace/logo.svg` (an SVG drawn only with shapes, or a PNG, JPEG or WebP, at most 512 KB), make sure `files` packs it, and set `logo: {{light: './marketplace/logo.svg'}}` in {}; add `dark` for a version drawn for dark backgrounds.",
        if file == "package.json" { "the integration file" } else { file.as_str() }
    );
    let files: Option<Vec<String>> = match pkg.get("files") {
        Some(Value::Array(a)) => Some(a.iter().map(crate::cli::format::js_string).collect()),
        _ => None,
    };
    let undefined = |v: Option<&Value>| v.is_none() || v.is_some_and(|v| v.get("__js").and_then(|x| x.as_str()) == Some("undefined"));
    let problem = |value: Option<&Value>, field: &str| -> Option<String> {
        let where_ = format!("{file} `{field}`");
        let text = value.and_then(|v| v.as_str()).filter(|s| !js_trim(s).is_empty());
        let Some(value) = text else {
            return Some(format!("{where_} is {}", if undefined(value) { "not set" } else { "not a path" }));
        };
        let normalized = np::normalize(js_trim(value));
        let rel = normalized.strip_prefix("./").map(String::from).unwrap_or(normalized);
        if np::is_absolute(value) || rel == ".." || rel.starts_with("../") {
            return Some(format!("{where_} \"{value}\" points outside the package"));
        }
        let full = np::join2(base, &rel);
        if !np::is_file(&full) {
            return Some(format!("{where_} names {rel}, which does not exist"));
        }
        if !is_listing_image(&np::read_bytes(&full).unwrap_or_default(), &rel) {
            return Some(format!(
                "{where_} names {rel}, which is not a PNG, JPEG, WebP or shapes-only SVG of at most 512 KB whose contents match its extension"
            ));
        }
        if files.is_none() && super::examples::ignore_files_for(base, &rel).is_empty() {
            return None;
        }
        if super::packlist::npm_packs_file(base, &rel, files.as_deref()) {
            return None;
        }
        Some(format!("{where_} names {rel}, which npm leaves out of the package"))
    };
    if let Some(light) = problem(light, &format!("{field}.light")) {
        notes.push(note(
            "package_without_logo",
            format!("{light}, so a catalog that lists this package shows no logo beside its name. {fix}"),
        ));
    } else if !undefined(dark) {
        if let Some(dark) = problem(dark, &format!("{field}.dark")) {
            notes.push(note(
                "package_without_logo",
                format!(
                    "{dark}, so on a dark background a catalog shows no logo for this package. Fix: point `{field}.dark` at a packed image, or remove it to use the light logo everywhere."
                ),
            ));
        }
    }
    if let Some((needed, false)) = examples.filter(|(n, _)| *n > 0) {
        notes.push(note(
            "package_without_example",
            format!(
                "The package contributes {needed} component{} but no example block, so a catalog that lists it has nothing to preview. Fix: add a block template that renders one of them, with `exampleFor: '<Component>'` and `isShowcase: true` in its .doc.mjs; each `component_without_example` note gives the files to add.",
                if needed == 1 { "" } else { "s" }
            ),
        ));
    }
    (notes, unchecked)
}
