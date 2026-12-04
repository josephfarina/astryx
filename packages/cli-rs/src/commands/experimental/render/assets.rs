//! The files a page's markup and stylesheets load, inlined as data: URIs
//! (`assetRef`, `inlineAssets`, `rewriteRefs` and the carry marks of
//! `foundation/render/render-page.mjs`).

use super::html_reader::{scan_html, Token, VOID};
use super::page::{asset_data_uri, decode_attr, is_asset_path, RenderError, Warning, MAX_ASSET_BYTES};
use super::srcset::{format_srcset, parse_srcset, shows_image, Candidate};
use crate::discovery::nodepath as np;
use indexmap::IndexMap;
use std::collections::HashMap;

/// The render's own attribute on a first-paint element whose `src`,
/// `srcset` or `poster` it carries (`CARRY_ATTR`).
pub const CARRY_ATTR: &str = "data-astryx-carried";

/// What a remote image fetch gave: its data, or why it could not.
#[derive(Clone, Debug)]
pub enum Fetched {
    Uri(String),
    Failed { reason: String, answered: bool },
}

/// The state one render's inlining keeps (`ctx` of `renderPage`).
pub struct AssetCtx {
    pub dir: String,
    pub page_dir: String,
    pub root: String,
    pub warnings: Vec<Warning>,
    pub counted: Vec<String>,
    pub local_assets: Vec<String>,
    pub leave_large_style_assets: bool,
    /// Each attribute value the markup's rewrite replaced, as the page wrote
    /// it, with what it became.
    pub rewrites: IndexMap<String, String>,
    /// Each value the markup numbers for the page's script; none in a
    /// markup-only render.
    pub carried: Option<IndexMap<String, usize>>,
    pub srcsets: Vec<String>,
    pub remote: Option<HashMap<String, Fetched>>,
}

/// What a reference names (`assetRef`).
pub enum AssetRef {
    Remote { clean: String, url: String },
    Missing { clean: String },
    NotFile { clean: String, file: String },
    Unreadable { clean: String, file: String },
    File { clean: String, file: String },
}

fn not_a_load(s: &str) -> bool {
    let l = s.to_lowercase();
    ["data:", "blob:", "#", "about:", "mailto:", "tel:", "javascript:"].iter().any(|p| l.starts_with(p))
}

fn is_remote(s: &str) -> bool {
    regress::Regex::with_flags(r"^(https?:)?\/\/", "i").unwrap().find(s).is_some()
}

/// JavaScript's `decodeURIComponent`; None where it throws.
fn decode_uri_component(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// `fileNamed(ref)`: the file name URL text names, its escapes decoded.
pub fn file_named(r: &str) -> String {
    decode_uri_component(r).unwrap_or_else(|| r.to_string())
}

/// `assetRef(ref, at)`.
pub fn asset_ref(r: &str, dir: &str, root: &str) -> Option<AssetRef> {
    let decoded = decode_attr(r);
    let trimmed = crate::commands::gap_report::api::js_trim(&decoded).to_string();
    let clean = trimmed.split(['?', '#']).next().unwrap_or("").to_string();
    if clean.is_empty() || not_a_load(&clean) {
        return None;
    }
    if is_remote(&clean) {
        return Some(AssetRef::Remote { clean, url: trimmed });
    }
    let named = file_named(&clean);
    if !is_asset_path(&named) {
        return None;
    }
    let public_dir = np::join2(root, "public");
    let found = if named.starts_with('/') { np::join2(&public_dir, &named) } else { np::resolve(&[dir, &named]) };
    if named.starts_with('/') && !super::is_inside(&found, &public_dir) {
        return Some(AssetRef::Missing { clean });
    }
    let Ok(meta) = std::fs::metadata(&found) else { return Some(AssetRef::Missing { clean }) };
    if !meta.is_file() {
        return Some(AssetRef::NotFile { clean, file: found });
    }
    if std::fs::File::open(&found).is_err() {
        return Some(AssetRef::Unreadable { clean, file: found });
    }
    Some(AssetRef::File { clean, file: found })
}

/// `publicFolderOf(at)`.
fn public_folder_of(ctx: &AssetCtx) -> String {
    format!("{}/", np::relative(&ctx.page_dir, &np::join2(&ctx.root, "public")))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Html,
    Css,
}

/// `inlineAssets(text, kind, ctx)`.
pub fn inline_assets(text: &str, kind: Kind, ctx: &mut AssetCtx) -> Result<String, RenderError> {
    let mut resolve = |r: &str, place: Option<(&str, &str)>, ctx: &mut AssetCtx| -> Result<Option<String>, RenderError> {
        let Some(named) = asset_ref(r, &ctx.dir, &ctx.root) else { return Ok(None) };
        let (clean, found) = match named {
            AssetRef::Remote { url, .. } => {
                // The fetched images go only where an element shows an
                // image, or in a CSS `url()`.
                let shows = place.map_or(true, |(tag, attr)| shows_image(tag, attr));
                let fetched = if shows { ctx.remote.as_ref().and_then(|m| m.get(&url)).cloned() } else { None };
                if let Some(Fetched::Uri(uri)) = &fetched {
                    return Ok(Some(uri.clone()));
                }
                let key = format!("remote:{url}");
                if !ctx.counted.contains(&key) {
                    ctx.counted.push(key);
                    let why = match &fetched {
                        Some(Fetched::Failed { reason, .. }) => format!(" The render could not fetch it: {reason}."),
                        _ => String::new(),
                    };
                    ctx.warnings.push(Warning {
                        code: "remote-asset",
                        message: format!("{url} is loaded from the network, which a sandboxed page cannot reach; save it beside the page and import it instead.{why}"),
                    });
                }
                return Ok(None);
            }
            AssetRef::File { clean, file } => (clean, file),
            other => {
                let (clean, message) = match other {
                    AssetRef::Missing { clean } => {
                        let m = if clean.starts_with('/') {
                            format!("{clean} was not found in {}, where a path from the site's root is read, so it is left as is and will not show.", public_folder_of(ctx))
                        } else {
                            format!("{clean} was not found next to the page, so it is left as is and will not show.")
                        };
                        (clean, m)
                    }
                    AssetRef::Unreadable { clean, .. } => {
                        let m = format!("{clean} cannot be read (no permission), so it is left as is and will not show.");
                        (clean, m)
                    }
                    AssetRef::NotFile { clean, .. } => {
                        let m = format!("{clean} is not a regular file (a pipe, a device or a folder), so it is not read and will not show.");
                        (clean, m)
                    }
                    _ => unreachable!(),
                };
                let key = format!("missing:{clean}");
                if !ctx.counted.contains(&key) {
                    ctx.counted.push(key);
                    ctx.warnings.push(Warning { code: "missing-asset", message });
                }
                return Ok(None);
            }
        };
        if kind == Kind::Css && ctx.leave_large_style_assets && std::fs::metadata(&found).map_or(0, |m| m.len()) > MAX_ASSET_BYTES {
            let key = format!("large:{clean}");
            if !ctx.counted.contains(&key) {
                ctx.counted.push(key);
                ctx.warnings.push(Warning {
                    code: "missing-asset",
                    message: format!("{clean} is larger than {} MB, the most a rendered page carries of one file, so it is left as is and will not show.", MAX_ASSET_BYTES / 1048576),
                });
            }
            return Ok(None);
        }
        let k = format!("file:{found}");
        if !ctx.counted.contains(&k) {
            ctx.counted.push(k);
        }
        if !ctx.local_assets.contains(&found) {
            ctx.local_assets.push(found.clone());
        }
        Ok(Some(asset_data_uri(&found)?))
    };
    let (written, log) = rewrite_refs(text, kind, &mut |r, place| resolve(r, place, ctx))?;
    // The rewrites, in the order the pass made them.
    let mut became: IndexMap<String, Vec<String>> = IndexMap::new();
    for (was, now, carry) in &log {
        ctx.rewrites.insert(was.clone(), now.clone());
        if *carry {
            became.entry(now.clone()).or_default().push(was.clone());
        }
    }
    if kind == Kind::Html && !became.is_empty() {
        if let Some(carried) = ctx.carried.as_mut() {
            return Ok(with_carry_marks(&written, &became, &ctx.rewrites, carried, &mut ctx.srcsets));
        }
    }
    Ok(written)
}

/// The CSS `url()` pattern (`CSS_URL`).
pub fn css_url_re() -> regress::Regex {
    regress::Regex::new(r#"url\(\s*(?:"([^"]*)"|'([^']*)'|([^'"()\s]+))\s*\)"#).unwrap()
}

type Resolve<'r> = dyn FnMut(&str, Option<(&str, &str)>) -> Result<Option<String>, RenderError> + 'r;

/// `rewriteRefs(text, kind, resolve, rewrites)`: the text with the
/// replacements made, and each replaced value in order (`true` where the
/// first paint may mark it).
pub fn rewrite_refs(text: &str, kind: Kind, resolve: &mut Resolve) -> Result<(String, Vec<(String, String, bool)>), RenderError> {
    let mut log: Vec<(String, String, bool)> = vec![];
    let urls = |value: &str, record: bool, resolve: &mut Resolve, log: &mut Vec<(String, String, bool)>| -> Result<String, RenderError> {
        let re = css_url_re();
        let mut out = String::new();
        let mut at = 0;
        for m in re.find_iter(value) {
            let r = m.group(1).or(m.group(2)).or(m.group(3)).map(|g| &value[g]).unwrap_or("");
            out.push_str(&value[at..m.start()]);
            match resolve(r, None)? {
                Some(uri) => {
                    if record && !r.is_empty() {
                        log.push((r.to_string(), uri.clone(), false));
                    }
                    out.push_str(&format!("url(\"{uri}\")"));
                }
                None => out.push_str(&value[m.range()]),
            }
            at = m.end();
        }
        out.push_str(&value[at..]);
        Ok(out)
    };
    if kind == Kind::Css {
        let t = urls(text, false, resolve, &mut log)?;
        return Ok((t, log));
    }
    let tag_re = regress::Regex::new(r#"<([a-zA-Z][\w-]*)\b((?:[^>"']|"[^"]*"|'[^']*')*)>"#).unwrap();
    let src_re = regress::Regex::with_flags(r#"\s(src|poster)="([^"]*)""#, "gi").unwrap();
    let srcset_re = regress::Regex::with_flags(r#"\s(srcset)="([^"]*)""#, "gi").unwrap();
    let style_re = regress::Regex::new(r#"\sstyle="([^"]*)""#).unwrap();
    let mut out = String::new();
    let mut at = 0;
    for m in tag_re.find_iter(text) {
        let name = &text[m.group(1).unwrap()];
        let attrs = &text[m.group(2).unwrap()];
        let tag = name.to_lowercase();
        // src and poster.
        let mut a = String::new();
        let mut k = 0;
        for x in src_re.find_iter(attrs) {
            let attr = &attrs[x.group(1).unwrap()];
            let r = &attrs[x.group(2).unwrap()];
            a.push_str(&attrs[k..x.start()]);
            match resolve(r, Some((&tag, &attr.to_lowercase())))? {
                Some(uri) => {
                    log.push((decode_attr(r), uri.clone(), true));
                    a.push_str(&format!(" {attr}=\"{uri}\""));
                }
                None => a.push_str(&attrs[x.range()]),
            }
            k = x.end();
        }
        a.push_str(&attrs[k..]);
        // srcset.
        let mut b = String::new();
        let mut k = 0;
        for x in srcset_re.find_iter(&a) {
            let attr = &a[x.group(1).unwrap()];
            let written = decode_attr(&a[x.group(2).unwrap()]);
            b.push_str(&a[k..x.start()]);
            let mut carried = false;
            let mut candidates: Vec<Candidate> = vec![];
            for c in parse_srcset(&written) {
                let uri = resolve(&c.url, Some((&tag, "srcset")))?;
                if uri.is_some() {
                    carried = true;
                }
                candidates.push(Candidate { url: uri.unwrap_or(c.url), descriptor: c.descriptor });
            }
            if carried {
                let rewritten = format_srcset(&candidates);
                log.push((written.clone(), rewritten.clone(), true));
                b.push_str(&format!(" {attr}=\"{}\"", rewritten.replace('"', "&quot;")));
            } else {
                b.push_str(&a[x.range()]);
            }
            k = x.end();
        }
        b.push_str(&a[k..]);
        // style.
        let mut c = String::new();
        let mut k = 0;
        for x in style_re.find_iter(&b) {
            let style = &b[x.group(1).unwrap()];
            c.push_str(&b[k..x.start()]);
            let css = urls(&decode_attr(style), true, resolve, &mut log)?;
            c.push_str(&format!(" style=\"{}\"", css.replace('&', "&amp;").replace('"', "&quot;")));
            k = x.end();
        }
        c.push_str(&b[k..]);
        out.push_str(&text[at..m.start()]);
        if c == attrs {
            out.push_str(&text[m.range()]);
        } else {
            out.push_str(&format!("<{name}{c}>"));
        }
        at = m.end();
    }
    out.push_str(&text[at..]);
    Ok((out, log))
}

/// The elements whose `src`, `srcset` or `poster` is an image the page shows.
const IMAGE_TAGS: [&str; 4] = ["img", "source", "input", "video"];

/// The tags whose content a browser running scripts never builds (`UNBUILT`).
const UNBUILT: [&str; 3] = ["noscript", "template", "select"];

/// The tags a serializer writes inside a `<select>`.
const SELECT_CONTENT: [&str; 3] = ["option", "optgroup", "hr"];

fn token_start(t: &Token) -> usize {
    match t {
        Token::Text { start, .. } | Token::Raw { start, .. } | Token::Comment { start, .. } | Token::Cdata { start, .. } | Token::Doctype { start, .. } | Token::Start { start, .. } | Token::End { start, .. } => *start,
    }
}

/// `unread(text)`: the ranges of markup a browser running scripts never
/// builds elements from.
fn unread(text: &str) -> Vec<(usize, usize)> {
    let mut ranges = vec![];
    let mut open: Vec<String> = vec![];
    let mut start = 0;
    for piece in scan_html(text) {
        let ps = token_start(&piece);
        if open.is_empty() && matches!(piece, Token::Comment { .. } | Token::Cdata { .. } | Token::Raw { .. }) {
            let cdata = matches!(piece, Token::Comment { .. }) && text[ps..].starts_with("<![CDATA[");
            let close = if cdata { text[ps + 9..].find("]]>").map(|i| i + ps + 9) } else { None };
            let end = if cdata { close.map_or(text.len(), |c| c + 3) } else { piece.end() };
            ranges.push((ps, end));
            continue;
        }
        match &piece {
            Token::Start { tag, self_closing, .. } if UNBUILT.contains(&tag.as_str()) => {
                if *self_closing {
                    continue;
                }
                if open.is_empty() {
                    start = ps;
                }
                open.push(tag.clone());
            }
            Token::End { tag, end, .. } if UNBUILT.contains(&tag.as_str()) => {
                let Some(at) = open.iter().rposition(|t| t == tag) else { continue };
                open.truncate(at);
                if open.is_empty() {
                    ranges.push((start, *end));
                }
            }
            _ => {}
        }
    }
    if !open.is_empty() {
        ranges.push((start, text.len()));
    }
    if let Some(off) = off_script(text) {
        ranges.push((off, text.len()));
    }
    ranges
}

/// `offScript(text)`: where `text` first holds a shape a serializer such as
/// React's never writes.
fn off_script(text: &str) -> Option<usize> {
    let mut open: Vec<String> = vec![];
    let mut noscripts: Vec<(usize, usize)> = vec![];
    let noscript_end = regress::Regex::with_flags(r"<\/noscript[\t\n\f\r />]", "gi").unwrap();
    for piece in scan_html(text) {
        let ps = token_start(&piece);
        if let Some(outer) = noscripts.first() {
            if ps > outer.1 {
                return Some(outer.0);
            }
        }
        let written = &text[ps..piece.end()];
        if matches!(piece, Token::Cdata { .. }) || (matches!(piece, Token::Comment { .. }) && (!written.starts_with("<!--") || written.contains("--!>"))) {
            return Some(ps);
        }
        match &piece {
            Token::Start { tag, self_closing, end, .. } => {
                if tag == "plaintext" || tag == "frameset" {
                    return Some(ps);
                }
                if open.iter().any(|t| t == "select") && !SELECT_CONTENT.contains(&tag.as_str()) {
                    return Some(ps);
                }
                if VOID.contains(&tag.as_str()) {
                    continue;
                }
                if written.ends_with("/>") && !self_closing {
                    return Some(ps);
                }
                if !self_closing {
                    open.push(tag.clone());
                }
                if tag == "noscript" && !self_closing {
                    let close = noscript_end.find_from(text, *end).next().map(|m| m.start());
                    noscripts.push((ps, close.unwrap_or(text.len())));
                }
            }
            Token::End { tag, .. } => {
                if open.last() != Some(tag) {
                    return Some(ps);
                }
                open.pop();
                if tag == "noscript" {
                    let own = noscripts.pop().unwrap_or((0, 0));
                    if noscripts.is_empty() && ps != own.1 {
                        return Some(own.0);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// `withCarryMarks(text, became, rewrites, marked, srcsets)`.
fn with_carry_marks(text: &str, became: &IndexMap<String, Vec<String>>, rewrites: &IndexMap<String, String>, marked: &mut IndexMap<String, usize>, srcsets: &mut Vec<String>) -> String {
    let ranges = unread(text);
    let mut inserts: Vec<(usize, String)> = vec![];
    for piece in scan_html(text) {
        let Token::Start { tag, attrs, start, .. } = &piece else { continue };
        if !IMAGE_TAGS.contains(&tag.as_str()) || attrs.is_empty() {
            continue;
        }
        if ranges.iter().any(|(from, to)| *start > *from && *start < *to) {
            continue;
        }
        let mut marks: Vec<String> = vec![];
        let mut seen: Vec<&str> = vec![];
        for (name, value, _, _) in attrs {
            if seen.contains(&name.as_str()) {
                continue;
            }
            seen.push(name);
            if name != "src" && name != "srcset" && name != "poster" {
                continue;
            }
            let now = decode_attr(value);
            for was in became.get(&now).map(|v| v.as_slice()).unwrap_or(&[]) {
                if rewrites.get(was) != Some(&now) {
                    continue;
                }
                if !marked.contains_key(was) {
                    let index = rewrites.get_index_of(was).unwrap_or(0);
                    marked.insert(was.clone(), index);
                }
                if name == "srcset" && !srcsets.contains(was) {
                    srcsets.push(was.clone());
                }
                let mark = format!("{name}:{}", marked[was]);
                if !marks.contains(&mark) {
                    marks.push(mark);
                }
            }
        }
        if !marks.is_empty() {
            inserts.push((attrs.last().unwrap().3, format!(" {CARRY_ATTR}=\"{}\"", marks.join(" "))));
        }
    }
    let mut out = String::new();
    let mut at = 0;
    for (where_, mark) in inserts {
        out.push_str(&text[at..where_]);
        out.push_str(&mark);
        at = where_;
    }
    out.push_str(&text[at..]);
    out
}

/// `remoteRefsIn(text, kind, at)`: the remote addresses markup or CSS names
/// where an image goes.
pub fn remote_refs_in(text: &str, kind: Kind, dir: &str, root: &str) -> Vec<String> {
    let not_an_image = regress::Regex::with_flags(r"\.(woff2?|ttf|otf|eot|mp4|webm|mov|mp3|wav|ogg|css|[cm]?js|json|html?|pdf|txt|xml)$", "i").unwrap();
    let mut found: Vec<String> = vec![];
    let _ = rewrite_refs(text, kind, &mut |r, place| {
        if let Some((tag, attr)) = place {
            if !shows_image(tag, attr) {
                return Ok(None);
            }
        }
        if let Some(AssetRef::Remote { url, .. }) = asset_ref(r, dir, root) {
            let clean = url.split(['?', '#']).next().unwrap_or("").to_string();
            if not_an_image.find(&clean).is_none() && !found.contains(&url) {
                found.push(url);
            }
        }
        Ok(None)
    });
    found
}
