//! The palette's notes and small readers of `_palette.mjs` (a part of
//! `palette.rs`): what a color dial did, the checks a dial fails, where
//! each token starts, and the look's lines of a change.

use super::*;
use crate::commands::theme_build::palette::color::{contrast_ratio, hex_to_oklch, oklch_clamped_hex};
use crate::commands::theme_build::palette::derive_look::cvd_clashes;
use crate::commands::theme_build::palette::mapping::{lift_grounds, ACCENT_MUTED, BORDER, DARK_FILL, NEUTRAL_INSIDE, NEUTRAL_STOPS, NEUTRAL_TINTS, NON_TEXT, ON_MUTED, STATUS_MUTED, TEXT, TEXT_STOP};

fn strs(v: Option<&Value>) -> Vec<String> {
    v.and_then(|x| x.as_array()).map(|a| a.iter().map(|s| sval(Some(s))).collect()).unwrap_or_default()
}

/// `PALETTE_TOKENS`: every token a color dial can point at a shade.
pub fn palette_tokens() -> Vec<String> {
    let mut out: Vec<String> = NEUTRAL_STOPS.iter().map(|(t, _)| t.to_string()).collect();
    out.extend(NEUTRAL_TINTS.iter().map(|(t, _)| t.to_string()));
    for t in ["--color-accent", "--color-on-accent", "--color-text-accent", "--color-icon-accent", "--color-accent-muted", "--focus-outline-color"] {
        out.push(t.into());
    }
    for (_, w) in STATUS_TOKEN {
        for t in [format!("--color-{w}"), format!("--color-on-{w}"), format!("--color-text-{w}"), format!("--color-icon-{w}"), format!("--color-{w}-muted"), format!("--color-on-{w}-muted"), format!("--color-border-{w}")] {
            if !out.contains(&t) {
                out.push(t);
            }
        }
    }
    out
}

/// `paletteDialOf(token)`.
pub fn palette_dial_of(token: &str) -> Option<&'static str> {
    if !palette_tokens().iter().any(|t| t == token) {
        return None;
    }
    if token.contains("accent") || token == "--focus-outline-color" {
        return Some("accent");
    }
    for (dial, word) in STATUS_TOKEN {
        if token.ends_with(&format!("-{word}")) || token.ends_with(&format!("-{word}-muted")) {
            return Some(dial);
        }
    }
    Some("neutral")
}

/// `mappingRows(dial)`.
pub fn mapping_rows(dial: &str) -> Vec<String> {
    if dial == "neutral" {
        let mut rows = vec!["your exact color sits at its own shade, light and dark, and the shades around it follow it (white and black are already the ends of every ramp)".to_string()];
        for (t, [l, d]) in NEUTRAL_STOPS {
            let tail = if t.ends_with("-secondary") {
                format!(" (moves to a shade that reads at {}:1 on the surfaces)", js_num(if t.contains("icon") { NON_TEXT } else { TEXT }))
            } else if NEUTRAL_INSIDE.contains(&t) {
                " (the card surface of the other mode, for tooltips and toasts, at the nearest shade inside the ramp so it carries your color)".into()
            } else {
                String::new()
            };
            rows.push(format!("{t}: light shade {}, dark shade {}{tail}", js_num(l), js_num(d)));
        }
        for (t, [(l, la), (d, da)]) in NEUTRAL_TINTS {
            rows.push(format!("{t}: light shade {} at opacity {la}, dark shade {} at opacity {da}", js_num(l), js_num(d)));
        }
        let grounds = lift_grounds();
        for (g, what, parts) in &grounds {
            if !g.starts_with("--color-background-") {
                rows.push(format!("--color-text-secondary on {parts}: the shade nearest the secondary text's that reads at {}:1 on {what} and under a hover, as the official theme lifts it", js_num(TEXT)));
            }
        }
        if grounds.iter().any(|(g, _, _)| g.starts_with("--color-background-")) {
            rows.push(format!("--color-text-secondary on coloured cards: the shade nearest the secondary text's that reads at {}:1 on each card's fill, as the official theme lifts it", js_num(TEXT)));
        }
        return rows;
    }
    let word = if dial == "accent" { None } else { status_token(dial) };
    if dial != "accent" && word.is_none() {
        return vec![];
    }
    let t = |a: &str, b: &str| match word {
        Some(w) => a.replacen('$', w, 1),
        None => b.to_string(),
    };
    let on_first = if dial == "warning" { "near-black first in both modes" } else { "white first in light, near-black first in dark" };
    let mut rows = vec![
        format!("{}: the color you gave, exactly, in light, and in dark when text on it reads at {}:1 and it stands out from the dark page at {}:1; otherwise dark mode uses shade {}, or the shade nearest it that passes both, and the result says so. A light fill that stands out from the page at under {}:1 keeps your color, and the result says so", t("--color-$", "--color-accent"), js_num(TEXT), js_num(NON_TEXT), js_num(DARK_FILL), js_num(NON_TEXT)),
        format!("{}: the neutral color's white or near-black ({on_first}; pure white or black without a neutral color), whichever reads at {}:1 on the fill the theme uses", t("--color-on-$", "--color-on-accent"), js_num(TEXT)),
        format!("{} and {}: light shade {}, dark shade {} (moves to the nearest shade, darker or lighter, that reads at {}:1 on the surfaces and the muted tint)", t("--color-text-$", "--color-text-accent"), t("--color-icon-$", "--color-icon-accent"), js_num(TEXT_STOP[0]), js_num(TEXT_STOP[1]), js_num(TEXT)),
        match word {
            Some(w) => format!("--color-{w}-muted: light shade {}, dark shade {} at opacity {} over the surface, never the fill's own shade", js_num(STATUS_MUTED.0), js_num(STATUS_MUTED.1 .0), STATUS_MUTED.1 .1),
            None => format!("--color-accent-muted: light shade {}, dark shade {}, as the official neutral theme maps it, never the fill's own shade; secondary text on the parts that sit on it (selected items and rows, a dropzone, numbered citations) is lifted instead, to the gray nearest it that reads at {}:1 on the tint and under a hover: the neutral color's shades, else grays grown from the base theme's own secondary text", js_num(ACCENT_MUTED[0]), js_num(ACCENT_MUTED[1]), js_num(TEXT)),
        },
    ];
    match word {
        Some(w) => {
            rows.push(format!("--color-on-{w}-muted: light shade {}, dark shade {} (moves until it reads at {}:1 on the muted tint)", js_num(ON_MUTED[0]), js_num(ON_MUTED[1]), js_num(TEXT)));
            rows.push(format!("--color-border-{w}: light shade {}, dark shade {}", js_num(BORDER[0]), js_num(BORDER[1])));
        }
        None => {
            rows.push(format!("--focus-outline-color (the focus ring): the fill's shade, moved until it reads at {}:1 on the surfaces; with an exact --color-accent it follows that", js_num(NON_TEXT)));
            rows.push("links and selection read --color-text-accent and --color-accent; Core has no separate accent hover or pressed tokens (buttons tint with the overlay tokens, which the neutral dial sets)".into());
        }
    }
    rows.push(format!("an exact {} setting wins: the text on it is picked to read on your color, and the other tokens keep the generated shades", t("--color-$", "--color-accent")));
    rows
}

fn checks_of(pal: &Value) -> Vec<Obj> {
    pal.get("contrast").and_then(|c| c.as_array()).map(|a| a.iter().filter_map(|c| c.as_object().cloned()).collect()).unwrap_or_default()
}

/// `dialChecks(pal, dial, modes)`.
fn dial_checks(pal: &Value, dial: &str, modes: &[&str]) -> Vec<Obj> {
    checks_of(pal)
        .into_iter()
        .filter(|c| {
            let token = sval(c.get("token"));
            let family = pal.get("tokens").and_then(|t| t.get(&token)).and_then(|t| t.get("family")).and_then(|f| f.as_str());
            (family == Some(dial) || strs(c.get("dials")).iter().any(|d| d == dial)) && modes.contains(&sval(c.get("mode")).as_str())
        })
        .collect()
}

/// `checkNote(c, dial)`.
fn check_note(c: &Obj, dial: &str) -> String {
    match c.get("note").and_then(|n| n.as_str()).filter(|n| !n.is_empty()) {
        Some(n) => n.to_string(),
        None => format!(
            "{} reads at only {}:1 in {} on {} (needs {}:1) even at shade {}, the most contrasting one: pick a lighter or darker {dial}, or set {} exactly",
            sval(c.get("token")),
            sval(c.get("ratio")),
            sval(c.get("mode")),
            sval(c.get("against")),
            sval(c.get("needs")),
            mp::shade_text(mp::num_of(c.get("stop"))),
            sval(c.get("token"))
        ),
    }
}

/// `paletteCheckKey(c)`.
pub fn palette_check_key(c: &Obj) -> String {
    format!("palette|{}|{}|{}", sval(c.get("token")), sval(c.get("mode")), sval(c.get("against")))
}

/// `paletteFailures(pal, dial, modes)`: `{key, text, fix?}` of each.
pub fn palette_failures(pal: &Value, dial: &str, modes: &[&str]) -> Vec<Value> {
    if !truthy(Some(pal)) {
        return vec![];
    }
    dial_checks(pal, dial, modes)
        .into_iter()
        .filter(|c| !truthy(c.get("pass")))
        .map(|c| {
            let mut o = Map::new();
            o.insert("key".into(), lit(&palette_check_key(&c)));
            o.insert("text".into(), lit(&check_note(&c, dial)));
            if let Some(f) = c.get("fix").filter(|f| truthy(Some(f))) {
                o.insert("fix".into(), f.clone());
            }
            Value::Object(o)
        })
        .collect()
}

/// `paletteFailedKeys(pal)`.
pub fn palette_failed_keys(pal: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in checks_of(pal).iter().filter(|c| !truthy(c.get("pass"))) {
        let k = palette_check_key(c);
        if !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

/// `pairWords(pair)`.
fn pair_words(pair: &Value) -> String {
    let g = |k: &str| sval(pair.get(k));
    match g("kind").as_str() {
        "category" => format!("{} category text", g("hue")),
        "status" => {
            if truthy(pair.get("tint")) {
                format!("text on the {} tint", g("role"))
            } else {
                format!("text on {}", g("role"))
            }
        }
        _ => {
            let block = g("block");
            let which = crate::commands::experimental::theme_editor::jsr::exec(r"^(?:variant|color):(.+)$", "", &block).and_then(|m| m[1].clone()).unwrap_or_else(|| block.replacen(':', " ", 1));
            let prop = g("prop");
            let role = if prop == "color" { "text".to_string() } else { format!("{} text", prop.strip_prefix("--color-text-").unwrap_or(&prop)) };
            format!("the {}{}'s {role}", if which == "base" { String::new() } else { format!("{which} ") }, g("part").replace('-', " "))
        }
    }
}

/// `categoryNotes(pal, dial, slug, vibrancyRuns)`.
pub fn category_notes(pal: &Value, dial: &str, slug: &str, vibrancy_runs: bool) -> Vec<String> {
    let Some(c) = pal.get("categories").filter(|c| truthy(Some(c))) else { return vec![] };
    let mut out = Vec::new();
    let has_code = pal.get("tokens").and_then(|t| t.as_object()).map(|t| t.keys().any(|k| k.starts_with("--color-syntax-"))).unwrap_or(false);
    let derived: Vec<&str> = [
        (sval(c.get("badges")) == "derived").then_some("category colors (badges, tokens and card tints)"),
        (sval(c.get("chart")) == "derived").then_some("chart colors"),
        has_code.then_some("code colors"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if dial == "accent" && !derived.is_empty() {
        let joined = derived.join(", ");
        let joined = match joined.rfind(", ") {
            Some(i) if !joined[i + 2..].contains(',') => format!("{} and {}", &joined[..i], &joined[i + 2..]),
            _ => joined,
        };
        out.push(format!("{joined} grow from Core's hues at your accent's strength and the palette's vibrancy, so they match the look; card tints stay tints that the page's text reads on where a shade allows, code reads at 4.5:1 on its background, and an exact --color-<role>-<hue>, --color-data-* or --color-syntax-* setting wins"));
    }
    let limits = strs(c.get("limits"));
    let moved = strs(c.get("moved"));
    if !limits.is_empty() || !moved.is_empty() {
        let vib = mp::num_of(pal.get("vibrancy"));
        let apart = if truthy(c.get("alike")) && vibrancy_runs && vib < 100.0 { format!("; a higher vibrancy draws the hues apart: {P} set {slug} vibrancy more") } else { String::new() };
        let moves = if moved.is_empty() { String::new() } else { format!("{}{}", moved[0], if moved.len() > 1 { format!(", and {} more moved apart", moved.len() - 1) } else { String::new() }) };
        let mut parts = limits.clone();
        if !moves.is_empty() {
            parts.push(moves);
        }
        out.push(format!(
            "category and chart colors follow your look: {}{apart}{}",
            parts.join("; "),
            if truthy(c.get("unread")) { "; an exact setting of a color that does not read chooses it" } else { "" }
        ));
    }
    let cvd: Vec<Obj> = pal.get("cvd").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_object().cloned()).collect()).unwrap_or_default();
    let mut said: Vec<String> = Vec::new();
    for c in &cvd {
        let (a, b) = (sval(c.get("a")), sval(c.get("b")));
        let id = format!("{a}|{b}");
        if said.contains(&id) {
            continue;
        }
        said.push(id);
        let same: Vec<&Obj> = cvd.iter().filter(|x| sval(x.get("a")) == a && sval(x.get("b")) == b).collect();
        let mut visions: Vec<String> = Vec::new();
        let mut pages: Vec<String> = Vec::new();
        for x in &same {
            let v = format!("{} ({})", sval(x.get("vision")), sval(x.get("mode")));
            if !visions.contains(&v) {
                visions.push(v);
            }
            let ps = match x.get("pages").filter(|p| truthy(Some(p))) {
                Some(p) => strs(Some(p)),
                None => x.get("page").filter(|p| truthy(Some(p))).map(|p| vec![sval(Some(p))]).unwrap_or_default(),
            };
            for p in ps {
                if !pages.contains(&p) {
                    pages.push(p);
                }
            }
        }
        let colors = strs(c.get("colors"));
        let p0 = hex_to_oklch(&colors[0]);
        let p1 = hex_to_oklch(&colors[1]);
        let mut found = None;
        'search: for d in [0.06, 0.09, 0.12, 0.15, 0.18, 0.21, 0.24, 0.27, 0.3] {
            for (who, way) in [(1, 1.0), (1, -1.0), (0, 1.0), (0, -1.0)] {
                let (me, other) = if who == 1 { (p1, p0) } else { (p0, p1) };
                let sign = (if me.l >= other.l { 1.0 } else { -1.0 }) * way;
                let l = me.l + sign * d;
                if !(0.15..=0.95).contains(&l) {
                    continue;
                }
                let to = oklch_clamped_hex(l, me.c, me.h);
                if !pages.iter().all(|pg| contrast_ratio(&to, pg) >= NON_TEXT) {
                    continue;
                }
                let role = if who == 1 { b.clone() } else { a.clone() };
                let mut pair = IndexMap::new();
                pair.insert(a.clone(), if role == a { to.clone() } else { colors[0].clone() });
                pair.insert(b.clone(), if role == b { to.clone() } else { colors[1].clone() });
                if cvd_clashes(&pair).iter().any(|x| x.0 == a && x.1 == b) {
                    continue;
                }
                found = Some((role, to, sign > 0.0));
                break 'search;
            }
        }
        let line = match &found {
            Some((role, to, lighter)) => {
                let d = if role == "error" { "danger" } else { role.as_str() };
                format!("a {} {d} keeps the colors apart: {P} set {slug} {d} {}", if *lighter { "lighter" } else { "darker" }, crate::discovery::package_manager::quote_command_argument(to))
            }
            None => "no lighter or darker shade of either keeps both standing out from the page; pick a status color of another hue".into(),
        };
        out.push(format!("for color-blind readers, the {a} and {b} fills may look alike ({}: {}); {line}", visions.join(", "), colors.join(" and ")));
    }
    let code = strs(pal.get("code"));
    if !code.is_empty() {
        let many = code.len() > 1;
        out.push(format!("{} {} the base theme's: no shade of {} color reads at 4.5:1 on the code background and the page", code.join(", "), if many { "keep" } else { "keeps" }, if many { "their" } else { "its" }));
    }
    let held: Vec<Obj> = pal.get("kept").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_object().cloned()).collect()).unwrap_or_default();
    if !held.is_empty() {
        let mut tokens: Vec<String> = Vec::new();
        let mut pairs: Vec<String> = Vec::new();
        for h in &held {
            let t = sval(h.get("token"));
            if !tokens.contains(&t) {
                tokens.push(t);
            }
            let p = format!("{} ({})", pair_words(h.get("pair").unwrap_or(&Value::Null)), sval(h.get("mode")));
            if !pairs.contains(&p) {
                pairs.push(p);
            }
        }
        out.push(format!(
            "{} of the colors the look grows keep the base theme's where the base theme draws its own text with them, so it stays readable: {}{}",
            tokens.len(),
            pairs.iter().take(3).cloned().collect::<Vec<_>>().join(", "),
            if pairs.len() > 3 { format!(", and {} more", pairs.len() - 3) } else { String::new() }
        ));
    }
    let st = pal.get("statuses");
    let grown: Vec<&str> = ["info", "success", "warning", "danger"].into_iter().filter(|r| st.and_then(|s| s.get("roles")).and_then(|x| x.get(*r)).and_then(|v| v.as_str()) == Some("derived")).collect();
    if dial == "accent" && !grown.is_empty() {
        let many = grown.len() > 1;
        out.push(format!(
            "{} {} from the base theme's {} at your accent's strength and the palette's vibrancy, kept apart from your accent where a shade allows (badges, banners, status dots, field status); an exact setting of {} chooses it",
            grown.join(", "),
            if many { "grow" } else { "grows" },
            if many { "hues" } else { "hue" },
            if many { "one" } else { "it" }
        ));
    }
    let why = strs(st.and_then(|s| s.get("why")));
    if !why.is_empty() {
        let short = strs(st.and_then(|s| s.get("short")));
        out.push(format!("status colors follow your look: {}; to choose one: {}", why.join("; "), short.iter().map(|r| format!("{P} set {slug} {r} <color>")).collect::<Vec<_>>().join(", ")));
    }
    out
}

/// `paletteNotes(pal, dial, slug, modes, vibrancyRuns)`.
pub fn palette_notes(pal: &Value, dial: &str, slug: &str, modes: &[&str], vibrancy_runs: bool) -> Vec<String> {
    if !truthy(Some(pal)) {
        return vec![];
    }
    let f = palette_files(slug);
    let token = palette_token(dial);
    let main = pal.get("tokens").and_then(|t| t.get(&token)).filter(|v| truthy(Some(v)));
    let exact = pal.get("exact").and_then(|t| t.get(&token)).filter(|v| truthy(Some(v)));
    let mut notes = Vec::new();
    if let Some(exact) = exact {
        let shown: Vec<String> = modes
            .iter()
            .filter(|m| truthy(exact.get(**m)))
            .map(|m| format!("{}{}", sval(exact.get(*m)), if modes.len() > 1 { format!(" in {m}") } else { String::new() }))
            .collect();
        notes.push(format!(
            "{token} uses your exact setting ({}), not the generated {dial} shade: an exact setting wins{}{}",
            shown.join(" and "),
            if dial == "neutral" { "" } else { "; the text on it is picked to read on your color" },
            if dial == "accent" { ", and the focus ring keeps following it" } else { "" }
        ));
    }
    let unread = pal.get("unread").and_then(|u| u.get(&token)).filter(|v| truthy(Some(v)));
    if let Some(u) = unread {
        notes.push(format!(
            "{token} keeps your exact setting ({}), which the editor cannot read as one color{}: an exact setting wins, so the generated {dial} shade does not show{}",
            sval(Some(u)),
            if exact.is_some() { " in every mode" } else { "" },
            if dial == "neutral" { "" } else { " there, and the text on it is not checked against your color: set a fixed color, or set the text color on it exactly" }
        ));
    } else if let (None, Some(main)) = (exact, main) {
        let part = |m: &str| {
            let h = &main[m];
            if truthy(h.get("exact")) {
                if m == "dark" && modes.len() > 1 {
                    "the same exact color in dark".to_string()
                } else {
                    format!("your exact color ({}, {dial} shade {}) in {m}", sval(h.get("color")), mp::shade_text(mp::num_of(h.get("stop"))))
                }
            } else {
                format!("{dial} shade {} ({}) in {m}", mp::shade_text(mp::num_of(h.get("stop"))), sval(h.get("color")))
            }
        };
        notes.push(format!("{token} uses {}", modes.iter().map(|m| part(m)).collect::<Vec<_>>().join(" and ")));
    }
    let given = pal.get("families").and_then(|f| f.as_array()).and_then(|a| a.iter().find(|x| x.get("dial").and_then(|d| d.as_str()) == Some(dial)));
    if let Some(g) = given {
        let value = sval(g.get("value"));
        if crate::commands::experimental::theme_editor::css_color::is_clipped(&value) {
            let near = seed_of(&value).unwrap_or_else(|| "null".into());
            notes.push(match g.get("source").filter(|s| truthy(Some(s))) {
                Some(src) => format!("your {dial} {value} is outside the colors every screen shows (sRGB); the nearest one is {near}, but the {} your theme source sets, {}, is used", sval(Some(src)), sval(g.get("seed"))),
                None => format!("your {dial} {value} is outside the colors every screen shows (sRGB), so the nearest one, {near}, is used"),
            });
        }
    }
    for c in dial_checks(pal, dial, modes) {
        let note = c.get("note").and_then(|n| n.as_str()).filter(|n| !n.is_empty());
        if note.is_some() || !truthy(c.get("pass")) {
            notes.push(check_note(&c, dial));
        } else if mp::num_of(c.get("stop")) != mp::num_of(c.get("preferred")) {
            notes.push(format!(
                "{} uses shade {} in {}, not {}, so it reads at {}:1 on {}",
                sval(c.get("token")),
                mp::shade_text(mp::num_of(c.get("stop"))),
                sval(c.get("mode")),
                mp::shade_text(mp::num_of(c.get("preferred"))),
                sval(c.get("ratio")),
                sval(c.get("against"))
            ));
        }
    }
    notes.extend(category_notes(pal, dial, slug, vibrancy_runs));
    notes.push(format!("the generated colors are in {}, made from {} (receipt: {}); the theme imports only the shades it uses, from {}", f.palette, f.config, f.receipt, f.refs));
    notes
}

fn is_code_token(t: &str) -> bool {
    t == "--color-overlay" || t.strip_prefix("--color-syntax-").map(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_lowercase())).unwrap_or(false)
}

/// `lookCollapsed(lines, statusWords, exact)`: `(lines, look)`.
pub fn look_collapsed(lines: &[String], status_words: &[String], exact: &[String]) -> (Vec<String>, Vec<String>) {
    let token_of = |c: &str| c.split(|ch: char| ch == ':' || crate::commands::experimental::theme_editor::jsr::is_ws(ch)).next().unwrap_or("").to_string();
    let words = if status_words.is_empty() { "(?!)".to_string() } else { status_words.join("|") };
    let status = format!("^--color-(?:(?:on|text|icon|border)-)?(?:{words})(?:-muted)?$");
    let folded = |c: &str| crate::commands::experimental::theme_editor::jsr::test(&status, "", &token_of(c)) && !exact.contains(&token_of(c));
    let status_lines: Vec<String> = lines.iter().filter(|c| folded(c)).cloned().collect();
    let rest: Vec<String> = lines.iter().filter(|c| !folded(c)).cloned().collect();
    let counted = |c: &str| mp::is_look_token(&token_of(c)) && !exact.contains(&token_of(c));
    let look: Vec<String> = rest.iter().filter(|c| counted(c)).cloned().collect();
    let code = look.iter().filter(|c| is_code_token(&token_of(c))).count();
    let badges = look.iter().filter(|c| !token_of(c).starts_with("--color-data-") && !is_code_token(&token_of(c))).count();
    let chart = look.len() - badges - code;
    let mut out: Vec<String> = rest.iter().filter(|c| !counted(c)).cloned().collect();
    if badges > 0 {
        out.push(format!("category colors (badges, tokens and card tints): {badges} values moved with the look"));
    }
    if chart > 0 {
        out.push(format!("chart colors: {chart} values moved with the look"));
    }
    if code > 0 {
        out.push(format!("code colors and the overlay: {code} values moved with the look"));
    }
    if !status_lines.is_empty() {
        out.push(format!("status colors ({}): {} values moved with the look", status_words.join(", "), status_lines.len()));
    }
    let mut all_look = look;
    all_look.extend(status_lines);
    (out, all_look)
}
