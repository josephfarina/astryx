//! Port of `resolvedTokens(ctx, slug)` (`_settings.mjs`): the built theme's
//! tokens in both modes, read through Core's own resolver, and the tokens
//! each part sets for itself.

use super::context::Ctx;
use super::err::{aerr, not_cloned, plain, Fail, R};
use super::jsr;
use super::settings::theme_files;
use super::tables::P;
use super::types::Resolved;
use crate::cli::command::Suggestion;
use crate::json::Value;
use indexmap::IndexMap;

/// The theme object of the loaded module with its null tokens left out
/// (`withoutNullTokens`), its own token maps as data, and a reader that
/// resolves it in a mode. The theme stays a live object: Core reads its
/// fields and prototype as the app does, so the copy keeps every property
/// descriptor as the JS does.
const LOADED: &str = r#"(mod) => {
  const MAPS = ['tokens', 'localTokens'];
  const SURFACES = ['onDark', 'onLight', '__onDark', '__onLight'];
  const hasNull = map => !!map && typeof map === 'object' && Object.values(map).includes(null);
  const nulls = block =>
    !!block && typeof block === 'object' &&
    (MAPS.some(m => hasNull(block[m])) || SURFACES.some(f => block[f] !== block && nulls(block[f])));
  const strip = block => {
    if (!block || typeof block !== 'object') return block;
    const fields = Object.getOwnPropertyDescriptors(block);
    for (const [f, d] of Object.entries(fields)) {
      if (!('value' in d)) continue;
      if (MAPS.includes(f) && hasNull(d.value))
        fields[f] = {...d, value: Object.fromEntries(Object.entries(d.value).filter(([, v]) => v !== null))};
      else if (SURFACES.includes(f) && nulls(d.value)) fields[f] = {...d, value: strip(d.value)};
    }
    return Object.defineProperties(Object.create(Object.getPrototypeOf(block)), fields);
  };
  const found = Object.values(mod).find(v => v && typeof v === 'object' && typeof v.name === 'string');
  return nulls(found) ? strip(found) : found;
}"#;

/// `resolve(mode)`: Core's resolved tokens of the theme in a mode, each as
/// its text, or the error's message.
const RESOLVE: &str = r#"(core, t, mode) => {
  try {
    const m = core.resolveThemeTokens(t, {mode});
    return {ok: Object.fromEntries(Object.entries(m ?? {}).map(([k, v]) => [k, typeof v === 'string' ? v : String(v)]))};
  } catch (e) {
    return {error: e instanceof Error ? e.message : String(e)};
  }
}"#;

/// The tokens each part sets for itself, and the theme's own token map.
const PARTS: &str = r#"(t) => {
  const parts = {};
  for (const [target, blocks] of Object.entries(t?.components ?? {}))
    for (const block of Object.values(blocks ?? {}))
      for (const [k, v] of Object.entries(block ?? {}))
        if (k.startsWith('--') && typeof v === 'string') (parts[target] ??= {})[k] = v;
  const kinds = {};
  for (const [k, raw] of Object.entries(t?.tokens ?? {}))
    kinds[k] = raw && typeof raw === 'object' && !Array.isArray(raw) ? 'object'
      : Array.isArray(raw) ? (raw.length === 2 && raw.every(x => typeof x === 'string') ? 'pair' : 'badPair')
      : typeof raw;
  return {parts, kinds, tokens: Object.fromEntries(Object.entries(t?.tokens ?? {}).filter(([, v]) => typeof v === 'string'))};
}"#;

fn eval(s: &mut crate::js::live::LiveSession, src: &str) -> R<boa_engine::JsValue> {
    s.ctx().eval(boa_engine::Source::from_bytes(src)).map_err(|e| plain(e.to_string()))
}

fn string_map(v: &Value) -> IndexMap<String, String> {
    v.as_object().map(|m| m.iter().map(|(k, x)| (k.clone(), x.as_str().unwrap_or("").to_string())).collect()).unwrap_or_default()
}

/// `nonTextToken(t, typeOf)` over the theme's own tokens as read: the
/// first token a build would write as no CSS value, or None.
fn non_text_token(ctx: &Ctx, kinds: &Value, tokens: &Value) -> Option<String> {
    let kinds = kinds.as_object()?;
    for (k, kind) in kinds {
        match kind.as_str().unwrap_or("") {
            "object" | "badPair" => return Some(k.clone()),
            "pair" => {
                if ctx.c.type_of(k) != "color" {
                    return Some(k.clone());
                }
            }
            "string" => {
                let raw = tokens.get(k).and_then(|x| x.as_str()).unwrap_or("");
                let Some(m) = jsr::exec(r"^light-dark\((.*)\)$", "s", jsr::trim(raw)) else { continue };
                let parts: Vec<String> = super::css_color::split_top(m[1].as_deref().unwrap_or(""), ',').iter().map(|x| jsr::trim(x).to_string()).collect();
                if parts.len() != 2 {
                    continue;
                }
                let missing = parts.iter().any(|x| jsr::test("^(|null|undefined|true|false)$", "", x));
                let unitless = ctx.c.type_of(k) == "size" && parts.iter().any(|x| jsr::test(r"^-?\d+(\.\d+)?$", "", x) && super::catalog::js_number(x) != 0.0);
                if missing || unitless || ctx.c.type_of(k) != "color" {
                    return Some(k.clone());
                }
            }
            _ => return Some(k.clone()),
        }
    }
    None
}

/// `resolvedTokens(ctx, slug)`.
pub fn resolved_tokens(ctx: &Ctx, slug: &str) -> R<Resolved> {
    let f = theme_files(&ctx.project.cwd, slug);
    let source = std::fs::read_to_string(&f.js).map_err(|e| plain(e.to_string()))?;
    let name = format!(".{slug}.load-{}-{}.mjs", crate::host::process::id(), super::parts::random_suffix());
    let code = jsr::replace(r"//.*$", "gm", &jsr::replace(r"/\*[\s\S]*?\*/", "g", &source, ""), "");
    let local = jsr::test(r#"^\s*(import|export)\b[^;]*\bfrom\s+['"]\.\.?/"#, "m", &code);
    if local {
        return not_cloned("experimental theme editor: a built theme module with imports of its own folder");
    }
    let mut copy = f.dir.join(&name);
    if let Some(cache) = &ctx.project.cache_dir {
        if std::fs::create_dir_all(cache).is_ok() && std::fs::write(cache.join(&name), &source).is_ok() {
            copy = cache.join(&name);
        }
    }
    if copy.starts_with(&f.dir) {
        std::fs::write(&copy, &source).map_err(|e| plain(e.to_string()))?;
    }
    let loaded = super::base::import(&copy);
    let _ = std::fs::remove_file(&copy);
    let module = match loaded {
        Ok(m) => m,
        Err(Fail::A(mut e)) => {
            e.message = e.message.replace(&copy.to_string_lossy().to_string(), &f.js.to_string_lossy());
            return Err(Fail::A(e));
        }
        Err(e) => return Err(e),
    };
    let core = super::base::import(&ctx.project.theme_file)?;
    let (light, dark, parts_v) = crate::js::live::with_live(|s| -> R<(Value, Value, Value)> {
        let loaded = eval(s, LOADED)?;
        let t = s.call(&loaded, &[boa_engine::JsValue::from(module.clone())]).map_err(|e| plain(s.error_message(&e).unwrap_or_default()))?;
        let parts = eval(s, PARTS)?;
        let p = s.call(&parts, &[t.clone()]).map_err(|e| plain(s.error_message(&e).unwrap_or_default()))?;
        let p = s.to_value(&p).map_err(plain)?;
        let resolve = eval(s, RESOLVE)?;
        let mut modes = vec![];
        for mode in ["light", "dark"] {
            let r = s
                .call(&resolve, &[boa_engine::JsValue::from(core.clone()), t.clone(), boa_engine::JsValue::from(boa_engine::JsString::from(mode))])
                .map_err(|e| plain(s.error_message(&e).unwrap_or_default()))?;
            modes.push(s.to_value(&r).map_err(plain)?);
        }
        let dark = modes.pop().unwrap();
        let light = modes.pop().unwrap();
        Ok((light, dark, p))
    })?;
    let bad = non_text_token(ctx, &parts_v["kinds"], &parts_v["tokens"]);
    let list = || vec![Suggestion { name: format!("{P} how --list tokens"), reason: Some("every token and its type".into()) }];
    for r in [&light, &dark] {
        if let Some(msg) = r.get("error").and_then(|x| x.as_str()) {
            if bad.is_some() {
                return not_cloned("experimental theme editor: the message for a token value that is not text");
            }
            return Err(aerr(format!("{slug} could not be read: {msg}."), list(), "ERR_THEME_INVALID"));
        }
    }
    if bad.is_some() {
        return not_cloned("experimental theme editor: the message for a token value that is not text");
    }
    Ok(Resolved {
        light: string_map(&light["ok"]),
        dark: string_map(&dark["ok"]),
        parts: parts_v["parts"].as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), string_map(v))).collect()).unwrap_or_default(),
    })
}
