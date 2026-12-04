//! The values the palette mapping passes around, as the JS objects are:
//! a shade of a family (`StopRef`, `{stop, color, alpha?, family?,
//! exact?, base?}`) and a token's shades in both modes (`{family, light,
//! dark}`), with the JS reads the mapping makes of them.

use crate::json::{self, Map, Value};

/// `StopRef`: one token pointed at a palette stop in one mode.
#[derive(Clone, Debug, PartialEq)]
pub struct Shade {
    pub stop: f64,
    pub color: String,
    pub alpha: Option<String>,
    pub family: Option<String>,
    pub exact: bool,
    pub base: bool,
}

impl Shade {
    pub fn new(stop: f64, color: String) -> Shade {
        Shade { stop, color, alpha: None, family: None, exact: false, base: false }
    }

    pub fn with_family(mut self, family: &str) -> Shade {
        self.family = Some(family.to_string());
        self
    }

    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("stop".into(), json::num(self.stop));
        m.insert("color".into(), Value::String(self.color.clone()));
        if let Some(a) = &self.alpha {
            m.insert("alpha".into(), Value::String(a.clone()));
        }
        if let Some(f) = &self.family {
            m.insert("family".into(), Value::String(f.clone()));
        }
        if self.exact {
            m.insert("exact".into(), Value::Bool(true));
        }
        if self.base {
            m.insert("base".into(), Value::Bool(true));
        }
        Value::Object(m)
    }
}

/// A token's shade in each mode, and the family it belongs to.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub family: String,
    pub light: Shade,
    pub dark: Shade,
}

impl Token {
    pub fn new(family: &str, light: Shade, dark: Shade) -> Token {
        Token { family: family.to_string(), light, dark }
    }

    pub fn mode(&self, m: &str) -> &Shade {
        if m == "light" {
            &self.light
        } else {
            &self.dark
        }
    }

    pub fn mode_mut(&mut self, m: &str) -> &mut Shade {
        if m == "light" {
            &mut self.light
        } else {
            &mut self.dark
        }
    }

    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("family".into(), Value::String(self.family.clone()));
        m.insert("light".into(), self.light.to_json());
        m.insert("dark".into(), self.dark.to_json());
        Value::Object(m)
    }
}

/// A comparator's number as `Array#sort` reads it (NaN as 0).
pub fn js_cmp(d: f64) -> std::cmp::Ordering {
    if d < 0.0 {
        std::cmp::Ordering::Less
    } else if d > 0.0 {
        std::cmp::Ordering::Greater
    } else {
        std::cmp::Ordering::Equal
    }
}

/// A number as a template literal writes it.
pub fn js_num(n: f64) -> String {
    json::js_number_to_string(n)
}

/// `Boolean(v)` of a JSON value.
pub fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0 && !f.is_nan()).unwrap_or(false),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// `palette[id][m][stop]` as text (`String(undefined)` when missing).
pub fn pcolor(palette: &Value, id: &str, m: &str, stop: f64) -> String {
    match palette.get(id).and_then(|f| f.get(m)).and_then(|r| r.get(json::js_number_to_string(stop))) {
        Some(Value::String(s)) => s.clone(),
        Some(v) => crate::cli::format::js_string(v),
        None => "undefined".into(),
    }
}

/// `Object.keys(o)` of a JSON object, in JS order.
pub fn js_keys(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Object(m)) => json::js_key_order(m.clone()).keys().cloned().collect(),
        _ => vec![],
    }
}
