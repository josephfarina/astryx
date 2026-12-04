//! The rest of `ownTokenProblems` (`_edit.mjs`): every theme the exported
//! one extends that the source defines, the typography fields as given and
//! the tokens Core builds from them, and the radius scale.

use super::compile::own_source::OwnTokenEntry;
use super::err::{Fail, R};
use super::names::nearest;
use super::own_judge::{typo_entries, OwnJudge as Judge};
use super::own_tokens::{at_of, At, OwnProblem, Places};
use super::own_values::{as_written, to_input, vars_in, J};
use crate::commands::theme_build::typography as ty;

fn place(j: &Judge, e: Option<&OwnTokenEntry>) -> At {
    e.map(|e| at_of(j.places.cwd, e)).unwrap_or_default()
}

fn problem(token: String, value: String, why: String, at: At) -> OwnProblem {
    OwnProblem { token, key: None, value, why, run: vec![], line: at.line, file: at.file }
}

#[allow(clippy::too_many_arguments)]
fn walk(j: &mut Judge, node: &J, path: &[String], typo: &[OwnTokenEntry], flagged: &mut Vec<String>, takes_at: &dyn Fn(&[String]) -> Option<Vec<String>>) {
    if !node.is_object() {
        return;
    }
    let takes = takes_at(path);
    for (k, v) in node.entries() {
        let mut kp = path.to_vec();
        kp.push(k.clone());
        let key = kp.join(".");
        if v.is_undef() {
            continue;
        }
        let level_key = path.last().map(|s| s.as_str()) == Some("weights");
        if let Some(takes) = &takes {
            let ok = if level_key { ty::is_heading_level(&k, takes) } else { takes.contains(&k) };
            if !ok {
                let near = if level_key { None } else { nearest(&k, takes, 3).into_iter().next() };
                let e = typo.iter().find(|x| x.key == key || x.key.starts_with(&format!("{key}.")));
                flagged.push(path.first().cloned().unwrap_or_else(|| k.clone()));
                let why = if level_key {
                    format!("{k} is no heading level: Core reads weights for levels {}, so typography.{key} builds nothing", takes.join(", "))
                } else {
                    format!(
                        "{k} is no field {} ({}), so Core builds nothing from it{}",
                        if path.is_empty() { "typography takes".to_string() } else { format!("typography.{} takes", path.join(".")) },
                        takes.join(", "),
                        near.map(|n| format!("; did you mean {n}?")).unwrap_or_default()
                    )
                };
                let at = place(j, e);
                let mut p = problem(format!("typography.{key}"), String::new(), why, at);
                p.key = Some(k.clone());
                j.out.push(p);
                continue;
            }
        }
        if v.is_block() {
            walk(j, &v, &kp, typo, flagged, takes_at);
        } else {
            let Some(inp) = to_input(&v) else { continue };
            let Some(why) = ty::typography_value_problem(&key, &inp) else { continue };
            let e = typo.iter().find(|x| x.key == key).or(typo.first());
            flagged.push(key.split('.').next().unwrap_or("").to_string());
            let at = place(j, e);
            j.out.push(problem(format!("typography.{key}"), v.as_str().map(String::from).unwrap_or_default(), why, at));
        }
    }
}

/// The judge after the blocks: the chain, the typography and the radius.
pub fn judge_rest(j: &mut Judge, input: &J) -> R<()> {
    let mut page_vars: Vec<String> = vars_in(&input.get("tokens"));
    for v in vars_in(&input.get("localTokens")) {
        if !page_vars.contains(&v) {
            page_vars.push(v);
        }
    }
    let settings_name = format!("{}-settings", j.slug);
    let chain = j.loaded.chain.clone();
    for (i, parent) in chain.iter().enumerate() {
        if parent.get("name").as_str() == Some(settings_name.as_str()) {
            break;
        }
        let theme = match parent.get("name") {
            J::Undef | J::Null => String::new(),
            n => n.string(),
        };
        let t2 = theme.clone();
        let where_chain = move |p: &Places, _scope: &str, key: &str| -> At {
            let e = p
                .entries
                .iter()
                .find(|x| x.kind == "chain" && x.theme.as_deref() == Some(t2.as_str()) && x.token.as_deref() == Some(key))
                .or_else(|| p.entries.iter().find(|x| x.kind == "chain" && x.theme.as_deref() == Some(t2.as_str()) && x.token.is_none()));
            e.map(|e| at_of(p.cwd, e)).unwrap_or_default()
        };
        super::own_block::judge_block_in(j, parent, &[], &[], &where_chain, &format!("theme '{theme}' "), &[format!("\u{0}chain{i}")])?;
    }
    let typo = typo_entries(j);
    let mut flagged: Vec<String> = vec![];
    let fields = crate::commands::theme_build::input_fields::core_input_fields(&j.ctx.project.theme_file.to_string_lossy());
    let takes_at = |path: &[String]| -> Option<Vec<String>> {
        let f = fields.as_ref()?;
        Some(match path {
            [] => f.typography.clone(),
            [s] if s == "scale" => f.scale.clone(),
            [_] => f.role.clone(),
            [_, w] if w == "weights" => f.levels.clone(),
            _ => return None,
        })
    };
    let typography = input.get("typography");
    if !matches!(typography, J::Undef | J::Null) && (!typography.is_object() || matches!(typography, J::Arr(_))) {
        let at = place(j, typo.first());
        let shown = match to_input(&typography) {
            Some(i) => ty::describe_input(&i),
            None => "undefined".into(),
        };
        let why = format!("typography is a block of roles and a scale, such as typography: {{body: {{family: 'Inter'}}}}, and Core reads nothing from {shown}, so it builds nothing");
        j.out.push(problem("typography".into(), typography.as_str().map(String::from).unwrap_or_default(), why, at));
    }
    walk(j, &typography, &[], &typo, &mut flagged, &takes_at);
    let levels = fields.as_ref().map(|f| f.levels.clone()).unwrap_or_default();
    if typography.is_object() {
        for (role, r) in typography.entries() {
            let weights = if r.is_object() { r.get("weights") } else { J::Undef };
            if !weights.is_object() || matches!(weights, J::Arr(_)) {
                continue;
            }
            let pairs: Vec<(String, crate::commands::theme_build::input_fields::Input)> = weights.entries().iter().filter_map(|(k, v)| Some((k.clone(), to_input(v)?))).collect();
            for (dk, why) in ty::level_duplicates(&role, &pairs, &levels) {
                let key = format!("{role}.weights.{dk}");
                let e = typo.iter().find(|x| x.key == key).or(typo.first());
                flagged.push(role.clone());
                let at = place(j, e);
                j.out.push(problem(format!("typography.{key}"), weights.get(&dk).as_str().map(String::from).unwrap_or_default(), why, at));
            }
        }
        for role in ["body", "heading", "code"] {
            let r = typography.get(role);
            if !r.is_object() || flagged.iter().any(|f| f == role) || r.get("fallbacks").is_undef() || r.get("family").truthy() {
                continue;
            }
            let key = format!("{role}.fallbacks");
            let e = typo.iter().find(|x| x.key == key).or(typo.first());
            let at = place(j, e);
            let tail = match role {
                "body" => String::new(),
                "heading" => "; a heading with no family takes the body list whole".into(),
                _ => "; give the code family beside them".into(),
            };
            let why = format!("Core builds a role's font list from its family, with the fallbacks after it, so typography.{key} builds nothing without typography.{role}.family{tail}: give {role}.family beside them (such as family: 'Inter')");
            j.out.push(problem(format!("typography.{key}"), r.get("fallbacks").as_str().map(String::from).unwrap_or_default(), why, at));
        }
        if !typography.get("scale").truthy() {
            for role in ["body", "heading", "code"] {
                let r = typography.get(role);
                if !r.is_object() || flagged.iter().any(|f| f == role) {
                    continue;
                }
                for field in ["weight", "weights"] {
                    if r.get(field).is_undef() {
                        continue;
                    }
                    let key = format!("{role}.{field}");
                    let e = typo.iter().find(|x| x.key == key || x.key.starts_with(&format!("{key}."))).or(typo.first());
                    let given = r.get(field).as_str().map(String::from);
                    let mut run: Vec<String> = vec![];
                    if role == "heading" && field == "weight" {
                        if let Some(g) = &given {
                            match super::check::check_setting(j.ctx, j.slug, j.data, "headings", Some(g), &Default::default(), false) {
                                Ok(_) => run = vec![super::own_tokens::headings_line(j.slug, g)],
                                Err(Fail::A(x)) => {
                                    let lead = format!("{} set {} headings ", super::tables::P, j.slug);
                                    run = x.suggestions.iter().map(|y| y.name.clone()).filter(|n| n.starts_with(&lead)).collect();
                                }
                                Err(e) => return Err(e),
                            }
                        }
                    }
                    let instead = if !run.is_empty() {
                        "run the line below, which changes only the heading weight".to_string()
                    } else {
                        format!("give the weight as the {} token{} in tokens, which changes only that weight", ty::role_weight_tokens(role), if role == "heading" { "s" } else { "" })
                    };
                    let at = place(j, e);
                    let why = format!("Core writes a role's weight only from a type scale, and this typography has none, so {key} builds nothing. Take it out and {instead}; a type scale would also resize all text");
                    let mut p = problem(format!("typography.{key}"), given.unwrap_or_default(), why, at);
                    p.run = run;
                    j.out.push(p);
                }
            }
        }
    }
    let scale = typography.get("scale");
    for field in ["base", "ratio"] {
        if scale.is_object() && scale.get(field).is_undef() && !flagged.iter().any(|f| f == "scale") {
            flagged.push("scale".into());
            let e = typo.iter().find(|x| x.key == "scale").or_else(|| typo.iter().find(|x| x.key.starts_with("scale."))).or(typo.first());
            let at = place(j, e);
            j.out.push(problem("typography.scale".into(), String::new(), ty::missing_scale_field_why(field), at));
        }
    }
    let radius_entry = j.places.entries.iter().find(|x| x.kind == "field" && x.key == "radius").cloned();
    let radius = input.get("radius");
    for (path, why) in crate::commands::theme_build::validate::radius_input_problems(&super::own_values::to_value(&radius), false) {
        let value = if path.len() > 1 { radius.get(&path[1]) } else { radius.clone() };
        let at = place(j, radius_entry.as_ref());
        j.out.push(problem(path.join("."), value.as_str().map(String::from).unwrap_or_default(), why, at));
    }
    let tokens = j.loaded.theme_tokens.clone();
    if typography.truthy() && tokens.is_object() {
        let role_entry = |role: &str| typo.iter().find(|e| e.key.starts_with(&format!("{role}."))).or_else(|| if role == "heading" { typo.iter().find(|e| e.key.starts_with("body.")) } else { None }).cloned();
        let typography_of = |token: &str| -> Option<OwnTokenEntry> {
            if let Some(m) = super::jsr::exec(r"^--font-family-([a-z]+)$", "", token) {
                return role_entry(m[1].as_deref().unwrap_or(""));
            }
            if !super::jsr::test(r"^--(font-size|text|heading)-", "", token) {
                return None;
            }
            if super::jsr::test(r"-weight$", "", token) {
                let role = if token.contains("heading") { "heading" } else if token.contains("code") { "code" } else { "body" };
                return typo
                    .iter()
                    .find(|e| e.key == format!("{role}.weight") || e.key.starts_with(&format!("{role}.weights")))
                    .cloned()
                    .or_else(|| role_entry(role))
                    .or_else(|| typo.iter().find(|e| e.key.contains("weight")).cloned())
                    .or_else(|| typo.first().cloned());
            }
            typo.iter().find(|e| e.key.starts_with("scale.")).or(typo.first()).cloned()
        };
        let own_tokens = input.get("tokens");
        let mut reported: Vec<String> = vec![];
        for (token, value) in tokens.entries() {
            if !j.known.contains_key(&token) || own_tokens.has(&token) {
                continue;
            }
            let Some(owner) = typography_of(&token) else { continue };
            if reported.contains(&owner.key) || flagged.iter().any(|f| Some(f.as_str()) == owner.key.split('.').next()) {
                continue;
            }
            if let (Some(Some(b)), J::Str(v)) = (j.loaded.base.get(&token), &value) {
                if b == v {
                    continue;
                }
            }
            let role = super::jsr::exec(r"^--font-family-([a-z]+)$", "", &token).and_then(|m| m[1].clone());
            let fallbacks = role.as_ref().map(|r| typography.get(r).get("fallbacks")).unwrap_or(J::Undef);
            let owner_file = j.file_name(&at_of(j.places.cwd, &owner));
            let fallback_entry = match &fallbacks {
                J::Str(_) if j.judge(&token, &fallbacks, &owner_file, &page_vars, None)?.is_some() => typo.iter().find(|e| Some(e.key.clone()) == role.as_ref().map(|r| format!("{r}.fallbacks"))).cloned(),
                _ => None,
            };
            let field = fallback_entry.unwrap_or(owner.clone());
            let at = at_of(j.places.cwd, &field);
            let file = j.file_name(&at);
            if let Some(why) = j.judge(&token, &value, &file, &page_vars, None)? {
                reported.push(owner.key.clone());
                j.out.push(problem(format!("typography.{} (builds {token})", field.key), as_written(&value), why, at));
            }
        }
    }
    Ok(())
}
