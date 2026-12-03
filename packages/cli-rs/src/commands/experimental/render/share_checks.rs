//! Port of `foundation/render/share-checks.mjs`: the checks a render runs on
//! the file it wrote, which vouch for the bytes on disk: what it loads from
//! outside the file, and whether import gives back the carried files.

use super::html_reader::{decode, js_trim, read_tag, scan_html, Token};
use super::page::SOURCE_TYPE;
use crate::discovery::nodepath as np;
use crate::json::Value;

/// `pageParts(html)`: the title's text, the first style element, and where
/// the body's content starts.
fn page_parts(html: &str) -> (Option<String>, Option<String>, Option<usize>) {
    let mut title = None;
    let mut style = None;
    let mut style_start: Option<usize> = None;
    let mut title_next = false;
    for token in scan_html(html) {
        match token {
            Token::Start { tag, start, end, .. } => {
                if tag == "body" {
                    return (title, style, Some(end));
                }
                title_next = tag == "title" && title.is_none();
                if tag == "style" && style_start.is_none() {
                    style_start = Some(start);
                }
            }
            Token::Raw { start, end } if title_next => {
                title = Some(html[start..end].to_string());
                title_next = false;
            }
            Token::End { tag, end, .. } if tag == "style" && style_start.is_some() && style.is_none() => {
                style = Some(html[style_start.unwrap()..end].to_string());
            }
            _ => {}
        }
    }
    (title, style, None)
}

/// One embedded source block.
pub struct BlockAt {
    pub index: usize,
    pub json: String,
    pub closed: bool,
}

/// `blocksIn(html)`.
pub fn blocks_in(html: &str) -> Vec<BlockAt> {
    let mut blocks = vec![];
    let opening = regress::Regex::with_flags("<script(?=[\\t\\n\\f\\r />])", "gi").unwrap();
    let closing = regress::Regex::with_flags("<\\/script", "gi").unwrap();
    let mut from = page_parts(html).2.unwrap_or(0);
    while let Some(m) = opening.find_from(html, from).next() {
        let Some(tag) = read_tag(html, m.start() + 1) else {
            from = m.end();
            continue;
        };
        let is_source = tag.attrs.iter().find(|(n, ..)| n == "type").map_or(false, |(_, v, ..)| js_trim(&decode(v)).to_lowercase() == SOURCE_TYPE);
        if !is_source {
            from = m.end();
            continue;
        }
        let end = closing.find_from(html, tag.end).next().map(|c| c.start());
        blocks.push(BlockAt { index: m.start(), json: html[tag.end..end.unwrap_or(html.len())].to_string(), closed: end.is_some() });
        from = end.unwrap_or(html.len());
        if from >= html.len() {
            break;
        }
    }
    blocks
}

/// `renderedMarkupOf(html)`.
pub fn rendered_markup_of(html: &str) -> Option<String> {
    let block = blocks_in(html).pop()?;
    let start = page_parts(html).2?;
    if start > block.index {
        None
    } else {
        Some(html[start..block.index].to_string())
    }
}

/// `renderedHeadOf(html)`: the title and the style element.
pub fn rendered_head_of(html: &str) -> (Option<String>, Option<String>) {
    let (t, s, _) = page_parts(html);
    (t, s)
}

/// `NOT_A_LOAD`.
fn not_a_load(r: &str) -> bool {
    regress::Regex::with_flags(r"^(data:|blob:|#|about:|mailto:|tel:|javascript:)", "i").unwrap().find(js_trim(r)).is_some()
}

/// `isLoad(ref)`.
pub fn is_load(r: &str) -> bool {
    !js_trim(r).is_empty() && !not_a_load(r)
}

/// The references a CSS text names in `url()`: `CSS_URL` read with
/// `cssUrlRef`.
pub fn css_url_refs(css: &str) -> Vec<String> {
    let re = regress::Regex::new(r#"url\(\s*(?:"([^"]*)"|'([^']*)'|([^'"()\s]+))\s*\)"#).unwrap();
    re.find_iter(css)
        .map(|m| m.group(1).or(m.group(2)).or(m.group(3)).map(|r| css[r].to_string()).unwrap_or_default())
        .collect()
}

/// `embeddedLoads(markup)`: what a page's markup loads that the render
/// does not carry, each once.
pub fn embedded_loads(markup: &str) -> Vec<(String, String)> {
    let fetching = ["stylesheet", "icon", "apple-touch-icon", "mask-icon", "manifest", "preload", "modulepreload", "prefetch"];
    let mut loads: Vec<(String, String)> = vec![];
    let mut add = |tag: &str, r: &str| {
        if r.is_empty() || not_a_load(r) || loads.iter().any(|(t, x)| t == tag && x == r) {
            return;
        }
        loads.push((tag.to_string(), r.to_string()));
    };
    let image_set = regress::Regex::with_flags(r#"(?:-webkit-)?image-set\(([^()]*(?:\([^()]*\)[^()]*)*)\)"#, "gi").unwrap();
    let quoted = regress::Regex::new(r#"(?<![\w(])(["'])([^"']*)\1"#).unwrap();
    let image_sets = |css: &str, out: &mut Vec<String>| {
        for m in image_set.find_iter(css) {
            let inner = &css[m.group(1).unwrap()];
            for q in quoted.find_iter(inner) {
                out.push(inner[q.group(2).unwrap()].to_string());
            }
        }
    };
    let import_re = regress::Regex::with_flags(r"@import\s+([^;]+);?", "gi").unwrap();
    let mut in_style = false;
    for token in scan_html(markup) {
        match token {
            Token::Raw { start, end } => {
                if in_style {
                    let css = &markup[start..end];
                    for m in import_re.find_iter(css) {
                        let url = super::page::import_params(&css[m.group(1).unwrap()]).map(|p| p.url).unwrap_or_default();
                        add("style", &url);
                    }
                    for r in css_url_refs(css) {
                        add("style", &r);
                    }
                    let mut sets = vec![];
                    image_sets(css, &mut sets);
                    for r in sets {
                        add("style", &r);
                    }
                }
            }
            Token::Start { tag, attrs, .. } => {
                in_style = tag == "style";
                let get = |n: &str| attrs.iter().rev().find(|(a, ..)| a == n).map(|(_, v, ..)| super::page::decode_attr(v));
                if let Some(style) = get("style").filter(|s| !s.is_empty()) {
                    let mut sets = vec![];
                    image_sets(&style, &mut sets);
                    for r in sets {
                        add(&tag, &r);
                    }
                }
                match tag.as_str() {
                    "link" => {
                        let rels = get("rel").unwrap_or_default().to_lowercase();
                        if rels.split(super::html_reader::js_space).any(|r| fetching.contains(&r)) {
                            add("link", &get("href").unwrap_or_default());
                        }
                    }
                    "iframe" | "embed" => add(&tag, &get("src").unwrap_or_default()),
                    "object" => add(&tag, &get("data").unwrap_or_default()),
                    "image" | "use" | "feimage" => add(&tag, &get("href").or_else(|| get("xlink:href")).unwrap_or_default()),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    loads
}

/// Each reference markup names where it loads: `src`, `poster` and `srcset`
/// attributes and `url()` in `style` attributes, each within its element
/// (`rewriteRefs(markup, 'html', resolve)` with a resolver that keeps every
/// reference).
pub fn markup_refs(markup: &str) -> Vec<String> {
    let mut out = vec![];
    let tag_re = regress::Regex::new(r#"<([a-zA-Z][\w-]*)\b((?:[^>"']|"[^"]*"|'[^']*')*)>"#).unwrap();
    let src = regress::Regex::with_flags(r#"\s(src|poster)="([^"]*)""#, "gi").unwrap();
    let srcset = regress::Regex::with_flags(r#"\s(srcset)="([^"]*)""#, "gi").unwrap();
    let style = regress::Regex::new(r#"\sstyle="([^"]*)""#).unwrap();
    for t in tag_re.find_iter(markup) {
        let attrs = &markup[t.group(2).unwrap()];
        for m in src.find_iter(attrs) {
            out.push(attrs[m.group(2).unwrap()].to_string());
        }
        for m in srcset.find_iter(attrs) {
            let written = super::page::decode_attr(&attrs[m.group(2).unwrap()]);
            for c in super::srcset::parse_srcset(&written) {
                out.push(c.url);
            }
        }
        for m in style.find_iter(attrs) {
            out.extend(css_url_refs(&super::page::decode_attr(&attrs[m.group(1).unwrap()])));
        }
    }
    out
}

/// `outsideRequests(html)`: every reference the written file loads from
/// outside itself when it opens.
pub fn outside_requests(html: &str) -> Vec<String> {
    let mut found: Vec<String> = vec![];
    let mut add = |value: &str| {
        let r = js_trim(&decode(value)).to_string();
        if is_load(&r) && !found.contains(&r) {
            found.push(r);
        }
    };
    let (_, style) = rendered_head_of(html);
    let markup = rendered_markup_of(html).unwrap_or_default();
    for (_, r) in embedded_loads(style.as_deref().unwrap_or("")).into_iter().chain(embedded_loads(&markup)) {
        add(&r);
    }
    for r in markup_refs(&markup) {
        add(&r);
    }
    found
}

/// `roundTrip(html, input, files)`: whether import gives back every carried
/// file byte for byte.
pub fn round_trip(html: &str, input: &str, files: &[String]) -> Value {
    let mut out = crate::json::Map::new();
    let parsed = blocks_in(html).pop().filter(|b| b.closed).and_then(|b| serde_json::from_str::<Value>(&b.json).ok());
    let embedded: Vec<(String, String)> = parsed
        .as_ref()
        .and_then(|p| p.get("files"))
        .and_then(|f| f.as_array())
        .map(|a| a.iter().map(|f| (f["path"].as_str().unwrap_or("").to_string(), f["base64"].as_str().unwrap_or("").to_string())).collect())
        .unwrap_or_default();
    if parsed.is_none() || embedded.is_empty() {
        out.insert("exact".into(), Value::Bool(false));
        out.insert("files".into(), Value::from(0));
        out.insert("differs".into(), Value::Array(files.iter().cloned().map(Value::String).collect()));
        return Value::Object(out);
    }
    let page = files.first().cloned().unwrap_or_else(|| np::basename(input));
    let mut root = np::dirname(input);
    for _ in 1..page.split('/').count() {
        root = np::dirname(&root);
    }
    let mut all: Vec<String> = files.to_vec();
    for (p, _) in &embedded {
        if !all.contains(p) {
            all.push(p.clone());
        }
    }
    let mut differs = vec![];
    for rel in all {
        let copy = embedded.iter().find(|(p, _)| *p == rel).map(|(_, b)| b);
        let same = match copy {
            Some(b) if files.contains(&rel) => {
                std::fs::read(np::join2(&root, &rel)).map_or(false, |bytes| super::reverse::base64_decode(b) == bytes)
            }
            _ => false,
        };
        if !same {
            differs.push(Value::String(rel));
        }
    }
    out.insert("exact".into(), Value::Bool(differs.is_empty()));
    out.insert("files".into(), Value::from(embedded.len()));
    out.insert("differs".into(), Value::Array(differs));
    Value::Object(out)
}
