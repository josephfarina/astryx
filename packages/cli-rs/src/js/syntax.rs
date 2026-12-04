//! Syntax-error messages as Node shows them: V8's wording for a native
//! import, jiti's (babel's) wording and position for a jiti load.
//!
//! oxc finds the first error; its kind and the token at its position map to
//! the message the reference parser gives for that shape. The shapes and
//! their reference messages live in `testdata/syntax.json`.

use oxc::allocator::Allocator;
use oxc::parser::Parser;
use oxc::semantic::SemanticBuilder;
use oxc::span::SourceType;
use std::path::Path;

/// Which parser's wording to copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    /// V8, parsing an ES module.
    V8Module,
    /// V8, parsing a CommonJS script.
    V8Script,
    /// jiti (babel), any source.
    Jiti,
}

/// The first syntax error in `source` as `(name, message)`, or `None` when
/// oxc finds none. jiti words babel's error as its message up to the first
/// `(` of `<message> (<line>:<column>)`, then the file and place.
pub fn syntax_error(source: &str, path: &Path, dialect: Dialect, ts: bool, jsx: bool) -> Option<(String, String)> {
    Some(match first_error(source, dialect, ts, jsx)? {
        Found::Babel { message, line, col } => {
            let full = format!("{message} ({line}:{col})");
            let head = &full[..full.find('(').unwrap_or(full.len())];
            ("Error".into(), format!("ParseError: {head} \n {}:{line}:{col}", path.display()))
        }
        Found::V8(message) => ("SyntaxError".into(), message),
    })
}

enum Found {
    /// babel's message, its 1-based line and 0-based UTF-16 column.
    Babel { message: String, line: usize, col: usize },
    V8(String),
}

fn first_error(source: &str, dialect: Dialect, ts: bool, jsx: bool) -> Option<Found> {
    let allocator = Allocator::default();
    let mut st = if ts { SourceType::ts() } else if dialect == Dialect::V8Script { SourceType::cjs() } else { SourceType::mjs() };
    st = st.with_jsx(jsx);
    let normalized = if dialect == Dialect::Jiti { babel_normalize(source, ts, jsx) } else { None };
    if let Some(n) = &normalized {
        let a = Allocator::default();
        if Parser::new(&a, n, st).parse().diagnostics.is_empty() {
            return None;
        }
    }
    let ret = Parser::new(&allocator, source, st).parse();
    // babel reads `}` and `>` in JSX text as text; oxc reports them.
    let lenient = |m: &str| jsx && dialect == Dialect::Jiti && m.contains("Did you mean `{'");
    if dialect == Dialect::Jiti && jsx && !ret.diagnostics.is_empty() {
        if let Some(pos) = babel_unterminated_jsx(source) {
            let (line, col) = line_col(source, pos);
            return Some(Found::Babel { message: "Unterminated JSX contents.".into(), line, col });
        }
    }
    let first = ret.diagnostics.iter().find(|d| !lenient(&d.message));
    let spans = |d: &oxc::diagnostics::OxcDiagnostic| -> Vec<(usize, usize)> { d.labels.iter().map(|l| (l.offset() as usize, l.len() as usize)).collect() };
    let (message, labels): (String, Vec<(usize, usize)>) = match first {
        Some(d) => {
            let parse_at = spans(d).first().map(|l| l.0).unwrap_or(0);
            // babel stops at the first error in the source, and it checks
            // labels while it parses: a label error before oxc's parse error
            // is the one babel reports.
            let earlier = if dialect == Dialect::Jiti {
                SemanticBuilder::new()
                    .with_check_syntax_error(true)
                    .build(&ret.program)
                    .diagnostics
                    .into_iter()
                    .find(|e| babel_checks_while_parsing(&e.message) && spans(e).first().is_some_and(|l| l.0 < parse_at))
            } else {
                None
            };
            match earlier {
                Some(e) => (e.message.to_string(), spans(&e)),
                None => (d.message.to_string(), spans(d)),
            }
        }
        None => {
            let sem = SemanticBuilder::new().with_check_syntax_error(true).build(&ret.program);
            let d = sem.diagnostics.into_iter().next()?;
            (d.message.to_string(), d.labels.iter().map(|l| (l.offset() as usize, l.len() as usize)).collect())
        }
    };
    let at = labels.first().map(|l| l.0).unwrap_or(0).min(source.len());
    Some(match dialect {
        Dialect::Jiti => {
            JSX_ON.with(|j| j.set(jsx));
            let (message, pos) = babel_message(source, &message, &labels, at);
            let (line, col) = line_col(source, pos);
            Found::Babel { message, line, col }
        }
        _ => Found::V8(v8_message(source, &message, &labels, at, dialect)),
    })
}

/// babel's own parse error for `source` (what jiti's babel throws before
/// jiti rewords it): the message without its `(line:column)` suffix, the
/// 1-based line and the 0-based column. `None` when the source parses.
pub fn babel_error(source: &str, ts: bool, jsx: bool) -> Option<(String, usize, usize)> {
    match first_error(source, Dialect::Jiti, ts, jsx)? {
        Found::Babel { message, line, col } => Some((message, line, col)),
        Found::V8(_) => None,
    }
}

/// 1-based line and 0-based UTF-16 column of a byte offset, as babel counts.
fn line_col(src: &str, pos: usize) -> (usize, usize) {
    let mut line = 1;
    let mut col = 0;
    let mut chars = src[..pos.min(src.len())].chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                line += 1;
                col = 0;
            }
            '\n' | '\u{2028}' | '\u{2029}' => {
                line += 1;
                col = 0;
            }
            c => col += c.len_utf16(),
        }
    }
    (line, col)
}

#[derive(Debug, PartialEq)]
enum Tok {
    Eof,
    Ident(String),
    Keyword(String),
    StrictReserved,
    Await,
    Number,
    Str,
    Template,
    Punct(String),
    Invalid,
}

const KEYWORDS: &[&str] = &[
    "break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete", "do", "else",
    "export", "extends", "finally", "for", "function", "if", "import", "in", "instanceof", "new", "return",
    "super", "switch", "this", "throw", "try", "typeof", "var", "void", "while", "with", "null", "true",
    "false", "enum",
];
const STRICT_RESERVED: &[&str] =
    &["implements", "interface", "let", "package", "private", "protected", "public", "static", "yield"];
const PUNCTS: &[&str] = &[
    ">>>=", "...", "===", "!==", "**=", "<<=", ">>=", ">>>", "&&=", "||=", "??=", "=>", "==", "!=", "<=", ">=",
    "&&", "||", "??", "?.", "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<", ">>", "**", "{",
    "}", "(", ")", "[", "]", ";", ",", "<", ">", "+", "-", "*", "/", "%", "&", "|", "^", "!", "~", "?", ":",
    "=", ".",
];

fn is_id_start(c: char) -> bool {
    c == '$' || c == '_' || c.is_alphabetic()
}

fn is_id_part(c: char) -> bool {
    is_id_start(c) || c.is_alphanumeric() || c == '\u{200c}' || c == '\u{200d}'
}

/// Skip whitespace and comments from `pos`.
fn skip_trivia(src: &str, mut pos: usize) -> usize {
    let b = src.as_bytes();
    loop {
        let rest = &src[pos..];
        let Some(c) = rest.chars().next() else { return pos };
        if c.is_whitespace() || c == '\u{feff}' {
            pos += c.len_utf8();
        } else if rest.starts_with("//") {
            pos += rest.find(['\n', '\r']).unwrap_or(rest.len());
        } else if rest.starts_with("/*") {
            pos += rest[2..].find("*/").map(|i| i + 4).unwrap_or(rest.len());
        } else {
            let _ = b;
            return pos;
        }
    }
}

fn token_at(src: &str, pos: usize) -> Tok {
    let rest = &src[pos.min(src.len())..];
    let Some(c) = rest.chars().next() else { return Tok::Eof };
    if is_id_start(c) || c == '\\' && rest.starts_with("\\u") {
        let word: String = rest.chars().take_while(|c| is_id_part(*c)).collect();
        return if word == "await" {
            Tok::Await
        } else if KEYWORDS.contains(&word.as_str()) {
            Tok::Keyword(word)
        } else if STRICT_RESERVED.contains(&word.as_str()) {
            Tok::StrictReserved
        } else {
            Tok::Ident(word)
        };
    }
    if c.is_ascii_digit() || (c == '.' && rest[1..].starts_with(|d: char| d.is_ascii_digit())) {
        return Tok::Number;
    }
    match c {
        '\'' | '"' => return Tok::Str,
        '`' => return Tok::Template,
        _ => {}
    }
    for p in PUNCTS {
        if rest.starts_with(p) {
            return Tok::Punct((*p).to_string());
        }
    }
    Tok::Invalid
}

fn unexpected(tok: Tok, dialect: Dialect) -> String {
    match tok {
        Tok::Eof => "Unexpected end of input".into(),
        Tok::Ident(n) => format!("Unexpected identifier '{n}'"),
        Tok::Keyword(k) => format!("Unexpected token '{k}'"),
        Tok::StrictReserved => "Unexpected strict mode reserved word".into(),
        Tok::Await if dialect == Dialect::V8Module => "Unexpected reserved word".into(),
        Tok::Await => "Unexpected identifier 'await'".into(),
        Tok::Number => "Unexpected number".into(),
        Tok::Str => "Unexpected string".into(),
        Tok::Template => "Unexpected template string".into(),
        Tok::Punct(p) => format!("Unexpected token '{p}'"),
        Tok::Invalid => "Invalid or unexpected token".into(),
    }
}

/// The word that ends just before `pos` (skipping spaces back).
fn word_before(src: &str, pos: usize) -> &str {
    let head = src[..pos.min(src.len())].trim_end();
    let start = head.rfind(|c: char| !is_id_part(c)).map(|i| i + head[i..].chars().next().unwrap().len_utf8()).unwrap_or(0);
    &head[start..]
}

fn quoted_name(message: &str) -> Option<String> {
    let s = message.find(['`', '\''])?;
    let q = message[s..].chars().next()?;
    let e = message[s + 1..].find(q)?;
    Some(message[s + 1..s + 1 + e].to_string())
}

fn v8_message(src: &str, message: &str, labels: &[(usize, usize)], at: usize, dialect: Dialect) -> String {
    let m = message;
    {
        // V8 stops at an `export` that no declaration or `{` follows.
        let before = lex(src, 0, at);
        let word = src[at..].chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$').collect::<String>();
        if before.last().is_some_and(|&(s, e)| &src[s..e] == "export")
            && !word.is_empty()
            && !matches!(word.as_str(), "default" | "function" | "class" | "const" | "let" | "var" | "async" | "from" | "as")
        {
            return "Unexpected token 'export'".into();
        }
    }
    if m.starts_with("Expected `;` but found") {
        // `for (const x` with no `=`, `in` or `of` after the binding.
        let tokens = lex(src, 0, at);
        let n = tokens.len();
        if n >= 4 {
            let t = |k: usize| &src[tokens[k].0..tokens[k].1];
            if t(n - 4) == "for" && t(n - 3) == "(" && t(n - 2) == "const" && t(n - 1).starts_with(is_id_start) {
                return "Missing initializer in const declaration".into();
            }
        }
    }
    if m.starts_with("Expected function body") {
        // V8 stops at the token after the parameters, where the body's `{`
        // belongs.
        let (start, len) = labels.first().copied().unwrap_or((at, 0));
        return unexpected(token_at(src, skip_trivia(src, start + len)), dialect);
    }
    if m.starts_with("Unterminated string") {
        return if src[at..].starts_with('`') { "Unexpected end of input".into() } else { "Invalid or unexpected token".into() };
    }
    if m.starts_with("Unterminated regular expression") {
        return "Invalid regular expression: missing /".into();
    }
    if m.starts_with("Invalid Character") || m.starts_with("Invalid character") {
        return "Invalid or unexpected token".into();
    }
    if m.starts_with("Missing initializer in const declaration") {
        return m.into();
    }
    if m.starts_with("Invalid assignment in object literal") {
        return "Invalid shorthand property initializer".into();
    }
    if m.starts_with("A 'return' statement can only be used") {
        return "Illegal return statement".into();
    }
    if m.starts_with("`await` is only allowed") {
        return "Unexpected reserved word".into();
    }
    if m.starts_with("HTML comments are not allowed in modules") {
        return m.into();
    }
    if m.starts_with("Duplicated export") || m.contains("has already been declared") {
        let name = quoted_name(m).unwrap_or_default();
        let second = labels.get(1).map(|l| l.0).unwrap_or(at);
        let first = labels.first().map(|l| l.0).unwrap_or(at);
        let decl = |p: usize| matches!(word_before(src, p), "const" | "let" | "var" | "function" | "class");
        return if m.starts_with("Duplicated export") && !(decl(first) && decl(second)) {
            format!("Duplicate export of '{name}'")
        } else {
            format!("Identifier '{name}' has already been declared")
        };
    }
    if m.contains("octal") || m.contains("Octal") {
        return "Octal literals are not allowed in strict mode.".into();
    }
    if m.contains("'with' statements") || m.contains("with") && m.contains("strict") {
        return "Strict mode code may not include a with statement".into();
    }
    if m.starts_with("Delete of an unqualified identifier") || m.contains("Deleting") {
        return "Delete of an unqualified identifier in strict mode.".into();
    }
    if m.starts_with("Expected a semicolon") || m.starts_with("Type assertion expressions") {
        let pos = if m.starts_with("Type assertion") {
            // `expr as T` / `expr satisfies T`: V8 stops at the keyword.
            let end = at + labels.first().map(|l| l.1).unwrap_or(0);
            let span = &src[at..end.min(src.len())];
            match span.rfind(" as ").or_else(|| span.rfind(" satisfies ")) {
                Some(i) => at + i,
                None => end,
            }
        } else {
            at
        };
        // A strict reserved word used as a name is the error itself.
        if STRICT_RESERVED.contains(&word_before(src, pos)) && dialect == Dialect::V8Module {
            return "Unexpected strict mode reserved word".into();
        }
        let next = skip_trivia(src, pos);
        if m.starts_with("Type assertion") {
            // `expr as T`: V8 stops at `as`.
            return unexpected(token_at(src, next), dialect);
        }
        return unexpected(token_at(src, next), dialect);
    }
    if m.starts_with("Expected `,` or `)`") {
        // Inside call arguments V8 says so; parameters and parentheses do not.
        if let Some(open) = labels.get(1).map(|l| l.0) {
            let before = src[..open].trim_end();
            let callee = before.chars().last().map(|c| is_id_part(c) || c == ')' || c == ']').unwrap_or(false);
            let word = word_before(src, open);
            let head = before[..before.len() - word.len()].trim_end();
            let is_function = head.ends_with("function") || head.ends_with('*') || KEYWORDS.contains(&word);
            if callee && !is_function {
                return "missing ) after argument list".into();
            }
        }
    }
    if m.starts_with("Identifier expected after '?.'") {
        return unexpected(token_at(src, skip_trivia(src, at + 2)), dialect);
    }
    if m.starts_with("Unexpected JSX expression") {
        return "Unexpected token '<'".into();
    }
    unexpected(token_at(src, at), dialect)
}

/// `<` at `at` starts JSX (babel with the JSX plugin reads it so).
fn jsx_at(src: &str, at: usize) -> bool {
    src[at..].starts_with('<') && JSX_ON.with(|j| j.get())
}

thread_local! {
    static JSX_ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether `at` is inside a JSX opening tag (after `<name`, before `>`).
fn in_jsx_tag(src: &str, at: usize) -> bool {
    let head = &src[..at];
    match (head.rfind('<'), head.rfind('>')) {
        (Some(lt), Some(gt)) => lt > gt && head[lt + 1..].starts_with(|c: char| c.is_alphabetic()),
        (Some(lt), None) => head[lt + 1..].starts_with(|c: char| c.is_alphabetic()),
        _ => false,
    }
}

/// babel's JSX tokenizer reaches the end of the file inside an element's
/// children: the position of the text it was reading ("Unterminated JSX
/// contents."). `None` when every JSX element closes.
fn babel_unterminated_jsx(src: &str) -> Option<usize> {
    scan_jsx(src, &mut Vec::new())
}

/// `<T>(x: T) => …` in TSX: babel falls back to an arrow function with
/// type parameters when the JSX reading fails; oxc reads JSX. Write such
/// type parameters as `<T,>` (the same arrow). `None` when none is found.
pub fn tsx_generic_arrows(src: &str) -> Option<String> {
    let b = src.as_bytes();
    let mut inserts = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'<' {
            let head = src[..i].trim_end();
            let starts = head.ends_with('=') || head.ends_with('(') || head.ends_with(',') || head.ends_with(':')
                || head.ends_with('?') || head.ends_with("return") || head.ends_with("default") || head.ends_with("=>");
            if starts {
                let mut j = i + 1;
                while j < b.len() && b[j] == b' ' {
                    j += 1;
                }
                let id_start = j;
                while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'$') {
                    j += 1;
                }
                let id_end = j;
                while j < b.len() && b[j] == b' ' {
                    j += 1;
                }
                if id_end > id_start && b[id_start].is_ascii_alphabetic() && b.get(j) == Some(&b'>') {
                    let mut k = j + 1;
                    while k < b.len() && b[k].is_ascii_whitespace() {
                        k += 1;
                    }
                    if b.get(k) == Some(&b'(') {
                        inserts.push(id_end);
                    }
                }
            }
        }
        i += 1;
    }
    if inserts.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(src.len() + inserts.len());
    let mut cursor = 0;
    for at in inserts {
        out.push_str(&src[cursor..at]);
        out.push(',');
        cursor = at;
    }
    out.push_str(&src[cursor..]);
    Some(out)
}

/// The source as babel would read it, in a form oxc reads the same way:
/// TSX generic arrows, and JSX text with `}` or `>`. Only applied when oxc
/// rejects the source as written.
pub fn babel_normalize(src: &str, ts: bool, jsx: bool) -> Option<String> {
    if !jsx {
        return None;
    }
    let st = if ts { SourceType::tsx() } else { SourceType::mjs().with_jsx(true) };
    let fails = |s: &str| {
        let a = Allocator::default();
        !Parser::new(&a, s, st).parse().diagnostics.is_empty()
    };
    if !fails(src) {
        return None;
    }
    let mut cur = src.to_string();
    let mut changed = false;
    if ts {
        if let Some(t) = tsx_generic_arrows(&cur) {
            cur = t;
            changed = true;
        }
    }
    if fails(&cur) {
        if let Some(t) = babel_jsx_text(&cur) {
            cur = t;
            changed = true;
        }
    }
    changed.then_some(cur)
}

/// JSX text with `}` or `>` in it, which babel reads as text and oxc
/// rejects, rewritten as one string expression with babel's whitespace
/// rules. `None` when no text needs it.
pub fn babel_jsx_text(src: &str) -> Option<String> {
    let mut texts = Vec::new();
    if scan_jsx(src, &mut texts).is_some() {
        return None;
    }
    let mut out = String::new();
    let mut cursor = 0;
    let mut changed = false;
    for (start, end) in texts {
        let text = &src[start..end];
        if !(text.contains('}') || text.contains('>')) || text.contains('&') || start < cursor {
            continue;
        }
        let lines: Vec<&str> = text.split("\r\n").flat_map(|l| l.split(['\n', '\r'])).collect();
        let last_non_empty = lines.iter().rposition(|l| l.chars().any(|c| c != ' ' && c != '\t'));
        let mut value = String::new();
        for (i, line) in lines.iter().enumerate() {
            let mut t = line.replace('\t', " ");
            if i != 0 {
                t = t.trim_start_matches(' ').to_string();
            }
            if i != lines.len() - 1 {
                t = t.trim_end_matches(' ').to_string();
            }
            if !t.is_empty() {
                if Some(i) != last_non_empty {
                    t.push(' ');
                }
                value.push_str(&t);
            }
        }
        out.push_str(&src[cursor..start]);
        if !value.is_empty() {
            out.push('{');
            out.push_str(&serde_json::to_string(&value).unwrap_or_default());
            out.push('}');
        }
        cursor = end;
        changed = true;
    }
    if !changed {
        return None;
    }
    out.push_str(&src[cursor..]);
    Some(out)
}

fn scan_jsx(src: &str, texts: &mut Vec<(usize, usize)>) -> Option<usize> {
    match scan_js(src.as_bytes(), 0, false, texts) {
        Err(Some(pos)) => Some(pos),
        _ => None,
    }
}

/// Whether a token ending with `prev` leaves the scanner where an
/// expression starts (so `/` is a regex and `<` may open JSX).
fn expr_start(prev: u8) -> bool {
    matches!(prev, b'(' | b'=' | b',' | b':' | b'?' | b'[' | b'{' | b'}' | b'&' | b'|' | b'!' | b'>' | b'<' | b'+' | b'-' | b'*' | b'%' | b'^' | b'~' | b'R' | b';' | b'S')
}

/// Skip a string literal starting at `i` (its quote); returns the end.
fn skip_quoted(b: &[u8], i: usize) -> usize {
    let q = b[i];
    let mut j = i + 1;
    while j < b.len() {
        if b[j] == b'\\' {
            j += 2;
            continue;
        }
        if b[j] == q || (q != b'`' && b[j] == b'\n') {
            return j + 1;
        }
        j += 1;
    }
    b.len()
}

/// Skip a regex literal starting at `i` (its `/`); returns the end.
fn skip_regex(b: &[u8], i: usize) -> usize {
    let mut j = i + 1;
    let mut class = false;
    while j < b.len() {
        match b[j] {
            b'\\' => j += 1,
            b'[' => class = true,
            b']' => class = false,
            b'/' if !class => {
                j += 1;
                while j < b.len() && b[j].is_ascii_alphabetic() {
                    j += 1;
                }
                return j;
            }
            b'\n' => return j,
            _ => {}
        }
        j += 1;
    }
    b.len()
}

/// Scan JS from `i`: to the end of input, or (`in_braces`) past the `}`
/// that closes the brace at `i - 1`. JSX elements found on the way are
/// scanned as babel scans them. Err(Some(pos)): unterminated JSX contents;
/// Err(None): some other shape.
fn scan_js(b: &[u8], mut i: usize, in_braces: bool, texts: &mut Vec<(usize, usize)>) -> Result<usize, Option<usize>> {
    let n = b.len();
    let mut depth = 0usize;
    let mut prev: u8 = b'S';
    while i < n {
        let c = b[i];
        match c {
            b'\'' | b'"' => {
                i = skip_quoted(b, i);
                prev = b'a';
                continue;
            }
            b'`' => {
                // Template: `${` opens a nested scan.
                let mut j = i + 1;
                while j < n && b[j] != b'`' {
                    if b[j] == b'\\' {
                        j += 2;
                        continue;
                    }
                    if b[j] == b'$' && b.get(j + 1) == Some(&b'{') {
                        j = scan_js(b, j + 2, true, texts)?;
                        continue;
                    }
                    j += 1;
                }
                i = (j + 1).min(n);
                prev = b'a';
                continue;
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < n && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i = b[i + 2..].windows(2).position(|w| w == b"*/").map(|k| i + k + 4).unwrap_or(n);
                continue;
            }
            b'/' if expr_start(prev) => {
                i = skip_regex(b, i);
                prev = b'a';
                continue;
            }
            // babel parses an expression container as JS; a closing tag in
            // it is that parser's error, not unterminated contents.
            b'<' if in_braces && b.get(i + 1) == Some(&b'/') && expr_start(prev) => return Err(None),
            // `<T,>`: type parameters (a generic arrow), never a JSX tag.
            b'<' if expr_start(prev) && type_parameter_list(b, i) => {
                i += 1;
                prev = b'<';
                continue;
            }
            b'<' if expr_start(prev) && b.get(i + 1).map(|d| d.is_ascii_alphabetic() || *d == b'>').unwrap_or(false) => {
                i = jsx_element(b, i, texts)?;
                prev = b'a';
                continue;
            }
            b'{' => depth += 1,
            b'}' => {
                if depth == 0 {
                    if in_braces {
                        return Ok(i + 1);
                    }
                } else {
                    depth -= 1;
                }
            }
            c if c.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            c if c.is_ascii_alphanumeric() || c == b'_' || c == b'$' => {
                let start = i;
                while i < n && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$') {
                    i += 1;
                }
                let word = std::str::from_utf8(&b[start..i]).unwrap_or("");
                prev = if matches!(word, "return" | "default" | "yield" | "await" | "case" | "in" | "of" | "typeof" | "void" | "else" | "do" | "new" | "delete" | "throw") {
                    b'R'
                } else {
                    b'a'
                };
                continue;
            }
            _ => {}
        }
        prev = if c == b')' || c == b']' { b'a' } else { c };
        i += 1;
    }
    if in_braces {
        Err(None)
    } else {
        Ok(n)
    }
}

/// Does the `<` at `i` open a type parameter list that a comma follows
/// the first name of (`<T,>`, `<K, V>`)?
fn type_parameter_list(b: &[u8], i: usize) -> bool {
    let mut j = i + 1;
    let start = j;
    while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'$') {
        j += 1;
    }
    if j == start || !b[start].is_ascii_alphabetic() {
        return false;
    }
    while j < b.len() && b[j] == b' ' {
        j += 1;
    }
    b.get(j) == Some(&b',')
}

/// A JSX element at `i` (its `<`): Ok(end) when it closes.
fn jsx_element(b: &[u8], i: usize, texts: &mut Vec<(usize, usize)>) -> Result<usize, Option<usize>> {
    let mut j = i + 1;
    // Opening tag.
    loop {
        if j >= b.len() {
            return Err(None);
        }
        match b[j] {
            b'"' | b'\'' => j = skip_quoted(b, j),
            b'{' => j = scan_js(b, j + 1, true, texts)?,
            b'/' if b.get(j + 1) == Some(&b'>') => return Ok(j + 2),
            b'>' => {
                j += 1;
                break;
            }
            _ => j += 1,
        }
    }
    // Children.
    let mut text = j;
    loop {
        if j >= b.len() {
            return Err(Some(text));
        }
        match b[j] {
            b'<' if b.get(j + 1) == Some(&b'/') => {
                if j > text {
                    texts.push((text, j));
                }
                while j < b.len() && b[j] != b'>' {
                    j += 1;
                }
                return if j < b.len() { Ok(j + 1) } else { Err(None) };
            }
            b'<' => {
                if j > text {
                    texts.push((text, j));
                }
                j = jsx_element(b, j, texts)?;
                text = j;
            }
            b'{' => {
                if j > text {
                    texts.push((text, j));
                }
                j = scan_js(b, j + 1, true, texts)?;
                text = j;
            }
            _ => j += 1,
        }
    }
}

/// The tokens of `src[from..to]` as byte spans, skipping whitespace and
/// comments. A string, a template (with its `${}` parts) and a regex are
/// one token each; a `/` starts a regex where an expression can start.
fn lex(src: &str, from: usize, to: usize) -> Vec<(usize, usize)> {
    let b = src.as_bytes();
    let to = to.min(src.len());
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut pos = from;
    loop {
        pos = skip_trivia(src, pos);
        if pos >= to {
            return out;
        }
        let rest = &src[pos..];
        let c = rest.chars().next().unwrap_or(' ');
        let end = if c == '\'' || c == '"' {
            skip_quoted(b, pos)
        } else if c == '`' {
            skip_template(b, pos)
        } else if is_id_start(c) || c == '\\' {
            pos + rest.char_indices().find(|(i, ch)| *i > 0 && !is_id_part(*ch)).map_or(rest.len(), |(i, _)| i)
        } else if c.is_ascii_digit() || (c == '.' && rest[1..].starts_with(|d: char| d.is_ascii_digit())) {
            pos + rest.char_indices().find(|(i, ch)| *i > 0 && !(ch.is_ascii_alphanumeric() || *ch == '.' || *ch == '_')).map_or(rest.len(), |(i, _)| i)
        } else if c == '/' && regex_can_start(src, out.last().copied()) {
            skip_regex(b, pos)
        } else {
            pos + PUNCTS.iter().find(|p| rest.starts_with(**p)).map_or(c.len_utf8(), |p| p.len())
        };
        let end = end.min(src.len()).max(pos + c.len_utf8());
        out.push((pos, end));
        pos = end;
    }
}

/// Skip a template literal starting at `i` (its backtick), `${}` parts included.
fn skip_template(b: &[u8], i: usize) -> usize {
    let mut j = i + 1;
    while j < b.len() {
        match b[j] {
            b'\\' => j += 2,
            b'`' => return j + 1,
            b'$' if b.get(j + 1) == Some(&b'{') => {
                let mut depth = 1usize;
                j += 2;
                while j < b.len() && depth > 0 {
                    match b[j] {
                        b'{' => depth += 1,
                        b'}' => depth -= 1,
                        b'\'' | b'"' => {
                            j = skip_quoted(b, j);
                            continue;
                        }
                        b'`' => {
                            j = skip_template(b, j);
                            continue;
                        }
                        _ => {}
                    }
                    j += 1;
                }
            }
            _ => j += 1,
        }
    }
    b.len()
}

/// Can a `/` after the token `prev` start a regex (rather than divide)?
fn regex_can_start(src: &str, prev: Option<(usize, usize)>) -> bool {
    let Some((s, e)) = prev else { return true };
    let t = &src[s..e];
    match t {
        ")" | "]" | "}" => false,
        _ if t.starts_with(is_id_start) => {
            matches!(t, "return" | "typeof" | "instanceof" | "in" | "of" | "new" | "delete" | "void" | "throw" | "case" | "do" | "else" | "yield" | "await")
        }
        _ if t.starts_with(|c: char| c.is_ascii_digit() || c == '\'' || c == '"' || c == '`' || c == '.') => false,
        _ => true,
    }
}

/// The label errors babel raises while it parses (oxc finds them after).
fn babel_checks_while_parsing(message: &str) -> bool {
    message.starts_with("Use of undefined label")
        || message.starts_with("Jump target cannot cross function boundary")
        || message.starts_with("Illegal break statement")
        || message.starts_with("Illegal continue statement")
        || (message.starts_with("Label `") && message.ends_with("has already been declared"))
}

/// Where babel stops `a ?? b && c` (MixingCoalesceWithLogical): the first
/// `??`, `&&` or `||` outside brackets in the span that mixes with an
/// earlier one of the other kind.
fn mixed_logical_at(src: &str, start: usize, len: usize) -> Option<usize> {
    let mut depth = 0i32;
    let (mut coalesce, mut logical) = (false, false);
    for (s, e) in lex(src, start, start + len) {
        match &src[s..e] {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth -= 1,
            "??" if depth == 0 => {
                if logical {
                    return Some(s);
                }
                coalesce = true;
            }
            "&&" | "||" if depth == 0 => {
                if coalesce {
                    return Some(s);
                }
                logical = true;
            }
            _ => {}
        }
    }
    None
}

/// Is the string literal at `at` (its quote) cut off by a line end or the
/// end of the source?
fn string_unterminated(src: &str, at: usize) -> bool {
    let b = src.as_bytes();
    let end = skip_quoted(b, at);
    end > b.len() || b.get(end - 1) != Some(&b[at]) || end - 1 == at
}

/// A `break label` or `continue label` that ends the source and names no
/// enclosing label (for `continue`, no enclosing labeled loop): babel's
/// "Unsyntactic" error at the statement, which it raises before it reaches
/// the end of the source.
fn unsyntactic_jump_at_end(src: &str) -> Option<(String, usize)> {
    let tokens = lex(src, 0, src.len());
    let text = |k: usize| &src[tokens[k].0..tokens[k].1];
    let mut last = tokens.len().checked_sub(1)?;
    if text(last) == ";" {
        last = last.checked_sub(1)?;
    }
    let kw = text(last.checked_sub(1)?);
    let name = text(last);
    if !(kw == "break" || kw == "continue") || !name.starts_with(is_id_start) || KEYWORDS.contains(&name) {
        return None;
    }
    // Labels whose statement is still open: (name, bracket depth, labels a loop, entered).
    let mut labels: Vec<(&str, usize, bool, bool)> = Vec::new();
    let mut depth = 0usize;
    for k in 0..last - 1 {
        match text(k) {
            "(" | "[" | "{" => {
                depth += 1;
                for l in labels.iter_mut().filter(|l| depth > l.1) {
                    l.3 = true;
                }
            }
            ")" | "]" | "}" => {
                depth = depth.saturating_sub(1);
                labels.retain(|l| !(l.3 && depth <= l.1 && text(k) == "}"));
            }
            ":" if k > 0 && text(k - 1).starts_with(is_id_start) && (k < 2 || matches!(text(k - 2), ";" | "{" | "}" | ")" | ":")) => {
                let iteration = k + 1 < tokens.len() && matches!(text(k + 1), "for" | "while" | "do");
                labels.push((text(k - 1), depth, iteration, false));
            }
            _ => {}
        }
    }
    let found = labels.iter().any(|l| l.0 == name && (kw == "break" || l.2));
    if found {
        return None;
    }
    Some((format!("Unsyntactic {kw}."), tokens[last - 1].0))
}

/// babel's message where the source ends inside the `${}` of an
/// unterminated template literal: after a complete expression it expects
/// the `}`.
fn template_expression_at_end(src: &str) -> Option<String> {
    let tokens = lex(src, 0, src.len());
    let &(start, _) = tokens.last()?;
    let b = src.as_bytes();
    if b[start] != b'`' {
        return None;
    }
    // Where the last `${` of the template opens, if the source ends inside it.
    let mut j = start + 1;
    let mut open = None;
    while j < b.len() {
        match b[j] {
            b'\\' => j += 2,
            b'`' => return None,
            b'$' if b.get(j + 1) == Some(&b'{') => {
                let at = j + 2;
                let mut depth = 1usize;
                j = at;
                while j < b.len() && depth > 0 {
                    match b[j] {
                        b'{' => depth += 1,
                        b'}' => depth -= 1,
                        b'\'' | b'"' => {
                            j = skip_quoted(b, j);
                            continue;
                        }
                        b'`' => {
                            j = skip_template(b, j);
                            continue;
                        }
                        _ => {}
                    }
                    j += 1;
                }
                if depth > 0 {
                    open = Some(at);
                }
            }
            _ => j += 1,
        }
    }
    let at = open?;
    let inner = lex(src, at, src.len());
    let last = inner.last()?;
    let mut depth = 0i32;
    for (s, e) in &inner {
        match &src[*s..*e] {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth -= 1,
            _ => {}
        }
    }
    Some(if depth == 0 && ends_value(&src[last.0..last.1]) { "Unexpected token, expected \"}\"".into() } else { "Unexpected token".into() })
}

/// Can the token `t` end an expression (so a list may go on after it)?
fn ends_value(t: &str) -> bool {
    if t.starts_with(is_id_start) {
        return !KEYWORDS.contains(&t) || matches!(t, "this" | "null" | "true" | "false" | "super");
    }
    matches!(t, ")" | "]" | "}" | "++" | "--") || t.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '\'' | '"' | '`' | '/' | '.'))
}

/// babel's message where the source ends inside a bracket: a list (object
/// literal, array, arguments, parenthesized expression, import or export
/// names) after a complete item expects a comma; a computed member and a
/// statement header expect their closing bracket; anything else is an
/// unexpected token.
fn babel_at_eof(src: &str) -> Option<String> {
    let tokens = lex(src, 0, src.len());
    let mut stack: Vec<usize> = Vec::new();
    for (k, (s, e)) in tokens.iter().enumerate() {
        match &src[*s..*e] {
            "(" | "[" | "{" => stack.push(k),
            ")" | "]" | "}" => {
                stack.pop();
            }
            _ => {}
        }
    }
    let open = *stack.last()?;
    let text = |k: usize| &src[tokens[k].0..tokens[k].1];
    let bracket = text(open);
    let prev = open.checked_sub(1).map(text);
    let last = tokens.len() - 1;
    let unexpected = Some("Unexpected token".to_string());
    if last == open || !ends_value(text(last)) {
        return unexpected;
    }
    let comma = Some("Unexpected token, expected \",\"".to_string());
    let prev_ends_value = prev.is_some_and(|p| ends_value(p) && p != "}");
    match bracket {
        "{" => {
            let before_prev = open.checked_sub(2).map(text);
            let list = match prev {
                Some("export" | "import") => true,
                Some("default") => before_prev == Some("export"),
                Some("type") if matches!(before_prev, Some("import" | "export")) => true,
                Some("const" | "let" | "var") => true,
                Some(p) if p.starts_with(is_id_start) => matches!(p, "return" | "typeof" | "instanceof" | "in" | "of" | "delete" | "void" | "throw" | "case" | "yield" | "await"),
                Some(p) => !matches!(p, ")" | "]" | "}" | "{" | ";" | "=>") && !p.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '\'' | '"' | '`')),
                None => false,
            };
            if !list {
                return unexpected;
            }
            // A key alone: an identifier reads as shorthand; any other key
            // needs its value.
            let before_last = text(last - 1);
            if (before_last == "{" || before_last == ",") && !text(last).starts_with(is_id_start) {
                return unexpected;
            }
            comma
        }
        "[" if prev_ends_value => {
            Some("Unexpected token, expected \"]\"".to_string())
        }
        "[" => comma,
        "(" if matches!(prev, Some("if" | "while" | "for" | "switch" | "catch" | "with")) => {
            Some("Unexpected token, expected \")\"".to_string())
        }
        "(" => comma,
        _ => unexpected,
    }
}

fn babel_message(src: &str, message: &str, labels: &[(usize, usize)], at: usize) -> (String, usize) {
    let m = message;
    if m.starts_with("Unterminated string") {
        return if src[at..].starts_with('`') { ("Unterminated template.".into(), at + 1) } else { ("Unterminated string constant.".into(), at) };
    }
    if m.starts_with("Unterminated regular expression") {
        return ("Unterminated regular expression.".into(), at + 1);
    }
    if m.starts_with("Invalid characters after number") {
        return ("Identifier directly after number.".into(), at);
    }
    if m.starts_with("Identifier expected.") && m.contains("is a reserved word") {
        let w = quoted_name(m).unwrap_or_default();
        return (format!("Unexpected keyword '{w}'."), at);
    }
    if m.starts_with("Invalid Character") || m.starts_with("Invalid character") {
        let c = src[at..].chars().next().unwrap_or(' ');
        return (format!("Unexpected character '{c}'."), at);
    }
    if m.starts_with("Use of undefined label") || m.starts_with("Jump target cannot cross function boundary") {
        // babel: a `break` or `continue` whose label no enclosing statement
        // of the function has, at the statement.
        let kw = word_before(src, at);
        if kw == "break" || kw == "continue" {
            let start = src[..at].trim_end().len() - kw.len();
            return (format!("Unsyntactic {kw}."), start);
        }
    }
    if m.starts_with("Illegal break statement") {
        return ("Unsyntactic break.".into(), at);
    }
    if m.starts_with("Illegal continue statement") {
        return ("Unsyntactic continue.".into(), at);
    }
    if m.starts_with("Label `") && m.ends_with("has already been declared") {
        let name = quoted_name(m).unwrap_or_default();
        return (format!("Label '{name}' is already declared."), labels.get(1).map(|l| l.0).unwrap_or(at));
    }
    if m.starts_with("Expected `") && matches!(src[at..].chars().next(), Some('\'' | '"')) && string_unterminated(src, at) {
        return ("Unterminated string constant.".into(), at);
    }
    if m.starts_with("Expected function body") {
        // babel expects the body's `{` after the parameters.
        let (start, len) = labels.first().copied().unwrap_or((at, 0));
        return ("Unexpected token, expected \"{\"".into(), skip_trivia(src, start + len));
    }
    if m.starts_with("Logical expressions and coalesce expressions cannot be mixed") {
        let (start, len) = labels.first().copied().unwrap_or((at, 0));
        return ("Nullish coalescing operator(??) requires parens when mixing with logical operators.".into(), mixed_logical_at(src, start, len).unwrap_or(at));
    }
    if m.starts_with("Empty parenthesized expression") {
        // babel stops at the `)`, which no arrow follows.
        let (start, len) = labels.first().copied().unwrap_or((at, 1));
        return ("Unexpected token".into(), (start + len).saturating_sub(1).max(start));
    }
    if m.starts_with("Expected `;` but found") {
        // `for (const x` with no `=`, `in` or `of` after the binding.
        let tokens = lex(src, 0, at);
        let n = tokens.len();
        if n >= 4 {
            let t = |k: usize| &src[tokens[k].0..tokens[k].1];
            if t(n - 4) == "for" && t(n - 3) == "(" && t(n - 2) == "const" && t(n - 1).starts_with(is_id_start) {
                return ("Missing initializer in const declaration.".into(), tokens[n - 1].1);
            }
        }
    }
    if m == "Unexpected token" && word_before(src, at) == "export" && matches!(token_at(src, at), Tok::Ident(_)) {
        return ("Unexpected token, expected \"{\"".into(), at);
    }
    if m.starts_with("Unexpected end of file") && src[..at].trim_end().ends_with('#') {
        // babel stops at a `#` that starts no private name.
        return ("Unexpected token".into(), src[..at].trim_end().len() - 1);
    }
    if m == "Expected `(` but found `EOF`" {
        return ("Unexpected token, expected \"(\"".into(), at);
    }
    if m.starts_with("Expected `") && m.ends_with("but found `EOF`") {
        if let Some(msg) = template_expression_at_end(src) {
            return (msg, at);
        }
        // babel checks a `break` or `continue` label before it reaches the end.
        if let Some((msg, pos)) = unsyntactic_jump_at_end(src) {
            return (msg, pos);
        }
        if let Some(msg) = babel_at_eof(src) {
            return (msg, at);
        }
    }
    if m.starts_with("Missing initializer in const declaration") {
        // babel stops at the end of the declarator: after its type
        // annotation, when it has one.
        let id_end = at + labels.first().map(|l| l.1).unwrap_or(0);
        let tokens = lex(src, id_end, src.len());
        if tokens.first().is_some_and(|t| &src[t.0..t.1] == ":") {
            let mut depth = 0i32;
            let mut end = tokens[0].1;
            for (k, t) in tokens.iter().enumerate().skip(1) {
                let tok = &src[t.0..t.1];
                if depth == 0 && k > 1 && matches!(tok, ";" | "," | ")" | "}") {
                    break;
                }
                match tok {
                    "(" | "[" | "{" | "<" => depth += 1,
                    ")" | "]" | "}" | ">" => depth -= 1,
                    _ => {}
                }
                end = t.1;
            }
            return ("Missing initializer in const declaration.".into(), end);
        }
        return ("Missing initializer in const declaration.".into(), id_end);
    }
    if m.starts_with("Invalid assignment in object literal") {
        let eq = src[at..].find('=').map(|i| at + i).unwrap_or(at);
        return ("Invalid shorthand property initializer.".into(), eq);
    }
    if m.starts_with("A 'return' statement can only be used") {
        return ("'return' outside of function.".into(), at);
    }
    if m.starts_with("`await` is only allowed") {
        return ("Unexpected reserved word 'await'.".into(), at);
    }
    if m.starts_with("Duplicated export") || m.contains("has already been declared") {
        let name = quoted_name(m).unwrap_or_default();
        let second = labels.get(1).map(|l| l.0).unwrap_or(at);
        return (format!("Identifier '{name}' has already been declared."), second);
    }
    if m.contains("octal") || m.contains("Octal") {
        return ("Legacy octal literals are not allowed in strict mode.".into(), at);
    }
    if m.contains("'with' statements") || m.contains("with") && m.contains("strict") {
        return ("'with' in strict mode.".into(), at);
    }
    if m.starts_with("Delete of an unqualified identifier") || m.contains("Deleting") {
        let start = src[..at].rfind("delete").unwrap_or(at);
        return ("Deleting local variable in strict mode.".into(), start);
    }
    if m.starts_with("Expected a semicolon") {
        if STRICT_RESERVED.contains(&word_before(src, at)) || word_before(src, at) == "interface" {
            let w = word_before(src, at);
            return (format!("Unexpected reserved word '{w}'."), at - w.len());
        }
        return ("Missing semicolon.".into(), at);
    }
    if m.starts_with("HTML comments") {
        return ("Unexpected token".into(), if jsx_at(src, at) { at } else { at + 1 });
    }
    if m.starts_with("Adjacent JSX elements must be wrapped") {
        return ("Adjacent JSX elements must be wrapped in an enclosing tag. Did you want a JSX fragment <>...</>?".into(), at);
    }
    if m == "Unexpected token" && src[..at].trim_end().ends_with('=') && in_jsx_tag(src, at) {
        return ("JSX value should be either an expression or a quoted JSX text.".into(), at);
    }
    if m.starts_with("Identifier expected after '?.'") {
        return ("Unexpected token".into(), skip_trivia(src, at + 2));
    }
    if let Some(rest) = m.strip_prefix("Expected `") {
        let found_eof = m.ends_with("`EOF`");
        if rest.starts_with(",`") || (rest.starts_with(">`") && !found_eof) {
            return ("Unexpected token, expected \",\"".into(), at);
        }
        return ("Unexpected token".into(), at);
    }
    ("Unexpected token".into(), at)
}
