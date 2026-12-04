//! Port of the font dial's readers (`_check.mjs` `fontListProblem`,
//! `fontListMeant`, `fontFileReason`, `knownFamily`, `knownFamilyRun`;
//! `_tables.mjs` `FONTS`, `OPEN_FONTS`, `fontStack`, `isSystemFamily`,
//! `oneSystemOf`; `_normal.mjs` `familyPieces`, `familiesOf`;
//! `_settings.mjs` `fontsourcePackageOf`).

use super::cache::ThemeProject;
use super::jsr;
use super::tables;
use crate::json::Value;

/// `FONTS[w]`: a preset's family and fallbacks.
pub fn font_preset(w: &str) -> Option<(String, String)> {
    let a = tables::data()["fonts"].get(w)?.as_array()?;
    Some((a[0].as_str()?.to_string(), a[1].as_str()?.to_string()))
}

/// `OPEN_FONTS[w]`: an open font's family, fallbacks and package.
pub fn open_font(w: &str) -> Option<(String, String, String)> {
    let o = tables::data()["openFonts"].get(w)?;
    Some((o["family"].as_str()?.to_string(), o["fallbacks"].as_str()?.to_string(), o["pkg"].as_str()?.to_string()))
}

fn keys(k: &str) -> Vec<String> {
    tables::data()[k].as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default()
}

/// The preset names the font dial takes: `FONTS` then `OPEN_FONTS`.
pub fn presets() -> Vec<String> {
    let mut out = keys("fonts");
    out.extend(keys("openFonts"));
    out
}

/// Every family a preset or an open font names.
fn named_families() -> Vec<String> {
    let mut out: Vec<String> = keys("openFonts").iter().filter_map(|k| open_font(k).map(|f| f.0)).collect();
    out.extend(keys("fonts").iter().filter_map(|k| font_preset(k).map(|f| f.0)));
    out
}

/// `isSystemFamily(family)`: a CSS generic or a family on the theme
/// build's own list of system fonts.
pub fn is_system_family(family: &str) -> bool {
    let t = jsr::trim(family);
    if t.is_empty() {
        return false;
    }
    let mut tokens = crate::json::Map::new();
    tokens.insert("--font-family-body".into(), Value::String(crate::json::stringify(&Value::String(t.to_string()), 0)));
    let mut theme = crate::json::Map::new();
    theme.insert("tokens".into(), Value::Object(tokens));
    crate::commands::theme_build::fonts::collect_unloaded_fonts(&Value::Object(theme)).is_empty()
}

/// `oneSystemOf(family)`: the one system that ships a family on the list.
pub fn one_system_of(family: &str) -> Option<String> {
    if !is_system_family(family) {
        return None;
    }
    let key = jsr::replace(r"\s+", "g", jsr::trim(family), " ").to_lowercase();
    tables::data()["oneSystemFamilies"].as_array()?.iter().find(|e| e[0].as_str() == Some(&key)).and_then(|e| e[1].as_str()).map(String::from)
}

/// `fontStack(word)`: the CSS font-family stack a font dial word stands for.
pub fn font_stack(word: &str) -> Option<String> {
    let w = jsr::trim(word).to_lowercase();
    let (family, fallbacks) = match font_preset(&w) {
        Some(p) => p,
        None => {
            let (f, fb, _) = open_font(&w)?;
            (f.replace('"', ""), fb)
        }
    };
    Some(format!("{}, {fallbacks}", if jsr::test(r"\s", "", &family) { format!("\"{family}\"") } else { family }))
}

/// `fontsourcePackageOf(family)`: the Fontsource package a family is in.
pub fn fontsource_package_of(family: &str) -> Option<String> {
    let name = jsr::trim(&crate::commands::doctor::fonts::css_unescape(&jsr::replace(r#"["']"#, "g", family, ""))).to_string();
    for k in keys("openFonts") {
        let (f, _, pkg) = open_font(&k)?;
        if jsr::trim(&jsr::replace(r#"["']"#, "g", &f, "")).to_lowercase() == name.to_lowercase() {
            return Some(pkg);
        }
    }
    let slug = |n: &str| jsr::replace(r"^-+|-+$", "g", &jsr::replace("[^a-z0-9]+", "g", &n.to_lowercase(), "-"), "");
    let variable = jsr::exec(r"^(.+?)\s+variable$", "i", &name);
    let base = slug(variable.as_ref().and_then(|m| m[1].as_deref()).unwrap_or(&name));
    if base.is_empty() {
        return None;
    }
    Some(if variable.is_some() { format!("@fontsource-variable/{base}") } else { format!("@fontsource/{base}") })
}

/// `knownFamily(ctx, family)`: a system family, an open font or a preset's
/// family, or one whose Fontsource package the project has.
pub fn known_family(project: &ThemeProject, family: &str) -> bool {
    let name = jsr::trim(family).to_lowercase();
    if name.is_empty() {
        return false;
    }
    if is_system_family(family) {
        return true;
    }
    if named_families().iter().any(|f| f.to_lowercase() == name) {
        return true;
    }
    match fontsource_package_of(family) {
        Some(pkg) => crate::discovery::paths::find_node_modules_package(&project.cwd.to_string_lossy(), &pkg).is_some(),
        None => false,
    }
}

/// `knownFamilyRun(name)`: two or more known families with no comma.
fn known_family_run(name: &str) -> Option<Vec<String>> {
    let words: Vec<String> = jsr::split(r"\s+", "", name).into_iter().filter(|w| !w.is_empty()).collect();
    if words.len() < 2 {
        return None;
    }
    let known = |span: &str| is_system_family(span) || named_families().iter().any(|f| jsr::replace(r#"["']"#, "g", f, "").to_lowercase() == span.to_lowercase());
    let mut out = vec![];
    let mut at = 0;
    while at < words.len() {
        let mut end = words.len();
        while end > at && !known(&words[at..end].join(" ")) {
            end -= 1;
        }
        if end == at {
            return None;
        }
        out.push(words[at..end].join(" "));
        at = end;
    }
    (out.len() > 1).then_some(out)
}

/// One piece of a family list: its name and whether it was quoted.
#[derive(Debug, Clone)]
pub struct Piece {
    pub name: String,
    pub quoted: bool,
}

/// `familyPieces(v)`: a family list split at its commas, or None when the
/// quotes make no stack of whole pieces.
pub fn family_pieces(v: &str) -> Option<Vec<Piece>> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut quoted = false;
    let mut q: Option<char> = None;
    let mut closed = false;
    for c in v.chars() {
        if let Some(qc) = q {
            if c == qc {
                q = None;
                closed = true;
            } else {
                cur.push(c);
            }
            continue;
        }
        if c == '"' || c == '\'' {
            if !jsr::trim(&cur).is_empty() || closed {
                return None;
            }
            q = Some(c);
            quoted = true;
            continue;
        }
        if closed && c != ',' && !jsr::trim(&c.to_string()).is_empty() {
            return None;
        }
        if c == ',' {
            out.push(Piece { name: jsr::trim(&cur).to_string(), quoted });
            cur.clear();
            quoted = false;
            closed = false;
            continue;
        }
        cur.push(c);
    }
    if q.is_some() {
        return None;
    }
    out.push(Piece { name: jsr::trim(&cur).to_string(), quoted });
    Some(out)
}

/// `familiesOf(v)`: the families a typed font stack names.
pub fn families_of(v: &str) -> Option<Vec<String>> {
    let mut s = jsr::replace(r",+\s*$", "", jsr::trim(v), "");
    if let Some(w) = jsr::exec(r#"^(["'])([\s\S]*)\1$"#, "", &s) {
        let (q, inner) = (w[1].clone().unwrap_or_default(), w[2].clone().unwrap_or_default());
        if inner.contains(&q) {
            s = jsr::replace(r",+\s*$", "", jsr::trim(&inner), "");
        }
    }
    Some(family_pieces(&s)?.into_iter().map(|p| p.name).filter(|n| !n.is_empty()).collect())
}

/// `fontFileReason(value)`: why a font value names a file or a link.
pub fn font_file_reason(value: &str) -> Option<String> {
    let list = families_of(value).unwrap_or_else(|| value.split(',').map(String::from).collect());
    let families: Vec<String> = list.iter().map(|f| crate::commands::doctor::fonts::css_unescape(&jsr::replace(r#"^["']|["']$"#, "g", jsr::trim(f), ""))).collect();
    let hit = families.iter().find(|f| jsr::test(r"^url\(", "i", f) || f.contains("://") || jsr::test(r"[\\/]", "", f) || jsr::test(r"\.(woff2?|ttf|otf|eot)$", "i", f));
    let colon = families.iter().find(|f| f.contains(':'));
    match (hit, colon) {
        (None, Some(c)) => Some(format!("\"{c}\" holds a colon, so it is a pasted declaration or a link, not a font family name. Give the family alone, such as Inter, sans-serif.")),
        (Some(h), _) => Some(format!("\"{h}\" is a font file or a link, not a font family name. A theme names a family (such as Inter); load the file with @font-face in your app's CSS, or install a font package, then set the family it defines.")),
        _ => None,
    }
}

/// A family kept as typed that may be a misspelling, noted.
#[derive(Debug, Clone)]
pub struct NearNote {
    pub name: String,
    pub near: String,
    pub rung: Option<String>,
    pub words: Option<String>,
}

/// What `fontListProblem` finds wrong with a family list.
#[derive(Debug, Clone)]
pub struct ListProblem {
    pub why: String,
    pub families: String,
    pub as_typed: Option<String>,
    pub rung: Option<String>,
    pub size: bool,
    pub text_size: Option<f64>,
    pub style: Option<String>,
}

fn word_table(k: &str) -> Vec<(String, String)> {
    let v = match k {
        "headingWeights" | "headingTracking" => &tables::data()[k],
        _ => &tables::data()["gate"][k],
    };
    v.as_object().map(|m| m.iter().map(|(a, b)| (a.clone(), super::jsv::string(Some(b)))).collect()).unwrap_or_default()
}

fn get_word(k: &str, w: &str) -> Option<String> {
    word_table(k).into_iter().find(|(a, _)| a == w).map(|(_, b)| b)
}

/// The headings rung nearest a weight.
fn nearest_rung(w: f64) -> Option<String> {
    let entries = word_table("headingWeights");
    let mut best = entries.first()?.clone();
    for e in entries.iter().skip(1) {
        if (super::catalog::js_number(&e.1) - w).abs() < (super::catalog::js_number(&best.1) - w).abs() {
            best = e.clone();
        }
    }
    Some(best.0)
}

const NUMBERISH: &str = r"^[+-]?(\d+\.?\d*|\.\d+)(px|rem|em|pt|%)?$";
const STYLE: &str = "^(italic|oblique)$";
const JS_NUMBER: &str = r"^[-+]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[-+]?\d+)?$";

fn bare(w: &str) -> String {
    jsr::replace(r"[\s_-]+", "g", &w.to_lowercase(), "")
}

/// `weightOf(w)`.
fn weight_of(w: &str) -> Option<f64> {
    let k = bare(w);
    if jsr::test(r"^\d{3,4}$", "", &k) {
        let n = super::catalog::js_number(&k);
        if n % 100.0 == 0.0 && n <= 1000.0 {
            return Some(n);
        }
    }
    get_word("headingWeights", &k).or_else(|| get_word("weightWords", &k)).map(|v| super::catalog::js_number(&v))
}

fn typo_near(a: &str, b: &str) -> bool {
    crate::commands::experimental::theme::normal::typo_near(a, b)
}

/// `wordTypo(w)`: the one weight or style word a typo is near.
fn word_typo(w: &str) -> Option<String> {
    if get_word("headingTracking", &w.to_lowercase()).is_some() {
        return None;
    }
    if jsr::test(r"^\d[\dOo]{2,3}$", "", w) && jsr::test("[Oo]", "", w) {
        let n = jsr::replace("[Oo]", "g", w, "0");
        return weight_of(&n).map(|_| n);
    }
    let first = w.chars().next().map(|c| c.to_lowercase().to_string());
    let mut hits: Vec<String> = vec![];
    let mut all: Vec<String> = word_table("headingWeights").into_iter().map(|(k, _)| k).collect();
    all.extend(word_table("weightWords").into_iter().map(|(k, _)| k));
    all.push("italic".into());
    all.push("oblique".into());
    for k in all {
        if jsr::test("^[a-z]+$", "", &k) && Some(k.chars().next().unwrap().to_string()) == first && typo_near(&w.to_lowercase(), &k) && !hits.contains(&k) {
            hits.push(k);
        }
    }
    (hits.len() == 1).then(|| hits.remove(0))
}

fn generics() -> Vec<String> {
    tables::data()["fontGenerics"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// `familyNamed(k)`: the family a preset key or a system family names.
fn family_named(k: &str) -> String {
    let lower = k.to_lowercase();
    let named = font_preset(&lower).map(|p| p.0).or_else(|| open_font(&lower).map(|f| f.0)).unwrap_or_else(|| k.to_string());
    jsr::replace(r#"["']"#, "g", &named, "")
}

/// `genericOf(name)`.
fn generic_of(name: &str) -> Option<String> {
    let g = generics();
    if let Some(exact) = g.iter().find(|x| bare(x) == bare(name)) {
        return Some(exact.clone());
    }
    let hits: Vec<&String> = g.iter().filter(|x| typo_near(&name.to_lowercase(), x)).collect();
    (hits.len() == 1).then(|| hits[0].clone())
}

/// One word read off a family name: a weight, a style, a size or a number.
#[derive(Debug, Clone)]
struct Tail {
    kind: &'static str,
    text: String,
    value: Option<f64>,
    typo: bool,
}

/// `fontListProblem(value, ctx, presets, notes)`.
pub fn font_list_problem(value: &str, project: &ThemeProject, presets_on: bool, notes: &mut Vec<NearNote>) -> Option<ListProblem> {
    let pasted = super::check::pasted_font(value);
    let source = pasted.unwrap_or_else(|| value.to_string());
    let pieces = family_pieces(&super::gate::without_copy_debris(&source))?;
    let all_presets = presets();
    let generics = generics();
    let family_of_known = |k: &str| bare(&family_named(k));
    let mut kept: Vec<String> = vec![];
    let mut as_typed: std::collections::HashMap<usize, String> = Default::default();
    let mut weight: Option<f64> = None;
    let mut number = false;
    let mut size = false;
    let mut size_typed: Option<String> = None;
    let mut style: Option<String> = None;
    let mut quoted_generic = false;
    let mut misspelled = false;
    let mut joined = false;
    let quote = |s: &str| crate::json::stringify(&Value::String(s.to_string()), 0);
    let take = |t: &Tail, weight: &mut Option<f64>, style: &mut Option<String>, size: &mut bool, size_typed: &mut Option<String>, number: &mut bool| match t.kind {
        "weight" => {
            if weight.is_none() {
                *weight = t.value;
            }
        }
        "style" => {
            if style.is_none() {
                *style = Some(t.text.clone());
            }
        }
        "size" => {
            *size = true;
            if size_typed.is_none() {
                *size_typed = Some(t.text.clone());
            }
        }
        _ => *number = true,
    };
    for p in &pieces {
        let name = jsr::trim(&p.name).to_string();
        if name.is_empty() {
            continue;
        }
        if p.quoted {
            if generics.contains(&name.to_lowercase()) {
                quoted_generic = true;
                kept.push(name.to_lowercase());
            } else {
                kept.push(if jsr::test("[^a-z0-9-]", "i", &name) { quote(&name) } else { name });
            }
            continue;
        }
        if jsr::test(NUMBERISH, "i", &name) {
            if pieces.len() < 2 {
                return None;
            }
            if jsr::test("[a-z%]$", "i", &name) {
                size = true;
                if size_typed.is_none() {
                    size_typed = Some(name.clone());
                }
            } else if let Some(w) = weight_of(&name) {
                if weight.is_none() {
                    weight = Some(w);
                }
            } else {
                number = true;
            }
            continue;
        }
        if presets_on && all_presets.contains(&name.to_lowercase()) {
            kept.push(name);
            continue;
        }
        if known_family(project, &name) {
            kept.push(name);
            continue;
        }
        if let Some(run) = known_family_run(&name) {
            joined = true;
            for (i, family) in run.into_iter().enumerate() {
                kept.push(family);
                as_typed.insert(kept.len() - 1, if i == 0 { quote(&name) } else { String::new() });
            }
            continue;
        }
        let mut words: Vec<String> = jsr::split(r"\s+", "", &name);
        let mut tail: Vec<Tail> = vec![];
        {
            let mut start = 0;
            while start + 1 < words.len() {
                let w = &words[start];
                let n = jsr::test(JS_NUMBER, "i", w).then(|| super::catalog::js_number(w));
                let lead = match n {
                    Some(n) if (1.0..=1000.0).contains(&n) => Some(Tail { kind: "weight", text: w.clone(), value: Some(n), typo: false }),
                    _ if jsr::test(STYLE, "i", w) => Some(Tail { kind: "style", text: w.to_lowercase(), value: None, typo: false }),
                    None if weight_of(w).is_some() => Some(Tail { kind: "weight", text: w.clone(), value: weight_of(w), typo: false }),
                    _ => None,
                };
                let Some(lead) = lead else { break };
                let rest = &words[start + 1..];
                let plain: Vec<String> = rest.iter().filter(|x| weight_of(x).is_none() && !jsr::test(STYLE, "i", x)).cloned().collect();
                if !known_family(project, &rest.join(" ")) && !known_family(project, &plain.join(" ")) {
                    break;
                }
                tail.push(lead);
                start += 1;
            }
            words = words[start..].to_vec();
        }
        let mut end = words.len();
        let family_before = |k: usize, words: &[String]| -> bool {
            let mut i = k;
            while i > 1 && (weight_of(&words[i - 1]).is_some() || jsr::test(STYLE, "i", &words[i - 1]) || word_typo(&words[i - 1]).is_some()) {
                i -= 1;
            }
            let mut j = k as i64;
            while j >= i as i64 {
                if j > 0 && known_family(project, &words[..j as usize].join(" ")) {
                    return true;
                }
                j -= 1;
            }
            false
        };
        while end > 0 {
            if end < words.len() && known_family(project, &words[..end].join(" ")) {
                break;
            }
            let two = if end >= 2 { weight_of(&words[end - 2..end].join("")) } else { None };
            let w = words[end - 1].clone();
            if two.is_some() && end >= 3 {
                tail.insert(0, Tail { kind: "weight", text: words[end - 2..end].join(" "), value: two, typo: false });
                end -= 2;
            } else if jsr::test(STYLE, "i", &w) {
                tail.insert(0, Tail { kind: "style", text: w.to_lowercase(), value: None, typo: false });
                end -= 1;
            } else if let Some(v) = weight_of(&w) {
                tail.insert(0, Tail { kind: "weight", text: w, value: Some(v), typo: false });
                end -= 1;
            } else if jsr::test(NUMBERISH, "i", &w) && jsr::test("[a-z%]$", "i", &w) {
                tail.insert(0, Tail { kind: "size", text: w, value: None, typo: false });
                end -= 1;
            } else if end >= 2 && jsr::test(JS_NUMBER, "i", &w) && family_before(end - 1, &words) {
                let n = super::catalog::js_number(&w);
                tail.insert(0, if (1.0..=1000.0).contains(&n) { Tail { kind: "weight", text: w, value: Some(n), typo: false } } else { Tail { kind: "number", text: w, value: None, typo: false } });
                end -= 1;
            } else if end >= 2 && word_typo(&w).is_some() && family_before(end - 1, &words) {
                let meant = word_typo(&w).unwrap();
                tail.insert(
                    0,
                    if jsr::test(STYLE, "i", &meant) {
                        Tail { kind: "style", text: meant, value: None, typo: true }
                    } else {
                        let v = weight_of(&meant);
                        Tail { kind: "weight", text: meant, value: v, typo: true }
                    },
                );
                end -= 1;
            } else {
                break;
            }
        }
        let base = words[..end].join(" ");
        if base.is_empty() {
            if pieces.len() < 2 {
                return None;
            }
            for t in &tail {
                if t.kind != "number" {
                    take(t, &mut weight, &mut style, &mut size, &mut size_typed, &mut number);
                }
            }
            continue;
        }
        let typo_of = |n: &str| -> (Option<String>, Option<String>) {
            let generic = generic_of(n);
            let mut known: Vec<String> = if presets_on && pieces.len() == 1 { all_presets.clone() } else { vec![] };
            known.extend(tables::data()["systemFamilies"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>()).unwrap_or_default());
            let unknown = generic.is_none() && !is_system_family(&crate::commands::doctor::fonts::css_unescape(n));
            let hits_in = |names: &[String]| -> Vec<String> { if unknown { names.iter().filter(|k| typo_near(&bare(n), &bare(k))).cloned().collect() } else { vec![] } };
            let distance = |k: &str| crate::text::levenshtein::levenshtein_within(&bare(n), &bare(k), 99, true);
            let one_reading = |hits: Vec<String>| -> Option<String> {
                if hits.is_empty() {
                    return None;
                }
                let fams: std::collections::HashSet<String> = hits.iter().map(|h| family_of_known(h)).collect();
                if fams.len() != 1 {
                    return None;
                }
                let mut best = hits[0].clone();
                for h in hits.iter().skip(1) {
                    if distance(h) < distance(&best) {
                        best = h.clone();
                    }
                }
                Some(best)
            };
            let preset_hit = one_reading(if presets_on { hits_in(&all_presets) } else { vec![] });
            let preset_word = preset_hit.map(|ph| one_reading(hits_in(&known).into_iter().filter(|h| family_of_known(h) == family_of_known(&ph)).collect()).unwrap_or_else(|| family_named(&ph)));
            let editor = generic.or_else(|| preset_word.clone());
            let near = preset_word.or_else(|| one_reading(hits_in(&known)));
            (editor, near)
        };
        if tail.is_empty() {
            let (editor, near) = typo_of(&name);
            if let Some(e) = editor {
                misspelled = true;
                kept.push(e);
                as_typed.insert(kept.len() - 1, quote(&name));
            } else {
                if let Some(n) = near {
                    notes.push(NearNote { name: name.clone(), near: n, rung: None, words: None });
                }
                kept.push(name);
            }
            continue;
        }
        if !known_family(project, &base) {
            let whole = typo_of(&name);
            if let Some(e) = whole.0 {
                misspelled = true;
                kept.push(e);
                as_typed.insert(kept.len() - 1, quote(&name));
                continue;
            }
            if let Some(n) = whole.1 {
                notes.push(NearNote { name: name.clone(), near: n, rung: None, words: None });
                kept.push(name);
                continue;
            }
            let head = typo_of(&base);
            if let Some(e) = head.0 {
                misspelled = true;
                for t in &tail {
                    take(t, &mut weight, &mut style, &mut size, &mut size_typed, &mut number);
                }
                kept.push(e);
                as_typed.insert(kept.len() - 1, quote(&name));
                continue;
            }
            if let Some(n) = head.1 {
                let w = tail.iter().find(|t| t.kind == "weight").and_then(|t| t.value);
                notes.push(NearNote { name: name.clone(), near: n, rung: w.and_then(nearest_rung), words: None });
                kept.push(name);
                continue;
            }
        }
        let base_words: Vec<String> = jsr::split(r"\s+", "", &base);
        let known_start = (0..base_words.len()).any(|i| known_family(project, &base_words[..i + 1].join(" ")));
        if tail.iter().all(|t| t.kind == "style" || (t.kind == "weight" && !jsr::test(r"^[-+.\d]", "", &t.text))) && !(!known_family(project, &name) && known_start) {
            if !known_family(project, &name) {
                let w = tail.iter().find(|t| t.kind == "weight").and_then(|t| t.value);
                notes.push(NearNote { name: name.clone(), near: base.clone(), rung: w.and_then(nearest_rung), words: Some(tail.iter().map(|t| t.text.clone()).collect::<Vec<_>>().join(" ")) });
            }
            kept.push(name);
            continue;
        }
        for t in &tail {
            take(t, &mut weight, &mut style, &mut size, &mut size_typed, &mut number);
        }
        kept.push(base);
        if tail.iter().any(|t| t.typo) && !tail.iter().any(|t| t.kind == "style") {
            misspelled = true;
            as_typed.insert(kept.len() - 1, quote(&name));
        }
    }
    if weight.is_none() && !size && style.is_none() && !number && !quoted_generic && !misspelled && !joined {
        return None;
    }
    let rung = weight.and_then(nearest_rung);
    let why = if weight.is_some() {
        "holds a weight where a family goes, so the browser reads it as a family named that and falls back"
    } else if size {
        "holds a size where a family goes, so the browser reads it as a family named that and falls back"
    } else if style.is_some() {
        "holds a style where a family goes, so the browser reads it as a family named that and falls back"
    } else if number {
        "holds a number where a family goes (a weight is a number from 1 to 1000, a size has a unit), so the browser reads it as a family named that and falls back"
    } else if quoted_generic {
        "quotes a generic family, which makes it a family named that, so there is no generic to fall back to"
    } else if joined && !misspelled {
        "names families the editor knows with no comma between them, so the browser reads one family named that, which no system has; a family the editor does not know is kept as written when it is quoted"
    } else {
        "is near a generic family or font the editor knows; a family the editor does not know is kept as written when it is quoted"
    };
    let as_typed_text = (misspelled || joined).then(|| kept.iter().enumerate().map(|(i, k)| as_typed.get(&i).cloned().unwrap_or_else(|| k.clone())).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", "));
    Some(ListProblem {
        why: why.to_string(),
        families: kept.join(", "),
        as_typed: as_typed_text,
        rung,
        size,
        text_size: size_typed.as_deref().and_then(super::check::text_size_px_of),
        style,
    })
}
