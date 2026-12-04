//! `planPalette`, the sync of the palette files, and the mapping of
//! `_palette.mjs` (a part of `palette.rs`).

use super::*;
use crate::commands::theme_build::palette::shade::Shade;

fn family_seed_of(existing: &Value, id: &str) -> Option<Value> {
    existing.get("families").and_then(|f| f.as_array())?.iter().find(|x| x.get("id").and_then(|v| v.as_str()) == Some(id))?.get("seed").cloned().filter(|v| !v.is_null())
}

fn stored_has(stored: Option<&Value>, id: &str) -> bool {
    truthy(stored.and_then(|s| s.get("palette")).and_then(|p| p.get(id)))
}

fn strict_eq(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(Value::Number(x)), Some(Value::Number(y))) => x.as_f64() == y.as_f64(),
        (Some(x @ (Value::String(_) | Value::Bool(_) | Value::Null)), Some(y)) => x == y,
        _ => false,
    }
}

fn anchor_cmp_sort(list: &mut [Value]) {
    mp::sort_anchors(list);
}

/// `planPalette(cwd, slug, data, base)`.
pub fn plan_palette(cwd: &Path, slug: &str, data: &PData, base: &Value) -> R<Option<Plan>> {
    let file = palette_files(slug).config;
    let existing = read_config(&cwd.join(&file));
    let own_tokens = own_source_token_values(cwd, slug);
    let fams = dial_families_of(&data.settings, &own_tokens);
    let existing_truthy = existing.as_ref().map(|e| truthy(Some(e))).unwrap_or(false);
    if !existing_truthy && fams.is_empty() {
        return Ok(None);
    }
    let mut notes: Vec<String> = Vec::new();
    let own = matches!(existing, Some(Value::Object(_)));
    let existing = existing.unwrap_or(Value::Null);
    if own && newer_recipe(existing.get("recipe")).is_some() {
        return newer_plan(cwd, slug, data, &existing, &fams, &own_tokens, &file).map(Some);
    }
    let mut config = if own { existing.clone() } else { Value::Object([("recipe".to_string(), lit(PALETTE_RECIPE_V2))].into_iter().collect()) };
    let saved_data = saved_theme(cwd, slug);
    let saved = objs(saved_data.as_ref().and_then(|d| d.get("settings")));
    let saved_mode = saved_data.as_ref().and_then(|d| d.get("mode")).and_then(|m| m.as_str()).map(str::to_string);
    let modes = ["light", "dark"];
    let cfg = config.as_object_mut().unwrap();
    let vibrancy = dial_vibrancy(&data.settings);
    let saved_vibrancy = dial_vibrancy(&saved);
    let cv = jsv::present(cfg.get("vibrancy")).cloned();
    if let Some(v) = vibrancy {
        if let Some(c) = &cv {
            if saved_vibrancy.is_none() && !strict_num_eq(Some(c), v) {
                notes.push(format!("{file}: your vibrancy {} there is replaced by the vibrancy setting, {}", sv(c), js_num(v)));
            }
        }
        cfg.insert("vibrancy".into(), json::num(v));
    } else if saved_vibrancy.is_some() {
        cfg.shift_remove("vibrancy");
    } else if let Some(c) = &cv {
        notes.push(format!("{file} keeps the vibrancy {} written there by hand; {P} set {slug} vibrancy {} makes it a setting", sv(c), sv(c)));
    }
    let strategy = strategy_of(&modes);
    let wrote = saved_mode.as_ref().filter(|m| !m.is_empty()).map(|m| strategy_of(&modes_of(m)));
    if let Some(ms) = jsv::present(cfg.get("modeStrategy")) {
        let s = ms.as_str();
        if s != Some(strategy.as_str()) && (wrote.is_none() || s != wrote.as_deref()) {
            notes.push(format!("{file}: modeStrategy {} is now {strategy}, the modes the theme has", sv(ms)));
        }
    }
    cfg.insert("modeStrategy".into(), lit(&strategy));
    usable_stops(cfg.get("stops"), slug)?;
    if jsv::present(cfg.get("families")).is_some() && !cfg.get("families").map(|f| f.is_array()).unwrap_or(false) {
        notes.push(format!("{file}: families was not a list, so it is made again from your color settings"));
    }
    let before: Vec<Value> = cfg.get("families").and_then(|f| f.as_array()).cloned().unwrap_or_default();
    let saved_seeds = dial_families_of(&saved, &own_tokens);
    let config_mine = config_written_by_editor(cwd, slug, data);
    let family_of = |config: &Value, notes: &mut Vec<String>, prev: Option<&Value>, f: &DialFamily| -> R<(Value, f64)> {
        let old: Obj = prev.and_then(|p| p.as_object()).cloned().unwrap_or_default();
        let neutral = f.id == "neutral";
        let old_seed = jsv::present(old.get("seed")).cloned();
        let was: Option<Value> = if config_mine { old.get("seed").cloned() } else { saved_seeds.iter().find(|x| x.id == f.id).map(|x| lit(&x.seed)) };
        let was_t = truthy(was.as_ref());
        let was_s = was.as_ref().map(sv).unwrap_or_default();
        if let Some(os) = &old_seed {
            if was_t && !mp::same_color(&sv(os), &was_s) {
                let by = match &f.source {
                    Some(s) => format!("the {s} your theme source sets"),
                    None => format!("your {} setting", f.id),
                };
                notes.push(format!("{file}: the {} seed {} there is replaced by {by}, {}", f.id, sv(os), f.seed));
            }
        }
        let (made, stop) = mp::dial_family(&f.as_dial(), config, &modes).map_err(plain)?;
        let kind: Option<String> = made.get("kind").and_then(|k| k.as_str()).map(str::to_string).or_else(|| is(&old, "kind", "chromatic").then(|| "chromatic".into()));
        if is(&old, "kind", "neutral") && kind.is_none() && !neutral {
            let gray = was_t && mp::is_gray(&was_s).map_err(plain)?;
            if !gray {
                notes.push(format!(
                    "{file}: the {} kind \"neutral\" is dropped: your {} is not a gray, and a neutral kind turns its shades gray where no exact color holds them",
                    f.id, f.id
                ));
            }
        }
        let mine: Vec<Value> = made.get("anchors").and_then(|a| a.as_array()).cloned().unwrap_or_default();
        let anchors: Vec<Value> = old.get("anchors").and_then(|a| a.as_array()).cloned().unwrap_or_default();
        let seed_colored = |a: &Value| -> bool {
            if a.get("policy").and_then(|p| p.as_str()) != Some("exact") {
                return false;
            }
            let c = jsv::string(a.get("color"));
            mp::same_color(&c, &jsv::string(old.get("seed")))
                || mp::same_color(&c, &f.seed)
                || (was_t && mp::same_color(&c, &was_s))
        };
        let editor_stop = anchors
            .iter()
            .find(|a| seed_colored(a) && a.get("mode").and_then(|m| m.as_str()) == Some("light"))
            .or_else(|| anchors.iter().find(|a| seed_colored(a)))
            .map(|a| a.get("stop").cloned());
        let mut kept: Vec<Value> = Vec::new();
        for a in &anchors {
            if let Some(es) = &editor_stop {
                if seed_colored(a) && strict_eq(a.get("stop"), es.as_ref()) {
                    continue;
                }
            }
            let mode = a.get("mode");
            if !mode.and_then(|m| m.as_str()).map(|m| modes.contains(&m)).unwrap_or(false) {
                let ms = jsv::string(mode);
                notes.push(format!("{file}: the {} {ms} anchor at shade {} is dropped: the theme has no {ms} mode", f.id, mp::shade_text(mp::num_of(a.get("stop")))));
                continue;
            }
            if mine.iter().any(|x| strict_eq(x.get("mode"), a.get("mode")) && strict_eq(x.get("stop"), a.get("stop"))) {
                notes.push(format!(
                    "{file}: your {} anchor at shade {} of {} is replaced by your exact {} color",
                    jsv::string(mode),
                    mp::shade_text(mp::num_of(a.get("stop"))),
                    f.id,
                    f.id
                ));
                continue;
            }
            kept.push(a.clone());
        }
        if !kept.is_empty() && was_t && !mp::same_color(&was_s, &f.seed) {
            notes.push(format!(
                "{file} keeps your own {} anchors ({}): they were set for your earlier {}, {}, and still pull its shades toward them",
                f.id,
                kept.iter().map(|a| format!("{} {} {}", jsv::string(a.get("mode")), jsv::string(a.get("stop")), jsv::string(a.get("color")))).collect::<Vec<_>>().join(", "),
                f.id,
                was_s
            ));
        }
        let mut out = old.clone();
        out.insert("id".into(), lit(&f.id));
        let name = jsv::present(old.get("name")).cloned().unwrap_or_else(|| made["name"].clone());
        out.insert("name".into(), name);
        out.insert("seed".into(), lit(&f.seed));
        if let Some(k) = &kind {
            out.insert("kind".into(), lit(k));
        }
        let mut all = mine.clone();
        all.extend(kept);
        anchor_cmp_sort(&mut all);
        let empty = all.is_empty();
        out.insert("anchors".into(), Value::Array(all));
        if kind.is_none() {
            out.shift_remove("kind");
        }
        if empty {
            out.shift_remove("anchors");
        }
        let out = json::js_key_order(out);
        let mut ordered = Map::new();
        for k in gen::FAMILY_INPUT_KEYS {
            if let Some(v) = out.get(k) {
                ordered.insert(k.to_string(), v.clone());
            }
        }
        for (k, v) in &out {
            if !ordered.contains_key(k) {
                ordered.insert(k.clone(), v.clone());
            }
        }
        Ok((Value::Object(ordered), stop))
    };
    let mut fills: IndexMap<String, Fill> = IndexMap::new();
    let mut families: Vec<Value> = Vec::new();
    for f in &before {
        let id = f.get("id").and_then(|v| v.as_str());
        if !id.map(|i| PALETTE_DIALS.contains(&i)).unwrap_or(false) {
            if truthy(Some(f)) {
                families.push(f.clone());
            }
            continue;
        }
        let Some(mine) = fams.iter().find(|x| Some(x.id.as_str()) == id) else { continue };
        let (family, stop) = family_of(&config, &mut notes, Some(f), mine)?;
        if mine.id != "neutral" {
            fills.insert(mine.id.clone(), mp::fill_at(stop));
        }
        families.push(family);
    }
    for f in &fams {
        if !families.iter().any(|x| x.get("id").and_then(|v| v.as_str()) == Some(f.id.as_str())) {
            let (family, stop) = family_of(&config, &mut notes, None, f)?;
            if f.id != "neutral" {
                fills.insert(f.id.clone(), mp::fill_at(stop));
            }
            families.push(family);
        }
    }
    families.retain(|f| !crate::commands::theme_build::palette::derive_look::is_look_family(f));
    if families.is_empty() {
        return Ok(None);
    }
    let fid = |f: &Value| f.get("id").and_then(|v| v.as_str()).map(str::to_string);
    let slots: Vec<usize> = families.iter().enumerate().filter(|(_, f)| fid(f).map(|i| PALETTE_DIALS.contains(&i.as_str())).unwrap_or(false)).map(|(i, _)| i).collect();
    let in_order: Vec<Value> = fams.iter().filter_map(|x| families.iter().find(|f| fid(f).as_deref() == Some(x.id.as_str())).cloned()).collect();
    if in_order.len() == slots.len() {
        for (k, i) in slots.into_iter().enumerate() {
            families[i] = in_order[k].clone();
        }
    }
    let dials: Vec<Dial> = fams.iter().map(|f| f.as_dial()).collect();
    for (id, name, seed) in editor_look::grown_families(&dials, Some(base), &reader_rgb, &reader_alpha) {
        if !families.iter().any(|f| fid(f).as_deref() == Some(id.as_str())) {
            families.push(Value::Object([("id".to_string(), lit(&id)), ("name".to_string(), lit(&name)), ("seed".to_string(), lit(&seed))].into_iter().collect()));
        }
    }
    config.as_object_mut().unwrap().insert("families".into(), Value::Array(families.clone()));
    let colors_of = |c: &Value| -> String {
        let fams: Vec<Value> = c
            .get("families")
            .and_then(|f| f.as_array())
            .map(|a| a.iter().map(|f| Value::Array(vec![f.get("id").cloned().unwrap_or(Value::Null), lit(&key_lower(f.get("seed")))])).collect())
            .unwrap_or_default();
        json::stringify(&Value::Array(vec![jsv::present(c.get("vibrancy")).cloned().unwrap_or(Value::Null), Value::Array(fams)]), 0)
    };
    let recipe = jsv::present(config.get("recipe")).cloned().unwrap_or_else(|| lit(PALETTE_RECIPE));
    if own && recipe.as_str() == Some(PALETTE_RECIPE) && colors_of(&existing) != colors_of(&config) {
        notes.push(format!(
            "{file} makes its colors with the {PALETTE_RECIPE} recipe it was made with, whose pale shades stay at the edge of what a screen shows whatever the vibrancy; \"recipe\": \"{PALETTE_RECIPE_V2}\" there makes them follow the vibrancy and each color's own strength (its colors change once)"
        ));
    }
    let dead = dead_keys(&config);
    if !dead.is_empty() {
        notes.push(format!("{file}: the color generator does not read {}, so {} nothing", dead.join(", "), if dead.len() > 1 { "they change" } else { "it changes" }));
    }
    if let Some(np) = jsv::present(config.get("neutralProfile")) {
        let grays: Vec<&Value> = families.iter().filter(|f| f.get("kind").and_then(|k| k.as_str()) == Some("neutral")).collect();
        let unheld = grays.iter().filter(|f| {
            let anchors = f.get("anchors").and_then(|a| a.as_array()).cloned().unwrap_or_default();
            modes.iter().any(|m| !anchors.iter().any(|a| a.get("mode").and_then(|x| x.as_str()) == Some(m)))
        });
        if unheld.count() == 0 {
            notes.push(format!(
                "{file}: neutralProfile {} changes nothing here: {}",
                sv(np),
                if grays.is_empty() { "no color is a gray" } else { "each gray color holds its exact color in every mode, and that sets its grays" }
            ));
        }
    }
    if !fills.is_empty() {
        let ctx = Ctx::new(cwd, slug, data, base, &Map::new());
        let mut replaced = |id: &str, stop: f64| notes.push(format!("{file}: your dark anchor at shade {} of {id} is replaced by your exact {id} color", mp::shade_text(stop)));
        let r = ctx.with(|c| mp::anchor_dark_fills(&config, &dials, &mut fills, c, &mut replaced));
        match r {
            Ok(f) => {
                config.as_object_mut().unwrap().insert("families".into(), f);
            }
            Err(e) => {
                generate(&config, &file, None)?;
                return Err(plain(e));
            }
        }
    }
    Ok(Some(Plan { config, notes, fills, stored: false }))
}

fn key_lower(v: Option<&Value>) -> String {
    sval(v).to_lowercase()
}

/// The plan for a palette a newer CLI's recipe made (`planPalette`'s first
/// branch): kept as saved, or refused.
fn newer_plan(cwd: &Path, slug: &str, data: &PData, existing: &Value, fams: &[DialFamily], own_tokens: &Obj, file: &str) -> R<Plan> {
    let stored = stored_candidate(cwd, slug, existing);
    let dir = theme_dir(cwd, slug);
    let saved_key = SAVED_COLORS.with(|m| m.borrow().get(&dir).cloned()).unwrap_or_else(|| palette_made_from_key(saved_theme(cwd, slug).as_ref()));
    let differing = |list: &[DialFamily]| -> Option<DialFamily> {
        list.iter()
            .find(|f| {
                if !stored_has(stored.as_ref(), &f.id) {
                    return true;
                }
                match family_seed_of(existing, &f.id) {
                    Some(was) if truthy(Some(&was)) => !mp::same_color(&sv(&was), &f.seed),
                    _ => false,
                }
            })
            .cloned()
    };
    let made_from = differing(fams).is_none();
    let loaded = LOADED_SETTINGS.with(|m| m.borrow().get(&dir).cloned()).or_else(|| saved_theme(cwd, slug));
    let loaded_settings = loaded.as_ref().and_then(|l| l.get("settings")).filter(|s| s.is_array()).map(|s| objs(Some(s)));
    let hand = match (&stored, &loaded_settings) {
        (Some(_), Some(ls)) => differing(&dial_families_of(ls, own_tokens)),
        _ => None,
    };
    let existing_vibrancy = jsv::present(existing.get("vibrancy")).cloned().unwrap_or_else(|| json::num(VIBRANCY_DEFAULT));
    let back = hand.is_some()
        && dial_families_of(loaded_settings.as_deref().unwrap_or(&[]), own_tokens).iter().all(|l| !stored_has(stored.as_ref(), &l.id) || fams.iter().any(|f| f.id == l.id))
        && strict_num_eq(Some(&existing_vibrancy), dial_vibrancy(&data.settings).unwrap_or(VIBRANCY_DEFAULT));
    let data_key = palette_made_from_key(Some(&data.key_json()));
    if let Some(st) = &stored {
        if made_from && (data_key == saved_key || back) {
            let mut fills = IndexMap::new();
            for f in fams.iter().filter(|f| f.id != "neutral") {
                let anchors: Vec<Value> = existing
                    .get("families")
                    .and_then(|x| x.as_array())
                    .and_then(|a| a.iter().find(|x| x.get("id").and_then(|v| v.as_str()) == Some(f.id.as_str())))
                    .and_then(|x| x.get("anchors"))
                    .and_then(|a| a.as_array())
                    .cloned()
                    .unwrap_or_default();
                let exact = |m: &str| {
                    anchors.iter().find(|a| a.get("mode").and_then(|x| x.as_str()) == Some(m) && a.get("policy").and_then(|x| x.as_str()) == Some("exact") && mp::same_color(&jsv::string(a.get("color")), &f.seed)).cloned()
                };
                let ramp = st["palette"].get(&f.id).and_then(|r| jsv::present(r.get("light"))).cloned();
                let stop = exact("light")
                    .and_then(|a| jsv::present(a.get("stop")).cloned())
                    .or_else(|| ramp.as_ref().filter(|r| truthy(Some(r))).and_then(|r| mp::nearest_shade(r, &f.seed)).map(Value::String))
                    .unwrap_or_else(|| json::num(50.0));
                fills.insert(f.id.clone(), Fill { stop: mp::num_of(Some(&stop)), dark: exact("dark").is_some(), why: String::new(), ratio: 0.0 });
            }
            return Ok(Plan { config: existing.clone(), notes: vec![format!("{file}: {}", kept_palette_words(slug, existing.get("recipe")))], fills, stored: true });
        }
    }
    let recipe = jsv::string(existing.get("recipe"));
    let Some(stored) = stored.as_ref() else {
        return Err(aerr(
            format!(
                "{file}: {slug}'s colors use the {recipe} recipe, which this Astryx CLI ({}) does not make, and its palette file ({}) is missing or does not read, so the theme cannot be built until that file is back. Nothing was changed.",
                cli_version(),
                palette_files(slug).palette
            ),
            vec![],
            "ERR_PALETTE_GENERATION",
        ));
    };
    if let Some(hand) = hand {
        let ls = loaded_settings.unwrap_or_default();
        let named = |f: &DialFamily| f.source.clone().unwrap_or_else(|| if ls.iter().any(|x| is(x, "source", "dial") && is(x, "thing", &f.dial)) { f.dial.clone() } else { "--color-accent".into() });
        let name = named(&hand);
        let seed = stored_has(Some(stored), &hand.id).then(|| family_seed_of(existing, &hand.id).map(|v| sv(&v)).unwrap_or_else(|| "undefined".into()));
        let was = match &seed {
            Some(s) => format!("the saved palette was made from {s}"),
            None => format!("the saved palette has no shades for {}", hand.dial),
        };
        let diffs: Vec<DialFamily> = dial_families_of(&ls, own_tokens).into_iter().filter(|f| differing(std::slice::from_ref(f)).is_some()).collect();
        let vibrancy_off = !strict_num_eq(Some(&existing_vibrancy), dial_vibrancy(&ls).unwrap_or(VIBRANCY_DEFAULT));
        let source_file = format!("themes/{slug}/{slug}.theme.ts");
        let back_of = |f: &DialFamily| {
            if stored_has(Some(stored), &f.id) {
                format!("{} back to {}{}", named(f), family_seed_of(existing, &f.id).map(|v| sv(&v)).unwrap_or_else(|| "undefined".into()), if f.source.is_some() { format!(" in {source_file}") } else { String::new() })
            } else {
                format!("{} out{}", named(f), if f.source.is_some() { format!(" of {source_file}") } else { String::new() })
            }
        };
        let way = if diffs.len() == 1 && !vibrancy_off {
            if hand.source.is_some() {
                format!("Change it back in {source_file} to open the theme.")
            } else if let Some(s) = &seed {
                format!("Put it back by hand, or with set {slug} {name} {s}, to open the theme.")
            } else {
                "Take it out of the file by hand to open the theme.".into()
            }
        } else {
            let mut list: Vec<String> = diffs.iter().map(back_of).collect();
            if vibrancy_off {
                list.push(format!("vibrancy back to {}", sv(&existing_vibrancy)));
            }
            format!("Put every one back by hand to open the theme: {}.", list.join(", "))
        };
        return Err(aerr(
            format!(
                "{slug}'s colors use the {recipe} recipe, which this Astryx CLI ({}) does not make; its palette is kept as saved. {} sets {name} to {}, but {was}. {way} Nothing was changed.",
                cli_version(),
                if hand.source.is_some() { source_file.clone() } else { format!("themes/{slug}/{slug}.settings.json") },
                if hand.source.is_some() { hand.seed.clone() } else { sv(&hand.value) }
            ),
            vec![],
            "ERR_PALETTE_GENERATION",
        ));
    }
    Err(aerr(format!("{} Nothing was changed.", kept_palette_words(slug, existing.get("recipe"))), vec![], "ERR_PALETTE_GENERATION"))
}

/// `paletteConfig(cwd, slug, data, base)`.
pub fn palette_config(cwd: &Path, slug: &str, data: &PData, base: &Value) -> R<Option<Value>> {
    Ok(plan_palette(cwd, slug, data, base)?.map(|p| p.config))
}

/// `syncPalette(cwd, slug, data, base)`: writes the palette files the
/// settings ask for; sets `data.palette`; gives the notes.
pub fn sync_with(cwd: &Path, slug: &str, data: &mut PData, base: &Value) -> R<Vec<String>> {
    KEPT_DAMAGED.with(|k| k.borrow_mut().clear());
    let config = cwd.join(palette_files(slug).config);
    read_config(&config);
    keep_damaged(&config);
    let notes = sync_files(cwd, slug, data, base)?;
    let mut out: Vec<String> = KEPT_DAMAGED.with(|k| std::mem::take(&mut *k.borrow_mut()));
    out.extend(notes);
    Ok(out)
}

fn sha256(bytes: &[u8]) -> String {
    crate::commands::experimental::render::page::sha256_hex(bytes)
}

/// `configWrittenByEditor(cwd, slug, data)`.
fn config_written_by_editor(cwd: &Path, slug: &str, data: &PData) -> bool {
    let file = cwd.join(palette_files(slug).config);
    let Ok(bytes) = std::fs::read(&file) else { return false };
    let hash = sha256(&bytes);
    let saved = saved_theme(cwd, slug).and_then(|d| d.get("palette").cloned());
    data.palette.as_deref() == Some(hash.as_str()) || saved.as_ref().and_then(|v| v.as_str()) == Some(hash.as_str()) || read_written_record(cwd, slug).get("palette.config.json").and_then(|v| v.as_str()) == Some(hash.as_str())
}

fn sync_files(cwd: &Path, slug: &str, data: &mut PData, base: &Value) -> R<Vec<String>> {
    let f = palette_files(slug);
    let abs = |p: &str| cwd.join(p);
    let Some(plan) = plan_palette(cwd, slug, data, base)? else {
        let mine = config_written_by_editor(cwd, slug, data);
        data.palette = None;
        if !mine {
            return Ok(vec![]);
        }
        let edited = palette_edited(cwd, slug);
        let mut notes = Vec::new();
        for p in [&f.config, &f.receipt, &f.refs] {
            rm(&abs(p));
        }
        note_written(cwd, slug, "palette.config.json", None);
        if edited {
            notes.push(format!("{} was edited by hand, so it stays: the theme no longer reads it. Move it out of tokens/ to keep it as your own, or delete it", f.palette));
        } else {
            rm(&abs(&f.palette));
        }
        let tokens_dir = abs(&f.palette).parent().map(Path::to_path_buf).unwrap();
        if std::fs::read_dir(&tokens_dir).map(|mut d| d.next().is_none()).unwrap_or(false) {
            let _ = std::fs::remove_dir(&tokens_dir);
        }
        return Ok(notes);
    };
    if plan.stored {
        data.palette = std::fs::read(abs(&f.config)).ok().map(|b| sha256(&b));
        return Ok(vec![]);
    }
    let text = format!("{}\n", json::stringify(&plan.config, 2));
    let receipt = read_text(&abs(&f.receipt)).and_then(|t| parse_json(&t));
    let same = read_text(&abs(&f.config)).as_deref() == Some(text.as_str())
        && abs(&f.palette).exists()
        && receipt.as_ref().and_then(|r| r.get("generatorVersion")).and_then(|v| v.as_str()) == Some(gen::PALETTE_GENERATOR_VERSION);
    if same {
        data.palette = Some(sha256(text.as_bytes()));
        return Ok(if palette_edited(cwd, slug) {
            vec![format!(
                "{} was edited by hand, but the theme never reads it: it reads {}, which the editor writes from the generator, so your edit does not show. The next color change asks whether to keep or discard it",
                f.palette, f.refs
            )]
        } else {
            vec![]
        });
    }
    if palette_edited(cwd, slug) {
        return Err(aerr(
            format!(
                "{} was edited by hand, so the editor will not write over it. The theme never read the edit: it reads {}, which the editor writes from the generator. To keep your edits, move the file out of tokens/ (it is then yours: import it in {slug}.theme.ts); to discard them, delete it. Then run the command again, and the editor writes the generated shades back. Only color changes wait for this; other changes still work. Nothing was changed.",
                f.palette, f.refs
            ),
            vec![sugg(
                format!("{P} show {slug}"),
                format!("do this next: after you move {} out of tokens/ (keeps your edits) or delete it (discards them), run your command again; show lists the theme as it is now", f.palette),
            )],
            "ERR_THEME_INVALID",
        ));
    }
    let _ = std::fs::create_dir_all(abs(&f.config).parent().unwrap());
    note_written(cwd, slug, "palette.config.json", Some(&sha256(text.as_bytes())));
    write(&abs(&f.config), &text)?;
    data.palette = Some(sha256(text.as_bytes()));
    let opts = crate::commands::theme_build::palette::generate::GenerateOptions { out: Some(&f.palette), preview: None, overwrite: true };
    crate::commands::theme_build::palette::generate::theme_palette_generate(&f.config, &opts, &cwd.to_string_lossy()).map_err(|e| aerr(e.message, vec![], e.code))?;
    Ok(plan.notes)
}

/// `readWrittenRecord(cwd, slug)`.
pub fn read_written_record(cwd: &Path, slug: &str) -> Obj {
    read_record_in(&theme_dir(cwd, slug), slug)
}

/// `readRecordIn(dir, slug)`.
pub fn read_record_in(dir: &Path, slug: &str) -> Obj {
    read_regular_file(&dir.join(format!("{slug}.pictures.json")))
        .and_then(|b| parse_json(&String::from_utf8_lossy(&b)))
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

/// `writeWrittenRecord(cwd, slug, map)`.
pub fn write_written_record(cwd: &Path, slug: &str, map: &Obj) {
    let file = theme_dir(cwd, slug).join(format!("{slug}.pictures.json"));
    if std::fs::symlink_metadata(&file).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
        return;
    }
    if map.is_empty() {
        rm(&file);
    } else {
        let _ = std::fs::create_dir_all(file.parent().unwrap());
        let _ = write(&file, &format!("{}\n", json::stringify(&Value::Object(map.clone()), 2)));
    }
}

/// `noteWritten(cwd, slug, name, hash)`.
pub fn note_written(cwd: &Path, slug: &str, name: &str, hash: Option<&str>) {
    let mut map = read_written_record(cwd, slug);
    match hash {
        Some(h) if !h.is_empty() => {
            map.insert(name.into(), lit(h));
        }
        _ => {
            if map.shift_remove(name).is_none() {
                return;
            }
        }
    }
    write_written_record(cwd, slug, &json::js_key_order(map));
}

/// `objectLiteral(text, from)`.
pub fn object_literal(text: &str, from: usize) -> Option<Value> {
    let t: Vec<char> = text.chars().collect();
    let find = |pat: &[char], at: usize| -> Option<usize> { (at..t.len()).find(|&i| t[i..].starts_with(pat)) };
    let open = find(&['{'], from)?;
    let mut out: Vec<String> = Vec::new();
    let mut depth = 0i32;
    let mut i = open;
    let quote = |s: &str| json::stringify(&lit(s), 0);
    while i < t.len() {
        let c = t[i];
        if c == '/' && t.get(i + 1) == Some(&'/') {
            i = find(&['\n'], i)?;
            continue;
        }
        if c == '/' && t.get(i + 1) == Some(&'*') {
            i = find(&['*', '/'], i + 2)? + 2;
            continue;
        }
        if c == '"' || c == '\'' {
            let mut j = i + 1;
            let mut v = String::new();
            while j < t.len() && t[j] != c {
                if t[j] == '\\' {
                    j += 1;
                }
                match t.get(j) {
                    Some(ch) => v.push(*ch),
                    None => v.push_str("undefined"),
                }
                j += 1;
            }
            out.push(quote(&v));
            i = j + 1;
            continue;
        }
        if crate::commands::experimental::theme_editor::jsr::is_ws(c) {
            i += 1;
            continue;
        }
        if c == '{' || c == '[' {
            depth += 1;
        }
        if c == '}' || c == ']' {
            if out.last().map(|s| s == ",").unwrap_or(false) {
                out.pop();
            }
            depth -= 1;
        }
        if "{}[]:,".contains(c) {
            out.push(c.to_string());
            i += 1;
            if depth == 0 {
                break;
            }
            continue;
        }
        let word: String = t[i..].iter().take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '$' | '+' | '-')).collect();
        if word.is_empty() {
            return None;
        }
        i += word.chars().count();
        out.push(quote(&word));
    }
    parse_json(&out.concat())
}

/// `paletteData(text)`: the palette, black and white of a palette module.
pub fn palette_data(text: &str) -> Option<(Value, Option<String>, Option<String>)> {
    let t = strip_bom(text);
    let at = crate::commands::experimental::theme_editor::jsr::re(r"\bconst\s+palette\s*=", "").find(t)?.range().start;
    let palette = object_literal(t, t[..at].chars().count())?;
    if !matches!(palette, Value::Object(_) | Value::Array(_)) {
        return None;
    }
    let end = |name: &str| crate::commands::experimental::theme_editor::jsr::exec(&format!(r#"\bconst\s+{name}\s*=\s*["'](#[0-9a-fA-F]{{6}})["']"#), "", t).and_then(|g| g[1].clone()).map(|s| s.to_lowercase());
    Some((palette, end("black"), end("white")))
}

fn entries(v: Option<&Value>) -> Vec<(String, Value)> {
    match v {
        Some(Value::Object(m)) => json::js_key_order(m.clone()).into_iter().collect(),
        Some(Value::Array(a)) => a.iter().enumerate().map(|(i, x)| (i.to_string(), x.clone())).collect(),
        Some(Value::String(s)) => s.chars().enumerate().map(|(i, c)| (i.to_string(), lit(&c.to_string()))).collect(),
        _ => vec![],
    }
}

/// `samePalette(a, b)`.
fn same_palette(a: &Value, b: &Value) -> bool {
    let flat = |p: &Value| {
        let mut out = Vec::new();
        for (fam, f) in entries(Some(p)) {
            for m in ["light", "dark"] {
                for (stop, color) in entries(jsv::present(f.get(m))) {
                    out.push(format!("{fam}.{m}.{}={}", js_num(mp::js_to_number(&stop)), sv(&color).to_lowercase()));
                }
            }
        }
        out.sort_by(|x, y| x.encode_utf16().cmp(y.encode_utf16()));
        out.join("|")
    };
    flat(a) == flat(b)
}

/// The first line of the empty palette module a kept preview page imports.
pub const PALETTE_STAND_IN: &str = "// A stand-in for a preview page that imports this file: the theme has no generated colors.";

/// `paletteEdited(cwd, slug)`.
pub fn palette_edited(cwd: &Path, slug: &str) -> bool {
    let f = palette_files(slug);
    let file = cwd.join(&f.palette);
    if !file.exists() {
        return false;
    }
    let Some(text) = read_text(&file) else { return true };
    if text.starts_with(PALETTE_STAND_IN) {
        return false;
    }
    let receipt = read_text(&cwd.join(&f.receipt)).and_then(|t| parse_json(&t));
    if receipt.as_ref().and_then(|r| r.get("candidateSha256")).and_then(|v| v.as_str()) == Some(sha256(text.as_bytes()).as_str()) {
        return false;
    }
    let Some(data) = palette_data(&text) else { return true };
    let receipt_request = receipt.as_ref().and_then(|r| jsv::present(r.get("request"))).cloned();
    let mut request = receipt_request.clone();
    let mut config_mine = false;
    if !truthy(request.as_ref()) {
        request = (|| {
            let config_text = read_text(&cwd.join(&f.config))?;
            let saved = parse_json(&read_text(&theme_dir(cwd, slug).join(format!("{slug}.settings.json")))?)?;
            let saved = jsv::present(saved.get("palette")).cloned();
            config_mine = saved.is_none() || saved.as_ref().and_then(|s| s.as_str()) == Some(sha256(config_text.as_bytes()).as_str());
            parse_json(strip_bom(&config_text))
        })();
    }
    if truthy(request.as_ref()) && (truthy(receipt_request.as_ref()) || config_mine) {
        return match generate_tonal_palette(request.as_ref().unwrap()) {
            Ok(c) => !(same_palette(&c["palette"], &data.0) && data.1.as_deref().map(|b| Some(b) == c["black"].as_str()).unwrap_or(true) && data.2.as_deref().map(|w| Some(w) == c["white"].as_str()).unwrap_or(true)),
            Err(_) => true,
        };
    }
    refs_differ(cwd, slug, &data.0) != Some(false)
}

/// `refsDiffer(cwd, slug, palette)`.
fn refs_differ(cwd: &Path, slug: &str, palette: &Value) -> Option<bool> {
    let file = cwd.join(palette_files(slug).refs);
    if !file.exists() {
        return None;
    }
    let refs = read_text(&file).and_then(|t| object_literal(&t, 0));
    let Some(refs) = refs.filter(|r| matches!(r, Value::Object(_) | Value::Array(_))) else { return Some(true) };
    for (fam, f) in entries(Some(&refs)) {
        if !matches!(f, Value::Object(_) | Value::Array(_)) {
            continue;
        }
        for (m, ramp) in entries(Some(&f)) {
            for (stop, color) in entries(Some(&ramp)) {
                let mine = palette.get(&fam).and_then(|x| x.get(&m)).filter(|x| truthy(Some(x)));
                let at = mine.and_then(|mine| entries(Some(mine)).into_iter().find(|(k, _)| mp::js_to_number(k) == mp::js_to_number(&stop)).map(|(_, v)| v));
                if sval(at.as_ref()).to_lowercase() != sv(&color).to_lowercase() {
                    return Some(true);
                }
            }
        }
    }
    Some(false)
}

/// `assertNoPlaceholder(file, text)`.
pub fn assert_no_placeholder(file: &str, text: &str) -> R<()> {
    let Some(at) = text.find("@@palette:") else { return Ok(()) };
    let piece: String = text[at..].encode_utf16().take(60).collect::<Vec<u16>>().iter().map(|u| char::from_u32(*u as u32).unwrap_or('\u{fffd}')).collect();
    let what = piece.split(|c: char| c == '"' || c == ',' || c == ')' || crate::commands::experimental::theme_editor::jsr::is_ws(c)).next().unwrap_or("").to_string();
    Err(aerr(
        format!("{file} would hold {what}, a color reference that never resolved, so the change was not made. This is a bug in the editor; palette.config.json may hold a stop layout it cannot write. Nothing was changed."),
        vec![],
        "ERR_THEME_INVALID",
    ))
}

/// `paletteRefsSource(slug, candidate, source)`.
pub fn palette_refs_source(slug: &str, candidate: &Value, source: &str) -> Option<String> {
    let mut used: IndexMap<String, IndexMap<String, Vec<f64>>> = IndexMap::new();
    let mut ends: Vec<String> = Vec::new();
    let reads = r#"\bpalette(?:\.([a-z]\w*)|\["([a-z][a-z0-9-]*)"\])\.(light|dark)\[(\d+(?:\.\d+)?)\]|\bpalette\.(black|white)\b"#;
    for m in crate::commands::experimental::theme_editor::jsr::match_all(reads, "g", source) {
        if let Some(e) = &m[5] {
            if !ends.contains(e) {
                ends.push(e.clone());
            }
            continue;
        }
        let family = m[1].clone().or_else(|| m[2].clone()).unwrap_or_default();
        let stop: f64 = m[4].as_deref().unwrap_or("0").parse().unwrap_or(0.0);
        let set = used.entry(family).or_default().entry(m[3].clone().unwrap_or_default()).or_default();
        if !set.contains(&stop) {
            set.push(stop);
        }
    }
    if used.is_empty() && ends.is_empty() {
        return None;
    }
    let key = |k: &str| if crate::commands::experimental::theme_editor::jsr::test(r"^[A-Za-z_$][\w$]*$", "", k) { k.to_string() } else { json::stringify(&lit(k), 0) };
    let mut body = Vec::new();
    for (family, modes) in &used {
        body.push(format!("  {}: {{", key(family)));
        for mode in ["light", "dark"] {
            let Some(stops) = modes.get(mode) else { continue };
            let mut s = stops.clone();
            s.sort_by(|a, b| js_cmp(a - b));
            let pairs: Vec<String> = s.iter().map(|x| format!("{}: '{}'", js_num(*x), pcolor(&candidate["palette"], family, mode, *x))).collect();
            body.push(format!("    {mode}: {{{}}},", pairs.join(", ")));
        }
        body.push("  },".into());
    }
    for e in &ends {
        body.push(format!("  {e}: '{}',", if e == "black" { gen::PALETTE_BLACK } else { gen::PALETTE_WHITE }));
    }
    let mut lines = vec![
        format!("// Generated by `{P}` on every change: do not edit."),
        format!("// Only the shades {slug}.settings.ts reads, from {slug}.palette.ts, so the"),
        "// theme ships no shade it does not use.".into(),
        "// prettier-ignore".into(),
        format!("export const {} = {{", refs_name(slug)),
    ];
    lines.extend(body);
    lines.push("};".into());
    lines.push(String::new());
    Some(lines.join("\n"))
}

/// `syncPaletteRefs(cwd, slug, source, pal)`.
pub fn sync_refs_with(cwd: &Path, slug: &str, source: &str, pal: &Value) -> R<()> {
    assert_no_placeholder(&format!("themes/{slug}/{slug}.settings.ts"), source)?;
    let file = cwd.join(palette_files(slug).refs);
    let text = if truthy(Some(pal)) { palette_refs_source(slug, &pal["candidate"], source) } else { None };
    match text {
        None => {
            rm(&file);
            Ok(())
        }
        Some(t) => {
            let _ = std::fs::create_dir_all(file.parent().unwrap());
            write(&file, &t)
        }
    }
}

/// `familyRamp(cwd, slug, data, base, family)`.
pub fn family_ramp_of(cwd: &Path, slug: &str, data: &PData, base: &Value, family: &str) -> R<Option<Value>> {
    if dial_families_of(&data.settings, &Map::new()).iter().any(|f| f.id == family) {
        if let Some(plan) = plan_palette(cwd, slug, data, base)? {
            let ramp = candidate_of(cwd, slug, &plan)?["palette"].get(family).cloned();
            if let Some(r) = ramp {
                if truthy(r.get("light")) && truthy(r.get("dark")) {
                    return Ok(Some(r));
                }
            }
        }
    }
    if family != "neutral" {
        return Ok(None);
    }
    let grown = |m: &str| -> Option<Value> {
        let set = data.settings.iter().find(|s| token_setting(s, "--color-text-secondary") && (!has(s, "mode") || is(s, "mode", m))).and_then(|s| s.get("value")).map(|v| sval(Some(v)));
        let v = set.filter(|s| !s.is_empty() && reader_rgb(s).is_some()).or_else(|| base.get(m).and_then(|b| b.get("--color-text-secondary")).map(|v| sval(Some(v))));
        let rgb = v.filter(|v| !v.is_empty()).and_then(|v| reader_rgb(&v))?;
        mp::grown_grays(&mp::hex(&rgb), m)
    };
    let (Some(light), Some(dark)) = (grown("light"), grown("dark")) else { return Ok(None) };
    Ok(Some(Value::Object([("light".to_string(), light), ("dark".to_string(), dark)].into_iter().collect())))
}

/// `paletteMapping(cwd, slug, data, base, tokenDefaults)`.
pub fn mapping_of(cwd: &Path, slug: &str, data: &PData, base: &Value, token_defaults: &Map<String, Value>) -> R<Value> {
    if dial_families_of(&data.settings, &Map::new()).is_empty() {
        return Ok(Value::Null);
    }
    let f = palette_files(slug);
    let config = read_text(&cwd.join(&f.config));
    if let Some(c) = &config {
        if parse_json(strip_bom(c)).is_none() {
            return mapping_made(cwd, slug, data, base, token_defaults);
        }
    }
    let opt = |s: Option<String>| s.map(Value::String).unwrap_or(Value::Null);
    let key = sha256(
        json::stringify(
            &Value::Array(vec![
                lit(&cwd.to_string_lossy()),
                lit(slug),
                data.key_json(),
                base.clone(),
                Value::Object(token_defaults.clone()),
                opt(config),
                opt(read_text(&theme_dir(cwd, slug).join(format!("{slug}.settings.json")))),
                Value::Object(own_source_token_values(cwd, slug)),
                opt(read_text(&cwd.join(&f.palette))),
                opt(read_text(&cwd.join(&f.receipt))),
            ]),
            0,
        )
        .as_bytes(),
    );
    if let Some(kept) = MAPPINGS.with(|m| {
        let mut m = m.borrow_mut();
        let v = m.shift_remove(&key)?;
        m.insert(key.clone(), v.clone());
        Some(v)
    }) {
        return Ok(kept);
    }
    let made = mapping_made(cwd, slug, data, base, token_defaults)?;
    if !made.is_null() {
        MAPPINGS.with(|m| {
            let mut m = m.borrow_mut();
            m.insert(key, made.clone());
            if m.len() > 8 {
                m.shift_remove_index(0);
            }
        });
    }
    Ok(made)
}

/// `paletteMappingOf(cwd, slug, data, base, tokenDefaults)`.
fn mapping_made(cwd: &Path, slug: &str, data: &PData, base: &Value, token_defaults: &Map<String, Value>) -> R<Value> {
    let fams = dial_families_of(&data.settings, &own_source_token_values(cwd, slug));
    if fams.is_empty() {
        return Ok(Value::Null);
    }
    let Some(plan) = plan_palette(cwd, slug, data, base)? else { return Ok(Value::Null) };
    let candidate = candidate_of(cwd, slug, &plan)?;
    let ctx = Ctx::new(cwd, slug, data, base, token_defaults);
    let dials: Vec<Dial> = fams.iter().map(|f| f.as_dial()).collect();
    let mut mapping = ctx.with(|c| mp::map_palette(&candidate, &dials, &plan.fills, c)).map_err(plain)?;
    let only = if plan.stored { None } else { fams.iter().find(|f| f.id == "accent").and_then(|f| f.only.clone()) };
    if let Some(only) = only {
        let other = if only == "light" { "dark" } else { "light" };
        mapping.contrast.retain(|c| c.get("mode").and_then(|m| m.as_str()) != Some(other));
        let rest_data = PData {
            settings: data.settings.iter().filter(|x| !(token_setting(x, "--color-accent") && is(x, "mode", &only))).cloned().collect(),
            ..data.clone()
        };
        let rest = mapping_of(cwd, slug, &rest_data, base, token_defaults)?;
        let keys: Vec<String> = mapping.tokens.keys().cloned().collect();
        for k in keys {
            let before = rest.get("tokens").and_then(|t| t.get(&k)).and_then(|t| t.get(other)).filter(|v| truthy(Some(v))).cloned();
            let v = mapping.tokens.get_mut(&k).unwrap();
            if let Some(before) = before {
                let bc = sval(before.get("color"));
                if v.mode(other).color.to_lowercase() != bc.to_lowercase() {
                    *v.mode_mut(other) = Shade::new(0.0, bc).with_family("literal");
                }
                continue;
            }
            match base.get(other).and_then(|b| b.get(&k)).filter(|x| !x.is_null()) {
                None => {
                    mapping.tokens.shift_remove(&k);
                }
                Some(kept) => {
                    let mut s = Shade::new(0.0, sv(kept)).with_family("literal");
                    s.base = true;
                    *v.mode_mut(other) = s;
                }
            }
        }
    }
    let mut out = Map::new();
    out.insert("candidate".into(), candidate);
    out.insert("families".into(), Value::Array(fams.iter().map(|f| f.to_json()).collect()));
    for (k, v) in mapping.fields() {
        out.insert(k.into(), v);
    }
    out.insert("stored".into(), Value::Bool(plan.stored));
    out.insert("vibrancy".into(), jsv::present(plan.config.get("vibrancy")).cloned().unwrap_or_else(|| json::num(VIBRANCY_DEFAULT)));
    let mut notes: Vec<Value> = plan.notes.iter().map(|n| lit(n)).collect();
    if palette_edited(cwd, slug) {
        let f = palette_files(slug);
        notes.push(lit(&format!(
            "{} was edited by hand, but the theme never reads it: it reads {}, which the editor writes from the generator, so the edit does not show. The next color change asks whether to keep or discard it",
            f.palette, f.refs
        )));
    }
    out.insert("notes".into(), Value::Array(notes));
    Ok(Value::Object(out))
}

/// `keepShades(pal, kept, base)` of `_settings.mjs`.
pub fn keep_shades_of(pal: Value, kept: Option<&Value>, base: &Value) -> Value {
    let Some(kept) = kept.filter(|k| truthy(Some(k))) else { return pal };
    if !truthy(Some(&pal)) {
        return pal;
    }
    let stored = truthy(pal.get("stored"));
    let shade = |k: &str, m: &str, r: Option<&Value>| -> Option<Value> {
        let r = r?;
        let fam = r.get("family");
        let fam_s = fam.and_then(|f| f.as_str());
        if fam_s == Some("mapped") {
            return pal.get("tokens").and_then(|t| t.get(k)).and_then(|t| t.get(m)).filter(|v| !v.is_null()).cloned();
        }
        if fam_s == Some("literal") {
            let isbase = truthy(r.get("base"));
            let color = if isbase { base.get(m).and_then(|b| b.get(k)).cloned() } else { r.get("color").cloned() };
            let Some(Value::String(color)) = color else { return None };
            let mut s = Shade::new(0.0, color).with_family("literal");
            s.base = isbase;
            return Some(s.to_json());
        }
        let color = if fam_s == Some("white") || fam_s == Some("black") {
            pal["candidate"].get(fam_s.unwrap()).cloned()
        } else {
            let fk = jsv::string(fam);
            pal["candidate"]["palette"].get(&fk).and_then(|f| f.get(m)).and_then(|x| x.get(json::js_number_to_string(mp::num_of(r.get("stop"))))).cloned()
        };
        let Some(Value::String(color)) = color else { return None };
        let mut o = Map::new();
        o.insert("stop".into(), r.get("stop").cloned().unwrap_or(Value::Null));
        let alpha = r.get("alpha").filter(|a| truthy(Some(a))).map(sv);
        o.insert("color".into(), lit(&match &alpha {
            Some(a) => format!("{color}{a}"),
            None => color,
        }));
        if let Some(a) = alpha {
            o.insert("alpha".into(), lit(&a));
        }
        o.insert("family".into(), fam.cloned().unwrap_or(Value::Null));
        Some(Value::Object(o))
    };
    let mut tokens = Map::new();
    for (k, v) in entries(pal.get("tokens")) {
        let Some(old) = kept.get(&k).filter(|o| truthy(Some(o))) else {
            if !stored {
                tokens.insert(k, v);
            }
            continue;
        };
        let mut next = v.as_object().cloned().unwrap_or_default();
        for m in ["light", "dark"] {
            if !stored && v.get(m).and_then(|x| x.get("family")).and_then(|f| f.as_str()) == Some("literal") {
                continue;
            }
            match shade(&k, m, old.get(m)) {
                Some(r) => {
                    next.insert(m.into(), r);
                }
                None if stored => {
                    next.insert(m.into(), Value::Null);
                }
                None => {}
            }
        }
        if truthy(next.get("light")) && truthy(next.get("dark")) {
            tokens.insert(k, Value::Object(next));
        }
    }
    let pal_tokens = pal.get("tokens").and_then(|t| t.as_object()).cloned().unwrap_or_default();
    for (k, old) in entries(Some(kept)) {
        if k == "lifted parts" || pal_tokens.contains_key(&k) {
            continue;
        }
        let light = shade(&k, "light", old.get("light"));
        let dark = shade(&k, "dark", old.get("dark"));
        if let (Some(l), Some(d)) = (light, dark) {
            if truthy(Some(&l)) && truthy(Some(&d)) {
                let lf = old.get("light").and_then(|x| x.get("family"));
                let family = if lf.and_then(|f| f.as_str()) == Some("literal") { old.get("dark").and_then(|x| x.get("family")).cloned() } else { lf.cloned() };
                let mut o = Map::new();
                o.insert("family".into(), family.unwrap_or(Value::Null));
                o.insert("light".into(), l);
                o.insert("dark".into(), d);
                tokens.insert(k, Value::Object(o));
            }
        }
    }
    let mut out = pal.as_object().cloned().unwrap_or_default();
    out.insert("tokens".into(), Value::Object(json::js_key_order(tokens)));
    let lift = if truthy(kept.get("lifted parts")) { pal.get("lift").cloned().unwrap_or(Value::Null) } else { Value::Null };
    out.insert("lift".into(), lift);
    Value::Object(out)
}

/// `syncPalette(cwd, slug, data, base)`: sets `data.palette`.
pub fn sync_palette(cwd: &Path, slug: &str, data: &mut ThemeData, base: &Base) -> R<Vec<String>> {
    let mut d = PData::of(data);
    let notes = sync_with(cwd, slug, &mut d, base)?;
    if d.palette.is_some() {
        data.touch("palette");
    }
    data.palette = d.palette;
    Ok(notes)
}

/// `paletteMapping(cwd, slug, data, base, tokenDefaults)`.
pub fn palette_mapping(cwd: &Path, slug: &str, data: &ThemeData, base: &Base, token_defaults: &Map<String, Value>) -> R<Value> {
    mapping_of(cwd, slug, &PData::of(data), base, token_defaults)
}

/// `keepShades(pal, kept, base)`.
pub fn keep_shades(pal: Value, kept: Option<&Value>, base: &Base) -> R<Value> {
    Ok(keep_shades_of(pal, kept, base))
}

/// `syncPaletteRefs(cwd, slug, source, pal)`.
pub fn sync_palette_refs(cwd: &Path, slug: &str, source: &str, pal: &Value) -> R<()> {
    sync_refs_with(cwd, slug, source, pal)
}

/// `paletteKeptAsSaved(cwd, slug, data, base)`.
pub fn palette_kept_as_saved(cwd: &Path, slug: &str, data: &ThemeData, base: &Base) -> R<bool> {
    Ok(kept_as_saved(cwd, slug, &PData::of(data), base))
}

/// `familyRamp(cwd, slug, data, base, family)`.
pub fn family_ramp(cwd: &Path, slug: &str, data: &ThemeData, base: &Value, family: &str) -> R<Option<Value>> {
    family_ramp_of(cwd, slug, &PData::of(data), base, family)
}
