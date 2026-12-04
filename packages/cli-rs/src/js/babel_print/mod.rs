//! Babel 7's compile of a TypeScript or JSX module, as theme build runs it
//! on a theme's local modules (api/theme/build/self-contained.mjs
//! `compileModule`): @babel/core's `transformSync` with
//! @babel/plugin-transform-typescript (`isTSX`, `allExtensions`,
//! `onlyRemoveTypeImports: false`), @babel/plugin-transform-react-jsx
//! (`runtime: 'automatic'`) and the import rewrite, printed by
//! @babel/generator. Each step is a port over oxc's parse: the tree Babel
//! parses (convert), its comment attachment (attach), the plugins'
//! traversal (transform) and the printer (generator).

pub mod ast;
pub mod attach;
pub mod convert;
pub mod generator;
pub mod jsx_entities;
pub mod transform;

/// The JavaScript Babel makes of `source`, the module at `file`, with each
/// local import `rewrite` names (as written, to what it becomes) rewritten.
pub fn compile(source: &str, file: &str, rewrite: &[(String, String)]) -> Result<String, String> {
    let lower = file.to_ascii_lowercase();
    let ts = [".ts", ".tsx", ".mts", ".cts"].iter().any(|e| lower.ends_with(e));
    let jsx = lower.ends_with(".tsx") || lower.ends_with(".jsx");
    let parsed = convert::parse(source, file, ts, jsx)?;
    let mut ast = parsed.ast;
    attach::attach(&mut ast, parsed.program, source, &parsed.paren_spans);
    let mut t = transform::Transform::new(ast, parsed.program, parsed.value_used, rewrite);
    t.run();
    if let Some(e) = t.error {
        return Err(e);
    }
    Ok(generator::Printer::new(&t.ast).generate(parsed.program))
}

#[cfg(test)]
mod tests {
    /// One source's output, for a look (BABEL_PRINT_FILE=<name>).
    #[test]
    fn show_one() {
        let Ok(name) = std::env::var("BABEL_PRINT_FILE") else { return };
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/js/babel_print/testdata/corpus");
        let source = std::fs::read_to_string(dir.join(&name)).unwrap();
        eprintln!("{}", super::compile(&source, &dir.join(&name).to_string_lossy(), &[]).unwrap_or_else(|e| e));
    }

    /// Every source of the corpus compiles to what @babel/core made of it
    /// (testdata/expected.json, recorded by scripts/babel-oracle.mjs); an
    /// `unported-*` source is refused as not cloned yet.
    #[test]
    fn corpus_matches_babel() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/js/babel_print/testdata");
        let expected: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("expected.json")).unwrap()).unwrap();
        let rewrites: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("rewrites.json")).unwrap()).unwrap();
        let mut failed = Vec::new();
        for (name, want) in expected.as_object().unwrap() {
            let source = std::fs::read_to_string(dir.join("corpus").join(name)).unwrap();
            let rewrite: Vec<(String, String)> = rewrites.get(name).and_then(|r| r.as_object()).map(|m| m.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect()).unwrap_or_default();
            let got = super::compile(&source, &dir.join("corpus").join(name).to_string_lossy(), &rewrite);
            let want = want["code"].as_str();
            // A construct the port does not take yet says so; it never
            // prints something else.
            if name.starts_with("unported-") {
                if !matches!(&got, Err(e) if e.starts_with("not cloned yet")) {
                    failed.push(name.clone());
                }
                continue;
            }
            match (got, want) {
                (Ok(g), Some(w)) if g == w => {}
                (got, _) => {
                    if std::env::var("BABEL_PRINT_SHOW").is_ok() {
                        let g = got.unwrap_or_else(|e| format!("ERROR {e}"));
                        let w = want.unwrap_or("");
                        let first = g.lines().zip(w.lines()).position(|(a, b)| a != b).unwrap_or(g.lines().count().min(w.lines().count()));
                        eprintln!("== {name} first difference at line {}:\n got: {:?}\nwant: {:?}", first + 1, g.lines().nth(first), w.lines().nth(first));
                    }
                    failed.push(name.clone());
                }
            }
        }
        assert!(failed.is_empty(), "{} of {} differ: {:?}", failed.len(), expected.as_object().unwrap().len(), failed);
    }
}
