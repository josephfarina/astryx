//! The preview's file hashes: ports of `canonicalCode`, `contentHash`,
//! `formatterNeutral`, `formatterHash`, `oldContentHash` and
//! `sameAsRecorded` in api/theme-edit/_preview-app.mjs. `canonicalCode`
//! reads a file's syntax tree as Babel's parser gives it (node types, field
//! names and field order), parsed here by oxc and written out in Babel's
//! shape.

use crate::json::{Map, Value};

/// `digest(text)`: the first 16 hex digits of its sha256.
pub fn digest(text: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text).iter().map(|b| format!("{b:02x}")).collect::<String>()[..16].to_string()
}

/// `contentHash(text)`: `v3:` and the digest of the canonical code, or the
/// formatter-neutral `v2:` hash for a file that does not parse.
pub fn content_hash(text: &str) -> Result<String, String> {
    Ok(match canonical_code(text)? {
        Some(code) => format!("v3:{}", digest(code.as_bytes())),
        None => formatter_hash(text),
    })
}

/// `sameAsRecorded(text, h)`.
pub fn same_as_recorded(text: &str, h: &str) -> Result<bool, String> {
    Ok(if h.starts_with("v3:") {
        content_hash(text)? == h
    } else if h.starts_with("v2:") {
        formatter_hash(text) == h
    } else {
        old_content_hash(text) == h || digest(text.as_bytes()) == h
    })
}

/// `oldContentHash(text)`: white space, semicolons, commas and quote kinds
/// dropped.
pub fn old_content_hash(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '"' | '\'' | '`' => out.push('\''),
            ';' | ',' => {}
            c if crate::cli::format::js_ws(c) => {}
            c => out.push(c),
        }
    }
    digest(out.as_bytes())
}

/// `formatterHash(text)`.
pub fn formatter_hash(text: &str) -> String {
    format!("v2:{}", digest(formatter_neutral(text).as_bytes()))
}

fn re(p: &str) -> regress::Regex {
    regress::Regex::new(p).expect("pattern")
}

/// `formatterNeutral(text)`: the text with white space, semicolons,
/// trailing commas and quote kinds made the same as any formatter leaves
/// them, strings and comments kept.
pub fn formatter_neutral(text: &str) -> String {
    let punct = |c: char| "{}()[],;:<>=/.?!&|+*%^~-".contains(c);
    let string_after = re(r"(?:^|[=({[,:;!&|?+<]|\b(?:from|import|return|case|in|of|typeof|export|default))$");
    let t: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut space = false;
    let put = |out: &mut String, space: &mut bool, s: &str| {
        if *space && !out.is_empty() && !punct(out.chars().last().unwrap_or(' ')) && !s.chars().next().map_or(false, punct) {
            out.push(' ');
        }
        *space = false;
        out.push_str(s);
    };
    let ws = |c: char| crate::cli::format::js_ws(c);
    let find = |from: usize, pat: &[char]| -> Option<usize> { (from..t.len()).find(|&k| t[k..].starts_with(pat)) };
    let mut i = 0;
    while i < t.len() {
        let c = t[i];
        if ws(c) {
            space = true;
            i += 1;
            continue;
        }
        if c == '/' && (t.get(i + 1) == Some(&'/') || t.get(i + 1) == Some(&'*')) {
            let end = if t[i + 1] == '/' { find(i, &['\n']).unwrap_or(t.len()) } else { find(i + 2, &['*', '/']).map_or(t.len(), |k| k + 2) };
            let body: String = t[i..end].iter().collect();
            let collapsed = body.split(ws).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
            put(&mut out, &mut space, &collapsed);
            space = true;
            i = end;
            continue;
        }
        if (c == '"' || c == '\'') && string_after.find(out.trim_end_matches(ws)).is_some() {
            let mut j = i + 1;
            let mut body = String::new();
            while j < t.len() && t[j] != c && t[j] != '\n' {
                if t[j] == '\\' && j + 1 < t.len() {
                    let n = t[j + 1];
                    if n == '"' || n == '\'' {
                        body.push(n);
                    } else {
                        body.push('\\');
                        body.push(n);
                    }
                    j += 2;
                } else {
                    body.push(t[j]);
                    j += 1;
                }
            }
            if j < t.len() && t[j] == c {
                put(&mut out, &mut space, &format!("'{}'", body.replace('\'', "\\'")));
                i = j + 1;
                continue;
            }
        }
        if c == '`' {
            let mut j = i + 1;
            let mut depth = 0;
            while j < t.len() && !(t[j] == '`' && depth == 0) {
                if t[j] == '\\' {
                    j += 1;
                } else if t[j] == '$' && t.get(j + 1) == Some(&'{') {
                    depth += 1;
                } else if t[j] == '}' && depth > 0 {
                    depth -= 1;
                }
                j += 1;
            }
            let s: String = t[i..(j + 1).min(t.len())].iter().collect();
            put(&mut out, &mut space, &s);
            i = j + 1;
            continue;
        }
        if c == ';' {
            space = true;
            i += 1;
            continue;
        }
        if c == ',' {
            let mut j = i + 1;
            while j < t.len() && ws(t[j]) {
                j += 1;
            }
            if j < t.len() && "}])".contains(t[j]) {
                i += 1;
                continue;
            }
        }
        put(&mut out, &mut space, &c.to_string());
        i += 1;
    }
    out
}

/// `canonicalCode(text)`: the file's syntax tree as JSON, without
/// positions, parentheses, quote kinds or formatting, with its comments by
/// text. None when it does not parse; an error for syntax this port does
/// not read yet.
pub fn canonical_code(text: &str) -> Result<Option<String>, String> {
    let alloc = oxc_allocator::Allocator::default();
    let st = oxc_span::SourceType::tsx().with_module(true);
    let ret = oxc_parser::Parser::new(&alloc, text, st).parse();
    if ret.fatal_error || !ret.diagnostics.is_empty() {
        return Ok(None);
    }
    let json: Value = serde_json::from_str(&ret.program.to_estree_json(true, false)).map_err(|e| e.to_string())?;
    let c = Conv;
    let program = c.program(&json)?;
    let comments: Vec<Value> = ret
        .program
        .comments
        .iter()
        .map(|cm| {
            let (s, e) = (cm.span.start as usize, cm.span.end as usize);
            let raw = &text[s..e];
            let block = !matches!(cm.kind, oxc_ast::ast::CommentKind::Line);
            let v = if block { &raw[2..raw.len() - 2] } else { &raw[2..] };
            Value::String(collapse(v))
        })
        .collect();
    Ok(Some(crate::json::stringify(&Value::Array(vec![program, Value::Array(comments)]), 0)))
}

/// `value.replace(/\s+/g, ' ').trim()`.
fn collapse(v: &str) -> String {
    let ws = crate::cli::format::js_ws;
    let mut out = String::new();
    let mut gap = false;
    for ch in v.chars() {
        if ws(ch) {
            gap = true;
        } else {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.push(ch);
        }
    }
    out
}

/// The reader of oxc's ESTree JSON into Babel's shape.
struct Conv;

type R = Result<Value, String>;

fn ty(v: &Value) -> &str {
    v.get("type").and_then(|t| t.as_str()).unwrap_or("")
}

fn bool_of(v: &Value, k: &str) -> bool {
    v.get(k).and_then(|b| b.as_bool()).unwrap_or(false)
}

fn present(v: &Value, k: &str) -> Option<Value> {
    v.get(k).filter(|x| !x.is_null()).cloned()
}

/// A node in Babel's shape: its type, then its fields in order.
struct B(Map<String, Value>);

impl B {
    fn new(t: &str) -> B {
        let mut m = Map::new();
        m.insert("type".into(), Value::String(t.into()));
        B(m)
    }
    fn f(mut self, k: &str, v: Value) -> B {
        self.0.insert(k.into(), v);
        self
    }
    fn opt(self, k: &str, v: Option<Value>) -> B {
        match v {
            Some(v) => self.f(k, v),
            None => self,
        }
    }
    fn done(self) -> Value {
        Value::Object(self.0)
    }
}

impl Conv {
    fn n(&self, v: Option<&Value>) -> R {
        match v {
            Some(x) if !x.is_null() => self.node(x),
            _ => Ok(Value::Null),
        }
    }

    /// A field that Babel leaves out when it is missing.
    fn on(&self, v: &Value, k: &str) -> Result<Option<Value>, String> {
        match v.get(k) {
            Some(x) if !x.is_null() => Ok(Some(self.node(x)?)),
            _ => Ok(None),
        }
    }

    fn l(&self, v: Option<&Value>) -> R {
        let mut out = Vec::new();
        for x in v.and_then(|a| a.as_array()).into_iter().flatten() {
            out.push(if x.is_null() { Value::Null } else { self.node(x)? });
        }
        Ok(Value::Array(out))
    }

    fn program(&self, v: &Value) -> R {
        let (dirs, body) = self.statements(v.get("body"))?;
        Ok(B::new("Program").f("sourceType", Value::String("module".into())).f("interpreter", Value::Null).f("body", body).f("directives", dirs).done())
    }

    /// Statements with the leading directives apart, as Babel reads them.
    fn statements(&self, v: Option<&Value>) -> Result<(Value, Value), String> {
        let mut dirs = Vec::new();
        let mut body = Vec::new();
        let mut leading = true;
        for st in v.and_then(|a| a.as_array()).into_iter().flatten() {
            if leading && ty(st) == "ExpressionStatement" && st.get("directive").map_or(false, |d| d.is_string()) {
                let raw = st["expression"].get("raw").and_then(|r| r.as_str()).unwrap_or("");
                let value = raw.get(1..raw.len().saturating_sub(1)).unwrap_or("").to_string();
                dirs.push(B::new("Directive").f("value", B::new("DirectiveLiteral").f("value", Value::String(value)).done()).done());
                continue;
            }
            leading = false;
            body.push(self.node(st)?);
        }
        Ok((Value::Array(dirs), Value::Array(body)))
    }

    fn block(&self, v: &Value) -> R {
        let (dirs, body) = self.statements(v.get("body"))?;
        Ok(B::new("BlockStatement").f("body", body).f("directives", dirs).done())
    }

    fn type_annotation(&self, v: &Value, k: &str) -> Result<Option<Value>, String> {
        self.on(v, k)
    }

    /// `typeArguments` as Babel's `typeParameters`.
    fn type_args(&self, v: &Value) -> Result<Option<Value>, String> {
        match present(v, "typeArguments").or_else(|| present(v, "typeParameters")) {
            Some(x) => Ok(Some(self.node(&x)?)),
            None => Ok(None),
        }
    }

    fn function_body(&self, f: &Value) -> R {
        match f.get("body") {
            Some(bd) if !bd.is_null() => {
                if ty(bd) == "BlockStatement" || ty(bd) == "FunctionBody" {
                    self.block(bd)
                } else {
                    self.node(bd)
                }
            }
            _ => Ok(Value::Null),
        }
    }

    /// A function's fields after its `id`, Babel's way.
    fn function_rest(&self, b: B, f: &Value) -> Result<B, String> {
        Ok(b.f("generator", Value::Bool(bool_of(f, "generator")))
            .f("async", Value::Bool(bool_of(f, "async")))
            .opt("typeParameters", self.on(f, "typeParameters")?)
            .f("params", self.params(f.get("params"), false)?)
            .opt("returnType", self.on(f, "returnType")?)
            .f("body", self.function_body(f)?))
    }

    fn literal(&self, v: &Value) -> R {
        if let Some(r) = present(v, "regex") {
            return Ok(B::new("RegExpLiteral").f("pattern", r["pattern"].clone()).f("flags", r["flags"].clone()).done());
        }
        if let Some(b) = present(v, "bigint") {
            return Ok(B::new("BigIntLiteral").f("value", b).done());
        }
        Ok(match v.get("value") {
            Some(Value::String(s)) => B::new("StringLiteral").f("value", Value::String(s.clone())).done(),
            Some(Value::Bool(b)) => B::new("BooleanLiteral").f("value", Value::Bool(*b)).done(),
            Some(Value::Number(n)) => B::new("NumericLiteral").f("value", Value::Number(n.clone())).done(),
            _ => B::new("NullLiteral").done(),
        })
    }

    /// Whether a member or call in an optional chain is past its first `?.`.
    fn in_optional(v: &Value) -> bool {
        if bool_of(v, "optional") {
            return true;
        }
        match ty(v) {
            "MemberExpression" => Self::in_optional(&v["object"]),
            "CallExpression" => Self::in_optional(&v["callee"]),
            "TSNonNullExpression" => Self::in_optional(&v["expression"]),
            _ => false,
        }
    }

    fn chain(&self, v: &Value) -> R {
        match ty(v) {
            "MemberExpression" if Self::in_optional(v) => Ok(B::new("OptionalMemberExpression")
                .f("object", self.chain(&v["object"])?)
                .f("computed", Value::Bool(bool_of(v, "computed")))
                .f("property", self.node(&v["property"])?)
                .f("optional", Value::Bool(bool_of(v, "optional")))
                .done()),
            "CallExpression" if Self::in_optional(v) => {
                let targs = self.type_args(v)?;
                let b = B::new("OptionalCallExpression").f("callee", self.chain(&v["callee"])?);
                Ok(match targs {
                    Some(t) => b.f("arguments", self.l(v.get("arguments"))?).f("typeParameters", t).f("optional", Value::Bool(bool_of(v, "optional"))),
                    None => b.f("optional", Value::Bool(bool_of(v, "optional"))).f("arguments", self.l(v.get("arguments"))?),
                }
                .done())
            }
            "TSNonNullExpression" => Ok(B::new("TSNonNullExpression").f("expression", self.chain(&v["expression"])?).done()),
            _ => self.node(v),
        }
    }

    fn property(&self, v: &Value, in_pattern: bool) -> R {
        let kind = v.get("kind").and_then(|k| k.as_str()).unwrap_or("init");
        let computed = bool_of(v, "computed");
        if bool_of(v, "method") || kind == "get" || kind == "set" {
            let f = &v["value"];
            let b = B::new("ObjectMethod")
                .f("method", Value::Bool(bool_of(v, "method")))
                .f("key", plain_key(self.node(&v["key"])?, computed))
                .f("computed", Value::Bool(computed))
                .f("kind", Value::String(if kind == "init" { "method".into() } else { kind.into() }))
                .f("id", Value::Null);
            return Ok(self.function_rest(b, f)?.done());
        }
        let key = plain_key(self.node(&v["key"])?, computed);
        let value = if in_pattern || ty(&v["value"]).ends_with("Pattern") || ty(&v["value"]) == "RestElement" { self.pattern_as(&v["value"], !in_pattern)? } else { self.node(&v["value"])? };
        let shorthand = Value::Bool(bool_of(v, "shorthand"));
        Ok(if in_pattern {
            B::new("ObjectProperty").f("key", key).f("computed", Value::Bool(computed)).f("method", Value::Bool(false)).f("shorthand", shorthand).f("value", value)
        } else if computed {
            B::new("ObjectProperty").f("method", Value::Bool(false)).f("computed", Value::Bool(true)).f("key", key).f("shorthand", shorthand).f("value", value)
        } else {
            B::new("ObjectProperty").f("method", Value::Bool(false)).f("key", key).f("computed", Value::Bool(false)).f("shorthand", shorthand).f("value", value)
        }
        .done())
    }

    fn pattern(&self, v: &Value) -> R {
        self.pattern_as(v, false)
    }

    /// A pattern; `expr` for one Babel first read as an expression (an
    /// arrow's parameters, an assignment's target), whose properties keep
    /// the expression field order.
    fn pattern_as(&self, v: &Value, expr: bool) -> R {
        match ty(v) {
            "ObjectPattern" => {
                let mut props = Vec::new();
                for p in v["properties"].as_array().into_iter().flatten() {
                    props.push(if ty(p) == "Property" { self.property(p, !expr)? } else { self.pattern_as(p, expr)? });
                }
                Ok(B::new("ObjectPattern").f("properties", Value::Array(props)).opt("typeAnnotation", self.type_annotation(v, "typeAnnotation")?).done())
            }
            "ArrayPattern" => {
                let mut els = Vec::new();
                for e in v["elements"].as_array().into_iter().flatten() {
                    els.push(if e.is_null() { Value::Null } else { self.pattern_as(e, expr)? });
                }
                Ok(B::new("ArrayPattern").f("elements", Value::Array(els)).opt("typeAnnotation", self.type_annotation(v, "typeAnnotation")?).done())
            }
            "AssignmentPattern" => Ok(B::new("AssignmentPattern").f("left", self.pattern_as(&v["left"], expr)?).f("right", self.node(&v["right"])?).done()),
            "RestElement" => Ok(B::new("RestElement").f("argument", self.pattern_as(&v["argument"], expr)?).opt("typeAnnotation", self.type_annotation(v, "typeAnnotation")?).done()),
            _ => self.node(v),
        }
    }

    fn class_member(&self, v: &Value) -> R {
        match ty(v) {
            "MethodDefinition" | "TSAbstractMethodDefinition" => {
                let f = &v["value"];
                let kind = v.get("kind").and_then(|k| k.as_str()).unwrap_or("method");
                let b = B::new("ClassMethod");
                let b = if bool_of(v, "override") { b.f("override", Value::Bool(true)) } else { b };
                let b = b.opt("accessibility", present(v, "accessibility"));
                let b = b
                    .f("static", Value::Bool(bool_of(v, "static")))
                    .f("key", self.node(&v["key"])?)
                    .f("computed", Value::Bool(bool_of(v, "computed")))
                    .f("kind", Value::String(kind.into()))
                    .f("id", Value::Null);
                Ok(self.function_rest(b, f)?.done())
            }
            "PropertyDefinition" => {
                let b = B::new("ClassProperty");
                let b = if bool_of(v, "override") { b.f("override", Value::Bool(true)) } else { b };
                let b = b.opt("accessibility", present(v, "accessibility"));
                let b = if bool_of(v, "readonly") { b.f("readonly", Value::Bool(true)) } else { b };
                let b = b.f("static", Value::Bool(bool_of(v, "static"))).f("key", plain_key(self.node(&v["key"])?, bool_of(v, "computed"))).f("computed", Value::Bool(bool_of(v, "computed")));
                let b = b.opt("typeAnnotation", self.on(v, "typeAnnotation")?);
                Ok(b.f("value", self.n(v.get("value"))?).done())
            }
            other => Err(format!("class member {other}")),
        }
    }

    fn jsx_name(&self, v: &Value) -> R {
        match ty(v) {
            "JSXIdentifier" => Ok(B::new("JSXIdentifier").f("name", v["name"].clone()).done()),
            "JSXMemberExpression" => Ok(B::new("JSXMemberExpression").f("object", self.jsx_name(&v["object"])?).f("property", self.jsx_name(&v["property"])?).done()),
            "JSXNamespacedName" => Ok(B::new("JSXNamespacedName").f("namespace", self.jsx_name(&v["namespace"])?).f("name", self.jsx_name(&v["name"])?).done()),
            // A component name that is a plain identifier.
            "Identifier" => Ok(B::new("JSXIdentifier").f("name", v["name"].clone()).done()),
            "ThisExpression" => Ok(B::new("JSXIdentifier").f("name", Value::String("this".into())).done()),
            other => Err(format!("JSX name {other}")),
        }
    }

    /// JSX children as they render (`jsxChildren`).
    fn jsx_children(&self, v: Option<&Value>) -> R {
        let mut out: Vec<Value> = Vec::new();
        for ch in v.and_then(|a| a.as_array()).into_iter().flatten() {
            let text = match ty(ch) {
                "JSXText" => Some(jsx_text(&jsx_decode(ch))),
                "JSXExpressionContainer" if ty(&ch["expression"]) == "Literal" && ch["expression"]["value"].is_string() => ch["expression"]["value"].as_str().map(String::from),
                _ => None,
            };
            match text {
                None => out.push(self.node(ch)?),
                Some(t) => {
                    if let Some(Value::Object(last)) = out.last_mut() {
                        if last.get("type").and_then(|x| x.as_str()) == Some("Text") {
                            let joined = format!("{}{t}", last["value"].as_str().unwrap_or(""));
                            last.insert("value".into(), Value::String(joined));
                            continue;
                        }
                    }
                    out.push(B::new("Text").f("value", Value::String(t)).done());
                }
            }
        }
        Ok(Value::Array(out.into_iter().filter(|c| !(c["type"] == "Text" && c["value"] == "")).collect()))
    }

    fn ts_type(&self, v: &Value) -> R {
        self.ts_type_bare(v)
    }

    fn ts_type_bare(&self, v: &Value) -> R {
        let t = ty(v);
        Ok(match t {
            "TSAnyKeyword" | "TSUnknownKeyword" | "TSNumberKeyword" | "TSObjectKeyword" | "TSBooleanKeyword" | "TSBigIntKeyword" | "TSStringKeyword" | "TSSymbolKeyword" | "TSVoidKeyword"
            | "TSUndefinedKeyword" | "TSNullKeyword" | "TSNeverKeyword" | "TSIntrinsicKeyword" | "TSThisType" => B::new(t).done(),
            "TSTypeReference" => B::new(t).f("typeName", self.node(&v["typeName"])?).opt("typeParameters", self.type_args(v)?).done(),
            "TSQualifiedName" => B::new(t).f("left", self.node(&v["left"])?).f("right", self.node(&v["right"])?).done(),
            "TSTypeLiteral" => B::new(t).f("members", self.l(v.get("members"))?).done(),
            "TSUnionType" | "TSIntersectionType" => B::new(t).f("types", self.types(v.get("types"))?).done(),
            "TSArrayType" => B::new(t).f("elementType", self.ts_type(&v["elementType"])?).done(),
            "TSTupleType" => B::new(t).f("elementTypes", self.types(v.get("elementTypes"))?).done(),
            "TSNamedTupleMember" => B::new(t).f("optional", Value::Bool(bool_of(v, "optional"))).f("label", self.node(&v["label"])?).f("elementType", self.ts_type(&v["elementType"])?).done(),
            "TSOptionalType" | "TSRestType" => B::new(t).f("typeAnnotation", self.ts_type(&v["typeAnnotation"])?).done(),
            "TSTypeOperator" => B::new(t).f("operator", v["operator"].clone()).f("typeAnnotation", self.ts_type(&v["typeAnnotation"])?).done(),
            "TSIndexedAccessType" => B::new(t).f("objectType", self.ts_type(&v["objectType"])?).f("indexType", self.ts_type(&v["indexType"])?).done(),
            "TSLiteralType" => B::new(t).f("literal", self.node(&v["literal"])?).done(),
            "TSTypeQuery" => B::new(t).f("exprName", self.node(&v["exprName"])?).opt("typeParameters", self.type_args(v)?).done(),
            "TSFunctionType" | "TSConstructorType" => {
                let b = B::new(t);
                let b = if t == "TSConstructorType" { b.f("abstract", Value::Bool(bool_of(v, "abstract"))) } else { b };
                b.opt("typeParameters", self.on(v, "typeParameters")?).f("parameters", self.l(v.get("params"))?).f("typeAnnotation", self.n(v.get("returnType"))?).done()
            }
            "TSTypePredicate" => B::new(t)
                .f("parameterName", self.node(&v["parameterName"])?)
                .f("typeAnnotation", self.n(v.get("typeAnnotation"))?)
                .f("asserts", Value::Bool(bool_of(v, "asserts")))
                .done(),
            "TSConditionalType" => B::new(t)
                .f("checkType", self.ts_type(&v["checkType"])?)
                .f("extendsType", self.ts_type(&v["extendsType"])?)
                .f("trueType", self.ts_type(&v["trueType"])?)
                .f("falseType", self.ts_type(&v["falseType"])?)
                .done(),
            "TSParenthesizedType" => B::new(t).f("typeAnnotation", self.ts_type(&v["typeAnnotation"])?).done(),
            other => return Err(format!("type {other}")),
        })
    }

    fn types(&self, v: Option<&Value>) -> R {
        let mut out = Vec::new();
        for x in v.and_then(|a| a.as_array()).into_iter().flatten() {
            out.push(self.ts_type(x)?);
        }
        Ok(Value::Array(out))
    }

    fn node(&self, v: &Value) -> R {
        let t = ty(v);
        if t.starts_with("TS") && (t.ends_with("Type") || t.ends_with("Keyword") || matches!(t, "TSTypeReference" | "TSQualifiedName" | "TSTypeLiteral" | "TSNamedTupleMember" | "TSTypePredicate" | "TSTypeQuery")) && t != "TSAsExpression" {
            if t != "TSQualifiedName" {
                return self.ts_type(v);
            }
        }
        Ok(match t {
            "Identifier" => B::new("Identifier")
                .f("name", v["name"].clone())
                .opt("optional", if bool_of(v, "optional") { Some(Value::Bool(true)) } else { None })
                .opt("typeAnnotation", self.on(v, "typeAnnotation")?)
                .done(),
            "PrivateIdentifier" => B::new("PrivateName").f("id", B::new("Identifier").f("name", v["name"].clone()).done()).done(),
            "Literal" => self.literal(v)?,
            "ThisExpression" | "Super" | "EmptyStatement" | "DebuggerStatement" => B::new(t).done(),
            "ParenthesizedExpression" => self.node(&v["expression"])?,
            "ExpressionStatement" => B::new(t).f("expression", self.node(&v["expression"])?).done(),
            "BlockStatement" => self.block(v)?,
            "ReturnStatement" | "ThrowStatement" => B::new(t).f("argument", self.n(v.get("argument"))?).done(),
            "IfStatement" => B::new(t).f("test", self.node(&v["test"])?).f("consequent", self.node(&v["consequent"])?).f("alternate", self.n(v.get("alternate"))?).done(),
            "SwitchStatement" => B::new(t).f("discriminant", self.node(&v["discriminant"])?).f("cases", self.l(v.get("cases"))?).done(),
            "SwitchCase" => B::new(t).f("consequent", self.l(v.get("consequent"))?).f("test", self.n(v.get("test"))?).done(),
            "BreakStatement" | "ContinueStatement" => B::new(t).f("label", self.n(v.get("label"))?).done(),
            "LabeledStatement" => B::new(t).f("body", self.node(&v["body"])?).f("label", self.node(&v["label"])?).done(),
            "WhileStatement" => B::new(t).f("test", self.node(&v["test"])?).f("body", self.node(&v["body"])?).done(),
            "DoWhileStatement" => B::new(t).f("body", self.node(&v["body"])?).f("test", self.node(&v["test"])?).done(),
            "ForStatement" => B::new(t).f("init", self.n(v.get("init"))?).f("test", self.n(v.get("test"))?).f("update", self.n(v.get("update"))?).f("body", self.node(&v["body"])?).done(),
            "ForOfStatement" => B::new(t).f("await", Value::Bool(bool_of(v, "await"))).f("left", self.for_left(&v["left"])?).f("right", self.node(&v["right"])?).f("body", self.node(&v["body"])?).done(),
            "ForInStatement" => B::new(t).f("left", self.for_left(&v["left"])?).f("right", self.node(&v["right"])?).f("body", self.node(&v["body"])?).done(),
            "TryStatement" => B::new(t).f("block", self.node(&v["block"])?).f("handler", self.n(v.get("handler"))?).f("finalizer", self.n(v.get("finalizer"))?).done(),
            "CatchClause" => B::new(t).f("param", match v.get("param") { Some(p) if !p.is_null() => self.pattern(p)?, _ => Value::Null }).f("body", self.node(&v["body"])?).done(),
            "VariableDeclaration" => {
                let mut ds = Vec::new();
                for d in v["declarations"].as_array().into_iter().flatten() {
                    let b = B::new("VariableDeclarator").f("id", self.pattern(&d["id"])?);
                    let b = if bool_of(d, "definite") { b.f("definite", Value::Bool(true)) } else { b };
                    ds.push(b.f("init", self.n(d.get("init"))?).done());
                }
                let b = B::new(t).f("declarations", Value::Array(ds)).f("kind", v["kind"].clone());
                if bool_of(v, "declare") { b.f("declare", Value::Bool(true)) } else { b }.done()
            }
            "FunctionDeclaration" | "FunctionExpression" => {
                let b = B::new(t).f("id", self.n(v.get("id"))?);
                self.function_rest(b, v)?.done()
            }
            "ArrowFunctionExpression" => {
                let b = B::new(t).opt("returnType", self.on(v, "returnType")?).f("id", Value::Null).f("generator", Value::Bool(false)).f("async", Value::Bool(bool_of(v, "async")));
                let b = b.opt("typeParameters", self.on(v, "typeParameters")?);
                let body = if bool_of(v, "expression") { self.node(&v["body"])? } else { self.function_body(v)? };
                b.f("params", self.params(v.get("params"), true)?).f("body", body).done()
            }
            "ClassDeclaration" | "ClassExpression" => {
                let b = B::new(t);
                let b = if bool_of(v, "abstract") { b.f("abstract", Value::Bool(true)) } else { b };
                let b = b.f("id", self.n(v.get("id"))?).opt("typeParameters", self.on(v, "typeParameters")?).f("superClass", self.n(v.get("superClass"))?);
                let b = b.opt("superTypeParameters", match present(v, "superTypeArguments").or_else(|| present(v, "superTypeParameters")) { Some(x) => Some(self.node(&x)?), None => None });
                let imps = v.get("implements").and_then(|i| i.as_array()).filter(|a| !a.is_empty());
                let b = match imps { Some(_) => b.f("implements", self.l(v.get("implements"))?), None => b };
                let mut body = Vec::new();
                for m in v["body"]["body"].as_array().into_iter().flatten() {
                    body.push(self.class_member(m)?);
                }
                b.f("body", B::new("ClassBody").f("body", Value::Array(body)).done()).done()
            }
            "ImportDeclaration" => {
                let mut specs = Vec::new();
                for sp in v["specifiers"].as_array().into_iter().flatten() {
                    specs.push(match ty(sp) {
                        "ImportSpecifier" => {
                            let imported = self.node(&sp["imported"])?;
                            let local = self.node(&sp["local"])?;
                            let kind = sp.get("importKind").cloned().unwrap_or(Value::String("value".into()));
                            // Babel sets the kind before `local` unless the
                            // specifier has its own `type` modifier.
                            if kind == "type" {
                                B::new("ImportSpecifier").f("imported", imported).f("local", local).f("importKind", kind).done()
                            } else {
                                B::new("ImportSpecifier").f("imported", imported).f("importKind", kind).f("local", local).done()
                            }
                        }
                        other => B::new(other).f("local", self.node(&sp["local"])?).done(),
                    });
                }
                B::new(t)
                    .f("importKind", v.get("importKind").cloned().unwrap_or(Value::String("value".into())))
                    .f("specifiers", Value::Array(specs))
                    .f("source", self.node(&v["source"])?)
                    .f("attributes", self.l(v.get("attributes"))?)
                    .done()
            }
            "ExportDefaultDeclaration" => B::new(t).f("exportKind", Value::String("value".into())).f("declaration", self.node(&v["declaration"])?).done(),
            "ExportNamedDeclaration" => {
                let b = B::new(t).f("exportKind", v.get("exportKind").cloned().unwrap_or(Value::String("value".into()))).f("specifiers", self.l(v.get("specifiers"))?).f("source", self.n(v.get("source"))?);
                let b = b.f("attributes", self.l(v.get("attributes"))?);
                match present(v, "declaration") {
                    Some(d) => b.f("declaration", self.node(&d)?),
                    None => b.f("declaration", Value::Null),
                }
                .done()
            }
            "ExportSpecifier" => B::new(t).f("local", self.node(&v["local"])?).f("exported", self.node(&v["exported"])?).f("exportKind", v.get("exportKind").cloned().unwrap_or(Value::String("value".into()))).done(),
            "ArrayExpression" => {
                let mut els = Vec::new();
                for e in v["elements"].as_array().into_iter().flatten() {
                    els.push(if e.is_null() { Value::Null } else { self.node(e)? });
                }
                B::new(t).f("elements", Value::Array(els)).done()
            }
            "ObjectExpression" => {
                let mut props = Vec::new();
                for p in v["properties"].as_array().into_iter().flatten() {
                    props.push(if ty(p) == "Property" { self.property(p, false)? } else { self.node(p)? });
                }
                B::new(t).f("properties", Value::Array(props)).done()
            }
            "ObjectPattern" | "ArrayPattern" | "AssignmentPattern" | "RestElement" => self.pattern(v)?,
            "SpreadElement" => B::new(t).f("argument", self.node(&v["argument"])?).done(),
            "TemplateLiteral" => {
                let mut qs = Vec::new();
                for q in v["quasis"].as_array().into_iter().flatten() {
                    let mut val = Map::new();
                    val.insert("raw".into(), q["value"]["raw"].clone());
                    val.insert("cooked".into(), q["value"]["cooked"].clone());
                    qs.push(B::new("TemplateElement").f("value", Value::Object(val)).f("tail", Value::Bool(bool_of(q, "tail"))).done());
                }
                B::new(t).f("expressions", self.l(v.get("expressions"))?).f("quasis", Value::Array(qs)).done()
            }
            "TaggedTemplateExpression" => B::new(t).f("tag", self.node(&v["tag"])?).opt("typeParameters", self.type_args(v)?).f("quasi", self.node(&v["quasi"])?).done(),
            "UnaryExpression" | "UpdateExpression" => B::new(t).f("operator", v["operator"].clone()).f("prefix", Value::Bool(bool_of(v, "prefix"))).f("argument", self.node(&v["argument"])?).done(),
            "BinaryExpression" | "LogicalExpression" => B::new(t).f("left", self.node(&v["left"])?).f("operator", v["operator"].clone()).f("right", self.node(&v["right"])?).done(),
            "AssignmentExpression" => B::new(t).f("operator", v["operator"].clone()).f("left", self.pattern_as(&v["left"], true)?).f("right", self.node(&v["right"])?).done(),
            "ConditionalExpression" => B::new(t).f("test", self.node(&v["test"])?).f("consequent", self.node(&v["consequent"])?).f("alternate", self.node(&v["alternate"])?).done(),
            "SequenceExpression" => B::new(t).f("expressions", self.l(v.get("expressions"))?).done(),
            "AwaitExpression" => B::new(t).f("argument", self.node(&v["argument"])?).done(),
            "YieldExpression" => B::new(t).f("delegate", Value::Bool(bool_of(v, "delegate"))).f("argument", self.n(v.get("argument"))?).done(),
            "MemberExpression" => B::new(t).f("object", self.node(&v["object"])?).f("computed", Value::Bool(bool_of(v, "computed"))).f("property", self.node(&v["property"])?).done(),
            "CallExpression" => B::new(t).f("callee", self.node(&v["callee"])?).f("arguments", self.l(v.get("arguments"))?).opt("typeParameters", self.type_args(v)?).done(),
            "NewExpression" => B::new(t).f("callee", self.node(&v["callee"])?).opt("typeParameters", self.type_args(v)?).f("arguments", self.l(v.get("arguments"))?).done(),
            "ChainExpression" => self.chain(&v["expression"])?,
            "ImportExpression" => B::new("CallExpression").f("callee", B::new("Import").done()).f("arguments", self.l(Some(&Value::Array(vec![v["source"].clone()])))?).done(),
            "MetaProperty" => B::new(t).f("meta", self.node(&v["meta"])?).f("property", self.node(&v["property"])?).done(),
            "JSXElement" => B::new(t)
                .f("openingElement", self.node(&v["openingElement"])?)
                .f("closingElement", self.n(v.get("closingElement"))?)
                .f("children", self.jsx_children(v.get("children"))?)
                .done(),
            "JSXFragment" => B::new(t)
                .f("openingFragment", B::new("JSXOpeningFragment").done())
                .f("closingFragment", B::new("JSXClosingFragment").done())
                .f("children", self.jsx_children(v.get("children"))?)
                .done(),
            "JSXOpeningElement" => B::new(t)
                .f("name", self.jsx_name(&v["name"])?)
                .opt("typeParameters", self.type_args(v)?)
                .f("attributes", self.l(v.get("attributes"))?)
                .f("selfClosing", Value::Bool(bool_of(v, "selfClosing")))
                .done(),
            "JSXClosingElement" => B::new(t).f("name", self.jsx_name(&v["name"])?).done(),
            "JSXAttribute" => {
                let value = match v.get("value") {
                    Some(x) if ty(x) == "Literal" => {
                        let raw = x.get("raw").and_then(|r| r.as_str()).unwrap_or("");
                        let inner = raw.get(1..raw.len().saturating_sub(1)).unwrap_or("");
                        B::new("StringLiteral").f("value", Value::String(crate::js::babel_print::jsx_entities::decode_attr(inner))).done()
                    }
                    other => self.n(other)?,
                };
                B::new(t).f("name", self.jsx_name(&v["name"])?).f("value", value).done()
            }
            "JSXSpreadAttribute" | "JSXSpreadChild" => B::new(t).f("argument", self.node(&v.get("argument").or(v.get("expression")).cloned().unwrap_or(Value::Null))?).done(),
            "JSXExpressionContainer" => B::new(t).f("expression", self.node(&v["expression"])?).done(),
            "JSXEmptyExpression" => B::new(t).done(),
            "JSXText" => B::new(t).f("value", Value::String(jsx_decode(v))).done(),
            "JSXIdentifier" | "JSXMemberExpression" | "JSXNamespacedName" => self.jsx_name(v)?,
            "TSAsExpression" | "TSSatisfiesExpression" => B::new(t).f("expression", self.node(&v["expression"])?).f("typeAnnotation", self.ts_type(&v["typeAnnotation"])?).done(),
            "TSNonNullExpression" => B::new(t).f("expression", self.node(&v["expression"])?).done(),
            "TSTypeAnnotation" => B::new(t).f("typeAnnotation", self.ts_type(&v["typeAnnotation"])?).done(),
            "TSTypeAliasDeclaration" => {
                let b = B::new(t).f("id", self.node(&v["id"])?).opt("typeParameters", self.on(v, "typeParameters")?).f("typeAnnotation", self.ts_type(&v["typeAnnotation"])?);
                if bool_of(v, "declare") { b.f("declare", Value::Bool(true)) } else { b }.done()
            }
            "TSInterfaceDeclaration" => {
                let b = B::new(t).f("id", self.node(&v["id"])?).opt("typeParameters", self.on(v, "typeParameters")?);
                let exts = v.get("extends").and_then(|e| e.as_array()).filter(|a| !a.is_empty());
                let b = match exts {
                    Some(list) => {
                        let mut out = Vec::new();
                        for e in list {
                            out.push(B::new("TSExpressionWithTypeArguments").f("expression", self.node(&e["expression"])?).opt("typeParameters", self.type_args(e)?).done());
                        }
                        b.f("extends", Value::Array(out))
                    }
                    None => b,
                };
                let b = b.f("body", B::new("TSInterfaceBody").f("body", self.l(v["body"].get("body"))?).done());
                if bool_of(v, "declare") { b.f("declare", Value::Bool(true)) } else { b }.done()
            }
            "TSPropertySignature" => {
                let b = B::new(t);
                let b = if bool_of(v, "readonly") { b.f("readonly", Value::Bool(true)) } else { b };
                let b = b.f("key", plain_key(self.node(&v["key"])?, bool_of(v, "computed"))).f("computed", Value::Bool(bool_of(v, "computed")));
                let b = if bool_of(v, "optional") { b.f("optional", Value::Bool(true)) } else { b };
                b.opt("typeAnnotation", self.on(v, "typeAnnotation")?).done()
            }
            "TSMethodSignature" => {
                let b = B::new(t).f("key", self.node(&v["key"])?).f("computed", Value::Bool(bool_of(v, "computed")));
                let b = if bool_of(v, "optional") { b.f("optional", Value::Bool(true)) } else { b };
                b.f("kind", v["kind"].clone())
                    .opt("typeParameters", self.on(v, "typeParameters")?)
                    .f("parameters", self.l(v.get("params"))?)
                    .opt("typeAnnotation", self.on(v, "returnType")?)
                    .done()
            }
            "TSIndexSignature" => {
                let b = B::new(t);
                let b = if bool_of(v, "readonly") { b.f("readonly", Value::Bool(true)) } else { b };
                b.f("parameters", self.l(v.get("parameters"))?).opt("typeAnnotation", self.on(v, "typeAnnotation")?).done()
            }
            "TSTypeParameterDeclaration" | "TSTypeParameterInstantiation" => B::new(t).f("params", self.types_or_params(t, v.get("params"))?).done(),
            "TSTypeParameter" => {
                let b = B::new(t);
                let b = if bool_of(v, "in") { b.f("in", Value::Bool(true)) } else { b };
                let b = if bool_of(v, "out") { b.f("out", Value::Bool(true)) } else { b };
                let b = if bool_of(v, "const") { b.f("const", Value::Bool(true)) } else { b };
                b.f("name", v["name"]["name"].clone())
                    .opt("constraint", match present(v, "constraint") { Some(c) => Some(self.ts_type(&c)?), None => None })
                    .opt("default", match present(v, "default") { Some(c) => Some(self.ts_type(&c)?), None => None })
                    .done()
            }
            "TSQualifiedName" => B::new(t).f("left", self.node(&v["left"])?).f("right", self.node(&v["right"])?).done(),
            other => return Err(format!("syntax {other}")),
        })
    }

    fn types_or_params(&self, t: &str, v: Option<&Value>) -> R {
        if t == "TSTypeParameterInstantiation" {
            self.types(v)
        } else {
            self.l(v)
        }
    }

    fn params(&self, v: Option<&Value>, expr: bool) -> R {
        let mut out = Vec::new();
        for p in v.and_then(|a| a.as_array()).into_iter().flatten() {
            out.push(if ty(p) == "TSParameterProperty" { return Err("syntax TSParameterProperty".into()) } else { self.pattern_as(p, expr)? });
        }
        Ok(Value::Array(out))
    }

    fn for_left(&self, v: &Value) -> R {
        if ty(v) == "VariableDeclaration" {
            self.node(v)
        } else {
            self.pattern_as(v, true)
        }
    }
}

/// A key written "a" or a is the same key: an identifier-like string key
/// reads as the identifier.
fn plain_key(key: Value, computed: bool) -> Value {
    if computed || key["type"] != "StringLiteral" {
        return key;
    }
    let name = key["value"].as_str().unwrap_or("");
    let mut chars = name.chars();
    let start = chars.next().map_or(false, |c| c.is_ascii_alphabetic() || c == '_' || c == '$');
    if start && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$') {
        B::new("Identifier").f("name", Value::String(name.to_string())).done()
    } else {
        key
    }
}

/// A JSX text's value as Babel reads it: its entities decoded.
fn jsx_decode(v: &Value) -> String {
    crate::js::babel_print::jsx_entities::decode(v.get("raw").and_then(|r| r.as_str()).unwrap_or(""))
}

/// `jsxText(value)`: the text a run of JSX text renders.
fn jsx_text(value: &str) -> String {
    let normalized = value.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut last = 0;
    for (i, l) in lines.iter().enumerate() {
        if l.chars().any(|c| c != ' ' && c != '\t') {
            last = i;
        }
    }
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        let mut t = line.replace('\t', " ");
        if i != 0 {
            t = t.trim_start_matches(' ').to_string();
        }
        if i != lines.len() - 1 {
            t = t.trim_end_matches(' ').to_string();
        }
        if !t.is_empty() {
            if i == last {
                out.push_str(&t);
            } else {
                out.push_str(&t);
                out.push(' ');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    /// Each file's canonical code beside it (`<file>.rs.json`), for a
    /// comparison with Babel's (CANON_FILES=<paths, one per line>).
    #[test]
    fn dump_canonical() {
        let Ok(list) = std::env::var("CANON_FILES") else { return };
        for f in list.lines().filter(|l| !l.is_empty()) {
            let text = std::fs::read_to_string(f).expect("file");
            match super::canonical_code(&text) {
                Ok(Some(c)) => std::fs::write(format!("{f}.rs.json"), c).expect("write"),
                Ok(None) => eprintln!("{f}: does not parse"),
                Err(e) => eprintln!("{f}: {e}"),
            }
        }
    }
}
