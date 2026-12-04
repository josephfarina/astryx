//! The set flow's part settings (`_check.mjs`, `_edit.mjs`): the border a
//! border color brings to a part that draws none (`borderFor`, with
//! `drawsLineAround`, `bordersBeyondCore`, `defaultLook`, `seamOnly`, and
//! where it goes, `broughtBorderAt`; `turnsBorderOff`), and the paints a
//! fill or color set on the plain part covers (`coveredPaints`).

use super::check::Flags;
use super::check_part::{with, BORDER_TO_COLOR};
use super::compile::js::{js_str, strs, tf, truthy, Obj};
use super::compile::parts::{parts_of, rec, rec_field, target};
use super::context::Ctx;
use super::css_color::CSS_WIDE;
use super::err::R;
use super::jsr;
use super::part_refusals::{border_set_to_none, draws_line, BORDER_COLOR_PROP};
use super::types::ThemeData;
use crate::json::Value;

const NATIVE_BORDER_TAGS: [&str; 7] = ["button", "input", "textarea", "select", "fieldset", "hr", "iframe"];

fn parts(ctx: &Ctx, s: &Obj) -> Vec<String> {
    parts_of(ctx, s, None)
}

/// `defaultLook(ctx, part)`: the part's documented default variant, as
/// `variant:<value>`, when the part records that variant.
pub fn default_look(ctx: &Ctx, part: &str) -> Option<String> {
    let values = super::compile::parts::variant_values(ctx, part).get("variant").cloned().unwrap_or_default();
    if values.is_empty() {
        return None;
    }
    let class = format!("astryx-{part}");
    for info in ctx.project.components().values() {
        let ok = info.get("targets").and_then(|t| t.as_array()).map(|t| t.iter().any(|x| x.get("className").and_then(|c| c.as_str()) == Some(class.as_str()))).unwrap_or(false);
        if !ok {
            continue;
        }
        let d = info.get("props").and_then(|p| p.get("variant")).and_then(|v| v.get("default")).filter(|v| !v.is_null()).map(|v| js_str(Some(v))).unwrap_or_default();
        let v = d.replace(['\'', '"'], "");
        if values.contains(&v) {
            return Some(format!("variant:{v}"));
        }
    }
    None
}

/// `seamOnly(C, part, when)`: every border side drawn at rest in a look is
/// cleared on the first child.
fn seam_only(ctx: &Ctx, part: &str, when: Option<&str>) -> bool {
    let v = jsr::replace("^variant:", "", when.unwrap_or(""), "");
    let blank = |x: &str| jsr::test(r"^\s*(?:0(?:px)?|none)\s*$", "", x);
    let Some(at) = rec_field(ctx, part, "at").and_then(|a| a.as_object()) else { return false };
    let mut drawn: Vec<(&crate::json::Map<String, Value>, String)> = vec![];
    for (prop, rules) in at {
        if !jsr::test(r"^border(?:-[a-z-]+)?-width$", "", prop) {
            continue;
        }
        let Some(rules) = rules.as_object() else { continue };
        for (sel, val) in rules {
            if !jsr::test(r"[\s:]", "", sel) && !blank(&js_str(Some(val))) && (v.is_empty() || !jsr::test("(?:^|,)variant=", "", sel) || sel.split(',').any(|x| x == format!("variant={v}"))) {
                drawn.push((rules, sel.clone()));
            }
        }
    }
    !drawn.is_empty() && drawn.iter().all(|(rules, sel)| blank(&js_str(rules.get(&format!("{sel} :first-child")))))
}

/// `drawsLineAround(ctx, part, state, when)`.
pub fn draws_line_around(ctx: &Ctx, part: &str, state: Option<&str>, when: Option<&str>) -> bool {
    let look = when.map(String::from).or_else(|| default_look(ctx, part));
    let p = [part.to_string()];
    let line = draws_line(ctx, &p, "border", None, look.as_deref()) || (state.is_some() && draws_line(ctx, &p, "border", state, look.as_deref()));
    line && !seam_only(ctx, part, look.as_deref())
}

/// `bordersBeyondCore(ctx, data, s, part)`: a border the part draws from
/// outside Core's own rules.
fn borders_beyond_core(ctx: &Ctx, data: &ThemeData, s: &Obj, part: &str) -> bool {
    let Some(r) = rec(ctx, part) else { return true };
    let wp = js_str(s.get("when")).replace("undefined", "");
    let wp = wp.split(':').next().unwrap_or("").to_string();
    let edge_prop = r"^border(?:-(?:top|right|bottom|left|block|inline)(?:-(?:start|end))?)?(?:-(?:width|style))?$";
    let blank = |v: &str| jsr::test(r"^\s*(?:none|hidden|0(?:px|rem|em)?)\s*$", "i", v) || jsr::test(r"^\s*(?:none|hidden)\b", "i", v);
    let recorded = r.get("at").and_then(|a| a.as_object()).map(|a| a.keys().any(|p| jsr::test(edge_prop, "", p))).unwrap_or(false);
    if !recorded && strs(r.get("tags")).iter().any(|t| NATIVE_BORDER_TAGS.contains(&t.as_str())) {
        return true;
    }
    fn draws_in(b: &Value, blank: &dyn Fn(&str) -> bool) -> bool {
        match b.as_object() {
            Some(o) => o.iter().any(|(k, v)| if v.is_object() { draws_in(v, blank) } else { super::jsv::truthy(Some(v)) && jsr::test(r"^border(?:Top|Right|Bottom|Left|Block|Inline)?(?:Start|End)?(?:Width|Style)?$", "", k) && !blank(&js_str(Some(v))) }),
            None => false,
        }
    }
    let base = ctx.run.borrow().base.clone();
    if let Some(blocks) = base.as_ref().and_then(|b| b.get("components")).and_then(|c| c.get(part)).and_then(|p| p.as_object()) {
        for (k, b) in blocks {
            if (k == "base" || wp.is_empty() || Some(k.as_str()) == tf(s, "when")) && draws_in(b, &blank) {
                return true;
            }
        }
    }
    let style_word = r"(?:^|\s)(?:solid|dashed|dotted|double|groove|ridge|inset|outset)(?:\s|$)";
    data.settings.iter().any(|x| {
        let x = &x.fields;
        let thing = js_str(x.get("thing"));
        let value = js_str(x.get("value"));
        tf(x, "source") == Some("property")
            && jsr::test(edge_prop, "", &thing)
            && !jsr::test("-width$", "", &thing)
            && (jsr::test("-style$", "", &thing) || jsr::test(style_word, "i", &value))
            && !blank(&value)
            && (!truthy(x, "when") || !truthy(s, "when") || x.get("when") == s.get("when"))
            && (!truthy(x, "state") || x.get("state") == s.get("state"))
            && (!truthy(x, "mode") || x.get("mode") == s.get("mode"))
            && parts(ctx, x).iter().any(|p| p == part)
    })
}

/// `borderFor(ctx, slug, data, s)`: the border a border color brings to
/// the part it is set on, when the part draws none there.
pub fn border_for(ctx: &Ctx, slug: &str, data: &ThemeData, s: &Obj) -> R<Option<Obj>> {
    if ctx.unchecked_now().is_some() || !truthy(s, "on") || tf(s, "source") != Some("property") {
        return Ok(None);
    }
    if !jsr::test(BORDER_COLOR_PROP, "", &js_str(s.get("thing"))) {
        return Ok(None);
    }
    let value = match s.get("value") {
        None | Some(Value::Null) => String::new(),
        v => js_str(v),
    };
    if CSS_WIDE.contains(&jsr::trim(&value).to_lowercase().as_str()) {
        return Ok(None);
    }
    let all = parts(ctx, s);
    let when = tf(s, "when").map(String::from);
    let draws = |t: &str| {
        let look = when.clone().or_else(|| default_look(ctx, t));
        let x = match &look {
            Some(l) => with(s, &[("when", Some(l))]),
            None => with(s, &[("when", None)]),
        };
        draws_line_around(ctx, t, tf(s, "state"), when.as_deref()) || borders_beyond_core(ctx, data, &x, t)
    };
    if all.is_empty() || all.iter().any(|t| draws(t) || border_set_to_none(ctx, data, s, t).is_some()) {
        return Ok(None);
    }
    let f = Flags { on: tf(s, "on").map(String::from), when: when.clone(), only: truthy(s, "only"), ..Default::default() };
    let mut edge = super::check::check_setting(ctx, slug, data, "border", Some(BORDER_TO_COLOR), &f, false)?;
    let seam = all.iter().any(|t| {
        let look = when.clone().or_else(|| default_look(ctx, t));
        draws_line(ctx, &[t.clone()], "border", None, look.as_deref())
    });
    if let (Some(mode), true) = (tf(s, "mode"), seam) {
        edge.insert("mode".into(), Value::String(mode.to_string()));
    }
    Ok(Some(edge))
}

/// `turnsBorderOff(x)`.
pub fn turns_border_off(x: &Obj) -> bool {
    jsr::test(r"^border(?:-(?:top|right|bottom|left|block|inline)(?:-(?:start|end))?)?(?:-(?:width|style))?$", "", &js_str(x.get("thing")))
        && jsr::split(r"\s+", "", jsr::trim(&match x.get("value") {
            None | Some(Value::Null) => String::new(),
            v => js_str(v),
        }))
        .iter()
        .any(|t| jsr::test("^(?:none|hidden|0(?:px|rem|em)?)$", "i", t))
}

/// `broughtBorderAt(ctx, settings, edge)`: where a border a color brings
/// goes in the theme's settings.
pub fn brought_border_at(ctx: &Ctx, settings: &[Obj], edge: &Obj) -> usize {
    let all = parts(ctx, edge);
    settings
        .iter()
        .position(|x| {
            let thing = js_str(x.get("thing"));
            tf(x, "source") == Some("property")
                && (jsr::test(r"^border(?:-(?:top|right|bottom|left|block|inline)(?:-(?:start|end))?)?(?:-(?:width|style))?$", "", &thing) || jsr::test(BORDER_COLOR_PROP, "", &thing))
                && (!truthy(x, "when") || !truthy(edge, "when") || x.get("when") == edge.get("when"))
                && parts(ctx, x).iter().any(|t| all.contains(t))
        })
        .unwrap_or(settings.len())
}

/// One paint `coveredPaints` names.
#[derive(Debug, Clone)]
pub struct Covered {
    pub token: String,
    pub flags: Option<String>,
    pub cond: String,
}

/// `coveredPaints(ctx, part, prop)`: the paints Core gives a part in its
/// variants and states at rest, which the property set on the plain part
/// covers, and the token the plain part reads at rest.
pub fn covered_paints(ctx: &Ctx, part: &str, prop: &str) -> (Option<String>, Vec<Covered>) {
    let c = &ctx.c;
    let group = c.group_of_prop(prop).map(String::from);
    let props: Vec<&str> = if prop.starts_with("background") { vec!["background-color", "background"] } else { vec![prop] };
    let t = target(ctx, part);
    let reads: Vec<_> = match &group {
        Some(g) => c.part_reads(part, Some(g)).into_iter().filter(|r| r.props.iter().any(|x| props.contains(&x.as_str())) && !jsr::test("overlay|tint", "", &r.token)).collect(),
        None => vec![],
    };
    let rest = reads.iter().find(|r| r.when.iter().any(|w| w.is_empty())).map(|r| r.token.clone());
    let states = t.as_ref().map(|t| strs(t.get("states"))).unwrap_or_default();
    let tprops = t.as_ref().map(|t| strs(t.get("props"))).unwrap_or_default();
    let mut covered = vec![];
    for r in &reads {
        for w in &r.when {
            let cond = jsr::trim(&jsr::replace(r"\s*\(not settable:.*$", "", &jsr::replace("^--when ", "", w, ""), "")).to_string();
            if cond.is_empty() || jsr::test(r"(^|\s):|--state", "", &cond) {
                continue;
            }
            let one = jsr::exec(r"^([\w-]+)[=:]([\w-]+)$", "", &cond);
            let flags = one.as_ref().and_then(|m| {
                let (k, v) = (m[1].clone().unwrap_or_default(), m[2].clone().unwrap_or_default());
                if states.contains(&k) && (v == k || v == "true") {
                    Some(format!("--state {k}"))
                } else if tprops.contains(&k) || rec_field(ctx, part, "attrs").and_then(|a| a.get(&k)).map(|x| strs(Some(x)).contains(&v)).unwrap_or(false) {
                    Some(format!("--when {k}:{v}"))
                } else {
                    None
                }
            });
            covered.push(Covered { token: r.token.clone(), flags, cond: cond.replacen(':', "=", 1) });
        }
    }
    (rest, covered)
}

/// `familyLeftOut(ctx, slug, data, s)`: the members of a part's family a
/// look set on the part leaves out, with the line that gives it to the
/// family: `{note, run}`.
pub fn family_left_out(ctx: &Ctx, slug: &str, data: &ThemeData, s: &Obj) -> Vec<(String, Vec<String>)> {
    let thing = super::names::kebab(&js_str(s.get("thing")));
    let state = match s.get("state") {
        None | Some(Value::Null) => String::new(),
        v => js_str(v),
    };
    let value = match s.get("value") {
        None | Some(Value::Null) => String::new(),
        v => js_str(v),
    };
    let on = js_str(s.get("on"));
    let selected = jsr::test("^(?:selected|active)$", "", &state);
    let look = if selected {
        jsr::test("^(?:background(?:-color|-image)?|border-radius|corners)$", "", &thing)
    } else {
        !truthy(s, "state") && !jsr::test("^(?:none|0|0px|transparent|initial|unset)$", "i", jsr::trim(&value)) && (jsr::test("^(?:background-image|box-shadow|border)$", "", &thing) || (thing == "background" && jsr::test(r"gradient\(", "", &value)))
    };
    let groups = super::compile::parts::groups_of(ctx);
    let member = |g: &str| groups.get(g).map(|m| m.contains(&on)).unwrap_or(false);
    let rule = !truthy(s, "state") && jsr::test("^border-(?:bottom|top|block-end|block-start)$", "", &thing) && member("overlay-headers");
    if !look && !rule {
        return vec![];
    }
    let role = if rule {
        Some("overlay-headers".to_string())
    } else {
        let roles: &[&str] = if selected { &["selected-items"] } else { &["button-like", "overlays", "option-rows", "status-surfaces"] };
        roles.iter().find(|r| member(r)).map(|r| r.to_string())
    };
    let Some(role) = role else { return vec![] };
    let others: Vec<String> = groups
        .get(&role)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|m| {
            *m != on
                && super::compile::parts::has_target(ctx, m)
                && !data.settings.iter().any(|x| x.str("on") == Some(m.as_str()) && super::names::kebab(&js_str(x.fields.get("thing"))) == thing && x.str("state").unwrap_or("") == state)
        })
        .collect();
    if others.is_empty() {
        return vec![];
    }
    let many = others.len() > 1;
    vec![(
        format!(
            "{} {} of {on}'s family ({role}) but {} not share this look; this gives it to the family (a member set on its own keeps its own):",
            others.join(", "),
            if many { "are" } else { "is" },
            if many { "do" } else { "does" }
        ),
        vec![format!(
            "{} set {slug} {} {} --on {role}{}{}",
            super::tables::P,
            js_str(s.get("thing")),
            crate::discovery::package_manager::quote_command_argument(&value),
            if state.is_empty() { String::new() } else { format!(" --state {state}") },
            tf(s, "mode").map(|m| format!(" --mode {m}")).unwrap_or_default()
        )],
    )]
}

/// What the part notes of a change read (changeOnce's own state).
pub struct PartNoteIn<'a> {
    pub sub: &'a str,
    /// The setting the change made.
    pub s: &'a Obj,
    /// The parts it styles.
    pub parts: &'a [String],
    /// The theme's settings after the change.
    pub after: &'a [Obj],
    /// The settings as the theme held them before the change.
    pub before: &'a [Obj],
    /// Whether the change changed nothing (`r.unchanged`).
    pub unchanged: bool,
    /// The built theme's tokens (`r.res`).
    pub res: &'a super::types::Resolved,
    /// The theme's mode.
    pub mode: &'a str,
}

/// The place of an entry equal to `x` in `settings`, as the JS finds the
/// same object there.
fn place_of(settings: &[Obj], x: &Obj) -> Option<usize> {
    settings.iter().position(|y| y == x)
}

/// `boxFrameOf({...ctx, themeSettings: settings}, x) ?? x.on`.
fn box_in(ctx: &Ctx, x: &Obj, settings: &[Obj]) -> String {
    let held = ctx.run.borrow_mut().theme_settings.replace(settings.iter().map(|f| super::types::Setting::new(f.clone())).collect());
    let frame = super::compile::parts::box_frame_of(ctx, x, place_of(settings, x));
    ctx.run.borrow_mut().theme_settings = held;
    frame.unwrap_or_else(|| js_str(x.get("on")))
}

/// The notes of a change of a part setting, in changeOnce's order, after
/// its own notes (`...r.notes`) and the group: the row a pager's frame goes
/// on and the entries a pager's fill or frame moves, the paints a fill on
/// the plain part covers, and the two tones a fill leaves with a
/// sub-part's own fill.
pub fn part_notes(ctx: &Ctx, slug: &str, n: &PartNoteIn) -> Vec<String> {
    use super::compile::parts::{box_frame_of, row_frame_of, wider_frame_of, FILL_THING, FRAME_THING};
    use super::damaged::{set_args, undo_args};
    use super::names::kebab;
    use super::tables::P;
    use crate::discovery::package_manager::quote_command_argument as q;
    let s = n.s;
    let mut notes: Vec<String> = vec![];
    let on = tf(s, "on").map(String::from);
    let thing = js_str(s.get("thing"));
    let value = match s.get("value") {
        None | Some(Value::Null) => String::new(),
        v => js_str(v),
    };
    // A border or shadow on a pager goes on the row that frames its pages.
    let frame = if n.sub == "set" && !n.unchanged {
        let held = ctx.run.borrow_mut().theme_settings.replace(n.after.iter().map(|f| super::types::Setting::new(f.clone())).collect());
        let f = box_frame_of(ctx, s, place_of(n.after, s));
        ctx.run.borrow_mut().theme_settings = held;
        f
    } else {
        None
    };
    if let Some(frame) = &frame {
        notes.push(format!("wrote on {frame}, the row that frames {}'s controls as one strip, so they draw one box together; to undo it: {P} undo {slug} {}", on.as_deref().unwrap_or(""), undo_args(s)));
    }
    let row = on.as_deref().and_then(|o| row_frame_of(ctx, o));
    let kthing = kebab(&thing);
    if let (Some(row), false) = (&row, n.unchanged) {
        if (jsr::test(FILL_THING, "", &kthing) || jsr::test(FRAME_THING, "", &kthing)) && (n.sub == "set" || n.sub == "undo") {
            let key = |x: &Obj, k: &str| match x.get(k) {
                None | Some(Value::Null) => None,
                v => v.cloned(),
            };
            let same = |x: &Obj| x.get("on") == s.get("on") && x.get("thing") == s.get("thing") && ["state", "when", "mode"].iter().all(|k| key(x, k) == key(s, k));
            let undone = n.before.iter().find(|x| same(x));
            let put_back = if n.sub == "set" {
                format!("{P} undo {slug} {}", undo_args(s))
            } else if let Some(u) = undone {
                let uv = match u.get("value") {
                    None | Some(Value::Null) => String::new(),
                    v => js_str(v),
                };
                format!("{P} set {slug} {}", set_args(u, &uv))
            } else {
                format!("{P} undo {slug}")
            };
            for x in n.after {
                if same(x) || x.get("on") != s.get("on") || tf(x, "source") != Some("property") {
                    continue;
                }
                let from = box_in(ctx, x, n.before);
                let to = box_in(ctx, x, n.after);
                if from == to {
                    continue;
                }
                let o = on.as_deref().unwrap_or("");
                let why = if wider_frame_of(n.after, x, place_of(n.after, x)).is_some() {
                    format!("it goes with the wider {o} frame it narrows, on {to}")
                } else if to == o {
                    format!("{o} is filled there, so it is its own box")
                } else {
                    format!("{o} shows no fill there, so its pages draw one strip on {row}")
                };
                notes.push(format!(
                    "{} on {o}{}{} draws on {to} now, not on {from}: {why}; to put it back: {put_back}",
                    js_str(x.get("thing")),
                    tf(x, "when").map(|w| format!(" (--when {w})")).unwrap_or_default(),
                    tf(x, "mode").map(|w| format!(" (--mode {w})")).unwrap_or_default()
                ));
            }
        }
    }
    let plain_fill = n.sub == "set" && on.is_some() && !truthy(s, "state") && !truthy(s, "when") && jsr::test("^background(-color)?$", "", &thing);
    if plain_fill {
        struct Cause {
            members: Vec<String>,
            rest: Option<String>,
            all: Vec<String>,
            flags: Vec<String>,
        }
        let mut causes: indexmap::IndexMap<String, Cause> = indexmap::IndexMap::new();
        for t in n.parts {
            let (rest, covered) = covered_paints(ctx, t, &thing);
            if covered.is_empty() {
                continue;
            }
            let mut kinds = super::compile::js::uniq(covered.iter().map(|c| c.cond.split('=').next().unwrap_or("").to_string()));
            kinds.sort();
            let key = crate::json::stringify(&serde_json::json!([kinds, rest]), 0);
            let cause = causes.entry(key).or_insert_with(|| Cause { members: vec![], rest: rest.clone(), all: vec![], flags: vec![] });
            cause.members.push(t.clone());
            for c in &covered {
                let a = format!("{} ({})", c.cond, c.token);
                if !cause.all.contains(&a) {
                    cause.all.push(a);
                }
                if let Some(f) = &c.flags {
                    if !cause.flags.contains(f) {
                        cause.flags.push(f.clone());
                    }
                }
            }
        }
        let undo = format!("{P} undo {slug} {}", undo_args(s));
        let mode_flag = tf(s, "mode").map(|m| format!(" --mode {m}")).unwrap_or_default();
        for cause in causes.values() {
            let mut all = cause.all.clone();
            all.sort();
            let mut named: Vec<String> = all.iter().take(4).cloned().collect();
            if all.len() > 4 {
                named.push(format!("{} more", all.len() - 4));
            }
            let targets: Vec<String> = if cause.members.len() == n.parts.len() { vec![on.clone().unwrap()] } else { cause.members.clone() };
            let lines = super::compile::js::uniq(targets.iter().flat_map(|o| cause.flags.iter().map(|f| format!("{P} set {slug} background-color {} --on {o} {f}{mode_flag}", q(&value))).collect::<Vec<_>>()));
            let m = &cause.members;
            let who = if m.len() > 3 { format!("{} and {} more", m[..3].join(", "), m.len() - 3) } else { m.join(", ") };
            let many = m.len() > 1;
            let own = if many { "their" } else { "its" };
            notes.push(format!(
                "{}{who}{} the fill Core gives {} {} {}, so {}{}{}",
                tf(s, "mode").map(|x| format!("in {x} mode, ")).unwrap_or_default(),
                if many { "'s fills now cover" } else { "'s fill now covers" },
                if many { "them" } else { "it" },
                if named.len() > 1 { "in each of" } else { "in" },
                named.join(", "),
                if named.len() > 1 { "those no longer differ" } else { "that no longer shows" },
                match &cause.rest {
                    Some(rest) => format!("; to change only {own} fill at rest: {undo}, then {}", targets.iter().map(|o| format!("{P} set {slug} {rest} {} --on {o}{mode_flag}", q(&value))).collect::<Vec<_>>().join("; ")),
                    None => String::new(),
                },
                if lines.is_empty() { String::new() } else { format!("; to fill only one of them: {undo}, then {}", lines.iter().take(3).cloned().collect::<Vec<_>>().join("; or ")) }
            ));
        }
        // Two tones: a sub-part's own resting fill.
        let mode = tf(s, "mode").map(String::from).unwrap_or_else(|| super::palette::modes_of(n.mode).first().map(|m| m.to_string()).unwrap_or_else(|| "light".into()));
        let tokens = super::contrast::res_mode(n.res, &mode);
        let now = super::css_color::parse_color(&value);
        for t in n.parts {
            let inner: Vec<String> = strs(rec_field(ctx, t, "contains")).into_iter().filter(|c| c.starts_with(&format!("{t}-"))).collect();
            for c in inner {
                if n.after.iter().any(|x| truthy(x, "on") && parts(ctx, x).contains(&c) && jsr::test("^background(-color)?$", "", &js_str(x.get("thing"))) && !truthy(x, "state") && !truthy(x, "when")) {
                    continue;
                }
                let read = ctx.c.part_reads(&c, Some("background")).into_iter().find(|r| r.when.iter().any(|w| w.is_empty()) && r.props.iter().any(|p| jsr::test("^background(-color)?$", "", p)) && !jsr::test("overlay|tint", "", &r.token));
                let Some(read) = read else { continue };
                let v = tokens.get(&read.token).cloned().unwrap_or_default();
                let Some(own) = super::css_color::parse_color(&v) else { continue };
                if super::css_color::alpha_of(&v) < 1.0 {
                    continue;
                }
                if now.as_ref().map(|x| super::css_color::hex(x) == super::css_color::hex(&own)).unwrap_or(false) {
                    continue;
                }
                let mm = tf(s, "mode");
                notes.push(format!(
                    "{c} inside {t} keeps its own fill ({}, {}{}), so {t} now shows two tones; to give it the same fill: {P} set {slug} background-color {} --on {c}{}",
                    read.token,
                    super::css_color::hex(&own),
                    mm.map(|m| format!(" in {m} mode")).unwrap_or_default(),
                    q(&value),
                    mm.map(|m| format!(" --mode {m}")).unwrap_or_default()
                ));
            }
        }
    }
    notes
}

/// The padding and height notes of a part setting, which changeOnce gives
/// after the one-mode note: the top and bottom padding a control that
/// grows with its content keeps, and the height a family member loses when
/// it alone changes.
pub fn part_size_notes(ctx: &Ctx, n: &PartNoteIn) -> Vec<String> {
    use super::compile::parts::{grows_with_content, not_growing_whens};
    let s = n.s;
    let thing = js_str(s.get("thing"));
    let when = tf(s, "when");
    let mut notes = vec![];
    if n.sub == "set" && tf(s, "source") == Some("property") && truthy(s, "on") && jsr::test("^padding(-(top|bottom|block(-start|-end)?))?$", "", &thing) {
        let grows: Vec<String> = parts(ctx, s).into_iter().filter(|t| grows_with_content(ctx, t, when)).collect();
        if !grows.is_empty() {
            let many = grows.len() > 1;
            let them = if many { "them" } else { "it" };
            let extra: String = grows
                .iter()
                .map(|t| (t.clone(), not_growing_whens(ctx, t, when)))
                .filter(|(_, w)| !w.is_empty())
                .map(|(t, w)| format!("; {t} takes them when {}, where it does not grow", w.join(" or ")))
                .collect();
            notes.push(format!(
                "{} {} Core's top and bottom padding, so a theme's padding never makes {them} taller than the other controls: {}{extra}",
                grows.join(", "),
                if many { "keep" } else { "keeps" },
                if thing == "padding" { format!("only the sides of {thing} reach {them}") } else { format!("{thing} does not reach {them}") }
            ));
        }
    }
    let on = tf(s, "on");
    let family = match on {
        Some(o) if truthy(s, "only") && super::compile::js::only_means(Some(o)) == "member" => super::compile::js::family_of(o),
        _ => None,
    };
    if let Some(family) = family {
        let o = on.unwrap();
        if !(thing.starts_with("padding") && grows_with_content(ctx, o, when)) && (thing == "spacing" || thing.starts_with("--size-element-") || jsr::test("^(min-|max-)?(height|block-size)$|^padding(-block(-start|-end)?|-top|-bottom)?$", "", &thing)) {
            notes.push(format!("{o} alone now differs in height from the rest of {family}, which are kept alike; --on {family} changes them together"));
        }
    }
    notes
}

/// The notes of a whole-theme color dial or token set on a theme whose
/// plain parts' own fills cover the paints it feeds (changeOnce's
/// `sub === 'set' && !s.on` block): it no longer reaches those parts there.
/// `tokens` are the tokens the change writes (the token itself, or the
/// dial's).
pub fn dial_covered_notes(ctx: &Ctx, data: &ThemeData, s: &Obj, tokens: &[String]) -> Vec<String> {
    let mut notes = vec![];
    let fill = |x: &Obj| jsr::test("^background(-color)?$", "", &js_str(x.get("thing")));
    for x in data.settings.iter().map(|x| &x.fields) {
        if x == s || !truthy(x, "on") || truthy(x, "state") || truthy(x, "when") || !fill(x) {
            continue;
        }
        let lost = super::compile::js::uniq(
            parts(ctx, x)
                .iter()
                .flat_map(|t| covered_paints(ctx, t, &js_str(x.get("thing"))).1)
                .filter(|c| tokens.contains(&c.token))
                .filter(|c| {
                    !data.settings.iter().map(|y| &y.fields).any(|y| {
                        y.get("on") == x.get("on") && fill(y) && c.flags.as_ref().map(|f| *f == format!("--when {}", js_str(y.get("when"))) || *f == format!("--state {}", js_str(y.get("state")))).unwrap_or(false)
                    })
                })
                .map(|c| c.cond)
                .collect::<Vec<_>>(),
        );
        if lost.is_empty() {
            continue;
        }
        let mode = tf(x, "mode");
        notes.push(format!(
            "{}the fill set on {} ({}) covers {}, so {} does not reach {} there{}",
            mode.map(|m| format!("in {m} mode, ")).unwrap_or_default(),
            js_str(x.get("on")),
            js_str(x.get("value")),
            lost.join(", "),
            js_str(s.get("thing")),
            js_str(x.get("on")),
            mode.map(|m| format!(" (it does in {} mode)", if m == "light" { "dark" } else { "light" })).unwrap_or_default()
        ));
    }
    notes
}

/// changeOnce's `drawnAlready`: a new plain part setting that only writes
/// what Core already draws there at rest is not written (taken back out of
/// `data`), and gives the style lines it would have written.
pub fn drawn_already(ctx: &Ctx, data: &mut ThemeData, s: &super::types::Setting, compiled_before: &Value, base: &Value) -> R<Option<Vec<String>>> {
    let x = &s.fields;
    if !truthy(x, "on") || truthy(x, "when") || truthy(x, "state") || truthy(x, "mode") || tf(x, "source") == Some("token") {
        return Ok(None);
    }
    let trial = super::compile::compile_theme(ctx, &mut data.clone(), base)?;
    let raw = super::set::styled_changes_with(ctx, compiled_before, &trial, base, false)?;
    let same_tokens = crate::json::stringify(trial.get("tokens").unwrap_or(&Value::Null), 0) == crate::json::stringify(compiled_before.get("tokens").unwrap_or(&Value::Null), 0);
    if !raw.is_empty() && same_tokens && super::set::styled_changes_with(ctx, compiled_before, &trial, base, true)?.is_empty() {
        data.settings.retain(|y| y != s);
        return Ok(Some(raw));
    }
    Ok(None)
}

/// The own-source hits of a change on a part (`ownPartHits`): each changed
/// property of a part's plain or variant rule (or a state block in it) the
/// theme's own source sets on that same rule, as `(target, key, state,
/// prop, value)`.
pub fn own_part_hits(ctx: &Ctx, cwd: &std::path::Path, slug: &str, before: &Value, after: &Value) -> Vec<(String, String, Option<String>, String, Option<String>)> {
    let _ = ctx;
    let empty = crate::json::Map::new();
    let a = before.get("components").and_then(|c| c.as_object()).unwrap_or(&empty);
    let b = after.get("components").and_then(|c| c.as_object()).unwrap_or(&empty);
    let keys = |x: Option<&crate::json::Map<String, Value>>, y: Option<&crate::json::Map<String, Value>>| super::compile::js::uniq(x.map(|m| m.keys().cloned().collect::<Vec<_>>()).unwrap_or_default().into_iter().chain(y.map(|m| m.keys().cloned().collect::<Vec<_>>()).unwrap_or_default()));
    let st = |v: Option<&Value>| v.map(|x| crate::json::stringify(x, 0)).unwrap_or_default();
    let mut hits = vec![];
    for target in keys(Some(a), Some(b)) {
        let (ta, tb) = (a.get(&target).and_then(|v| v.as_object()), b.get(&target).and_then(|v| v.as_object()));
        for key in keys(ta, tb) {
            if key != "base" && !key.starts_with("variant:") {
                continue;
            }
            let x = ta.and_then(|m| m.get(&key)).and_then(|v| v.as_object());
            let y = tb.and_then(|m| m.get(&key)).and_then(|v| v.as_object());
            fn compare(cwd: &std::path::Path, slug: &str, target: &str, key: &str, xs: Option<&crate::json::Map<String, Value>>, ys: Option<&crate::json::Map<String, Value>>, state: Option<&str>, hits: &mut Vec<(String, String, Option<String>, String, Option<String>)>) {
                let props = super::compile::js::uniq(xs.map(|m| m.keys().cloned().collect::<Vec<_>>()).unwrap_or_default().into_iter().chain(ys.map(|m| m.keys().cloned().collect::<Vec<_>>()).unwrap_or_default()));
                let mut own: Option<indexmap::IndexMap<String, Option<String>>> = None;
                for prop in props {
                    let (xv, yv) = (xs.and_then(|m| m.get(&prop)), ys.and_then(|m| m.get(&prop)));
                    if xv.map(|v| crate::json::stringify(v, 0)) == yv.map(|v| crate::json::stringify(v, 0)) {
                        continue;
                    }
                    if prop.starts_with(':') {
                        if state.is_none() {
                            compare(cwd, slug, target, key, xv.and_then(|v| v.as_object()), yv.and_then(|v| v.as_object()), Some(&prop), hits);
                        }
                        continue;
                    }
                    let css = if prop.starts_with("--") { prop.clone() } else { jsr::replace_fn("[A-Z]", "g", &prop, |m| format!("-{}", m[0].unwrap_or("").to_lowercase())) };
                    let o = own.get_or_insert_with(|| super::compile::own_source::own_part_tokens(cwd, slug, target, key, state));
                    if let Some(v) = o.get(&css) {
                        hits.push((target.to_string(), key.to_string(), state.map(String::from), css, v.clone()));
                    }
                }
            }
            let _ = st;
            compare(cwd, slug, &target, &key, x, y, None, &mut hits);
        }
    }
    hits
}

/// The note of a part setting in a state on a part whose derived
/// variables Core writes from the plain value only.
pub fn state_derived_notes(ctx: &Ctx, s: &Obj, parts: &[String]) -> Vec<String> {
    let Some(state) = tf(s, "state") else { return vec![] };
    if !truthy(s, "on") {
        return vec![];
    }
    let thing = js_str(s.get("thing"));
    let prop = if thing == "corners" || thing.ends_with("radius") {
        "borderRadius".to_string()
    } else if thing == "padding" || thing == "spacing" {
        "padding".to_string()
    } else {
        super::names::camel(&thing)
    };
    let vars = super::compile::js::uniq(parts.iter().flat_map(|t| super::check_part::derived_of_pub(ctx, t).into_iter().filter(|d| d["property"].as_str() == Some(prop.as_str())).flat_map(|d| strs(d.get("vars"))).collect::<Vec<_>>()));
    if vars.is_empty() {
        return vec![];
    }
    vec![format!("in the {state} state, {} (which Core sets from the plain value, for what is drawn inside the part) keeps the plain value", vars.join(", "))]
}

/// The note of a border-radius of several corners on a part whose content
/// Core gives one radius.
pub fn radius_corner_notes(ctx: &Ctx, s: &Obj) -> Vec<String> {
    let value = js_str(s.get("value"));
    let Some(on) = tf(s, "on") else { return vec![] };
    if tf(s, "source") != Some("property") || tf(s, "thing") != Some("border-radius") || !jsr::test(r"\s|\/", "", jsr::trim(&value)) {
        return vec![];
    }
    let one = super::check_part::derived_of_pub(ctx, on).iter().any(|d| d["property"].as_str() == Some("borderRadius") && !strs(d.get("vars")).is_empty() && !super::jsv::truthy(d.get("corners")));
    if !one {
        return vec![];
    }
    let first = jsr::split(r"[\s/]+", "", jsr::trim(&value)).into_iter().next().unwrap_or_default();
    vec![format!("each corner of {on} takes its own radius; the content that reaches its edges takes one, {first}, for every corner (Core gives it a single radius)")]
}

/// The notes of a plain part rule whose value matches what the part draws
/// today from a token: written as the person's own.
pub fn own_value_notes(ctx: &Ctx, styled: &[String], compiled_before: &Value, base: &Value) -> Vec<String> {
    styled
        .iter()
        .filter_map(|line| {
            let m = jsr::exec(r"^([a-z0-9-]+): ([a-z-]+) (.+)$", "", line)?;
            let (part, prop, value) = (m[1].clone()?, m[2].clone()?, m[3].clone()?);
            let r#ref = super::set::core_at_rest(ctx, &part, &prop, false)?;
            let now = super::set::core_at_rest_resolved(ctx, &part, &prop, compiled_before, base)?;
            (now == value && r#ref != value && r#ref.contains("var(")).then(|| format!("{part} already draws {prop} {now} at rest (from {}): this writes {now} as its own, so it holds if that token changes", r#ref))
        })
        .collect()
}

/// `nowAppliesIn`'s part branches: what the own source sets on the part's
/// rule, else what still reaches where the removed part setting applied
/// (the same thing on the part or its group, an exact property a dial
/// competed with, the dial that writes a removed property).
pub fn now_applies_on_part(ctx: &Ctx, data: &ThemeData, removed: &super::types::Setting, base: &Value, own_first: bool) -> Option<String> {
    use super::compile::saved::describe;
    let x = &removed.fields;
    let on = tf(x, "on")?;
    let thing = js_str(x.get("thing"));
    let source = tf(x, "source");
    if own_first {
        if source == Some("token") || source == Some("property") {
            let when = tf(x, "when").unwrap_or("base");
            let st = tf(x, "state").map(|s| format!(":{s}"));
            let own = super::compile::own_source::own_part_tokens(&ctx.project.cwd, &data.name, on, when, st.as_deref());
            if let Some(v) = own.get(&thing) {
                return Some(format!(
                    "{thing} = {} on {on}{}{} (set in {}.theme.ts)",
                    v.clone().unwrap_or_else(|| "its value".into()),
                    tf(x, "state").map(|s| format!(" :{s}")).unwrap_or_default(),
                    tf(x, "when").map(|w| format!(" when {w}")).unwrap_or_default(),
                    data.name
                ));
            }
        }
        return None;
    }
    let fam = super::compile::js::family_of(on);
    let key = |y: &Obj, k: &str| tf(y, k).unwrap_or("").to_string();
    let find = |scoped: &dyn Fn(&Obj) -> bool| {
        data.settings.iter().rev().find(|y| {
            let f = &y.fields;
            js_str(f.get("thing")) == thing && *y != removed && (!truthy(f, "mode") || f.get("mode") == x.get("mode")) && (tf(f, "on") == Some(on) || (fam.is_some() && tf(f, "on") == fam.as_deref())) && scoped(f)
        })
    };
    let reaches = if truthy(x, "when") || truthy(x, "state") { find(&|f| key(f, "when") == key(x, "when") && key(f, "state") == key(x, "state")) } else { None }.or_else(|| find(&|f| !truthy(f, "when") && !truthy(f, "state")));
    if let Some(r) = reaches {
        return Some(describe(&r.fields));
    }
    let dial_property = |d: &str| -> Option<&'static str> {
        match d {
            "corners" => Some("radius$"),
            "spacing" => Some("^(padding|gap)(-|$)"),
            _ => None,
        }
    };
    if source == Some("dial") {
        if let Some(re) = dial_property(&thing) {
            if let Some(e) = data.settings.iter().find(|y| y.str("source") == Some("property") && y.str("on") == Some(on) && jsr::test(re, "", y.str("thing").unwrap_or(""))) {
                return Some(describe(&e.fields));
            }
        }
    }
    if source == Some("property") {
        let targets = parts(ctx, x);
        let writer = data.settings.iter().rev().find(|y| {
            let f = &y.fields;
            tf(f, "source") == Some("dial")
                && *y != removed
                && (!truthy(f, "on") || tf(f, "on") == Some(on) || (fam.is_some() && tf(f, "on") == fam.as_deref()))
                && key(f, "when") == key(x, "when")
                && key(f, "state") == key(x, "state")
                && super::show::part_values::dial_writes(ctx, data, y, base).iter().any(|k| {
                    let mut b = k.split('\0');
                    let (t, p) = (b.next().unwrap_or(""), b.next().unwrap_or(""));
                    targets.iter().any(|x| x == t) && p == thing
                })
        });
        if let Some(w) = writer {
            return Some(describe(&w.fields));
        }
        let dial = ["corners", "spacing"].into_iter().find(|d| jsr::test(dial_property(d).unwrap(), "", &thing));
        if let Some(d) = dial {
            let from = data.settings.iter().rev().find(|y| {
                let f = &y.fields;
                tf(f, "thing") == Some(d) && (tf(f, "on") == Some(on) || (fam.is_some() && tf(f, "on") == fam.as_deref()) || !truthy(f, "on")) && key(f, "when") == key(x, "when") && key(f, "state") == key(x, "state")
            });
            if let Some(f) = from {
                return Some(describe(&f.fields));
            }
        }
    }
    None
}

/// A hit of the theme's own source on a part's rule: `(target, key, state,
/// prop, value)`.
pub type OwnHit = (String, String, Option<String>, String, Option<String>);

/// changeOnce's `ownPartHits` for a part property set on a part: what the
/// change writes that the own source sets on the same rule, and a padding
/// or radius the own source sets there whichever sides or corners each
/// names.
pub fn own_hits_of(ctx: &Ctx, cwd: &std::path::Path, slug: &str, s: &Obj, before: &Value, after: &Value) -> Vec<OwnHit> {
    let mut hits = own_part_hits(ctx, cwd, slug, before, after);
    let thing = js_str(s.get("thing"));
    if tf(s, "source") != Some("property") || !truthy(s, "on") {
        return hits;
    }
    let key = tf(s, "when").unwrap_or("base").to_string();
    let state = tf(s, "state").map(|x| format!(":{x}"));
    let blocks: [(&str, bool); 2] = [("^padding(-|$)", false), (r"^border(-[a-z]+)*-radius$", true)];
    for (re, radius) in blocks {
        if !jsr::test(re, "", &thing) {
            continue;
        }
        for target in parts(ctx, s) {
            for (prop, value) in super::compile::own_source::own_part_tokens(cwd, slug, &target, &key, state.as_deref()) {
                if jsr::test(re, "", &prop) && !(radius && value.as_deref().unwrap_or("").contains("var(--radius-")) && !hits.iter().any(|h| h.0 == target && h.3 == prop) {
                    hits.push((target.clone(), key.clone(), state.clone(), prop, value));
                    break;
                }
            }
        }
    }
    hits
}

/// The note of the own source winning over a part setting.
pub fn own_hits_note(slug: &str, s: &Obj, hits: &[OwnHit]) -> Option<String> {
    use super::tables::P;
    if hits.is_empty() {
        return None;
    }
    let thing = js_str(s.get("thing"));
    let direct = hits.len() == 1
        && matches!(tf(s, "source"), Some("token") | Some("property"))
        && Some(hits[0].0.as_str()) == tf(s, "on")
        && hits[0].3 == thing
        && hits[0].1 == tf(s, "when").unwrap_or("base")
        && hits[0].2 == tf(s, "state").map(|x| format!(":{x}"));
    let named = hits
        .iter()
        .take(3)
        .map(|(target, key, state, prop, value)| {
            format!(
                "{prop} on {target}{}{} itself{}",
                state.as_ref().map(|x| format!(" {x}")).unwrap_or_default(),
                if key == "base" { String::new() } else { format!(" when {key}") },
                value.as_ref().map(|v| format!(" ({v})")).unwrap_or_default()
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let sides_only = jsr::test("^padding(-|$)", "", &thing) && hits.iter().all(|h| h.3.starts_with("padding-"));
    Some(format!(
        "{slug}.theme.ts sets {named}{}, and your own source wins over the settings, so this does not show {}; change it in {slug}.theme.ts{}",
        if hits.len() > 3 { format!(" and {} more", hits.len() - 3) } else { String::new() },
        if sides_only { "on the sides that sets; its other sides take this setting" } else { "there" },
        if direct { format!(", or take this back with `{P} undo {slug} {}`", super::damaged::undo_args(s)) } else { String::new() }
    ))
}
