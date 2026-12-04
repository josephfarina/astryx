//! A theme's own source, judged before a build (`_edit.mjs`
//! `ownTokenProblems`): every value the source gives `defineTheme()`, as a
//! build evaluates it, checked with the rules `set` uses, each named with
//! the file and line that write it. This part holds the evaluated input as
//! JavaScript types it (`J`) and the helpers the judge reads values with.

use crate::json::Value;

/// A value the theme's input holds, with its JavaScript type.
#[derive(Clone, Debug, PartialEq)]
pub enum J {
    Undef,
    Null,
    Bool(bool),
    Num(f64),
    Big(String),
    Str(String),
    Sym(String),
    Func,
    /// A boxed primitive (`new String('red')`).
    Boxed(Box<J>),
    Arr(Vec<J>),
    /// A plain object, its own enumerable entries in order.
    Obj(Vec<(String, J)>),
    /// Any other object (a Map, a Date, a class instance): its tag and entries.
    Other(String, Vec<(String, J)>),
    /// A value past the depth read, or one that holds itself.
    Deep,
}

/// The engine-side reader that types every value of the input
/// (`typeof`, a boxed primitive, `Object.prototype.toString`), entries in
/// `Object.entries` order.
pub const SERIALIZE: &str = r#"(v) => {
  const on = new Set();
  const ser = (x, d) => {
    if (x === undefined) return {t: 'u'};
    if (x === null) return {t: 'n'};
    const ty = typeof x;
    if (ty === 'string') return {t: 's', v: x};
    if (ty === 'number') return {t: 'num', v: String(x)};
    if (ty === 'boolean') return {t: 'b', v: x};
    if (ty === 'bigint') return {t: 'big', v: String(x)};
    if (ty === 'symbol') return {t: 'sym', v: String(x)};
    if (ty === 'function') return {t: 'f'};
    if (x instanceof String || x instanceof Number || x instanceof Boolean) return {t: 'box', v: ser(x.valueOf(), d)};
    if (d > 40 || on.has(x)) return {t: 'deep'};
    on.add(x);
    let out;
    if (Array.isArray(x)) out = {t: 'a', v: Array.from({length: x.length}, (_, i) => ser(x[i], d + 1))};
    else {
      const tag = Object.prototype.toString.call(x);
      out = {t: tag === '[object Object]' ? 'o' : 'x', tag, v: Object.entries(x).map(([k, y]) => [k, ser(y, d + 1)])};
    }
    on.delete(x);
    return out;
  };
  return ser(v, 0);
}"#;

impl J {
    /// The value [`SERIALIZE`] gives, read back.
    pub fn from_tagged(v: &Value) -> J {
        let t = v.get("t").and_then(|x| x.as_str()).unwrap_or("");
        let s = || v.get("v").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let entries = || v.get("v").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|e| Some((e.get(0)?.as_str()?.to_string(), J::from_tagged(e.get(1)?)))).collect()).unwrap_or_default();
        match t {
            "u" => J::Undef,
            "n" => J::Null,
            "s" => J::Str(s()),
            "num" => J::Num(crate::commands::build::js_to_number(&s())),
            "b" => J::Bool(v.get("v").and_then(|x| x.as_bool()).unwrap_or(false)),
            "big" => J::Big(s()),
            "sym" => J::Sym(s()),
            "f" => J::Func,
            "box" => J::Boxed(Box::new(v.get("v").map(J::from_tagged).unwrap_or(J::Undef))),
            "a" => J::Arr(v.get("v").and_then(|x| x.as_array()).map(|a| a.iter().map(J::from_tagged).collect()).unwrap_or_default()),
            "o" => J::Obj(entries()),
            "x" => J::Other(v.get("tag").and_then(|x| x.as_str()).unwrap_or("").to_string(), entries()),
            _ => J::Deep,
        }
    }

    /// `v && typeof v === 'object'`.
    pub fn is_object(&self) -> bool {
        matches!(self, J::Arr(_) | J::Obj(_) | J::Other(..) | J::Boxed(_) | J::Deep)
    }

    /// A plain object (`isBlock`).
    pub fn is_block(&self) -> bool {
        matches!(self, J::Obj(_))
    }

    /// Own entries, as `Object.entries` lists them.
    pub fn entries(&self) -> Vec<(String, J)> {
        match self {
            J::Obj(e) | J::Other(_, e) => e.clone(),
            J::Arr(a) => a.iter().enumerate().map(|(i, x)| (i.to_string(), x.clone())).collect(),
            J::Boxed(b) => match b.as_ref() {
                J::Str(s) => s.chars().enumerate().map(|(i, c)| (i.to_string(), J::Str(c.to_string()))).collect(),
                _ => vec![],
            },
            _ => vec![],
        }
    }

    /// `v[k]`, own entries only (undefined when absent).
    pub fn get(&self, k: &str) -> J {
        match self {
            J::Obj(e) | J::Other(_, e) => e.iter().rev().find(|(x, _)| x == k).map(|(_, v)| v.clone()).unwrap_or(J::Undef),
            J::Arr(a) => k.parse::<usize>().ok().and_then(|i| a.get(i).cloned()).unwrap_or(J::Undef),
            _ => J::Undef,
        }
    }

    /// `Object.hasOwn(v, k)`.
    pub fn has(&self, k: &str) -> bool {
        match self {
            J::Obj(e) | J::Other(_, e) => e.iter().any(|(x, _)| x == k),
            J::Arr(a) => k.parse::<usize>().map(|i| i < a.len()).unwrap_or(false),
            _ => false,
        }
    }

    pub fn keys(&self) -> Vec<String> {
        self.entries().into_iter().map(|(k, _)| k).collect()
    }

    /// JavaScript truthiness.
    pub fn truthy(&self) -> bool {
        match self {
            J::Undef | J::Null => false,
            J::Bool(b) => *b,
            J::Num(n) => *n != 0.0 && !n.is_nan(),
            J::Big(s) => s != "0",
            J::Str(s) => !s.is_empty(),
            _ => true,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            J::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn is_undef(&self) -> bool {
        matches!(self, J::Undef)
    }

    /// `writtenPrimitive(value)`.
    pub fn written_primitive(&self) -> J {
        match self {
            J::Big(s) => J::Str(s.clone()),
            J::Boxed(b) => (**b).clone(),
            other => other.clone(),
        }
    }

    /// `asPrimitive(value)`: each half of a pair too.
    pub fn as_primitive(&self) -> J {
        match self {
            J::Arr(a) => J::Arr(a.iter().map(J::written_primitive).collect()),
            other => other.written_primitive(),
        }
    }

    /// `String(value)`.
    pub fn string(&self) -> String {
        match self {
            J::Undef => "undefined".into(),
            J::Null => "null".into(),
            J::Bool(b) => b.to_string(),
            J::Num(n) => crate::json::js_number_to_string(*n),
            J::Big(s) | J::Str(s) | J::Sym(s) => s.clone(),
            J::Func => "function".into(),
            J::Boxed(b) => b.string(),
            J::Arr(a) => a.iter().map(|x| if matches!(x, J::Undef | J::Null) { String::new() } else { x.string() }).collect::<Vec<_>>().join(","),
            J::Obj(_) | J::Deep => "[object Object]".into(),
            J::Other(tag, _) => tag.clone(),
        }
    }

    /// `JSON.stringify(value, replacer)` with a BigInt as `<n>n` and a symbol
    /// as its text; None where JSON writes nothing (or the value holds
    /// itself).
    fn json(&self, in_array: bool) -> Option<Option<String>> {
        let quote = |s: &str| crate::json::stringify(&Value::String(s.to_string()), 0);
        Some(match self {
            J::Undef | J::Func => {
                if in_array {
                    Some("null".into())
                } else {
                    None
                }
            }
            J::Null => Some("null".into()),
            J::Bool(b) => Some(b.to_string()),
            J::Num(n) => Some(if n.is_finite() { crate::json::js_number_to_string(*n) } else { "null".into() }),
            J::Big(s) => Some(quote(&format!("{s}n"))),
            J::Sym(s) | J::Str(s) => Some(quote(s)),
            J::Boxed(b) => return b.json(in_array),
            J::Deep => return None,
            J::Arr(a) => {
                let mut parts = vec![];
                for x in a {
                    parts.push(x.json(true)?.unwrap_or_else(|| "null".into()));
                }
                Some(format!("[{}]", parts.join(",")))
            }
            J::Obj(e) | J::Other(_, e) => {
                let mut parts = vec![];
                for (k, x) in e {
                    if let Some(t) = x.json(false)? {
                        parts.push(format!("{}:{t}", quote(k)));
                    }
                }
                Some(format!("{{{}}}", parts.join(",")))
            }
        })
    }
}

/// `describeValue(value)`.
pub fn describe_value(v: &J) -> String {
    match v {
        J::Big(s) => format!("{s}n"),
        J::Num(n) if !n.is_finite() => crate::json::js_number_to_string(*n),
        J::Sym(s) => s.clone(),
        J::Func => "a function".into(),
        J::Undef => "undefined".into(),
        other => match other.json(false) {
            Some(Some(t)) => t,
            Some(None) => "undefined".into(),
            None => other.string(),
        },
    }
}

/// `asWritten(v)`: a value as the build writes it, when it is text.
pub fn as_written(v: &J) -> String {
    match v {
        J::Str(s) => s.clone(),
        J::Arr(a) if a.len() == 2 && a.iter().all(|h| matches!(h, J::Str(_))) => format!("light-dark({}, {})", a[0].string(), a[1].string()),
        _ => String::new(),
    }
}

/// `varsIn(node)`: the custom properties a block of tokens sets.
pub fn vars_in(node: &J) -> Vec<String> {
    match node {
        J::Obj(_) | J::Other(..) => node.keys().into_iter().filter(|k| k.starts_with("--")).collect(),
        _ => vec![],
    }
}

/// `varNames(value)`: the var() names a value (a text, or a pair of them)
/// reads.
pub fn var_names(v: &J) -> Vec<String> {
    let texts: Vec<String> = match v {
        J::Arr(a) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
        J::Str(s) => vec![s.clone()],
        _ => vec![],
    };
    texts.iter().flat_map(|t| crate::commands::theme_build::written_values::var_refs(t).into_iter().map(|(n, _)| n)).collect()
}

/// `cycleProblem(name, values)` over a block's custom properties.
pub fn cycle_problem(name: &str, values: &[(String, J)]) -> Option<String> {
    let mut reads: Vec<(String, Vec<String>)> = vec![];
    for (k, v) in values {
        let names = var_names(v);
        match reads.iter_mut().find(|(x, _)| x == k) {
            Some(slot) => slot.1 = names,
            None => reads.push((k.clone(), names)),
        }
    }
    crate::commands::theme_build::written_values::cycle_problem(name, &reads)
}

/// `customPropertyCycle(name, values)`.
pub fn custom_property_cycle(name: &str, values: &[(String, J)]) -> Option<Vec<String>> {
    let reads: Vec<(String, Vec<String>)> = values.iter().map(|(k, v)| (k.clone(), var_names(v))).collect();
    crate::commands::theme_build::written_values::custom_property_cycle(name, &reads)
}

/// The value as the theme build's typography and radius judges read it.
pub fn to_input(v: &J) -> Option<crate::commands::theme_build::input_fields::Input> {
    use crate::commands::theme_build::input_fields::Input;
    Some(match v.written_primitive() {
        J::Undef => return None,
        J::Null => Input::Value(Value::Null),
        J::Bool(b) => Input::Value(Value::Bool(b)),
        J::Num(n) if n.is_finite() => Input::Value(crate::json::num(n)),
        J::Num(n) => Input::NonFinite(n),
        J::Str(s) => Input::Value(Value::String(s)),
        J::Sym(s) => Input::Symbol(s),
        J::Func => Input::Function,
        J::Obj(e) => Input::Block(e.iter().filter_map(|(k, x)| Some((k.clone(), to_input(x)?))).collect(), false),
        other => Input::Value(to_value(&other)),
    })
}

/// The value as JSON, for the judges that read plain data.
pub fn to_value(v: &J) -> Value {
    match v {
        J::Undef | J::Func | J::Deep => { let mut m = crate::json::Map::new(); m.insert("__js".into(), Value::String("undefined".into())); Value::Object(m) },
        J::Null => Value::Null,
        J::Bool(b) => Value::Bool(*b),
        J::Num(n) => crate::json::num(*n),
        J::Big(s) | J::Str(s) | J::Sym(s) => Value::String(s.clone()),
        J::Boxed(b) => to_value(b),
        J::Arr(a) => Value::Array(a.iter().map(to_value).collect()),
        J::Obj(e) | J::Other(_, e) => Value::Object(e.iter().map(|(k, x)| (k.clone(), to_value(x))).collect()),
    }
}
