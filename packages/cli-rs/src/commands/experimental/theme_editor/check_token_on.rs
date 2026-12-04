//! Port of the compiler's `checkTokenOn(theme, target, token, value, P,
//! when, also)` (`_compiler.mjs`): whether a part reads a token set on it,
//! and when it does not (or only in a look it is not drawn in by default),
//! the refusal with the tokens it does read for that and the property that
//! sets it directly.

use super::compile::js::{strs, uniq};
use super::compile::parts::{at_of, contains, own_of, rec, rec_field, target};
use super::compiler::{Compiler, Read};
use super::context::Ctx;
use super::jsr;
use super::tables::HOW;
use crate::discovery::package_manager::quote_command_argument as q;

/// A `checkTokenOn` refusal (`CheckFailure`).
#[derive(Debug, Clone, Default)]
pub struct CheckFailure {
    pub message: String,
    pub run: Vec<String>,
    pub also: Vec<String>,
    /// Said, and the setting stands.
    pub soft: bool,
    /// The tokens the parts the target holds read in its place.
    pub held: Vec<String>,
}

/// `fmtWhen(w)`.
pub fn fmt_when(w: &[String]) -> String {
    if w.iter().any(|x| x.is_empty()) || w.is_empty() {
        return String::new();
    }
    let shown: Vec<&String> = w.iter().filter(|x| !x.is_empty()).take(3).collect();
    format!(" (when {}{})", shown.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" | "), if w.len() > 3 { " | ..." } else { "" })
}

/// `statusNote(target, tok)`.
pub fn status_note(ctx: &Ctx, target_name: &str, tok: &str) -> String {
    const STATUS: &str = r"-(info|success|warning|error)(-|$)";
    let has_status = target(ctx, target_name).map(|t| strs(t.get("props")).iter().any(|p| p == "status")).unwrap_or(false);
    match jsr::exec(STATUS, "", tok) {
        Some(m) if has_status => format!(" [status {}; other statuses: same name with success|warning|error]", m[1].clone().unwrap_or_default()),
        _ => String::new(),
    }
}

/// `DIRECT[g]`: the property that sets a group's look directly.
fn direct(g: &str) -> Option<String> {
    super::prop_problem::part_table("direct").get(g).and_then(|v| v.as_str()).map(String::from)
}

/// `C.checkTokenOn(theme, target, token, value, P, when, also)`.
#[allow(clippy::too_many_arguments)]
pub fn check_token_on(ctx: &Ctx, theme: &str, target_name: &str, token: &str, value: &str, p: &str, when: Option<&str>, also: &str) -> Option<CheckFailure> {
    let c = &ctx.c;
    if rec(ctx, target_name).is_none() {
        return Some(CheckFailure {
            soft: true,
            message: format!("There is no compiled record of what {target_name} reads (it did not render in the catalog), so this change could not be checked."),
            ..Default::default()
        });
    }
    let g = Compiler::group_of_token(token);
    let whens: Vec<(String, String)> = when.unwrap_or("").split('+').map(|w| {
        let mut b = w.split(':');
        (b.next().unwrap_or("").to_string(), b.next().unwrap_or("").to_string())
    }).filter(|(a, b)| !a.is_empty() && !b.is_empty()).collect();
    let (w_prop, w_val) = whens.first().cloned().unwrap_or_default();
    let all = c.all_reads(target_name);
    let own = own_of(ctx, target_name);
    let conds_of = |tok: &str| -> Vec<String> { own.map(|o| o.values().flat_map(|x| strs(x.get("tokens").and_then(|t| t.get(tok)))).collect()).unwrap_or_default() };
    let inside_reads = |tok: &str| !strs(rec_field(ctx, target_name, "inside").and_then(|i| i.get(tok))).is_empty();
    if !w_prop.is_empty() && !w_val.is_empty() && all.contains_key(token) {
        let conds = conds_of(token);
        let in_variant = |cnd: &str| {
            let attrs: Vec<&str> = cnd.split(' ').next().unwrap_or("").split(',').collect();
            whens.iter().all(|(p, v)| match attrs.iter().find(|a| a.starts_with(&format!("{p}="))) {
                None => true,
                Some(a) => *a == format!("{p}={v}"),
            })
        };
        let inside = strs(rec_field(ctx, target_name, "line")).is_empty() && inside_reads(token);
        if !conds.is_empty() && !conds.iter().any(|x| in_variant(x)) && !inside {
            let there: Vec<String> = uniq(own.map(|o| {
                o.values()
                    .flat_map(|x| {
                        x.get("tokens").and_then(|t| t.as_object()).map(|t| t.iter().filter(|(_, cs)| strs(Some(cs)).iter().any(|y| in_variant(y))).map(|(k, _)| k.clone()).collect::<Vec<_>>()).unwrap_or_default()
                    })
                    .filter(|t| Compiler::group_of_token(t) == g && t.starts_with("--color-") == token.starts_with("--color-"))
                    .collect::<Vec<_>>()
            }).unwrap_or_default());
            return Some(CheckFailure {
                message: format!(
                    "{target_name} ({w_prop} {w_val}) never reads {token}: only its other {w_prop}s do.{}",
                    if there.is_empty() { String::new() } else { format!(" There it reads {}.", there.iter().take(4).cloned().collect::<Vec<_>>().join(", ")) }
                ),
                run: there.iter().take(3).map(|t| format!("{p} set {theme} {t} {} --on {target_name} --when {}{also}", q(value), when.unwrap_or(""))).collect(),
                ..Default::default()
            });
        }
    }
    if w_prop.is_empty() && all.contains_key(token) && (g == Some("text") || g == Some("background")) {
        let conds = conds_of(token);
        let attrs_of = |cnd: &str| cnd.split(' ').next().unwrap_or("").to_string();
        let side = if g == Some("text") { "fg" } else { "bg" };
        let drawn: Vec<String> = uniq(c.pairs.iter().filter(|pr| pr.get(side).and_then(|f| f.get("target")).and_then(|t| t.as_str()) == Some(target_name)).filter_map(|pr| pr.get(side).and_then(|s| s.get("tokens")).and_then(|t| t.get(0)).and_then(|t| t.as_str()).map(String::from)).filter(|t| !t.is_empty()));
        if !conds.is_empty() && conds.iter().all(|x| attrs_of(x).contains('=')) && !drawn.is_empty() && !drawn.iter().any(|d| d == token) && !inside_reads(token) {
            let named = uniq(conds.iter().flat_map(|x| attrs_of(x).split(',').map(|a| a.replacen('=', ":", 1)).collect::<Vec<_>>()));
            let v = q(value);
            return Some(CheckFailure {
                soft: true,
                message: format!(
                    "{target_name} reads {token} only when {}; as drawn by default it reads {}, so this changes nothing in its default look. For the default look: {p} set {theme} {} {v} --on {target_name}{also}; for {} alone: {p} set {theme} {token} {v} --on {target_name} --when {}{also}",
                    named.join(" or "),
                    drawn.join(", "),
                    drawn[0],
                    named[0],
                    named[0]
                ),
                run: vec![format!("{p} set {theme} {} {v} --on {target_name}{also}", drawn[0]), format!("{p} set {theme} {token} {v} --on {target_name} --when {}{also}", named[0])],
                ..Default::default()
            });
        }
    }
    if all.contains_key(token) {
        let fed = c.feeds(target_name, token);
        let wanted: Vec<&str> = match g {
            Some("text") => vec!["color", "fill"],
            Some("background") => vec!["background-color", "background", "background-image"],
            _ => vec![],
        };
        let clear = ["background-color", "background"].iter().any(|prop| strs(own.and_then(|o| o.get(*prop)).and_then(|x| x.get("values"))).iter().any(|v| v == "transparent") && !at_of(ctx, target_name, prop).map_or(false, |m| m.values().any(|v| v.as_str() == Some("transparent"))));
        if g == Some("background") && clear && fed.iter().any(|f| f.part == target_name && wanted.contains(&f.prop.as_str())) {
            let wf = when.filter(|w| !w.is_empty()).map(|w| format!(" --when {w}")).unwrap_or_default();
            return Some(CheckFailure {
                soft: true,
                message: format!(
                    "{target_name} is also drawn with no fill of its own inside another part (main content in an app shell is transparent, and the shell's fill shows), so there {token} colors only what inside {target_name} reads it, not {target_name} itself. To paint {target_name} itself everywhere: {p} set {theme} background-color {} --on {target_name}{wf}{also}",
                    q(value)
                ),
                run: vec![format!("{p} set {theme} background-color {} --on {target_name}{wf}{also}", q(value))],
                ..Default::default()
            });
        }
        return None;
    }
    let kind_of = |t: &str| -> String {
        if t.contains("family") {
            "family".into()
        } else if t.contains("weight") {
            "weight".into()
        } else if jsr::test("leading|line-height", "", t) {
            "leading".into()
        } else if jsr::test("tracking|letter-spacing", "", t) {
            "tracking".into()
        } else {
            c.type_of(t).to_string()
        }
    };
    let reads: Vec<Read> = match g {
        Some(g) => c.part_reads(target_name, Some(g)).into_iter().filter(|r| kind_of(&r.token) == kind_of(token)).collect(),
        None => vec![],
    };
    let v = q(value);
    let mut run: Vec<String> = reads.iter().take(3).map(|r| format!("{p} set {theme} {} {v} --on {target_name}{}", r.token, if fmt_when(&r.when).is_empty() { String::new() } else { format!("   #{}", fmt_when(&r.when)) })).collect();
    let direct_prop: Option<String> = match g {
        Some("font") => Some(
            if jsr::test("-(size)$|font-size-", "", token) {
                "font-size"
            } else if jsr::test("-leading$", "", token) {
                "line-height"
            } else if jsr::test("-tracking$", "", token) {
                "letter-spacing"
            } else if token.contains("family") {
                "font-family"
            } else {
                "font-weight"
            }
            .to_string(),
        ),
        Some(g) => direct(g),
        None => None,
    };
    let kids: Vec<String> = match g {
        Some(g) => contains(ctx, target_name).into_iter().filter(|k| !c.part_reads(k, Some(g)).is_empty()).take(4).collect(),
        None => vec![],
    };
    let kid_tokens: Vec<String> = if !reads.is_empty() || g != Some("font") { vec![] } else { uniq(kids.iter().flat_map(|k| c.part_reads(k, g).into_iter().filter(|r| kind_of(&r.token) == kind_of(token)).map(|r| r.token).collect::<Vec<_>>())).into_iter().take(3).collect() };
    run.extend(kid_tokens.iter().map(|t| format!("{p} set {theme} {t} {v} --on {target_name}")));
    if let (Some(d), true) = (&direct_prop, kid_tokens.is_empty()) {
        run.push(format!("{p} set {theme} {d} {v} --on {target_name}   # sets it directly, whatever token it uses"));
    }
    let what = match g {
        Some(g) => format!(
            "{target_name}'s {g} comes from {}",
            if !reads.is_empty() {
                reads.iter().take(4).map(|r| format!("{}{}{}", r.token, fmt_when(&r.when), status_note(ctx, target_name, &r.token))).collect::<Vec<_>>().join(", ")
            } else if !kid_tokens.is_empty() {
                format!("no token; the parts inside it read {} for theirs, so set {} on {target_name}", kid_tokens.join(", "), if kid_tokens.len() > 1 { "those" } else { "that" })
            } else {
                "no token, so set the property directly".to_string()
            }
        ),
        None => format!("{target_name} reads: {}", all.keys().take(8).cloned().collect::<Vec<_>>().join(", ")),
    };
    Some(CheckFailure {
        message: format!("{target_name} never reads {token}. {what}."),
        run,
        held: kid_tokens,
        also: if kids.is_empty() { vec![] } else { vec![format!("parts inside {target_name} with their own {}: {} ({HOW} {})", g.unwrap_or(""), kids.join(", "), kids[0])] },
        soft: false,
    })
}
