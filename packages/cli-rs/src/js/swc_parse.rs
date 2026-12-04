//! The first parse error in a TypeScript source, in the words of the parser
//! Node strips types with (swc), for `strip_types`. A small recursive-descent
//! parser of the TypeScript a module holds: it follows swc's structure where
//! that decides the message (what a construct expects next, which parts swc
//! tries and abandons, where it asks for a token and finds the end), and
//! nothing more. The reference answers live in `testdata/strip_types.json`.

#[derive(Clone, Debug, PartialEq)]
enum K {
    W(String),
    Num,
    Str,
    Tpl,
    Re,
    P(&'static str),
    Eof,
    /// A token the lexer cannot read, with swc's message.
    Bad(&'static str),
}

#[derive(Clone, Debug)]
struct Tk {
    k: K,
    nl: bool,
    s: usize,
    e: usize,
}

const PUNCT: &[&str] = &[
    "...", "===", "!==", "**=", "<<=", "&&=", "||=", "??=", "=>", "==", "!=", "<=", "&&", "||", "??", "?.", "++", "--", "+=", "-=",
    "*=", "/=", "%=", "&=", "|=", "^=", "**", "<<", "{", "}", "(", ")", "[", "]", ";", ",", "<", ">", "+", "-", "*", "/", "%", "&",
    "|", "^", "!", "~", "?", ":", "=", ".", "@", "#",
];

const REGEX_AFTER: &[&str] = &[
    "(", ",", "=", ":", "[", "!", "&", "|", "?", "{", "}", ";", "&&", "||", "??", "=>", "+", "-", "*", "%", "==", "===", "!=", "!==",
    "+=", "-=", "*=", "%=", "&=", "|=", "^=", "&&=", "||=", "??=", "~", "^",
];
const REGEX_AFTER_WORD: &[&str] = &["return", "typeof", "case", "do", "else", "in", "of", "new", "delete", "void", "throw", "yield", "await"];

fn lex(src: &str) -> Vec<Tk> {
    let b = src.as_bytes();
    let mut out: Vec<Tk> = Vec::new();
    let mut i = 0;
    let mut nl = false;
    loop {
        // Whitespace and comments.
        while i < b.len() {
            let c = b[i];
            if c == b'\n' || c == b'\r' {
                nl = true;
                i += 1;
            } else if c == b' ' || c == b'\t' || c == 0x0b || c == 0x0c {
                i += 1;
            } else if c == b'/' && b.get(i + 1) == Some(&b'/') {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
                match src[i + 2..].find("*/") {
                    Some(at) => {
                        if src[i..i + 2 + at].contains('\n') {
                            nl = true;
                        }
                        i += at + 4;
                    }
                    None => {
                        out.push(Tk { k: K::Bad("Unterminated block comment"), nl, s: i, e: b.len() });
                        return out;
                    }
                }
            } else if c >= 0x80 {
                let ch = src[i..].chars().next().unwrap();
                if ch.is_whitespace() {
                    if ch == '\u{2028}' || ch == '\u{2029}' {
                        nl = true;
                    }
                    i += ch.len_utf8();
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        let s = i;
        if i >= b.len() {
            out.push(Tk { k: K::Eof, nl, s, e: s });
            return out;
        }
        let c = b[i];
        let ch = src[i..].chars().next().unwrap();
        let k = if c == b'\'' || c == b'"' {
            i += 1;
            let mut ok = false;
            while i < b.len() {
                if b[i] == b'\\' {
                    i += 2;
                } else if b[i] == b'\n' || b[i] == b'\r' {
                    break;
                } else if b[i] == c {
                    i += 1;
                    ok = true;
                    break;
                } else {
                    i += 1;
                }
            }
            if !ok {
                out.push(Tk { k: K::Bad("Unterminated string constant"), nl, s, e: b.len() });
                return out;
            }
            K::Str
        } else if c == b'`' {
            match skip_template(b, i) {
                Some(end) => {
                    i = end;
                    K::Tpl
                }
                None => {
                    out.push(Tk { k: K::Bad("Unterminated template"), nl, s, e: b.len() });
                    return out;
                }
            }
        } else if c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let hex = c == b'0' && matches!(b.get(i + 1), Some(b'x' | b'X' | b'o' | b'O' | b'b' | b'B'));
            let mut dot = c == b'.';
            i += 1;
            while i < b.len() {
                let d = b[i];
                if d == b'.' && !dot && !hex && b[i - 1] != b'n' {
                    dot = true;
                    i += 1;
                } else if (d == b'e' || d == b'E') && !hex && matches!(b.get(i + 1), Some(b'+' | b'-')) {
                    i += 2;
                } else if d.is_ascii_alphanumeric() || d == b'_' {
                    i += 1;
                } else {
                    break;
                }
            }
            K::Num
        } else if ch == '$' || ch == '_' || ch.is_alphabetic() || c == b'\\' {
            while i < b.len() {
                let ch = src[i..].chars().next().unwrap();
                if ch == '$' || ch == '_' || ch.is_alphanumeric() || ch == '\u{200c}' || ch == '\u{200d}' {
                    i += ch.len_utf8();
                } else if ch == '\\' {
                    i += 2;
                } else {
                    break;
                }
            }
            K::W(src[s..i].to_string())
        } else if c == b'/' && regex_allowed(out.last()) {
            i += 1;
            let mut class = false;
            let mut ok = false;
            while i < b.len() {
                match b[i] {
                    b'\\' => i += 2,
                    b'\n' | b'\r' => break,
                    b'[' => {
                        class = true;
                        i += 1
                    }
                    b']' => {
                        class = false;
                        i += 1
                    }
                    b'/' if !class => {
                        i += 1;
                        ok = true;
                        break;
                    }
                    _ => i += 1,
                }
            }
            if !ok {
                out.push(Tk { k: K::Bad("Unterminated regexp literal"), nl, s, e: b.len() });
                return out;
            }
            while i < b.len() && b[i].is_ascii_alphanumeric() {
                i += 1;
            }
            K::Re
        } else {
            match PUNCT.iter().find(|p| src[i..].starts_with(**p)) {
                // `?.` before a digit is `?` and a number.
                Some(&"?.") if b.get(i + 2).is_some_and(|d| d.is_ascii_digit()) => {
                    i += 1;
                    K::P("?")
                }
                Some(p) => {
                    i += p.len();
                    K::P(p)
                }
                None => {
                    out.push(Tk { k: K::Bad("Unexpected character"), nl, s, e: b.len() });
                    return out;
                }
            }
        };
        out.push(Tk { k, nl, s, e: i });
        nl = false;
    }
}

fn regex_allowed(prev: Option<&Tk>) -> bool {
    match prev.map(|t| &t.k) {
        None => true,
        Some(K::P(p)) => REGEX_AFTER.contains(p),
        Some(K::W(w)) => REGEX_AFTER_WORD.contains(&w.as_str()),
        _ => false,
    }
}

/// The end of the template literal at `i`, `None` when it is not closed.
fn skip_template(b: &[u8], mut i: usize) -> Option<usize> {
    i += 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'`' => return Some(i + 1),
            b'$' if b.get(i + 1) == Some(&b'{') => {
                i += 2;
                let mut depth = 1;
                while depth > 0 {
                    match b.get(i)? {
                        b'{' => {
                            depth += 1;
                            i += 1
                        }
                        b'}' => {
                            depth -= 1;
                            i += 1
                        }
                        b'`' => i = skip_template(b, i)?,
                        q @ (b'\'' | b'"') => {
                            let q = *q;
                            i += 1;
                            while *b.get(i)? != q {
                                i += if b[i] == b'\\' { 2 } else { 1 };
                            }
                            i += 1;
                        }
                        _ => i += 1,
                    }
                }
            }
            _ => i += 1,
        }
    }
    None
}

/// Words swc's tokens name as themselves in a message; any other identifier
/// is `ident`.
const KNOWN_WORDS: &[&str] = &[
    "await", "break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete", "do", "else", "export", "extends",
    "false", "finally", "for", "function", "if", "import", "in", "instanceof", "new", "null", "return", "super", "switch", "this",
    "throw", "true", "try", "typeof", "var", "void", "while", "with", "yield", "let", "static", "abstract", "as", "async", "asserts",
    "assert", "accessor", "any", "bigint", "boolean", "constructor", "declare", "enum", "from", "get", "global", "implements",
    "interface", "intrinsic", "is", "keyof", "namespace", "never", "number", "object", "of", "out", "override", "package", "private",
    "protected", "public", "readonly", "require", "set", "string", "symbol", "target", "type", "undefined", "unique", "unknown",
    "using", "infer", "satisfies", "module", "meta",
];

const BIND_LIST: &str = "yield, an identifier, [ or {";
const KEY_LIST: &str = "identifier, string literal, numeric literal or [ for the computed key";
const SPEC_LIST: &str = "identifier or string";
const TYPE_LIST: &str = "an identifier, void, yield, null, await, break, a string literal, a numeric literal, true, false, `, -, import, this, typeof, {, [, (";
const EOF_MSG: &str = "Unexpected eof";

type R<T> = Result<T, String>;

/// swc's first parse error in `src`, `None` when this parser reads it whole.
pub fn first_error(src: &str) -> Option<String> {
    first_error_with(src).map(|(m, _)| m)
}

/// [`first_error`], and whether the error is one swc alone reports (a
/// strict-mode reserved word used as an identifier in a module).
pub fn first_error_with(src: &str) -> Option<(String, bool)> {
    let t = lex(src);
    let module = t.iter().enumerate().any(|(n, tk)| match &tk.k {
        K::W(w) if w == "export" => true,
        K::W(w) if w == "import" => !matches!(t.get(n + 1).map(|x| &x.k), Some(K::P("(")) | Some(K::P("."))),
        _ => false,
    });
    let mut p = Parser { src, t, i: 0, class_depth: 0, ambient: false, in_fn: false, arg_arrow_body: false, module, reserved: false, recovered: None, typed: false, arrow_params: false };
    let r = p.program().err().or_else(|| p.recovered.clone());
    r.map(|m| (m, p.reserved))
}

struct Parser<'a> {
    src: &'a str,
    t: Vec<Tk>,
    i: usize,
    /// Class bodies the parser is inside (swc reports the end of the source
    /// in one as an unexpected end, not as a missing `}`).
    class_depth: u32,
    ambient: bool,
    in_fn: bool,
    /// Parsing the concise body of an arrow function that is a call's
    /// argument: swc lets a unary operator there end the body.
    arg_arrow_body: bool,
    /// The source is an ES module (it imports or exports): strict mode.
    module: bool,
    /// The error is a strict-mode reserved word read as an identifier, which
    /// oxc does not report.
    reserved: bool,
    /// The first error swc records and parses on from (a block the source
    /// ends in, an operator with no operand); it stands when no later error
    /// stops the parse.
    recovered: Option<String>,
    /// A parameter list read so far has TypeScript-only syntax (a type, a
    /// `?`), so it can only be parameters.
    typed: bool,
    /// Reading an arrow function's parameters, which swc reads as the
    /// items of a parenthesized expression first.
    arrow_params: bool,
}

impl<'a> Parser<'a> {
    // ---- tokens -------------------------------------------------------
    fn k(&self) -> &K {
        &self.t[self.i.min(self.t.len() - 1)].k
    }
    fn peek(&self, n: usize) -> &K {
        &self.t[(self.i + n).min(self.t.len() - 1)].k
    }
    fn nl(&self) -> bool {
        self.t[self.i.min(self.t.len() - 1)].nl
    }
    fn nl_at(&self, n: usize) -> bool {
        self.t[(self.i + n).min(self.t.len() - 1)].nl
    }
    fn bump(&mut self) {
        if self.i < self.t.len() - 1 {
            self.i += 1;
        }
    }
    fn eof(&self) -> bool {
        matches!(self.k(), K::Eof | K::Bad(_))
    }
    fn is(&self, p: &str) -> bool {
        matches!(self.k(), K::P(q) if *q == p)
    }
    fn is_at(&self, n: usize, p: &str) -> bool {
        matches!(self.peek(n), K::P(q) if *q == p)
    }
    fn is_w(&self, w: &str) -> bool {
        matches!(self.k(), K::W(x) if x == w)
    }
    fn is_w_at(&self, n: usize, w: &str) -> bool {
        matches!(self.peek(n), K::W(x) if x == w)
    }
    fn word(&self) -> Option<&str> {
        match self.k() {
            K::W(w) => Some(w.as_str()),
            _ => None,
        }
    }
    fn word_at(&self, n: usize) -> Option<&str> {
        match self.peek(n) {
            K::W(w) => Some(w.as_str()),
            _ => None,
        }
    }
    fn eat(&mut self, p: &str) -> bool {
        if self.is(p) {
            self.bump();
            true
        } else {
            false
        }
    }
    fn eat_w(&mut self, w: &str) -> bool {
        if self.is_w(w) {
            self.bump();
            true
        } else {
            false
        }
    }
    /// Whether the next token sits right after this one (`>` `>` as `>>`).
    fn adjacent(&self, n: usize) -> bool {
        let a = &self.t[(self.i + n).min(self.t.len() - 1)];
        let b = &self.t[(self.i + n + 1).min(self.t.len() - 1)];
        a.e == b.s
    }

    // ---- messages -----------------------------------------------------
    fn shown(k: &K) -> String {
        match k {
            K::Eof | K::Bad(_) => "<eof>".into(),
            K::P(p) => (*p).into(),
            K::W(w) if KNOWN_WORDS.contains(&w.as_str()) => w.clone(),
            K::W(_) => "ident".into(),
            K::Num => "numeric literal".into(),
            K::Str => "string literal".into(),
            K::Tpl => "template".into(),
            K::Re => "regexp".into(),
        }
    }
    fn raw(&self) -> String {
        match self.k() {
            K::Eof | K::Bad(_) => "<eof>".into(),
            K::P(p) => (*p).into(),
            _ => {
                let t = &self.t[self.i];
                self.src[t.s..t.e].to_string()
            }
        }
    }
    fn fail<T>(&self, msg: String) -> R<T> {
        match self.k() {
            K::Bad(m) => Err((*m).to_string()),
            _ => Err(msg),
        }
    }
    fn expect(&mut self, p: &str) -> R<()> {
        if self.eat(p) {
            return Ok(());
        }
        self.fail(format!("Expected '{p}', got '{}'", Self::shown(self.k())))
    }
    fn expect_w(&mut self, w: &str) -> R<()> {
        if self.eat_w(w) {
            return Ok(());
        }
        self.fail(format!("Expected '{w}', got '{}'", Self::shown(self.k())))
    }
    fn unexpected<T>(&self, list: &str) -> R<T> {
        self.fail(format!("Unexpected token `{}`. Expected {list}", self.raw()))
    }
    fn end<T>(&self) -> R<T> {
        self.fail(EOF_MSG.into())
    }
    fn expr_expected<T>(&self) -> R<T> {
        self.fail("Expression expected".into())
    }
    fn ident(&mut self) -> R<()> {
        if self.word().is_some() {
            self.bump();
            return Ok(());
        }
        self.fail("Expected ident".into())
    }
    fn recover(&mut self, msg: &str) {
        if self.recovered.is_none() {
            self.recovered = Some(msg.to_string());
        }
    }

    /// A `}` that closes a block or module body.
    fn close_brace(&mut self) -> R<()> {
        if self.eof() && self.class_depth > 0 {
            return self.end();
        }
        self.expect("}")
    }
    fn semicolon(&mut self) -> R<()> {
        if self.eat(";") || self.eof() || self.is("}") || self.nl() {
            return Ok(());
        }
        self.fail("Expected a semicolon".into())
    }
    /// Runs `f`; on an error, puts the parser back and answers `None`.
    fn attempt<T>(&mut self, f: impl FnOnce(&mut Self) -> R<T>) -> Option<T> {
        let saved = (self.i, self.class_depth, self.ambient, self.in_fn);
        match f(self) {
            Ok(v) => Some(v),
            Err(_) => {
                (self.i, self.class_depth, self.ambient, self.in_fn) = saved;
                None
            }
        }
    }

    // ---- statements ---------------------------------------------------
    fn program(&mut self) -> R<()> {
        while !self.eof() {
            self.statement(true)?;
        }
        if let K::Bad(m) = self.k() {
            return Err((*m).to_string());
        }
        Ok(())
    }

    /// Statements up to the `}` of a block (the `{` read).
    fn block_body(&mut self) -> R<()> {
        loop {
            if self.eat("}") {
                return Ok(());
            }
            if matches!(self.k(), K::Eof) {
                self.recover("Expected '}', got '<eof>'");
                return Ok(());
            }
            if self.eof() {
                return self.close_brace();
            }
            self.statement(false)?;
        }
    }

    fn statement(&mut self, top: bool) -> R<()> {
        if self.eof() {
            return self.expr_expected();
        }
        while self.is("@") {
            self.decorator()?;
        }
        match self.k().clone() {
            K::P(";") => {
                self.bump();
                Ok(())
            }
            K::P("{") => {
                self.bump();
                self.block_body()
            }
            K::W(w) => self.word_statement(&w, top),
            _ => self.expression_statement(),
        }
    }

    fn word_statement(&mut self, w: &str, top: bool) -> R<()> {
        let next_same_line = !self.nl_at(1);
        match w {
            "import" if !self.is_at(1, "(") && !self.is_at(1, ".") => self.import_decl(),
            "export" => self.export_decl(),
            "const" | "var" => {
                self.bump();
                self.declarations(w == "const", false)?;
                self.semicolon()
            }
            "let" if self.starts_binding(1) => {
                self.bump();
                self.declarations(false, false)?;
                self.semicolon()
            }
            "function" => self.function(true, false),
            "async" if self.is_w_at(1, "function") && next_same_line => {
                self.bump();
                self.function(true, true)
            }
            "class" => self.class(true),
            "abstract" if self.is_w_at(1, "class") && next_same_line => {
                self.bump();
                self.class(true)
            }
            "interface" if self.word_at(1).is_some() && next_same_line => self.interface(),
            "let" if self.module && !self.ambient => {
                self.reserved = true;
                self.fail("`let` cannot be used as an identifier in strict mode".into())
            }
            "interface" | "implements" | "package" | "private" | "protected" | "public" if self.module && !self.ambient => {
                self.reserved = true;
                self.fail("Expression expected".into())
            }
            "type" if self.word_at(1).is_some() && next_same_line => self.type_alias(),
            "declare" if next_same_line && self.word_at(1).is_some_and(|n| DECLARABLE.contains(&n)) => {
                self.bump();
                let was = self.ambient;
                self.ambient = true;
                let r = self.statement(top);
                self.ambient = was;
                r
            }
            "namespace" | "module" if next_same_line && (self.word_at(1).is_some() || matches!(self.peek(1), K::Str)) => self.namespace(),
            "module" if next_same_line && matches!(self.peek(1), K::Eof) && self.ambient => self.end(),
            "global" if self.ambient && (self.is_at(1, "{") || matches!(self.peek(1), K::Eof)) => {
                self.bump();
                if self.eat("{") {
                    self.block_body()?;
                }
                Ok(())
            }
            "enum" => self.enum_decl(),
            "const" if self.is_w_at(1, "enum") => {
                self.bump();
                self.enum_decl()
            }
            "if" => {
                self.bump();
                self.expect("(")?;
                self.expression()?;
                self.expect(")")?;
                self.statement(false)?;
                if self.eat_w("else") {
                    self.statement(false)?;
                }
                Ok(())
            }
            "for" => self.for_statement(),
            "while" => {
                self.bump();
                self.expect("(")?;
                self.expression()?;
                self.expect(")")?;
                self.statement(false)
            }
            "do" => {
                self.bump();
                self.statement(false)?;
                self.expect_w("while")?;
                self.expect("(")?;
                self.expression()?;
                self.expect(")")?;
                self.eat(";");
                Ok(())
            }
            "return" => {
                self.bump();
                if !(self.is(";") || self.is("}") || self.eof() || self.nl()) {
                    self.expression()?;
                }
                self.semicolon()
            }
            "break" | "continue" => {
                self.bump();
                if self.word().is_some() && !self.nl() {
                    self.bump();
                }
                self.semicolon()
            }
            "throw" => {
                self.bump();
                self.expression()?;
                self.semicolon()
            }
            "try" => {
                self.bump();
                self.expect("{")?;
                self.block_body()?;
                let handled = self.is_w("catch") || self.is_w("finally");
                if self.eat_w("catch") {
                    if self.eat("(") {
                        self.binding()?;
                        if self.eat(":") {
                            self.ty()?;
                        }
                        self.expect(")")?;
                    }
                    self.expect("{")?;
                    self.block_body()?;
                }
                if self.eat_w("finally") {
                    self.expect("{")?;
                    self.block_body()?;
                }
                if !handled && !(matches!(self.k(), K::Eof) && self.recovered.is_some()) {
                    return self.fail("Expected a semicolon".into());
                }
                Ok(())
            }
            "switch" => {
                self.bump();
                self.expect("(")?;
                self.expression()?;
                self.expect(")")?;
                self.expect("{")?;
                if matches!(self.k(), K::Eof) {
                    self.recover("Expected '}', got '<eof>'");
                    return Ok(());
                }
                loop {
                    if self.eat("}") {
                        return Ok(());
                    }
                    if self.eof() {
                        return self.expr_expected();
                    }
                    if self.eat_w("case") {
                        self.expression()?;
                    } else {
                        self.expect_w("default")?;
                    }
                    self.expect(":")?;
                    while !self.is_w("case") && !self.is_w("default") && !self.is("}") {
                        if self.eof() {
                            return self.expr_expected();
                        }
                        self.statement(false)?;
                    }
                }
            }
            _ if self.is_at(1, ":") && !KNOWN_WORDS.contains(&w) => {
                self.bump();
                self.bump();
                self.statement(false)
            }
            _ => self.expression_statement(),
        }
    }

    fn expression_statement(&mut self) -> R<()> {
        self.expression()?;
        self.semicolon()
    }

    fn starts_binding(&self, n: usize) -> bool {
        matches!(self.peek(n), K::W(_)) || self.is_at(n, "[") || self.is_at(n, "{")
    }

    /// The declarators after `const`/`let`/`var`. `for_head`: inside the
    /// head of a `for` (the `of`/`in` decides, not an initializer).
    fn declarations(&mut self, is_const: bool, for_head: bool) -> R<()> {
        loop {
            self.binding()?;
            self.eat("!");
            if self.eat(":") {
                self.ty()?;
            }
            if self.eat("=") {
                self.assign()?;
            } else if for_head {
                return Ok(());
            } else if is_const && !self.ambient {
                return self.fail("'const' declarations must be initialized".into());
            }
            if !self.eat(",") {
                return Ok(());
            }
        }
    }

    fn for_statement(&mut self) -> R<()> {
        self.bump();
        self.eat_w("await");
        self.expect("(")?;
        if !self.is(";") {
            let decl = match self.word() {
                Some("const") | Some("var") => true,
                Some("let") => self.starts_binding(1),
                _ => false,
            };
            let pattern = decl && (self.is_at(1, "[") || self.is_at(1, "{"));
            let start = self.i;
            if decl {
                let is_const = self.is_w("const");
                self.bump();
                self.declarations(is_const, true)?;
            } else {
                self.expression()?;
            }
            if self.eat_w("of") || self.eat_w("in") {
                self.assign()?;
                self.expect(")")?;
                return self.statement(false);
            }
            if pattern && !self.t[start..self.i].iter().any(|t| t.k == K::P("=")) {
                return self.fail("Destructuring bindings require initializers".into());
            }
        }
        self.expect(";")?;
        if !self.is(";") {
            self.expression()?;
        }
        // swc reports the end of the source after a `for` test as a missing
        // expression.
        if self.eof() {
            return self.expr_expected();
        }
        self.expect(";")?;
        if !self.is(")") {
            self.expression()?;
        }
        self.expect(")")?;
        self.statement(false)
    }
}

const DECLARABLE: &[&str] =
    &["const", "let", "var", "function", "class", "enum", "namespace", "module", "global", "interface", "type", "abstract", "async"];

impl<'a> Parser<'a> {
    // ---- modules ------------------------------------------------------
    fn module_source(&mut self) -> R<()> {
        self.expect_w("from")?;
        if matches!(self.k(), K::Str) {
            self.bump();
        } else {
            return self.unexpected("a string literal");
        }
        if (self.is_w("with") || self.is_w("assert")) && !self.nl() {
            self.bump();
            self.expect("{")?;
            self.object_literal_body()?;
        }
        Ok(())
    }

    /// `{ a, b as c }` of an import (`import_side`) or an export.
    fn specifiers(&mut self, import_side: bool) -> R<()> {
        loop {
            if self.eat("}") {
                return Ok(());
            }
            if self.is_w("type") && (self.word_at(1).is_some() || matches!(self.peek(1), K::Str)) && !self.is_w_at(1, "as") {
                self.bump();
            }
            if self.word().is_some() || matches!(self.k(), K::Str) {
                self.bump();
            } else {
                return self.unexpected(SPEC_LIST);
            }
            if self.eat_w("as") {
                if self.word().is_some() || (!import_side && matches!(self.k(), K::Str)) {
                    self.bump();
                } else if import_side {
                    return self.fail("Expected ident".into());
                } else {
                    return self.unexpected(SPEC_LIST);
                }
            }
            if self.eat("}") {
                return Ok(());
            }
            self.expect(",")?;
        }
    }

    fn import_decl(&mut self) -> R<()> {
        self.bump();
        if matches!(self.k(), K::Str) {
            self.bump();
            return self.semicolon();
        }
        if self.is_w("type") && (self.is_at(1, "{") || self.is_at(1, "*") || (self.word_at(1).is_some() && !self.is_w_at(1, "from"))) {
            self.bump();
        }
        let mut named = true;
        if self.word().is_some() && !self.is_w("from") {
            self.bump();
            if self.eat("=") {
                // import x = require('y') / import x = A.B
                if self.eat_w("require") {
                    self.expect("(")?;
                    self.bump();
                    self.expect(")")?;
                } else {
                    self.entity_name()?;
                }
                return self.semicolon();
            }
            named = false;
            if !self.is_w("from") {
                self.expect(",")?;
                named = true;
            }
        }
        if named {
            if self.eat("*") {
                self.expect_w("as")?;
                self.ident()?;
            } else if self.eat("{") {
                self.specifiers(true)?;
            }
        }
        self.module_source()?;
        self.semicolon()
    }

    fn export_decl(&mut self) -> R<()> {
        self.bump();
        if self.eof() {
            return self.end();
        }
        match self.k().clone() {
            K::P("*") => {
                self.bump();
                if self.eat_w("as") {
                    if self.word().is_some() || matches!(self.k(), K::Str) {
                        self.bump();
                    } else {
                        return self.unexpected(SPEC_LIST);
                    }
                }
                self.module_source()?;
                self.semicolon()
            }
            K::P("{") => {
                self.bump();
                self.specifiers(false)?;
                if self.is_w("from") {
                    self.module_source()?;
                }
                self.semicolon()
            }
            K::P("=") => {
                self.bump();
                self.expression()?;
                self.semicolon()
            }
            K::W(w) => match w.as_str() {
                "default" => {
                    self.bump();
                    match self.word() {
                        Some("function") => self.function(false, false),
                        Some("async") if self.is_w_at(1, "function") => {
                            self.bump();
                            self.function(false, true)
                        }
                        Some("class") => self.class(false),
                        Some("abstract") if self.is_w_at(1, "class") => {
                            self.bump();
                            self.class(false)
                        }
                        Some("interface") if self.word_at(1).is_some() => self.interface(),
                        _ => {
                            self.assign()?;
                            self.semicolon()
                        }
                    }
                }
                "const" | "let" | "var" | "function" | "class" | "enum" => self.statement(false),
                "async" if self.is_w_at(1, "function") && !self.nl_at(1) => self.statement(false),
                "async" => self.fail("Expected '{', got 'async'".into()),
                "import" => {
                    self.bump();
                    self.ident()?;
                    self.expect("=")?;
                    self.entity_name()?;
                    self.semicolon()
                }
                "as" if self.is_w_at(1, "namespace") => {
                    self.bump();
                    self.bump();
                    self.ident()?;
                    self.semicolon()
                }
                "type" if self.is_at(1, "{") => {
                    self.bump();
                    self.bump();
                    self.specifiers(false)?;
                    if self.is_w("from") {
                        self.module_source()?;
                    }
                    self.semicolon()
                }
                "type" if self.is_at(1, "*") => {
                    self.bump();
                    self.bump();
                    if self.eat_w("as") {
                        self.ident()?;
                    }
                    self.module_source()?;
                    self.semicolon()
                }
                // swc tries a TypeScript declaration here; when it fails it
                // reads the export as `export {`, and fails on that.
                "type" => {
                    let after = Self::shown(self.peek(1));
                    if self.attempt(|p| p.type_alias()).is_some() {
                        return Ok(());
                    }
                    self.fail(format!("Expected '{{', got '{after}'"))
                }
                _ => {
                    let shown = Self::shown(self.k());
                    if TS_EXPORTS.contains(&w.as_str()) && self.attempt(|p| p.statement(false)).is_some() {
                        return Ok(());
                    }
                    self.fail(format!("Expected '{{', got '{shown}'"))
                }
            },
            _ => self.fail(format!("Expected '{{', got '{}'", Self::shown(self.k()))),
        }
    }

    // ---- declarations -------------------------------------------------
    fn decorator(&mut self) -> R<()> {
        self.bump();
        self.lhs(false)
    }

    /// `function` (the word at the cursor). `decl`: a declaration, which
    /// needs a name and may end without a body (an overload).
    fn function(&mut self, decl: bool, is_async: bool) -> R<()> {
        let _ = is_async;
        self.bump();
        self.eat("*");
        if self.word().is_some() && !self.is("(") {
            self.bump();
        } else if decl {
            return self.fail("Expected ident".into());
        }
        if self.is("<") {
            self.type_params()?;
        }
        self.expect("(")?;
        self.params()?;
        if self.eat(":") {
            self.return_type()?;
        }
        if self.eat("{") {
            let was = self.in_fn;
            self.in_fn = true;
            let r = self.block_body();
            self.in_fn = was;
            return r;
        }
        if decl {
            return self.semicolon();
        }
        self.unexpected("{")
    }

    /// The parameters after `(`, through `)`.
    fn params(&mut self) -> R<()> {
        loop {
            if self.eat(")") {
                return Ok(());
            }
            while self.is("@") {
                self.decorator()?;
            }
            while self.word().is_some_and(|w| PARAM_MODIFIERS.contains(&w)) && self.starts_binding(1) && !self.nl_at(1) {
                self.bump();
            }
            self.eat("...");
            self.binding()?;
            if self.is("?") && (matches!(self.peek(1), K::P(":") | K::P(",") | K::P(")") | K::P("=")) || matches!(self.peek(1), K::Eof) && !self.arrow_params) {
                self.bump();
                self.typed = true;
            }
            if self.eat(":") {
                self.typed = true;
                self.ty()?;
            }
            if self.eat("=") {
                self.assign()?;
            }
            if self.eat(")") {
                return Ok(());
            }
            self.expect(",")?;
        }
    }

    fn binding(&mut self) -> R<()> {
        if self.arrow_params && self.eof() {
            return self.expr_expected();
        }
        match self.k() {
            K::W(_) => {
                self.bump();
                Ok(())
            }
            K::P("[") => {
                self.bump();
                loop {
                    if self.eat("]") {
                        return Ok(());
                    }
                    if self.eat(",") {
                        continue;
                    }
                    self.eat("...");
                    self.binding()?;
                    if self.eat("=") {
                        self.assign()?;
                    }
                    if self.eat("]") {
                        return Ok(());
                    }
                    self.expect(",")?;
                }
            }
            K::P("{") => {
                self.bump();
                loop {
                    if self.eat("}") {
                        return Ok(());
                    }
                    if self.eat("...") {
                        self.binding()?;
                    } else {
                        self.property_key()?;
                        if self.eat(":") {
                            self.binding()?;
                        }
                        if self.eat("=") {
                            self.assign()?;
                        }
                    }
                    if self.eat("}") {
                        return Ok(());
                    }
                    self.expect(",")?;
                }
            }
            _ => self.unexpected(BIND_LIST),
        }
    }

    fn class(&mut self, decl: bool) -> R<()> {
        self.bump();
        if self.word().is_some_and(|w| w != "extends" && w != "implements") {
            self.bump();
        } else if decl {
            return self.fail("Expected ident".into());
        }
        if self.is("<") {
            self.type_params()?;
        }
        if self.eat_w("extends") {
            self.lhs(false)?;
            if self.is("<") {
                self.type_args()?;
            }
        }
        if self.eat_w("implements") {
            self.heritage_list()?;
        }
        self.expect("{")?;
        self.class_depth += 1;
        let r = self.class_body();
        self.class_depth -= 1;
        r
    }

    /// `A<B>, C` after `implements` or an interface's `extends`.
    fn heritage_list(&mut self) -> R<()> {
        loop {
            self.entity_name()?;
            if self.is("<") {
                self.type_args()?;
            }
            if self.is("{") {
                return Ok(());
            }
            self.expect(",")?;
        }
    }

    fn class_body(&mut self) -> R<()> {
        loop {
            if self.eat("}") {
                return Ok(());
            }
            if self.eof() {
                return self.end();
            }
            if self.eat(";") {
                continue;
            }
            self.class_member()?;
        }
    }

    /// Whether the token `n` ahead can start a member's name.
    fn starts_key(&self, n: usize) -> bool {
        matches!(self.peek(n), K::W(_) | K::Str | K::Num | K::P("[") | K::P("#") | K::P("*"))
    }

    fn class_member(&mut self) -> R<()> {
        while self.is("@") {
            self.decorator()?;
        }
        let mut is_static = false;
        while let Some(w) = self.word() {
            if !CLASS_MODIFIERS.contains(&w) || self.nl_at(1) && w != "static" {
                break;
            }
            if self.eof() || !(self.starts_key(1) || matches!(self.peek(1), K::Eof)) {
                break;
            }
            if matches!(self.peek(1), K::Eof) {
                self.bump();
                return self.end();
            }
            is_static |= w == "static";
            self.bump();
        }
        if is_static && self.is("{") {
            self.bump();
            return self.block_body();
        }
        let mut method = false;
        if self.is_w("async") && !self.nl_at(1) && self.starts_key(1) {
            self.bump();
            method = true;
        }
        if (self.is_w("get") || self.is_w("set")) && !self.member_follows(1) {
            self.bump();
            method = true;
        }
        if self.eat("*") {
            method = true;
        }
        let ctor = self.is_w("constructor");
        self.property_key()?;
        self.eat("?");
        self.eat("!");
        if method || self.is("(") || self.is("<") {
            if self.is("<") {
                self.type_params()?;
            }
            self.expect("(")?;
            // swc reads a constructor's parameters asking for each one's
            // modifiers first.
            if ctor && self.eof() {
                return self.end();
            }
            self.params()?;
            if self.eat(":") {
                self.return_type()?;
            }
            if self.eat("{") {
                let was = self.in_fn;
                self.in_fn = true;
                let r = self.block_body();
                self.in_fn = was;
                return r;
            }
            if self.eof() {
                return self.end();
            }
            return self.semicolon();
        }
        if ctor && !is_static {
            return self.fail("Classes may not have a non-static field named 'constructor'".into());
        }
        if self.eat(":") {
            self.ty()?;
        }
        if self.eat("=") {
            self.assign()?;
        }
        if self.eof() {
            return self.end();
        }
        self.semicolon()
    }

    /// Whether the token `n` ahead ends a member name (so the word before is
    /// the name itself, not a modifier).
    fn member_follows(&self, n: usize) -> bool {
        matches!(self.peek(n), K::P("(") | K::P("<") | K::P("=") | K::P(";") | K::P(":") | K::P("?") | K::P("!") | K::P("}") | K::P(","))
    }

    fn property_key(&mut self) -> R<()> {
        match self.k() {
            K::W(_) | K::Str | K::Num => {
                self.bump();
                Ok(())
            }
            K::P("#") => {
                self.bump();
                self.ident()
            }
            K::P("[") => {
                self.bump();
                self.assign()?;
                self.expect("]")
            }
            _ => self.unexpected(KEY_LIST),
        }
    }

    fn interface(&mut self) -> R<()> {
        self.bump();
        self.ident()?;
        if self.is("<") {
            self.type_params()?;
        }
        if self.eat_w("extends") {
            self.heritage_list()?;
        }
        self.expect("{")?;
        self.type_members()
    }

    fn type_alias(&mut self) -> R<()> {
        self.bump();
        self.ident()?;
        if self.is("<") {
            self.type_params()?;
        }
        if !self.eat("=") {
            return self.unexpected("=");
        }
        self.ty()?;
        self.semicolon()
    }

    fn namespace(&mut self) -> R<()> {
        self.bump();
        if matches!(self.k(), K::Str) {
            self.bump();
        } else {
            self.ident()?;
            while self.eat(".") {
                self.ident()?;
            }
        }
        if self.eat("{") {
            return self.block_body();
        }
        if self.ambient {
            return self.semicolon();
        }
        self.expect("{")
    }

    fn enum_decl(&mut self) -> R<()> {
        self.bump();
        self.ident()?;
        self.expect("{")?;
        loop {
            if self.eat("}") {
                return Ok(());
            }
            if self.word().is_some() || matches!(self.k(), K::Str) {
                self.bump();
            } else {
                return self.unexpected(SPEC_LIST);
            }
            if self.eat("=") {
                self.assign()?;
            }
            if self.eat("}") {
                return Ok(());
            }
            self.expect(",")?;
        }
    }
}

const TS_EXPORTS: &[&str] = &["interface", "declare", "abstract", "namespace", "module", "async"];
const PARAM_MODIFIERS: &[&str] = &["public", "private", "protected", "readonly", "override"];
const CLASS_MODIFIERS: &[&str] = &["declare", "abstract", "static", "readonly", "public", "private", "protected", "override", "accessor"];

impl<'a> Parser<'a> {
    // ---- types --------------------------------------------------------
    fn type_unexpected<T>(&self) -> R<T> {
        if self.eof() {
            return self.end();
        }
        self.unexpected(TYPE_LIST)
    }

    fn type_params(&mut self) -> R<()> {
        self.bump();
        loop {
            if self.eat(">") {
                return Ok(());
            }
            while self.word().is_some_and(|w| matches!(w, "in" | "out" | "const")) && self.word_at(1).is_some() {
                self.bump();
            }
            if self.word().is_some() {
                self.bump();
            } else {
                return self.type_unexpected();
            }
            if self.eat_w("extends") {
                self.ty()?;
            }
            if self.eat("=") {
                self.ty()?;
            }
            if self.eat(">") {
                return Ok(());
            }
            self.expect(",")?;
        }
    }

    fn type_args(&mut self) -> R<()> {
        self.bump();
        loop {
            if self.eat(">") {
                return Ok(());
            }
            self.ty()?;
            if self.eat(">") {
                return Ok(());
            }
            self.expect(",")?;
        }
    }

    fn entity_name(&mut self) -> R<()> {
        self.ident()?;
        while self.is(".") {
            self.bump();
            if self.eof() {
                return Ok(());
            }
            self.ident()?;
        }
        Ok(())
    }

    /// A return type: a type, or a type predicate (`x is T`, `asserts x`).
    fn return_type(&mut self) -> R<()> {
        if self.is_w("asserts") && self.word_at(1).is_some() && !self.nl_at(1) {
            self.bump();
            self.bump();
            if self.eat_w("is") {
                self.ty()?;
            }
            return Ok(());
        }
        if self.word().is_some() && self.is_w_at(1, "is") && !self.nl_at(1) {
            self.bump();
            self.bump();
            return self.ty();
        }
        self.ty()
    }

    fn ty(&mut self) -> R<()> {
        if self.is("<") {
            self.type_params()?;
            self.expect("(")?;
            self.params()?;
            self.expect("=>")?;
            return self.return_type();
        }
        if self.is_w("new") || (self.is_w("abstract") && self.is_w_at(1, "new")) {
            self.eat_w("abstract");
            self.bump();
            if self.is("<") {
                self.type_params()?;
            }
            self.expect("(")?;
            self.params()?;
            self.expect("=>")?;
            return self.return_type();
        }
        if self.is("(") {
            let saved = (self.i, self.typed);
            self.typed = false;
            self.bump();
            let r = self.params().and_then(|_| if self.is("=>") { Ok(()) } else { Err(String::new()) });
            let typed = self.typed;
            match r {
                Ok(()) => {
                    self.typed = saved.1;
                    self.bump();
                    return self.return_type();
                }
                Err(e) if typed => {
                    if e.is_empty() {
                        self.expect("=>")?;
                    }
                    return Err(e);
                }
                Err(_) => (self.i, self.typed) = saved,
            }
        }
        self.union()?;
        if self.is_w("extends") && !self.nl() {
            self.bump();
            self.union()?;
            self.expect("?")?;
            self.ty()?;
            self.expect(":")?;
            self.ty()?;
        }
        Ok(())
    }

    fn union(&mut self) -> R<()> {
        self.eat("|");
        self.eat("&");
        loop {
            self.type_operator()?;
            if !(self.eat("|") || self.eat("&")) {
                return Ok(());
            }
        }
    }

    fn type_operator(&mut self) -> R<()> {
        if let Some(w) = self.word() {
            if matches!(w, "keyof" | "unique" | "readonly") && !matches!(self.peek(1), K::P(")") | K::P(",") | K::P("]") | K::P(">") | K::P(";") | K::P("=")) {
                self.bump();
                return self.type_operator();
            }
            if w == "infer" && !self.member_follows(1) {
                self.bump();
                self.ident()?;
                if self.is_w("extends") && self.attempt(|p| {
                    p.bump();
                    p.union()?;
                    if p.is("?") { Err(String::new()) } else { Ok(()) }
                }).is_some()
                {
                    return Ok(());
                }
                return Ok(());
            }
        }
        self.type_primary()?;
        while !self.nl() && self.is("[") {
            self.bump();
            if self.eat("]") {
                continue;
            }
            self.ty()?;
            self.expect("]")?;
        }
        Ok(())
    }

    fn type_primary(&mut self) -> R<()> {
        match self.k().clone() {
            K::Eof | K::Bad(_) => self.end(),
            K::W(w) if w == "typeof" => {
                self.bump();
                if self.eat_w("import") {
                    self.expect("(")?;
                    if matches!(self.k(), K::Str) {
                        self.bump();
                    }
                    self.expect(")")?;
                    while self.eat(".") {
                        self.ident()?;
                    }
                    return Ok(());
                }
                self.entity_name()?;
                if self.is("<") && !self.nl() {
                    self.type_args()?;
                }
                Ok(())
            }
            K::W(w) if w == "import" && self.is_at(1, "(") => {
                self.bump();
                self.bump();
                self.ty()?;
                self.expect(")")?;
                while self.eat(".") {
                    self.ident()?;
                }
                if self.is("<") {
                    self.type_args()?;
                }
                Ok(())
            }
            K::W(_) => {
                self.entity_name()?;
                if self.is("<") && !self.nl() {
                    self.type_args()?;
                }
                Ok(())
            }
            K::Str | K::Num | K::Tpl => {
                self.bump();
                Ok(())
            }
            K::P("-") => {
                self.bump();
                if matches!(self.k(), K::Num) {
                    self.bump();
                    return Ok(());
                }
                self.unexpected("numeric literal or bigint literal")
            }
            K::P("{") => {
                self.bump();
                if self.mapped_type_ahead() {
                    return self.mapped_type();
                }
                self.type_members()
            }
            K::P("[") => {
                self.bump();
                loop {
                    if self.eat("]") {
                        return Ok(());
                    }
                    if self.eat("...") {
                        if self.word().is_some() && self.is_at(1, ":") {
                            self.bump();
                            self.bump();
                        }
                        self.ty()?;
                    } else {
                        let labelled = self.word().is_some() && (self.is_at(1, ":") || (self.is_at(1, "?") && self.is_at(2, ":")));
                        if labelled {
                            self.bump();
                            self.eat("?");
                            self.bump();
                        }
                        self.ty()?;
                        self.eat("?");
                    }
                    if self.eat("]") {
                        return Ok(());
                    }
                    self.expect(",")?;
                }
            }
            K::P("(") => {
                self.bump();
                self.ty()?;
                self.expect(")")
            }
            _ => self.type_unexpected(),
        }
    }

    fn mapped_type_ahead(&self) -> bool {
        let mut n = 0;
        if self.is("+") || self.is("-") {
            n += 1;
        }
        if self.is_w_at(n, "readonly") {
            n += 1;
        }
        self.is_at(n, "[") && self.word_at(n + 1).is_some() && self.is_w_at(n + 2, "in")
    }

    /// `{ [K in T]: U }`, the `{` read.
    fn mapped_type(&mut self) -> R<()> {
        if !self.eat("+") {
            self.eat("-");
        }
        self.eat_w("readonly");
        self.bump();
        self.bump();
        self.bump();
        self.ty()?;
        if self.eat_w("as") {
            self.ty()?;
        }
        self.expect("]")?;
        if !self.eat("+") {
            self.eat("-");
        }
        self.eat("?");
        if self.eat(":") {
            self.ty()?;
        }
        if !self.eat(";") {
            self.eat(",");
        }
        self.expect("}")
    }

    /// The members of an interface or an object type, the `{` read.
    fn type_members(&mut self) -> R<()> {
        loop {
            if self.eat("}") {
                return Ok(());
            }
            if self.eof() {
                return self.end();
            }
            self.type_member()?;
            if !self.eat(";") {
                self.eat(",");
            }
        }
    }

    fn type_member(&mut self) -> R<()> {
        if self.is("(") || self.is("<") {
            return self.signature_rest();
        }
        if self.is_w("new") && (self.is_at(1, "(") || self.is_at(1, "<")) {
            self.bump();
            return self.signature_rest();
        }
        if self.is_w("readonly") && !self.member_follows(1) && !matches!(self.peek(1), K::Eof) {
            self.bump();
        }
        if (self.is_w("get") || self.is_w("set")) && !self.member_follows(1) && !matches!(self.peek(1), K::Eof) {
            self.bump();
        }
        if self.is("[") && self.word_at(1).is_some() && self.is_at(2, ":") {
            // index signature
            self.bump();
            self.bump();
            self.bump();
            self.ty()?;
            self.expect("]")?;
            if self.eat(":") {
                self.ty()?;
            }
            return Ok(());
        }
        if self.eof() {
            return self.end();
        }
        self.property_key()?;
        if self.eof() {
            return self.end();
        }
        self.eat("?");
        if self.is("(") || self.is("<") {
            return self.signature_rest();
        }
        if self.eat(":") {
            self.ty()?;
        }
        Ok(())
    }

    fn signature_rest(&mut self) -> R<()> {
        if self.is("<") {
            self.type_params()?;
        }
        self.expect("(")?;
        self.params()?;
        if self.eat(":") {
            self.return_type()?;
        }
        Ok(())
    }
}

const ASSIGN_OPS: &[&str] = &["=", "+=", "-=", "*=", "/=", "%=", "**=", "<<=", "&=", "|=", "^=", "&&=", "||=", "??="];
const BINARY_OPS: &[&str] = &["??", "||", "&&", "|", "^", "&", "==", "!=", "===", "!==", "<", "<=", "+", "-", "*", "/", "%", "**", "<<"];

impl<'a> Parser<'a> {
    // ---- expressions --------------------------------------------------
    fn expression(&mut self) -> R<()> {
        self.assign()?;
        while self.eat(",") {
            self.assign()?;
        }
        Ok(())
    }

    /// An arrow function's head from `(` (or a lone parameter) through
    /// `=>`; swc tries it and goes back when it does not fit.
    fn arrow_head(&mut self) -> R<()> {
        if self.is("<") {
            self.type_params()?;
        }
        if self.word().is_some() && !self.is("(") {
            self.bump();
        } else {
            self.expect("(")?;
            let was = self.arrow_params;
            self.arrow_params = true;
            let r = self.params();
            self.arrow_params = was;
            r?;
            if self.is(":") {
                let returns = self.attempt(|p| {
                    p.bump();
                    p.return_type()?;
                    if p.is("=>") && !p.nl() { Ok(()) } else { Err(String::new()) }
                });
                if returns.is_none() {
                    return Err(String::new());
                }
            }
        }
        if self.is("=>") && !self.nl() {
            self.bump();
            return Ok(());
        }
        Err(String::new())
    }

    /// Tries an arrow function's head. `Ok(true)`: it is one (read through
    /// `=>`); `Ok(false)`: it is not, and nothing is read; `Err`: parameters
    /// with TypeScript-only syntax that do not make a head, which swc
    /// reports as the head they must be.
    fn try_arrow_head(&mut self) -> R<bool> {
        let saved = (self.i, self.class_depth, self.ambient, self.in_fn, self.typed);
        self.typed = false;
        let r = self.arrow_head();
        let typed = self.typed;
        let head_end = self.i;
        (self.i, self.class_depth, self.ambient, self.in_fn, self.typed) = saved;
        match r {
            Ok(()) => {
                self.i = head_end;
                Ok(true)
            }
            Err(e) if typed => {
                // Read it again to stop where swc does.
                self.typed = false;
                let r = self.typed_head();
                let _ = e;
                r.map(|_| true)
            }
            Err(_) => Ok(false),
        }
    }

    /// An arrow head whose parameters can only be parameters: errors are
    /// final, and a return type that does not fit leaves `=>` expected.
    fn typed_head(&mut self) -> R<()> {
        if self.is("<") {
            self.type_params()?;
        }
        self.expect("(")?;
        let was = self.arrow_params;
        self.arrow_params = true;
        let r = self.params();
        self.arrow_params = was;
        r?;
        if self.is(":") {
            let returns = self.attempt(|p| {
                p.bump();
                p.return_type()?;
                if p.is("=>") { Ok(()) } else { Err(String::new()) }
            });
            let _ = returns;
        }
        self.expect("=>")
    }

    fn arrow_body(&mut self) -> R<()> {
        if self.eat("{") {
            let was = (self.in_fn, self.arg_arrow_body);
            self.in_fn = true;
            self.arg_arrow_body = false;
            let r = self.block_body();
            (self.in_fn, self.arg_arrow_body) = was;
            return r;
        }
        self.assign()
    }

    fn assign(&mut self) -> R<()> {
        let simple_arrow = self.word().is_some_and(|w| !KNOWN_WORDS.contains(&w) || matches!(w, "async" | "type" | "get" | "set" | "of" | "from" | "as"))
            && self.is_at(1, "=>")
            && !self.nl_at(1);
        if simple_arrow {
            self.bump();
            self.bump();
            return self.arrow_body();
        }
        if self.is_w("async") && !self.nl_at(1) && (self.is_at(1, "(") || self.is_at(1, "<") || (self.word_at(1).is_some() && self.is_at(2, "=>"))) {
            let save = self.i;
            self.bump();
            if self.attempt(|p| p.arrow_head()).is_some() {
                return self.arrow_body();
            }
            self.i = save;
        }
        if self.is("<") && self.attempt(|p| {
            p.arrow_head()?;
            p.arrow_body()
        })
        .is_some()
        {
            return Ok(());
        }
        if self.is("(") && self.try_arrow_head()? {
            return self.arrow_body();
        }
        if self.is_w("yield") && self.in_fn {
            self.bump();
            if self.eat("*") {
                return self.assign();
            }
            if !(self.eof() || self.nl() || matches!(self.k(), K::P(")") | K::P("]") | K::P("}") | K::P(",") | K::P(";") | K::P(":"))) {
                self.assign()?;
            }
            return Ok(());
        }
        // An assignment needs a target: after an operator expression, swc
        // leaves the `=` to whatever comes next.
        if !self.conditional()? {
            return Ok(());
        }
        if matches!(self.k(), K::P(p) if ASSIGN_OPS.contains(p)) || self.shift_assign() {
            self.bump();
            return self.assign();
        }
        Ok(())
    }

    /// `>>=` / `>>>=`, which the lexer leaves as `>` tokens.
    fn shift_assign(&mut self) -> bool {
        if !self.is(">") || !self.adjacent(0) {
            return false;
        }
        let mut n = 1;
        while self.is_at(n, ">") && self.adjacent(n) && n < 3 {
            n += 1;
        }
        if n >= 2 && (self.is_at(n, "=") || self.is_at(n, ">=")) && self.adjacent(n - 1) {
            for _ in 0..n {
                self.bump();
            }
            return true;
        }
        false
    }

    /// Answers whether the expression can be an assignment's target.
    fn conditional(&mut self) -> R<bool> {
        let simple = self.binary()?;
        if self.eat("?") {
            self.assign()?;
            self.expect(":")?;
            self.assign()?;
            return Ok(false);
        }
        Ok(simple)
    }

    fn binary(&mut self) -> R<bool> {
        let mut simple = self.unary()?;
        loop {
            if self.eof() {
                return Ok(simple);
            }
            if (self.is_w("as") || self.is_w("satisfies")) && !self.nl() {
                self.bump();
                if self.is_w("const") {
                    self.bump();
                } else {
                    self.ty()?;
                }
                simple = false;
                continue;
            }
            let op = match self.k() {
                K::P(">") => {
                    // `>`, `>=`, `>>`, `>>>`
                    if self.shift_assign_ahead() {
                        return Ok(simple);
                    }
                    let mut n = 1;
                    while n < 3 && self.is_at(n, ">") && self.adjacent(n - 1) {
                        n += 1;
                    }
                    if self.is_at(n, "=") && self.adjacent(n - 1) && n == 1 {
                        n += 1;
                    }
                    for _ in 0..n - 1 {
                        self.bump();
                    }
                    true
                }
                K::P(p) => BINARY_OPS.contains(p),
                K::W(w) => (w == "instanceof" || w == "in") && !self.nl() || (w == "instanceof" || w == "in"),
                _ => false,
            };
            if !op {
                return Ok(simple);
            }
            self.bump();
            self.unary()?;
            simple = false;
        }
    }

    fn shift_assign_ahead(&self) -> bool {
        let mut n = 1;
        while n < 3 && self.is_at(n, ">") && self.adjacent(n - 1) {
            n += 1;
        }
        n >= 2 && self.is_at(n, "=") && self.adjacent(n - 1)
    }

    fn unary(&mut self) -> R<bool> {
        match self.k().clone() {
            K::P("!") | K::P("~") | K::P("+") | K::P("-") | K::P("++") | K::P("--") => {
                let update = matches!(self.k(), K::P("++") | K::P("--"));
                self.bump();
                if !update && matches!(self.k(), K::Eof) {
                    self.recover("Expression expected");
                    return Ok(false);
                }
                self.unary()?;
                Ok(false)
            }
            K::W(w) if matches!(w.as_str(), "typeof" | "void" | "delete") => {
                self.bump();
                if matches!(self.k(), K::Eof) {
                    self.recover("Expression expected");
                    return Ok(false);
                }
                self.unary()?;
                Ok(false)
            }
            K::W(w) if w == "await" && self.in_fn && matches!(self.peek(1), K::Eof) => {
                self.bump();
                self.expr_expected()
            }
            K::W(w) if w == "await" && !matches!(self.peek(1), K::P(")") | K::P(";") | K::P(",") | K::Eof) => {
                self.bump();
                self.unary()?;
                Ok(false)
            }
            K::P("<") => {
                // A type assertion `<T>expr`.
                self.bump();
                self.ty()?;
                self.expect(">")?;
                self.unary()?;
                Ok(false)
            }
            _ => {
                self.lhs(true)?;
                if (self.is("++") || self.is("--")) && !self.nl() {
                    self.bump();
                    return Ok(false);
                }
                Ok(true)
            }
        }
    }

    /// A member or call expression. `calls`: calls belong to it (not in a
    /// `new` callee or a decorator's chain head).
    fn lhs(&mut self, calls: bool) -> R<()> {
        if self.is_w("new") {
            self.bump();
            if self.eat(".") {
                self.ident()?;
            } else {
                self.lhs(false)?;
                if self.is("<") {
                    self.attempt(|p| p.type_args());
                }
                if self.eat("(") {
                    self.arguments()?;
                }
            }
        } else {
            self.primary()?;
        }
        loop {
            match self.k() {
                K::P(".") => {
                    self.bump();
                    if self.is("#") {
                        self.bump();
                    }
                    self.ident()?;
                }
                K::P("?.") => {
                    self.bump();
                    if self.eat("(") {
                        self.arguments()?;
                    } else if self.eat("[") {
                        self.expression()?;
                        self.expect("]")?;
                    } else {
                        self.ident()?;
                    }
                }
                K::P("[") => {
                    self.bump();
                    self.expression()?;
                    self.expect("]")?;
                }
                K::P("(") if calls => {
                    self.bump();
                    self.arguments()?;
                }
                K::Tpl => self.bump(),
                K::P("!") if !self.nl() => self.bump(),
                K::P("<") if calls && !self.nl() => {
                    let args = self.attempt(|p| {
                        p.type_args()?;
                        // An instantiation expression ends where a value cannot.
                        if p.is("(") || matches!(p.k(), K::Tpl) || p.eof() || p.nl() || matches!(p.k(), K::P(")") | K::P(";") | K::P(",") | K::P("]") | K::P("}") | K::P(".") | K::P("?.")) {
                            Ok(())
                        } else {
                            Err(String::new())
                        }
                    });
                    if args.is_none() {
                        return Ok(());
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    fn arguments(&mut self) -> R<()> {
        loop {
            if self.eat(")") {
                return Ok(());
            }
            self.eat("...");
            self.argument()?;
            if self.eat(")") {
                return Ok(());
            }
            self.expect(",")?;
        }
    }

    /// A call argument: an arrow function there has swc's argument rules.
    fn argument(&mut self) -> R<()> {
        let was = self.arg_arrow_body;
        self.arg_arrow_body = false;
        let arrow = if self.is("(") { self.try_arrow_head()? } else { self.word().is_some() && self.attempt(|p| p.arrow_head()).is_some() };
        let r = if arrow {
            self.arg_arrow_body = true;
            self.arrow_body()
        } else {
            self.assign()
        };
        self.arg_arrow_body = was;
        r
    }

    fn primary(&mut self) -> R<()> {
        match self.k().clone() {
            K::Eof | K::Bad(_) => self.expr_expected(),
            K::Num | K::Str | K::Tpl | K::Re => {
                self.bump();
                Ok(())
            }
            K::W(w) => match w.as_str() {
                "function" => self.function(false, false),
                "async" if self.is_w_at(1, "function") && !self.nl_at(1) => {
                    self.bump();
                    self.function(false, true)
                }
                "class" => self.class(false),
                "import" => {
                    self.bump();
                    if self.eat(".") {
                        return self.ident();
                    }
                    self.expect("(")?;
                    self.arguments()
                }
                _ => {
                    self.bump();
                    Ok(())
                }
            },
            K::P("(") => {
                self.bump();
                loop {
                    if self.eat("...") {
                        self.binding()?;
                    } else {
                        self.assign()?;
                    }
                    if self.eat(")") {
                        return Ok(());
                    }
                    self.expect(",")?;
                }
            }
            K::P("[") => {
                self.bump();
                loop {
                    if self.eat("]") {
                        return Ok(());
                    }
                    if self.eat(",") {
                        continue;
                    }
                    self.eat("...");
                    self.assign()?;
                    if self.eat("]") {
                        return Ok(());
                    }
                    self.expect(",")?;
                }
            }
            K::P("{") => {
                self.bump();
                self.object_literal_body()
            }
            K::P("#") => {
                self.bump();
                self.ident()
            }
            K::P("@") => {
                self.decorator()?;
                self.primary()
            }
            _ => self.expr_expected(),
        }
    }

    /// An object literal's members, the `{` read.
    fn object_literal_body(&mut self) -> R<()> {
        loop {
            if self.eat("}") {
                return Ok(());
            }
            if self.eat("...") {
                self.assign()?;
            } else {
                let mut method = false;
                if self.is_w("async") && !self.nl_at(1) && self.starts_key(1) && !self.member_follows(1) {
                    self.bump();
                    method = true;
                }
                if (self.is_w("get") || self.is_w("set")) && self.starts_key(1) && !self.member_follows(1) {
                    self.bump();
                    method = true;
                }
                if self.eat("*") {
                    method = true;
                }
                self.property_key()?;
                if method || self.is("(") || self.is("<") {
                    if self.is("<") {
                        self.type_params()?;
                    }
                    self.expect("(")?;
                    self.params()?;
                    if self.eat(":") {
                        self.return_type()?;
                    }
                    if matches!(self.k(), K::Eof) {
                        return self.expect(",");
                    }
                    self.expect("{")?;
                    let was = self.in_fn;
                    self.in_fn = true;
                    let r = self.block_body();
                    self.in_fn = was;
                    r?;
                } else if self.eat(":") {
                    self.assign()?;
                } else if self.eat("=") {
                    self.assign()?;
                }
            }
            if self.eat("}") {
                return Ok(());
            }
            self.expect(",")?;
        }
    }
}

#[cfg(test)]
mod tests {
    /// `SWC_SRC=... cargo test swc_parse_probe -- --nocapture --ignored`
    #[test]
    #[ignore]
    fn swc_parse_probe() {
        let src = std::env::var("SWC_SRC").unwrap_or_default().replace("\\n", "\n");
        eprintln!("{:?}", super::first_error(&src));
    }
}
