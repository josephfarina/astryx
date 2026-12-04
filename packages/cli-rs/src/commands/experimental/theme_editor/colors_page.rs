//! The preview's Colors page (`colorsPageSource` of `_preview.mjs`,
//! `colorsPage` of `_preview-app.mjs`): each generated color's shades in
//! light and dark, with the tokens that use each shade.

use super::err::R;
use super::settings::load_theme;
use crate::json::Value;
use std::path::Path;

fn q(s: &str) -> String {
    super::compile::js::quote(s)
}

/// `JSON.stringify` of an object whose keys JS orders: integer keys first,
/// ascending, then the others as inserted.
fn js_object(entries: &[(String, String)]) -> String {
    let is_index = |k: &str| !k.is_empty() && k.len() < 10 && k.bytes().all(|b| b.is_ascii_digit()) && (k == "0" || !k.starts_with('0'));
    let mut ints: Vec<&(String, String)> = entries.iter().filter(|(k, _)| is_index(k)).collect();
    ints.sort_by_key(|(k, _)| k.parse::<u64>().unwrap_or(0));
    let rest = entries.iter().filter(|(k, _)| !is_index(k));
    let parts: Vec<String> = ints.into_iter().chain(rest).map(|(k, v)| format!("{}:{v}", q(k))).collect();
    format!("{{{}}}", parts.join(","))
}

/// Uses: family -> mode -> shade -> tokens, in insertion order.
pub type Uses = Vec<(String, [(&'static str, Vec<(String, Vec<String>)>); 2])>;

const PAGE: &str = r#"{"padding":32,"display":"grid","gap":32,"fontFamily":"var(--font-family-body)","color":"var(--color-text-primary)"}"#;

/// `colorsPageSource({slug, module, seeds, uses})`.
pub fn colors_page_source(slug: &str, module: Option<&str>, seeds: &[(String, String)], uses: &Uses) -> String {
    let mut lines: Vec<String> = vec![
        "// Written by `astryx experimental theme preview add`: the theme's generated colors.".into(),
        "// `astryx experimental theme editor set` rewrites it with every change.".into(),
        "'use client';".into(),
        String::new(),
    ];
    let Some(module) = module else {
        lines.extend(
            [
                "",
                "export default function ColorsPage() {",
                "  return (",
                &format!("    <div style={{{PAGE}}}>"),
                "      <p style={{margin: 0}}>",
                &format!("        {{{}}}", q(&format!("This theme sets no color yet. Set one, and its shades show here: astryx experimental theme editor set {slug} accent \"#7c3aed\""))),
                "      </p>",
                "    </div>",
                "  );",
                "}",
                "",
            ]
            .iter()
            .map(|s| s.to_string()),
        );
        return lines.join("\n");
    };
    let seeds_json = js_object(&seeds.iter().map(|(k, v)| (k.clone(), q(v))).collect::<Vec<_>>());
    let uses_json = js_object(
        &uses
            .iter()
            .map(|(fam, modes)| {
                let m: Vec<(String, String)> = modes
                    .iter()
                    .map(|(mode, shades)| (mode.to_string(), js_object(&shades.iter().map(|(s, toks)| (s.clone(), format!("[{}]", toks.iter().map(|t| q(t)).collect::<Vec<_>>().join(",")))).collect::<Vec<_>>())))
                    .collect();
                (fam.clone(), js_object(&m))
            })
            .collect::<Vec<_>>(),
    );
    let body: Vec<String> = vec![
        format!("import {{palette}} from {};", q(module)),
        String::new(),
        "type Mode = 'light' | 'dark';".into(),
        "type Ramp = Readonly<Record<string, string>>;".into(),
        String::new(),
        format!("const SEEDS: Record<string, string> = {seeds_json};"),
        "// The tokens that use each shade, by color, mode and shade.".into(),
        format!("const USES: Record<string, Partial<Record<Mode, Record<string, string[]>>>> = {uses_json};"),
        "const COLORS = Object.entries(palette) as Array<[string, Readonly<Partial<Record<Mode, Ramp>>>]>;".into(),
        "const MODES: Mode[] = ['light', 'dark'];".into(),
        String::new(),
        "export default function ColorsPage() {".into(),
        "  return (".into(),
        format!("    <div style={{{PAGE}}}>"),
        "      <div>".into(),
        "        <h1 style={{margin: 0, fontSize: 28}}>Colors</h1>".into(),
        "        <p style={{margin: '8px 0 0', color: 'var(--color-text-secondary)'}}>".into(),
        format!("          {{{}}}", q(&format!("Each color is generated from one seed, light and dark. An outlined shade is one a token uses. Change one with: astryx experimental theme editor set {slug} accent <color>"))),
    ];
    lines.extend(body);
    lines.extend(
        [
            "        </p>",
            "      </div>",
            "      {COLORS.map(([name, ramps]) => (",
            "        <section key={name} style={{display: 'grid', gap: 12}}>",
            "          <h2 style={{margin: 0, fontSize: 20, textTransform: 'capitalize'}}>",
            "            {name}",
            "            {SEEDS[name] ? (",
            "              <span style={{marginLeft: 8, fontSize: 14, fontWeight: 400, textTransform: 'none', color: 'var(--color-text-secondary)'}}>",
            "                from {SEEDS[name]}",
            "              </span>",
            "            ) : null}",
            "          </h2>",
            "          {MODES.filter(mode => ramps[mode]).map(mode => (",
            "            <div key={mode} style={{display: 'grid', gap: 6}}>",
            "              <div style={{fontSize: 13, fontWeight: 600, textTransform: 'capitalize'}}>{mode}</div>",
            "              <div style={{display: 'grid', gridTemplateColumns: 'repeat(7, minmax(0, 1fr))', gap: 8}}>",
            "                {Object.entries(ramps[mode] ?? {}).map(([shade, hex]) => {",
            "                  const tokens = USES[name]?.[mode]?.[shade] ?? [];",
            "                  return (",
            "                    <div",
            "                      key={shade}",
            "                      title={tokens.join(', ')}",
            "                      style={{",
            "                        border: tokens.length ? '2px solid var(--color-text-primary)' : '1px solid var(--color-border)',",
            "                        borderRadius: 8,",
            "                        overflow: 'hidden',",
            "                        background: 'var(--color-background-card)',",
            "                      }}>",
            "                      <div style={{background: hex, height: 48}} />",
            "                      <div style={{padding: 6, fontSize: 11, lineHeight: 1.4, fontFamily: 'ui-monospace, monospace'}}>",
            "                        <div>",
            "                          <strong>{shade}</strong> {hex}",
            "                        </div>",
            "                        {tokens.map(t => (",
            "                          <div key={t} style={{color: 'var(--color-text-secondary)', overflowWrap: 'anywhere'}}>",
            "                            {t}",
            "                          </div>",
            "                        ))}",
            "                      </div>",
            "                    </div>",
            "                  );",
            "                })}",
            "              </div>",
            "            </div>",
            "          ))}",
            "        </section>",
            "      ))}",
            "    </div>",
            "  );",
            "}",
            "",
        ]
        .iter()
        .map(|s| s.to_string()),
    );
    lines.join("\n")
}

/// `colorsPage(cwd, dir, slug)`: the Colors page source of a theme, and
/// whether the theme has generated colors.
pub fn colors_page(cwd: &Path, dir: &Path, slug: &str) -> R<(String, bool)> {
    let data = load_theme(cwd, slug)?;
    let ctx = super::context::context(cwd)?;
    let base = super::base::base_resolved(&ctx.project, data.like.as_deref())?;
    let pal = super::palette::palette_mapping(cwd, slug, &data, &base, &super::parts::token_defaults(&ctx.project))?;
    let file = cwd.join(super::palette::palette_files(slug).palette);
    if !super::jsv::truthy(Some(&pal)) || !file.exists() {
        return Ok((colors_page_source(slug, None, &[], &vec![]), false));
    }
    let exact = |token: &str, m: &str| {
        data.settings.iter().any(|s| {
            s.str("source") == Some("token") && s.str("thing") == Some(token) && !super::jsv::truthy(s.fields.get("on")) && !super::jsv::truthy(s.fields.get("when")) && !super::jsv::truthy(s.fields.get("state")) && (!super::jsv::truthy(s.fields.get("mode")) || s.str("mode") == Some(m))
        })
    };
    let mut uses: Uses = vec![];
    let modes = data.modes();
    for (token, v) in pal.get("tokens").and_then(|t| t.as_object()).cloned().unwrap_or_default() {
        for m in &modes {
            if exact(&token, m) {
                continue;
            }
            let r = &v[*m];
            let fam = super::jsv::string(r.get("family"));
            if fam == "black" || fam == "white" {
                continue;
            }
            let family = match r.get("family") {
                None | Some(Value::Null) => super::jsv::string(v.get("family")),
                f => super::jsv::string(f),
            };
            let idx = match uses.iter().position(|(f, _)| *f == family) {
                Some(i) => i,
                None => {
                    uses.push((family.clone(), [("light", vec![]), ("dark", vec![])]));
                    uses.len() - 1
                }
            };
            let slot = &mut uses[idx].1[if *m == "light" { 0 } else { 1 }].1;
            let stop = super::jsv::string(r.get("stop"));
            let alpha = if super::jsv::truthy(r.get("alpha")) { format!(" (opacity {})", super::jsv::string(r.get("alpha"))) } else { String::new() };
            let entry = format!("{token}{alpha}");
            match slot.iter_mut().find(|(s, _)| *s == stop) {
                Some((_, l)) => l.push(entry),
                None => slot.push((stop, vec![entry])),
            }
        }
    }
    let page_dir = dir.join("_pages");
    let target = file.to_string_lossy().trim_end_matches(".ts").to_string();
    let rel = crate::discovery::nodepath::relative(&page_dir.to_string_lossy(), &target);
    let module = if rel.starts_with('.') { rel } else { format!("./{rel}") };
    let seeds: Vec<(String, String)> = pal.get("families").and_then(|f| f.as_array()).cloned().unwrap_or_default().iter().map(|f| (super::jsv::string(f.get("id")), super::jsv::string(f.get("seed")))).collect();
    Ok((colors_page_source(slug, Some(&module), &seeds, &uses), true))
}
