//! The generator and the look's seeds against what the JS CLI answers for
//! the corpus `scripts/palette-oracle.mjs` records.

use super::derive_look::*;
use super::generator::generate_tonal_palette;
use super::oracle;
use crate::json::{Map, Value};
use indexmap::IndexMap;

const RECORDING: &[u8] = include_bytes!("testdata/palette-oracle.jsonl.zz");

fn str_map(v: &Value) -> IndexMap<String, String> {
    v.as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string())).collect()).unwrap_or_default()
}

fn obj(map: IndexMap<String, String>) -> Value {
    Value::Object(map.into_iter().map(|(k, v)| (k, Value::String(v))).collect::<Map<String, Value>>())
}

fn opt(v: &Value) -> Option<&str> {
    v.as_str()
}

#[test]
fn generator_and_look_seeds_match_the_js_cli() {
    let lines = oracle::lines(RECORDING, "pure");
    let n = oracle::check(&lines, |f, input| {
        Some(match f {
            "generateTonalPalette" => generate_tonal_palette(&input[0]).map_err(|m| {
                let mut e = Map::new();
                e.insert("message".into(), Value::String(m));
                Value::Object(e)
            }),
            "lookSeeds" => Ok(obj(look_seeds(opt(&input[0]), opt(&input[1])))),
            "tintStops" => Ok(Value::Array(tint_stops(opt(&input[0])).iter().map(|s| crate::json::num(*s)).collect())),
            "statusSeeds" => Ok(obj(status_seeds(&str_map(&input[0]), opt(&input[1])))),
            "cvdClashes" => Ok(Value::Array(
                cvd_clashes(&str_map(&input[0]))
                    .into_iter()
                    .map(|(a, b, v)| {
                        let mut m = Map::new();
                        m.insert("a".into(), Value::String(a));
                        m.insert("b".into(), Value::String(b));
                        m.insert("vision".into(), Value::String(v.into()));
                        Value::Object(m)
                    })
                    .collect(),
            )),
            "isLookFamily" => Ok(Value::Bool(is_look_family(&input[0]))),
            _ => return None,
        })
    });
    assert!(n > 1000, "the recording holds {n} answers");
}
