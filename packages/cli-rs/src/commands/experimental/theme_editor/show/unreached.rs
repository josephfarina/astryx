//! `unreachedParts` (`_edit.mjs`): the parts whose fill or text color the
//! theme's own changes did not reach (the base's still), the most visible
//! first: overlays, feedback, navigation, then the rest.

use crate::commands::experimental::theme_editor::compile::parts_of;
use crate::commands::experimental::theme_editor::context::Ctx;
use crate::commands::experimental::theme_editor::err::R;
use crate::commands::experimental::theme_editor::jsr;
use crate::commands::experimental::theme_editor::jsv::{string, truthy};
use crate::commands::experimental::theme_editor::types::{Resolved, ThemeData};
use crate::json::Value;

/// `unreachedParts(ctx, data, res, base)`.
pub fn unreached_parts(ctx: &Ctx, data: &ThemeData, res: &Resolved, base: &Value) -> R<Vec<String>> {
    if data.settings.is_empty() {
        return Ok(vec![]);
    }
    let modes = ["light", "dark"];
    // `String(res[m]?.[token]) !== String(base[m]?.[token])`.
    let changed = |token: &str| {
        modes.iter().any(|m| {
            let now = if *m == "light" { res.light.get(token) } else { res.dark.get(token) };
            let now = now.cloned().unwrap_or_else(|| "undefined".into());
            let was = base.get(*m).and_then(|b| b.get(token)).map(|v| string(Some(v))).unwrap_or_else(|| "undefined".into());
            now != was
        })
    };
    let mut parts_by: Vec<Vec<String>> = vec![];
    for x in &data.settings {
        parts_by.push(if truthy(x.fields.get("on")) { parts_of(ctx, x)? } else { vec![] });
    }
    // A setting at rest on the part that covers its fill or its text color:
    // a background or color property, or a color token it paints them with.
    let covered = |part: &str, tokens: &[String]| {
        data.settings.iter().zip(parts_by.iter()).any(|(x, parts)| {
            let thing = x.str("thing").unwrap_or("");
            truthy(x.fields.get("on"))
                && !truthy(x.fields.get("state"))
                && !truthy(x.fields.get("when"))
                && parts.iter().any(|p| p == part)
                && (jsr::test(r"^(background(-color|-image)?|color)$", "", thing) || tokens.iter().any(|t| t == thing))
        })
    };
    // The color tokens a part paints a property with: never the shared hover
    // and pressed tints (--color-overlay-*), which lie over whatever fill a
    // part has and no setting moves.
    let painting = |reads: &[crate::commands::experimental::theme_editor::compiler::Read], prop: &dyn Fn(&str) -> bool| -> Vec<String> {
        reads.iter().filter(|r| r.token.starts_with("--color-") && !r.token.starts_with("--color-overlay-") && r.props.iter().any(|p| prop(p))).map(|r| r.token.clone()).collect()
    };
    let mut unreached: Vec<String> = vec![];
    for part in ctx.c.map.keys() {
        let reads = ctx.c.part_reads(part, None);
        if covered(part, &painting(&reads, &|x| jsr::test(r"^background|^color$", "", x))) {
            continue;
        }
        let fill = painting(&reads, &|x| x.starts_with("background"));
        if fill.is_empty() {
            continue;
        }
        let text = painting(&reads, &|x| x == "color");
        if !(fill.iter().any(|t| changed(t)) && (text.is_empty() || text.iter().any(|t| changed(t)))) {
            unreached.push(part.clone());
        }
    }
    // The most visible first: by the category of the component the part
    // belongs to.
    const RANK: [&str; 4] = ["overlay", "feedback & status", "navigation", "action"];
    let comps = ctx.project.components();
    let rank = |part: &str| -> usize {
        let name = ctx.project.target(part).and_then(|t| t.get("component").and_then(|c| c.as_str()).map(String::from));
        let info = name.as_deref().and_then(|n| comps.get(n));
        let parent = info.and_then(|i| i.get("subComponentOf")).and_then(|p| p.as_str()).and_then(|p| comps.get(p));
        let cat = [info, parent].into_iter().flatten().map(|c| c.get("category")).find(|c| truthy(*c)).map(|c| string(c)).unwrap_or_default().to_lowercase();
        RANK.iter().position(|r| *r == cat).unwrap_or(RANK.len())
    };
    let mut ranked: Vec<(usize, usize, String)> = unreached.into_iter().enumerate().map(|(i, p)| (rank(&p), i, p)).collect();
    ranked.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    Ok(ranked.into_iter().map(|x| x.2).collect())
}
