//! @babel/generator 7's printer, ported over the Babel-shaped tree: its
//! buffer (queued space and semicolon, indentation), comment printing,
//! parenthesization rules and the printers of the JavaScript node types,
//! with the options @babel/core gives it here (no `compact`, `minified`,
//! `retainLines`, or source maps).

use super::ast::{Ast, Comment, Id};
use std::collections::HashSet;

const TC_EXPRESSION_STATEMENT: u32 = 1;
const TC_ARROW_BODY: u32 = 2;
const TC_EXPORT_DEFAULT: u32 = 4;
const TC_FOR_INIT_HEAD: u32 = 16;
const TC_FOR_IN_HEAD: u32 = 32;
const TC_FOR_OF_HEAD: u32 = 64;
const TC_FOR_IN_OR_INIT_HEAD_ACCUMULATE: u32 = 128;

/// The buffer (@babel/generator lib/buffer.js).
struct Buffer {
    out: String,
    last: i32,
    queued: i32,
    line: u32,
    column: u32,
}

impl Buffer {
    fn flush(&mut self) {
        if self.queued != 0 {
            let c = self.queued;
            self.queued = 0;
            self.raw_char(c, 1);
        }
    }
    fn raw_char(&mut self, c: i32, repeat: u32) {
        self.last = c;
        if c == -1 {
            for _ in 0..repeat {
                self.out.push(' ');
            }
        } else {
            let ch = char::from_u32(c as u32).unwrap_or(' ');
            for _ in 0..repeat {
                self.out.push(ch);
            }
        }
        if c != 10 {
            self.column += repeat;
        } else {
            self.line += 1;
            self.column = 0;
        }
    }
    fn append(&mut self, s: &str, maybe_newline: bool) {
        self.flush();
        self.last = -1;
        self.out.push_str(s);
        let len = s.encode_utf16().count() as u32;
        if !maybe_newline {
            self.column += len;
            return;
        }
        match s.rfind('\n') {
            Some(i) => {
                self.line += s.matches('\n').count() as u32;
                self.column = s[i + 1..].encode_utf16().count() as u32;
            }
            None => self.column += len,
        }
    }
    fn append_char(&mut self, c: i32) {
        self.flush();
        self.raw_char(c, 1);
    }
    fn queue(&mut self, c: i32) {
        self.flush();
        self.queued = c;
    }
    fn last_char(&self, check_queue: bool) -> i32 {
        if check_queue && self.queued != 0 {
            self.queued
        } else {
            self.last
        }
    }
    fn newline_count(&self) -> u32 {
        if self.queued == 0 && self.last == 10 {
            1
        } else {
            0
        }
    }
    fn has_content(&self) -> bool {
        self.last != 0
    }
    fn current_column(&self) -> u32 {
        self.column + if self.queued != 0 { 1 } else { 0 }
    }
    fn get(mut self) -> String {
        let last = self.last;
        if self.queued != 32 {
            self.flush();
        }
        if last == 10 {
            self.out.trim_end().to_string()
        } else {
            self.out
        }
    }
}

pub struct Printer<'a> {
    ast: &'a Ast,
    buf: Buffer,
    indent: u32,
    token_context: u32,
    no_line_terminator: bool,
    no_line_terminator_after_node: Option<Id>,
    printed: HashSet<usize>,
    last_comment_line: u32,
    inner_state: u32,
    current: Option<Id>,
}

fn cid(c: &Comment) -> usize {
    std::rc::Rc::as_ptr(c) as usize
}

fn has_newline(s: &str) -> bool {
    s.contains(['\n', '\r', '\u{2028}', '\u{2029}'])
}

fn comment_is_newline(c: &Comment) -> bool {
    !c.block || has_newline(&c.value)
}

pub fn is_statement(ty: &str) -> bool {
    matches!(
        ty,
        "BlockStatement" | "BreakStatement" | "ContinueStatement" | "DebuggerStatement" | "DoWhileStatement" | "EmptyStatement" | "ExpressionStatement"
            | "ForInStatement" | "ForStatement" | "FunctionDeclaration" | "IfStatement" | "LabeledStatement" | "ReturnStatement" | "SwitchStatement"
            | "ThrowStatement" | "TryStatement" | "VariableDeclaration" | "WhileStatement" | "WithStatement" | "ClassDeclaration" | "ExportAllDeclaration"
            | "ExportDefaultDeclaration" | "ExportNamedDeclaration" | "ForOfStatement" | "ImportDeclaration" | "TSDeclareFunction"
            | "TSInterfaceDeclaration" | "TSTypeAliasDeclaration" | "TSEnumDeclaration" | "TSModuleDeclaration" | "TSImportEqualsDeclaration"
            | "TSExportAssignment" | "TSNamespaceExportDeclaration"
    )
}

pub fn is_function(ty: &str) -> bool {
    matches!(ty, "FunctionDeclaration" | "FunctionExpression" | "ObjectMethod" | "ArrowFunctionExpression" | "ClassMethod" | "ClassPrivateMethod")
}

pub fn is_expression(ty: &str) -> bool {
    matches!(
        ty,
        "ArrayExpression" | "AssignmentExpression" | "BinaryExpression" | "CallExpression" | "ConditionalExpression" | "FunctionExpression" | "Identifier"
            | "StringLiteral" | "NumericLiteral" | "NullLiteral" | "BooleanLiteral" | "RegExpLiteral" | "LogicalExpression" | "MemberExpression"
            | "NewExpression" | "ObjectExpression" | "SequenceExpression" | "ParenthesizedExpression" | "ThisExpression" | "UnaryExpression"
            | "UpdateExpression" | "ArrowFunctionExpression" | "ClassExpression" | "ImportExpression" | "MetaProperty" | "Super"
            | "TaggedTemplateExpression" | "TemplateLiteral" | "YieldExpression" | "AwaitExpression" | "Import" | "BigIntLiteral"
            | "OptionalMemberExpression" | "OptionalCallExpression" | "JSXElement" | "JSXFragment" | "TSAsExpression" | "TSSatisfiesExpression"
            | "TSTypeAssertion" | "TSNonNullExpression" | "TSInstantiationExpression"
    )
}

fn precedence(op: &str) -> Option<u32> {
    Some(match op {
        "||" => 0,
        "??" => 1,
        "&&" => 2,
        "|" => 3,
        "^" => 4,
        "&" => 5,
        "==" | "===" | "!=" | "!==" => 6,
        "<" | ">" | "<=" | ">=" | "in" | "instanceof" => 7,
        ">>" | "<<" | ">>>" => 8,
        "+" | "-" => 9,
        "*" | "/" | "%" => 10,
        "**" => 11,
        _ => return None,
    })
}

/// `jsesc(value, {quotes: "double", wrap: true, minimal: false})`.
pub fn jsesc(value: &str) -> String {
    let units: Vec<u16> = value.encode_utf16().collect();
    let mut out = String::from("\"");
    let mut i = 0;
    while i < units.len() {
        let u = units[i];
        let next = units.get(i + 1).copied();
        match u {
            0x5C => out.push_str("\\\\"),
            0x22 => out.push_str("\\\""),
            0x08 => out.push_str("\\b"),
            0x0C => out.push_str("\\f"),
            0x0A => out.push_str("\\n"),
            0x0D => out.push_str("\\r"),
            0x09 => out.push_str("\\t"),
            0x00 => {
                if next.map_or(false, |n| (0x30..=0x39).contains(&n)) {
                    out.push_str("\\x00");
                } else {
                    out.push_str("\\0");
                }
            }
            0x20..=0x7E => out.push(u as u8 as char),
            0xD800..=0xDBFF if next.map_or(false, |n| (0xDC00..=0xDFFF).contains(&n)) => {
                out.push_str(&format!("\\u{:04X}\\u{:04X}", u, next.unwrap()));
                i += 1;
            }
            _ if u < 0x100 => out.push_str(&format!("\\x{:02X}", u)),
            _ => out.push_str(&format!("\\u{:04X}", u)),
        }
        i += 1;
    }
    out.push('"');
    out
}

impl<'a> Printer<'a> {
    pub fn new(ast: &'a Ast) -> Self {
        Printer {
            ast,
            buf: Buffer { out: String::new(), last: 0, queued: 0, line: 1, column: 0 },
            indent: 0,
            token_context: 0,
            no_line_terminator: false,
            no_line_terminator_after_node: None,
            printed: HashSet::new(),
            last_comment_line: 0,
            inner_state: 0,
            current: None,
        }
    }

    pub fn generate(mut self, root: Id) -> String {
        self.print(Some(root), false, false, 0);
        self.buf.get()
    }

    // --- Low-level output (printer.js) ---

    fn enter_delimited(&mut self) -> Option<Id> {
        self.no_line_terminator_after_node.take()
    }

    fn semicolon(&mut self, force: bool) {
        if force {
            self.append_char(59, false);
        } else {
            self.queue(59);
        }
        self.no_line_terminator = false;
    }

    fn right_brace(&mut self, _node: Id) {
        self.token_char(125);
    }

    fn right_parens(&mut self, _node: Id) {
        self.token_char(41);
    }

    fn space(&mut self, force: bool) {
        if force {
            self.queue(32);
        } else {
            let last = self.buf.last_char(true);
            if last != 0 && last != 32 && last != 10 {
                self.queue(32);
            }
        }
    }

    fn word(&mut self, s: &str, no_line_terminator_after: bool) {
        self.token_context &= TC_FOR_IN_OR_INIT_HEAD_ACCUMULATE;
        self.maybe_print_inner_comments();
        let last = self.buf.last_char(false);
        if last == -2 || last == -3 || (last == 47 && s.starts_with('/')) {
            self.queue(32);
        }
        self.append(s, false);
        self.buf.last = -3;
        self.no_line_terminator = no_line_terminator_after;
    }

    fn number(&mut self, s: &str, value: f64) {
        self.word(s, false);
        let non_decimal = s.len() > 2 && s.starts_with('0') && matches!(s.as_bytes()[1], b'b' | b'o' | b'x');
        if value.fract() == 0.0 && value.is_finite() && !non_decimal && !s.contains(['e', 'E']) && !regress::Regex::new(r"\.0+$").unwrap().find(s).is_some() && !s.ends_with('.') {
            self.buf.last = -2;
        }
    }

    fn token(&mut self, s: &str, maybe_newline: bool, may_need_space: bool) {
        self.token_context &= TC_FOR_IN_OR_INIT_HEAD_ACCUMULATE;
        self.maybe_print_inner_comments();
        if may_need_space {
            let first = s.as_bytes()[0];
            let last = self.buf.last_char(false);
            if ((first == b'-' && s == "--") || first == b'=') && last == 33 || first == b'+' && last == 43 || first == b'-' && last == 45 || first == b'.' && last == -2 {
                self.queue(32);
            }
        }
        self.append(s, maybe_newline);
        self.no_line_terminator = false;
    }

    fn token_char(&mut self, c: i32) {
        self.token_context &= TC_FOR_IN_OR_INIT_HEAD_ACCUMULATE;
        self.maybe_print_inner_comments();
        let last = self.buf.last_char(false);
        if c == 43 && last == 43 || c == 45 && last == 45 || c == 46 && last == -2 {
            self.queue(32);
        }
        self.append_char(c, false);
        self.no_line_terminator = false;
    }

    fn newline(&mut self, i: u32) {
        if i == 0 {
            return;
        }
        let i = i.min(2).saturating_sub(self.buf.newline_count());
        for _ in 0..i {
            self.raw_newline();
        }
    }

    fn ends_with(&self, c: i32) -> bool {
        self.buf.last_char(true) == c
    }

    fn raw_newline(&mut self) {
        if self.buf.queued == 32 {
            self.buf.queued = 0;
        }
        self.append_char(10, true);
    }

    fn append(&mut self, s: &str, maybe_newline: bool) {
        self.maybe_indent();
        self.buf.append(s, maybe_newline);
    }

    fn append_char(&mut self, c: i32, no_indent: bool) {
        if !no_indent {
            self.maybe_indent();
        }
        self.buf.append_char(c);
    }

    fn queue(&mut self, c: i32) {
        self.buf.queue(c);
        self.buf.last = -1;
    }

    fn maybe_indent(&mut self) {
        let indent = self.should_indent();
        if indent > 0 {
            self.buf.raw_char(-1, indent);
        }
    }

    fn should_indent(&self) -> u32 {
        if self.ends_with(10) {
            self.indent
        } else {
            0
        }
    }

    fn do_indent(&mut self) {
        self.indent += 2;
    }

    fn dedent(&mut self) {
        self.indent -= 2;
    }

    fn print_terminatorless(&mut self, node: Option<Id>) {
        self.no_line_terminator = true;
        self.print(node, false, false, 0);
    }

    // --- Printing a node ---

    fn n(&self, id: Id, key: &str) -> Option<Id> {
        self.ast.get(id, key)
    }

    fn ty(&self, id: Option<Id>) -> &'static str {
        id.map_or("", |i| self.ast.ty(i))
    }

    fn is_last_child(&self, parent: Id, child: Id) -> bool {
        for (_, v) in self.ast.nodes[parent].fields.iter().rev() {
            match v {
                super::ast::V::N(n) => return *n == child,
                super::ast::V::L(l) => {
                    let mut j = l.len();
                    while j > 0 && l[j - 1].is_none() {
                        j -= 1;
                    }
                    return j > 0 && l[j - 1] == Some(child);
                }
                _ => {}
            }
        }
        false
    }

    pub fn print(&mut self, node: Option<Id>, mut no_line_terminator_after: bool, reset_token_context: bool, trailing_line_offset: u32) {
        let Some(node) = node else { return };
        self.inner_state = 0;
        let parent = self.current;
        self.current = Some(node);
        let mut old_token_context = 0;
        if reset_token_context {
            old_token_context = self.token_context;
            if old_token_context & TC_FOR_IN_OR_INIT_HEAD_ACCUMULATE != 0 {
                self.token_context = 0;
            } else {
                old_token_context = 0;
            }
        }
        let n = &self.ast.nodes[node];
        let parenthesized = n.extra.parenthesized;
        let mut should_print_parens = parent.map_or(false, |p| self.parent_needs_parens(node, p) || self.needs_parens(node, p));
        if !should_print_parens && parenthesized && n.leading.as_ref().map_or(false, |l| l.first().map_or(false, |c| c.block)) {
            let pty = self.ty(parent);
            match pty {
                "ExpressionStatement" | "VariableDeclarator" | "AssignmentExpression" | "ReturnStatement" => {}
                "CallExpression" | "OptionalCallExpression" | "NewExpression" if self.n(parent.unwrap(), "callee") != Some(node) => {}
                _ => should_print_parens = true,
            }
        }
        let mut indent_parenthesized = false;
        if !should_print_parens && self.no_line_terminator && n.leading.as_ref().map_or(false, |l| l.iter().any(comment_is_newline)) {
            should_print_parens = true;
            indent_parenthesized = true;
        }
        let mut old_after_node: Option<Option<Id>> = None;
        if !should_print_parens {
            if !no_line_terminator_after {
                no_line_terminator_after = parent.map_or(false, |p| self.no_line_terminator_after_node == Some(p) && self.is_last_child(p, node));
            }
            if no_line_terminator_after {
                if n.trailing.as_ref().map_or(false, |t| t.iter().any(comment_is_newline)) {
                    if is_expression(n.ty) {
                        should_print_parens = true;
                    }
                } else {
                    old_after_node = Some(self.no_line_terminator_after_node);
                    self.no_line_terminator_after_node = Some(node);
                }
            }
        }
        if should_print_parens {
            self.token_char(40);
            if indent_parenthesized {
                self.do_indent();
            }
            self.inner_state = 0;
            if !reset_token_context {
                old_token_context = self.token_context;
            }
            if old_token_context & TC_FOR_IN_OR_INIT_HEAD_ACCUMULATE != 0 {
                self.token_context = 0;
            }
            old_after_node = Some(self.no_line_terminator_after_node);
            self.no_line_terminator_after_node = None;
        }
        self.print_leading_comments(node, parent);
        self.print_method(node, parent);
        if should_print_parens {
            self.print_trailing_comments(node, parent, 0);
            if indent_parenthesized {
                self.dedent();
                self.newline(1);
            }
            self.token_char(41);
            self.no_line_terminator = no_line_terminator_after;
        } else if no_line_terminator_after && !self.no_line_terminator {
            self.no_line_terminator = true;
            self.print_trailing_comments(node, parent, 0);
        } else {
            self.print_trailing_comments(node, parent, trailing_line_offset);
        }
        if old_token_context != 0 {
            self.token_context = old_token_context;
        }
        self.current = parent;
        if let Some(o) = old_after_node {
            if o.is_some() {
                self.no_line_terminator_after_node = o;
            }
        }
        self.inner_state = 0;
    }

    fn print_join(&mut self, nodes: &[Option<Id>], statement: bool, indent: bool, separator: Option<fn(&mut Self, bool)>, trailing_separator: bool, reset_token_context: bool, trailing_line_offset: u32) {
        if nodes.is_empty() {
            return;
        }
        if indent {
            self.do_indent();
        }
        let len = nodes.len();
        for i in 0..len {
            let Some(node) = nodes[i] else { continue };
            if statement && i == 0 && self.buf.has_content() {
                self.newline(1);
            }
            self.print(Some(node), false, reset_token_context, trailing_line_offset);
            if let Some(sep) = separator {
                if i < len - 1 {
                    sep(self, false);
                } else if trailing_separator {
                    sep(self, true);
                }
            }
            if statement {
                if i + 1 == len {
                    self.newline(1);
                } else {
                    let last = self.last_comment_line;
                    if last > 0 {
                        let next_line = nodes[i + 1].and_then(|n| self.ast.nodes[n].loc).map_or(0, |l| l.start.line) as i64;
                        let offset = next_line - last as i64;
                        if offset >= 0 {
                            self.newline(if offset == 0 { 1 } else { offset as u32 });
                            continue;
                        }
                    }
                    self.newline(1);
                }
            }
        }
        if indent {
            self.dedent();
        }
    }

    fn print_sequence(&mut self, nodes: &[Option<Id>], indent: bool, trailing_line_offset: u32) {
        self.print_join(nodes, true, indent, None, false, false, trailing_line_offset);
    }

    fn print_list(&mut self, items: &[Option<Id>], statement: bool, indent: bool, separator: Option<fn(&mut Self, bool)>, reset_token_context: bool) {
        self.print_join(items, statement, indent, Some(separator.unwrap_or(comma_separator)), false, reset_token_context, 0);
    }

    fn print_and_indent_on_comments(&mut self, node: Option<Id>) {
        let indent = node.map_or(false, |n| self.ast.nodes[n].leading.as_ref().map_or(false, |l| !l.is_empty()));
        if indent {
            self.do_indent();
        }
        self.print(node, false, false, 0);
        if indent {
            self.dedent();
        }
    }

    fn print_block(&mut self, body: Option<Id>) {
        if self.ty(body) != "EmptyStatement" {
            self.space(false);
        }
        self.print(body, false, false, 0);
    }

    fn print_trailing_comments(&mut self, node: Id, parent: Option<Id>, line_offset: u32) {
        let n = &self.ast.nodes[node];
        let inner = n.inner.clone().unwrap_or_default();
        let trailing = n.trailing.clone().unwrap_or_default();
        if !inner.is_empty() {
            self.print_comments(2, &inner, node, parent, line_offset);
        }
        if !trailing.is_empty() {
            self.print_comments(2, &trailing, node, parent, line_offset);
        } else {
            self.last_comment_line = 0;
        }
    }

    fn print_leading_comments(&mut self, node: Id, parent: Option<Id>) {
        let comments = self.ast.nodes[node].leading.clone().unwrap_or_default();
        if comments.is_empty() {
            return;
        }
        self.print_comments(0, &comments, node, parent, 0);
    }

    fn maybe_print_inner_comments(&mut self) {
        let state = self.inner_state;
        match state & 3 {
            0 => self.inner_state = 1 | 4,
            1 => self.print_inner_comments((state & 4) > 0),
            _ => {}
        }
    }

    fn print_inner_comments(&mut self, indent: bool) {
        let Some(node) = self.current else { return };
        let comments = self.ast.nodes[node].inner.clone().unwrap_or_default();
        if comments.is_empty() {
            self.inner_state = 2;
            return;
        }
        let has_space = self.ends_with(32);
        if indent {
            self.do_indent();
        }
        match self.print_comments(1, &comments, node, None, 0) {
            2 => {
                self.inner_state = 2;
                if has_space {
                    self.space(false);
                }
            }
            1 => {
                if has_space {
                    self.space(false);
                }
            }
            _ => {}
        }
        if indent {
            self.dedent();
        }
    }

    fn no_indent_inner_comments_here(&mut self) {
        self.inner_state &= !4;
    }

    fn should_print_comment(&mut self, c: &Comment) -> u32 {
        if self.printed.contains(&cid(c)) {
            return 0;
        }
        if self.no_line_terminator && (has_newline(&c.value) || c.value.contains("*/")) {
            return 2;
        }
        self.printed.insert(cid(c));
        1
    }

    fn print_comment(&mut self, c: &Comment, skip_new_lines: u32) {
        let no_line_terminator = self.no_line_terminator;
        let is_block = c.block;
        let print_new_lines = is_block && skip_new_lines != 1 && !no_line_terminator;
        if print_new_lines && self.buf.has_content() && skip_new_lines != 2 {
            self.newline(1);
        }
        match self.buf.last_char(true) {
            47 => self.queue(32),
            91 | 123 | 40 => {}
            _ => self.space(false),
        }
        let val = if is_block {
            let mut val = format!("/*{}*/", c.value);
            if let Some(offset) = c.loc.map(|l| l.start.column).filter(|o| *o > 0) {
                let re = regress::Regex::new(&format!("\\n\\s{{1,{offset}}}")).unwrap();
                val = replace_all(&re, &val, "\n");
            }
            let mut indent_size = self.buf.current_column();
            if self.should_indent() > 0 {
                indent_size += self.indent;
            }
            let re = regress::Regex::new(r"\n(?!$)").unwrap();
            replace_all(&re, &val, &format!("\n{}", " ".repeat(indent_size as usize)))
        } else if !no_line_terminator {
            format!("//{}", c.value)
        } else {
            format!("/*{}*/", c.value)
        };
        self.append(&val, is_block);
        if !is_block && !no_line_terminator {
            self.raw_newline();
        }
        if print_new_lines && skip_new_lines != 3 {
            self.newline(1);
        }
    }

    fn print_comments(&mut self, ty: u32, comments: &[Comment], node: Id, parent: Option<Id>, line_offset: u32) -> u32 {
        let node_loc = self.ast.nodes[node].loc;
        let len = comments.len();
        let mut has_loc = node_loc.is_some();
        let node_start_line = node_loc.map_or(0, |l| l.start.line) as i64;
        let node_end_line = node_loc.map_or(0, |l| l.end.line) as i64;
        let mut last_line: i64 = 0;
        let mut leading_comment_newline: i64 = 0;
        let no_line_terminator = self.no_line_terminator;
        for i in 0..len {
            let c = &comments[i];
            let should = self.should_print_comment(c);
            if should == 2 {
                return if i == 0 { 0 } else { 1 };
            }
            if has_loc && c.loc.is_some() && should == 1 {
                let cl = c.loc.unwrap();
                let start_line = cl.start.line as i64;
                let end_line = cl.end.line as i64;
                if ty == 0 {
                    let mut offset = 0;
                    if i == 0 {
                        if self.buf.has_content() && (!c.block || start_line != end_line) {
                            offset = 1;
                            leading_comment_newline = 1;
                        }
                    } else {
                        offset = start_line - last_line;
                    }
                    last_line = end_line;
                    if offset > 0 && !no_line_terminator {
                        self.newline(offset as u32);
                    }
                    self.print_comment(c, 1);
                    if i + 1 == len {
                        let count = (node_start_line - last_line).max(leading_comment_newline);
                        if count > 0 && !no_line_terminator {
                            self.newline(count as u32);
                        }
                        last_line = node_start_line;
                    }
                } else if ty == 1 {
                    let offset = start_line - if i == 0 { node_start_line } else { last_line };
                    last_line = end_line;
                    if offset > 0 && !no_line_terminator {
                        self.newline(offset as u32);
                    }
                    self.print_comment(c, 1);
                    if i + 1 == len {
                        let count = 1.min(node_end_line - last_line);
                        if count > 0 && !no_line_terminator {
                            self.newline(count as u32);
                        }
                        last_line = node_end_line;
                    }
                } else {
                    let offset = start_line - if i == 0 { node_end_line - line_offset as i64 } else { last_line };
                    last_line = end_line;
                    if offset > 0 && !no_line_terminator {
                        self.newline(offset as u32);
                    }
                    self.print_comment(c, 1);
                }
            } else {
                has_loc = false;
                if should != 1 {
                    continue;
                }
                let nty = self.ast.ty(node);
                let pty = self.ty(parent);
                if len == 1 {
                    let single_line = match c.loc {
                        Some(l) => l.start.line == l.end.line,
                        None => !has_newline(&c.value),
                    };
                    let should_skip_newline = single_line && !is_statement(nty) && pty != "ClassBody" && pty != "TSInterfaceBody" && nty != "TSEnumMember";
                    if ty == 0 {
                        let fn_body = single_line && is_function(pty) && parent.map_or(false, |p| self.n(p, "body") == Some(node));
                        self.print_comment(c, if should_skip_newline && nty != "ObjectExpression" || fn_body { 1 } else { 0 });
                    } else if should_skip_newline && ty == 2 {
                        self.print_comment(c, 1);
                    } else {
                        self.print_comment(c, 0);
                    }
                } else if ty == 1 && !(nty == "ObjectExpression" && self.ast.list(node, "properties").len() > 1) && nty != "ClassBody" && nty != "TSInterfaceBody" {
                    self.print_comment(c, if i == 0 { 2 } else if i == len - 1 { 3 } else { 0 });
                } else {
                    self.print_comment(c, 0);
                }
            }
        }
        if ty == 2 && has_loc && last_line != 0 {
            self.last_comment_line = last_line as u32;
        }
        2
    }

    // --- Parentheses (node/index.js, node/parentheses.js) ---

    fn parent_needs_parens(&self, node: Id, parent: Id) -> bool {
        if self.ast.ty(parent) == "NewExpression" && self.n(parent, "callee") == Some(node) {
            fn has_call(a: &Ast, n: Id) -> bool {
                match a.ty(n) {
                    "CallExpression" => true,
                    "MemberExpression" => a.get(n, "object").map_or(false, |o| has_call(a, o)),
                    _ => false,
                }
            }
            return has_call(self.ast, node);
        }
        false
    }

    fn has_postfix_part(&self, node: Id, parent: Id) -> bool {
        match self.ast.ty(parent) {
            "MemberExpression" | "OptionalMemberExpression" => self.n(parent, "object") == Some(node),
            "CallExpression" | "OptionalCallExpression" | "NewExpression" => self.n(parent, "callee") == Some(node),
            "TaggedTemplateExpression" => self.n(parent, "tag") == Some(node),
            "TSNonNullExpression" => true,
            _ => false,
        }
    }

    fn is_class_extends(&self, node: Id, parent: Id) -> bool {
        matches!(self.ast.ty(parent), "ClassDeclaration" | "ClassExpression") && self.n(parent, "superClass") == Some(node)
    }

    fn binary_like(&self, node: Id, parent: Id, node_type: u32) -> bool {
        if self.is_class_extends(node, parent) {
            return true;
        }
        let pty = self.ast.ty(parent);
        if self.has_postfix_part(node, parent) || matches!(pty, "UnaryExpression" | "SpreadElement" | "AwaitExpression") {
            return true;
        }
        let parent_pos = match pty {
            "BinaryExpression" | "LogicalExpression" => self.ast.str(parent, "operator").and_then(precedence),
            "TSAsExpression" | "TSSatisfiesExpression" => Some(7),
            _ => None,
        };
        if let Some(pp) = parent_pos {
            let np = if node_type == 2 { 7 } else { self.ast.str(node, "operator").and_then(precedence).unwrap_or(0) };
            if pp > np {
                return true;
            }
            if pp == np && pty == "BinaryExpression" && (if np == 11 { self.n(parent, "left") == Some(node) } else { self.n(parent, "right") == Some(node) }) {
                return true;
            }
            if node_type == 1 && pty == "LogicalExpression" && (np == 1 && pp != 1 || pp == 1 && np != 1) {
                return true;
            }
        }
        false
    }

    fn unary_like(&self, node: Id, parent: Id) -> bool {
        self.has_postfix_part(node, parent) || self.ast.ty(parent) == "BinaryExpression" && self.ast.str(parent, "operator") == Some("**") && self.n(parent, "left") == Some(node) || self.is_class_extends(node, parent)
    }

    fn conditional_parens(&self, node: Id, parent: Id) -> bool {
        match self.ast.ty(parent) {
            "UnaryExpression" | "SpreadElement" | "BinaryExpression" | "LogicalExpression" | "AwaitExpression" => return true,
            "ConditionalExpression" if self.n(parent, "test") == Some(node) => return true,
            "TSAsExpression" | "TSSatisfiesExpression" | "TSTypeAssertion" => return true,
            _ => {}
        }
        self.unary_like(node, parent)
    }

    fn needs_parens(&self, node: Id, parent: Id) -> bool {
        let tc = self.token_context;
        let pty = self.ast.ty(parent);
        match self.ast.ty(node) {
            "UpdateExpression" => self.has_postfix_part(node, parent) || self.is_class_extends(node, parent),
            "ObjectExpression" => tc & (TC_EXPRESSION_STATEMENT | TC_ARROW_BODY) != 0,
            "BinaryExpression" => self.binary_like(node, parent, 0) || (tc & TC_FOR_IN_OR_INIT_HEAD_ACCUMULATE != 0 && self.ast.str(node, "operator") == Some("in")),
            "LogicalExpression" => self.binary_like(node, parent, 1),
            "TSAsExpression" | "TSSatisfiesExpression" => {
                (matches!(pty, "AssignmentExpression" | "AssignmentPattern") && self.n(parent, "left") == Some(node)) || (pty == "BinaryExpression" && matches!(self.ast.str(parent, "operator"), Some("|") | Some("&")) && self.n(parent, "left") == Some(node))
            }
            "SequenceExpression" => {
                if matches!(pty, "SequenceExpression" | "ParenthesizedExpression" | "TemplateLiteral") || (matches!(pty, "MemberExpression" | "OptionalMemberExpression") && self.n(parent, "property") == Some(node)) {
                    return false;
                }
                if pty == "ClassDeclaration" {
                    return true;
                }
                if pty == "ForOfStatement" {
                    return self.n(parent, "right") == Some(node);
                }
                if pty == "ExportDefaultDeclaration" {
                    return true;
                }
                !is_statement(pty)
            }
            "YieldExpression" | "AwaitExpression" => {
                matches!(pty, "BinaryExpression" | "LogicalExpression" | "UnaryExpression" | "SpreadElement")
                    || self.has_postfix_part(node, parent)
                    || (pty == "AwaitExpression" && self.ast.ty(node) == "YieldExpression")
                    || (pty == "ConditionalExpression" && self.n(parent, "test") == Some(node))
                    || self.is_class_extends(node, parent)
                    || matches!(pty, "TSAsExpression" | "TSSatisfiesExpression" | "TSTypeAssertion")
            }
            "ClassExpression" | "FunctionExpression" => tc & (TC_EXPRESSION_STATEMENT | TC_EXPORT_DEFAULT) != 0,
            "UnaryExpression" | "SpreadElement" | "TSTypeAssertion" => self.unary_like(node, parent),
            "ConditionalExpression" | "ArrowFunctionExpression" => self.conditional_parens(node, parent),
            "OptionalMemberExpression" | "OptionalCallExpression" => match pty {
                "CallExpression" => self.n(parent, "callee") == Some(node),
                "MemberExpression" => self.n(parent, "object") == Some(node),
                _ => false,
            },
            "AssignmentExpression" => {
                if tc & (TC_EXPRESSION_STATEMENT | TC_ARROW_BODY) != 0 && self.ty(self.n(node, "left")) == "ObjectPattern" {
                    return true;
                }
                self.conditional_parens(node, parent)
            }
            "Identifier" => {
                let n = &self.ast.nodes[node];
                if pty == "AssignmentExpression" && n.extra.parenthesized && self.n(parent, "left") == Some(node) {
                    let right = self.n(parent, "right");
                    if matches!(self.ty(right), "FunctionExpression" | "ClassExpression") && right.and_then(|r| self.n(r, "id")).is_none() {
                        return true;
                    }
                }
                let name = self.ast.str(node, "name").unwrap_or("");
                if tc & TC_FOR_OF_HEAD != 0 || (matches!(pty, "MemberExpression" | "OptionalMemberExpression") && tc & (TC_EXPRESSION_STATEMENT | TC_FOR_INIT_HEAD | TC_FOR_IN_HEAD) != 0) {
                    if name == "let" {
                        let followed_by_bracket = matches!(pty, "MemberExpression" | "OptionalMemberExpression") && self.n(parent, "object") == Some(node) && self.ast.flag(parent, "computed") && (pty == "MemberExpression" || !self.ast.flag(parent, "optional"));
                        if followed_by_bracket && tc & (TC_EXPRESSION_STATEMENT | TC_FOR_INIT_HEAD | TC_FOR_IN_HEAD) != 0 {
                            return true;
                        }
                        return tc & TC_FOR_OF_HEAD != 0;
                    }
                }
                pty == "ForOfStatement" && self.n(parent, "left") == Some(node) && name == "async" && !self.ast.flag(parent, "await")
            }
            _ => false,
        }
    }

    // --- Node printers (generators/*.js) ---

    fn print_method(&mut self, node: Id, parent: Option<Id>) {
        let a = self.ast;
        let ty = a.ty(node);
        match ty {
            "Program" => {
                self.print_inner_comments(false);
                let directives = a.list(node, "directives");
                if !directives.is_empty() {
                    let newline = if a.list(node, "body").is_empty() { 1 } else { 2 };
                    self.print_sequence(&directives, false, newline);
                    let last = directives.last().copied().flatten().unwrap();
                    if a.nodes[last].trailing.as_ref().map_or(true, |t| t.is_empty()) {
                        self.newline(newline);
                    }
                }
                self.print_sequence(&a.list(node, "body"), false, 0);
            }
            "BlockStatement" => {
                self.token_char(123);
                let old = self.enter_delimited();
                let directives = a.list(node, "directives");
                if !directives.is_empty() {
                    let newline = if a.list(node, "body").is_empty() { 1 } else { 2 };
                    self.print_sequence(&directives, true, newline);
                    let last = directives.last().copied().flatten().unwrap();
                    if a.nodes[last].trailing.as_ref().map_or(true, |t| t.is_empty()) {
                        self.newline(newline);
                    }
                }
                self.print_sequence(&a.list(node, "body"), true, 0);
                self.no_line_terminator_after_node = old;
                self.right_brace(node);
            }
            "Directive" => {
                self.print(self.n(node, "value"), false, false, 0);
                self.semicolon(false);
            }
            "DirectiveLiteral" => {
                let raw = a.nodes[node].extra.raw.clone();
                match raw {
                    Some(r) => self.token(&r, false, false),
                    None => {
                        let v = a.str(node, "value").unwrap_or("");
                        if !v.contains('"') {
                            self.token(&format!("\"{v}\""), false, false);
                        } else {
                            self.token(&format!("'{v}'"), false, false);
                        }
                    }
                }
            }
            "TemplateLiteral" => {
                let quasis = a.nodes(node, "quasis");
                let exprs = a.list(node, "expressions");
                let mut part = String::from("`");
                for i in 0..quasis.len().saturating_sub(1) {
                    part.push_str(a.str(quasis[i], "raw").unwrap_or(""));
                    self.token(&format!("{part}${{"), true, false);
                    self.print(exprs.get(i).copied().flatten(), false, false, 0);
                    part = "}".into();
                }
                if let Some(last) = quasis.last() {
                    part.push_str(a.str(*last, "raw").unwrap_or(""));
                }
                self.token(&format!("{part}`"), true, false);
            }
            "TaggedTemplateExpression" => {
                self.print(self.n(node, "tag"), false, false, 0);
                self.print(self.n(node, "quasi"), false, false, 0);
            }
            "Identifier" => {
                let name = a.str(node, "name").unwrap_or("").to_string();
                self.word(&name, false);
            }
            "RestElement" => {
                self.token("...", false, false);
                self.print(self.n(node, "argument"), false, false, 0);
            }
            "SpreadElement" => {
                self.token("...", false, false);
                self.print(self.n(node, "argument"), false, false, 0);
            }
            "ObjectExpression" | "ObjectPattern" => {
                let props = a.list(node, "properties");
                self.token_char(123);
                if !props.is_empty() {
                    let old = self.enter_delimited();
                    self.space(false);
                    self.print_list(&props, true, true, None, true);
                    self.space(false);
                    self.no_line_terminator_after_node = old;
                }
                self.right_brace(node);
            }
            "ObjectMethod" => {
                self.method_head(node);
                self.space(false);
                self.print(self.n(node, "body"), false, false, 0);
            }
            "ObjectProperty" => {
                let key = self.n(node, "key");
                let value = self.n(node, "value");
                if a.flag(node, "computed") {
                    self.token_char(91);
                    self.print(key, false, false, 0);
                    self.token_char(93);
                } else {
                    if self.ty(value) == "AssignmentPattern" && self.ty(key) == "Identifier" {
                        let left = value.and_then(|v| self.n(v, "left"));
                        if left.is_some() && a.str(key.unwrap(), "name") == a.str(left.unwrap(), "name") {
                            self.print(value, false, false, 0);
                            return;
                        }
                    }
                    self.print(key, false, false, 0);
                    if a.flag(node, "shorthand") && self.ty(key) == "Identifier" && self.ty(value) == "Identifier" && a.str(key.unwrap(), "name") == a.str(value.unwrap(), "name") {
                        return;
                    }
                }
                self.token_char(58);
                self.space(false);
                self.print(value, false, false, 0);
            }
            "ArrayExpression" | "ArrayPattern" => {
                let elems = a.list(node, "elements");
                let len = elems.len();
                self.token_char(91);
                let old = self.enter_delimited();
                for (i, elem) in elems.iter().enumerate() {
                    if let Some(e) = elem {
                        if i > 0 {
                            self.space(false);
                        }
                        self.print(Some(*e), false, true, 0);
                        if i < len - 1 {
                            self.token_char(44);
                        }
                    } else {
                        self.token_char(44);
                    }
                }
                self.no_line_terminator_after_node = old;
                self.token_char(93);
            }
            "RegExpLiteral" => {
                let s = format!("/{}/{}", a.str(node, "pattern").unwrap_or(""), a.str(node, "flags").unwrap_or(""));
                self.word(&s, false);
            }
            "BooleanLiteral" => {
                let v = a.flag(node, "value");
                self.word(if v { "true" } else { "false" }, false);
            }
            "NullLiteral" => self.word("null", false),
            "NumericLiteral" => {
                let value = a.num(node, "value").unwrap_or(0.0);
                match a.nodes[node].extra.raw.clone() {
                    Some(raw) => self.number(&raw, value),
                    None => self.number(&crate::json::js_number_to_string(value), value),
                }
            }
            "StringLiteral" => match a.nodes[node].extra.raw.clone() {
                Some(raw) => self.token(&raw, false, false),
                None => {
                    let s = jsesc(a.str(node, "value").unwrap_or(""));
                    self.token(&s, false, false);
                }
            },
            "BigIntLiteral" => match a.nodes[node].extra.raw.clone() {
                Some(raw) => self.word(&raw, false),
                None => {
                    let s = format!("{}n", a.str(node, "value").unwrap_or(""));
                    self.word(&s, false);
                }
            },
            "UnaryExpression" => {
                let op = a.str(node, "operator").unwrap_or("").to_string();
                if op.as_bytes().first().map_or(false, |c| c.is_ascii_lowercase()) {
                    self.word(&op, false);
                    self.space(false);
                } else {
                    self.token_char(op.as_bytes()[0] as i32);
                }
                self.print(self.n(node, "argument"), false, false, 0);
            }
            "UpdateExpression" => {
                let op = a.str(node, "operator").unwrap_or("").to_string();
                if a.flag(node, "prefix") {
                    self.token(&op, false, true);
                    self.print(self.n(node, "argument"), false, false, 0);
                } else {
                    self.print(self.n(node, "argument"), true, false, 0);
                    self.token(&op, false, true);
                }
            }
            "ConditionalExpression" => {
                self.print(self.n(node, "test"), false, false, 0);
                self.space(false);
                self.token_char(63);
                self.space(false);
                self.print(self.n(node, "consequent"), false, false, 0);
                self.space(false);
                self.token_char(58);
                self.space(false);
                self.print(self.n(node, "alternate"), false, false, 0);
            }
            "NewExpression" => {
                self.word("new", false);
                self.space(false);
                self.print(self.n(node, "callee"), false, false, 0);
                self.token_char(40);
                let old = self.enter_delimited();
                self.print_list(&a.list(node, "arguments"), false, false, None, true);
                self.no_line_terminator_after_node = old;
                self.right_parens(node);
            }
            "SequenceExpression" => self.print_list(&a.list(node, "expressions"), false, false, None, false),
            "ThisExpression" => self.word("this", false),
            "Super" => self.word("super", false),
            "Import" => self.word("import", false),
            "OptionalMemberExpression" | "MemberExpression" => {
                self.print(self.n(node, "object"), false, false, 0);
                let property = self.n(node, "property");
                let mut computed = a.flag(node, "computed");
                if self.ty(property) == "NumericLiteral" {
                    computed = true;
                }
                let optional = ty == "OptionalMemberExpression" && a.flag(node, "optional");
                if optional {
                    self.token("?.", false, false);
                }
                if computed {
                    let old = self.enter_delimited();
                    self.token_char(91);
                    self.print(property, false, true, 0);
                    self.token_char(93);
                    self.no_line_terminator_after_node = old;
                } else {
                    if !optional {
                        self.token_char(46);
                    }
                    self.print(property, false, false, 0);
                }
            }
            "OptionalCallExpression" => {
                self.print(self.n(node, "callee"), false, false, 0);
                if a.flag(node, "optional") {
                    self.token("?.", false, false);
                }
                self.token_char(40);
                let old = self.enter_delimited();
                self.print_list(&a.list(node, "arguments"), false, false, None, true);
                self.no_line_terminator_after_node = old;
                self.right_parens(node);
            }
            "CallExpression" => {
                self.print(self.n(node, "callee"), false, false, 0);
                self.token_char(40);
                let old = self.enter_delimited();
                self.print_list(&a.list(node, "arguments"), false, false, None, true);
                self.no_line_terminator_after_node = old;
                self.right_parens(node);
            }
            "AwaitExpression" => {
                self.word("await", false);
                self.space(false);
                self.print(self.n(node, "argument"), false, false, 0);
            }
            "YieldExpression" => {
                let arg = self.n(node, "argument");
                if a.flag(node, "delegate") {
                    self.word("yield", true);
                    self.token_char(42);
                    if arg.is_some() {
                        self.space(false);
                        self.print(arg, false, false, 0);
                    }
                } else if arg.is_some() {
                    self.word("yield", true);
                    self.space(false);
                    self.print(arg, false, false, 0);
                } else {
                    self.word("yield", false);
                }
            }
            "EmptyStatement" => self.semicolon(true),
            "ExpressionStatement" => {
                self.token_context |= TC_EXPRESSION_STATEMENT;
                self.print(self.n(node, "expression"), false, false, 0);
                self.semicolon(false);
            }
            "AssignmentPattern" => {
                self.print(self.n(node, "left"), false, false, 0);
                self.space(false);
                self.token_char(61);
                self.space(false);
                self.print(self.n(node, "right"), false, false, 0);
            }
            "AssignmentExpression" => {
                self.print(self.n(node, "left"), false, false, 0);
                self.space(false);
                let op = a.str(node, "operator").unwrap_or("").to_string();
                self.token(&op, false, true);
                self.space(false);
                self.print(self.n(node, "right"), false, false, 0);
            }
            "BinaryExpression" | "LogicalExpression" => {
                self.print(self.n(node, "left"), false, false, 0);
                self.space(false);
                let op = a.str(node, "operator").unwrap_or("").to_string();
                if op.starts_with('i') {
                    self.word(&op, false);
                } else {
                    self.token(&op, false, true);
                    self.buf.last = *op.as_bytes().last().unwrap() as i32;
                }
                self.space(false);
                self.print(self.n(node, "right"), false, false, 0);
            }
            "MetaProperty" => {
                self.print(self.n(node, "meta"), false, false, 0);
                self.token_char(46);
                self.print(self.n(node, "property"), false, false, 0);
            }
            "PrivateName" => {
                self.token_char(35);
                self.print(self.n(node, "id"), false, false, 0);
            }
            // Statements.
            "WithStatement" => {
                self.word("with", false);
                self.space(false);
                self.token_char(40);
                self.print(self.n(node, "object"), false, false, 0);
                self.token_char(41);
                self.print_block(self.n(node, "body"));
            }
            "IfStatement" => {
                self.word("if", false);
                self.space(false);
                self.token_char(40);
                self.print(self.n(node, "test"), false, false, 0);
                self.token_char(41);
                self.space(false);
                let consequent = self.n(node, "consequent");
                let alternate = self.n(node, "alternate");
                let needs_block = alternate.is_some() && consequent.map_or(false, |c| self.ast.ty(self.last_statement(c)) == "IfStatement");
                if needs_block {
                    self.token_char(123);
                    self.newline(1);
                    self.do_indent();
                }
                self.print_and_indent_on_comments(consequent);
                if needs_block {
                    self.dedent();
                    self.newline(1);
                    self.token_char(125);
                }
                if alternate.is_some() {
                    if self.ends_with(125) {
                        self.space(false);
                    }
                    self.word("else", false);
                    self.space(false);
                    self.print_and_indent_on_comments(alternate);
                }
            }
            "ForStatement" => {
                self.word("for", false);
                self.space(false);
                self.token_char(40);
                self.token_context |= TC_FOR_INIT_HEAD | TC_FOR_IN_OR_INIT_HEAD_ACCUMULATE;
                self.print(self.n(node, "init"), false, false, 0);
                self.token_context = 0;
                self.token_char(59);
                if let Some(t) = self.n(node, "test") {
                    self.space(false);
                    self.print(Some(t), false, false, 0);
                }
                self.token_char(59);
                if let Some(u) = self.n(node, "update") {
                    self.space(false);
                    self.print(Some(u), false, false, 0);
                }
                self.token_char(41);
                self.print_block(self.n(node, "body"));
            }
            "WhileStatement" => {
                self.word("while", false);
                self.space(false);
                self.token_char(40);
                self.print(self.n(node, "test"), false, false, 0);
                self.token_char(41);
                self.print_block(self.n(node, "body"));
            }
            "ForInStatement" => {
                self.word("for", false);
                self.space(false);
                self.no_indent_inner_comments_here();
                self.token_char(40);
                self.token_context |= TC_FOR_IN_HEAD | TC_FOR_IN_OR_INIT_HEAD_ACCUMULATE;
                self.print(self.n(node, "left"), false, false, 0);
                self.token_context = 0;
                self.space(false);
                self.word("in", false);
                self.space(false);
                self.print(self.n(node, "right"), false, false, 0);
                self.token_char(41);
                self.print_block(self.n(node, "body"));
            }
            "ForOfStatement" => {
                self.word("for", false);
                self.space(false);
                if a.flag(node, "await") {
                    self.word("await", false);
                    self.space(false);
                }
                self.no_indent_inner_comments_here();
                self.token_char(40);
                self.token_context |= TC_FOR_OF_HEAD;
                self.print(self.n(node, "left"), false, false, 0);
                self.space(false);
                self.word("of", false);
                self.space(false);
                self.print(self.n(node, "right"), false, false, 0);
                self.token_char(41);
                self.print_block(self.n(node, "body"));
            }
            "DoWhileStatement" => {
                self.word("do", false);
                self.space(false);
                self.print(self.n(node, "body"), false, false, 0);
                self.space(false);
                self.word("while", false);
                self.space(false);
                self.token_char(40);
                self.print(self.n(node, "test"), false, false, 0);
                self.token_char(41);
                self.semicolon(false);
            }
            "BreakStatement" | "ContinueStatement" | "ReturnStatement" | "ThrowStatement" => {
                let (w, key) = match ty {
                    "BreakStatement" => ("break", "label"),
                    "ContinueStatement" => ("continue", "label"),
                    "ReturnStatement" => ("return", "argument"),
                    _ => ("throw", "argument"),
                };
                self.word(w, false);
                if let Some(arg) = self.n(node, key) {
                    self.space(false);
                    self.print_terminatorless(Some(arg));
                }
                self.semicolon(false);
            }
            "LabeledStatement" => {
                self.print(self.n(node, "label"), false, false, 0);
                self.token_char(58);
                self.space(false);
                self.print(self.n(node, "body"), false, false, 0);
            }
            "TryStatement" => {
                self.word("try", false);
                self.space(false);
                self.print(self.n(node, "block"), false, false, 0);
                self.space(false);
                self.print(self.n(node, "handler"), false, false, 0);
                if let Some(f) = self.n(node, "finalizer") {
                    self.space(false);
                    self.word("finally", false);
                    self.space(false);
                    self.print(Some(f), false, false, 0);
                }
            }
            "CatchClause" => {
                self.word("catch", false);
                self.space(false);
                if let Some(p) = self.n(node, "param") {
                    self.token_char(40);
                    self.print(Some(p), false, false, 0);
                    self.token_char(41);
                    self.space(false);
                }
                self.print(self.n(node, "body"), false, false, 0);
            }
            "SwitchStatement" => {
                self.word("switch", false);
                self.space(false);
                self.token_char(40);
                self.print(self.n(node, "discriminant"), false, false, 0);
                self.token_char(41);
                self.space(false);
                self.token_char(123);
                self.print_sequence(&a.list(node, "cases"), true, 0);
                self.right_brace(node);
            }
            "SwitchCase" => {
                if let Some(t) = self.n(node, "test") {
                    self.word("case", false);
                    self.space(false);
                    self.print(Some(t), false, false, 0);
                    self.token_char(58);
                } else {
                    self.word("default", false);
                    self.token_char(58);
                }
                let cons = a.list(node, "consequent");
                if !cons.is_empty() {
                    self.newline(1);
                    self.print_sequence(&cons, true, 0);
                }
            }
            "DebuggerStatement" => {
                self.word("debugger", false);
                self.semicolon(false);
            }
            "VariableDeclaration" => {
                let kind = a.str(node, "kind").unwrap_or("var").to_string();
                match kind.as_str() {
                    "await using" => {
                        self.word("await", false);
                        self.space(false);
                        self.word("using", true);
                    }
                    "using" => self.word("using", true),
                    k => self.word(k, false),
                }
                self.space(false);
                let decls = a.list(node, "declarations");
                let pty = self.ty(parent);
                let is_for = matches!(pty, "ForInStatement" | "ForStatement" | "ForOfStatement");
                let has_inits = !is_for && decls.iter().flatten().any(|d| self.n(*d, "init").is_some());
                self.print_list(&decls, false, decls.len() > 1, if has_inits { Some(comma_separator_with_newline) } else { None }, false);
                if let Some(p) = parent {
                    match pty {
                        "ForStatement" if self.n(p, "init") == Some(node) => return,
                        "ForInStatement" | "ForOfStatement" if self.n(p, "left") == Some(node) => return,
                        _ => {}
                    }
                }
                self.semicolon(false);
            }
            "VariableDeclarator" => {
                self.print(self.n(node, "id"), false, false, 0);
                if let Some(init) = self.n(node, "init") {
                    self.space(false);
                    self.token_char(61);
                    self.space(false);
                    self.print(Some(init), false, false, 0);
                }
            }
            // Functions.
            "FunctionExpression" | "FunctionDeclaration" => {
                if a.flag(node, "async") {
                    self.word("async", false);
                    self.inner_state = 0;
                    self.space(false);
                }
                self.word("function", false);
                if a.flag(node, "generator") {
                    self.inner_state = 0;
                    self.token_char(42);
                }
                self.space(false);
                if let Some(id) = self.n(node, "id") {
                    self.print(Some(id), false, false, 0);
                }
                self.params(node, false);
                self.space(false);
                self.print(self.n(node, "body"), false, false, 0);
            }
            "ArrowFunctionExpression" => {
                if a.flag(node, "async") {
                    self.word("async", true);
                    self.space(false);
                }
                if self.should_print_arrow_params_parens(node) {
                    self.params(node, true);
                } else {
                    self.print(a.list(node, "params").first().copied().flatten(), true, false, 0);
                }
                self.space(false);
                self.print_inner_comments(true);
                self.token("=>", false, false);
                self.space(false);
                self.token_context |= TC_ARROW_BODY;
                self.print(self.n(node, "body"), false, false, 0);
            }
            // Modules.
            "ImportSpecifier" => {
                let imported = self.n(node, "imported");
                let local = self.n(node, "local");
                self.print(imported, false, false, 0);
                if let (Some(l), Some(i)) = (local, imported) {
                    if a.str(l, "name") != a.str(i, "name") {
                        self.space(false);
                        self.word("as", false);
                        self.space(false);
                        self.print(Some(l), false, false, 0);
                    }
                }
            }
            "ImportDefaultSpecifier" | "ImportNamespaceSpecifier" if ty == "ImportDefaultSpecifier" => self.print(self.n(node, "local"), false, false, 0),
            "ImportNamespaceSpecifier" => {
                self.token_char(42);
                self.space(false);
                self.word("as", false);
                self.space(false);
                self.print(self.n(node, "local"), false, false, 0);
            }
            "ExportSpecifier" => {
                let local = self.n(node, "local");
                let exported = self.n(node, "exported");
                self.print(local, false, false, 0);
                if let (Some(l), Some(e)) = (local, exported) {
                    if a.str(l, "name").or(a.str(l, "value")) != a.str(e, "name").or(a.str(e, "value")) || a.ty(l) != a.ty(e) {
                        self.space(false);
                        self.word("as", false);
                        self.space(false);
                        self.print(Some(e), false, false, 0);
                    }
                }
            }
            "ExportNamespaceSpecifier" => {
                self.token_char(42);
                self.space(false);
                self.word("as", false);
                self.space(false);
                self.print(self.n(node, "exported"), false, false, 0);
            }
            "ExportAllDeclaration" => {
                self.word("export", false);
                self.space(false);
                self.token_char(42);
                self.space(false);
                self.word("from", false);
                self.space(false);
                self.print(self.n(node, "source"), false, false, 0);
                self.semicolon(false);
            }
            "ExportNamedDeclaration" => {
                self.word("export", false);
                self.space(false);
                if let Some(d) = self.n(node, "declaration") {
                    self.print(Some(d), false, false, 0);
                    if !is_statement(a.ty(d)) {
                        self.semicolon(false);
                    }
                } else {
                    let mut specifiers = a.list(node, "specifiers");
                    let mut has_special = false;
                    while let Some(Some(first)) = specifiers.first().copied() {
                        if matches!(a.ty(first), "ExportDefaultSpecifier" | "ExportNamespaceSpecifier") {
                            has_special = true;
                            specifiers.remove(0);
                            self.print(Some(first), false, false, 0);
                            if !specifiers.is_empty() {
                                self.token_char(44);
                                self.space(false);
                            }
                        } else {
                            break;
                        }
                    }
                    if !specifiers.is_empty() || !has_special {
                        self.token_char(123);
                        if !specifiers.is_empty() {
                            self.space(false);
                            self.print_list(&specifiers, false, false, None, false);
                            self.space(false);
                        }
                        self.token_char(125);
                    }
                    if let Some(src) = self.n(node, "source") {
                        self.space(false);
                        self.word("from", false);
                        self.space(false);
                        self.print(Some(src), false, false, 0);
                    }
                    self.semicolon(false);
                }
            }
            "ExportDefaultDeclaration" => {
                self.word("export", false);
                self.no_indent_inner_comments_here();
                self.space(false);
                self.word("default", false);
                self.space(false);
                self.token_context |= TC_EXPORT_DEFAULT;
                let d = self.n(node, "declaration");
                self.print(d, false, false, 0);
                if !is_statement(self.ty(d)) {
                    self.semicolon(false);
                }
            }
            "ImportDeclaration" => {
                self.word("import", false);
                self.space(false);
                if let Some(phase) = a.str(node, "phase").filter(|p| !p.is_empty()) {
                    let phase = phase.to_string();
                    self.no_indent_inner_comments_here();
                    self.word(&phase, false);
                    self.space(false);
                }
                let mut specifiers = a.list(node, "specifiers");
                let has_specifiers = !specifiers.is_empty();
                while has_specifiers {
                    let Some(Some(first)) = specifiers.first().copied() else { break };
                    if matches!(a.ty(first), "ImportDefaultSpecifier" | "ImportNamespaceSpecifier") {
                        specifiers.remove(0);
                        self.print(Some(first), false, false, 0);
                        if !specifiers.is_empty() {
                            self.token_char(44);
                            self.space(false);
                        }
                    } else {
                        break;
                    }
                }
                if !specifiers.is_empty() {
                    self.token_char(123);
                    self.space(false);
                    self.print_list(&specifiers, false, false, None, false);
                    self.space(false);
                    self.token_char(125);
                }
                if has_specifiers {
                    self.space(false);
                    self.word("from", false);
                    self.space(false);
                }
                self.print(self.n(node, "source"), false, false, 0);
                self.semicolon(false);
            }
            // Classes.
            "ClassDeclaration" | "ClassExpression" => {
                self.word("class", false);
                if let Some(id) = self.n(node, "id") {
                    self.space(false);
                    self.print(Some(id), false, false, 0);
                }
                if let Some(sup) = self.n(node, "superClass") {
                    self.space(false);
                    self.word("extends", false);
                    self.space(false);
                    self.print(Some(sup), false, false, 0);
                }
                self.space(false);
                self.print(self.n(node, "body"), false, false, 0);
            }
            "ClassBody" => {
                self.token_char(123);
                let body = a.list(node, "body");
                if body.is_empty() {
                    self.token_char(125);
                } else {
                    let old = self.enter_delimited();
                    self.print_join(&body, true, true, None, true, true, 0);
                    self.no_line_terminator_after_node = old;
                    if !self.ends_with(10) {
                        self.newline(1);
                    }
                    self.right_brace(node);
                }
            }
            "ClassProperty" | "ClassPrivateProperty" | "ClassAccessorProperty" => {
                if a.flag(node, "static") {
                    self.word("static", false);
                    self.space(false);
                }
                if ty == "ClassAccessorProperty" {
                    self.word("accessor", true);
                    self.space(false);
                }
                if a.flag(node, "computed") {
                    self.token_char(91);
                    self.print(self.n(node, "key"), false, false, 0);
                    self.token_char(93);
                } else {
                    self.print(self.n(node, "key"), false, false, 0);
                }
                if let Some(v) = self.n(node, "value") {
                    self.space(false);
                    self.token_char(61);
                    self.space(false);
                    self.print(Some(v), false, false, 0);
                }
                self.semicolon(false);
            }
            "ClassMethod" | "ClassPrivateMethod" => {
                if a.flag(node, "static") {
                    self.word("static", false);
                    self.space(false);
                }
                self.method_head(node);
                self.space(false);
                self.print(self.n(node, "body"), false, false, 0);
            }
            "StaticBlock" => {
                self.word("static", false);
                self.space(false);
                self.token_char(123);
                let body = a.list(node, "body");
                if body.is_empty() {
                    self.token_char(125);
                } else {
                    self.newline(1);
                    self.print_sequence(&body, true, 0);
                    self.right_brace(node);
                }
            }
            other => {
                // A node the transforms leave no JavaScript printer for.
                self.word(&format!("/* unprintable {other} */"), false);
            }
        }
    }

    fn last_statement(&self, statement: Id) -> Id {
        match self.n(statement, "body") {
            Some(b) if is_statement(self.ast.ty(b)) => self.last_statement(b),
            _ => statement,
        }
    }

    fn params(&mut self, node: Id, no_line_terminator: bool) {
        self.token_char(40);
        let old = self.enter_delimited();
        let params = self.ast.list(node, "params");
        let len = params.len();
        for (i, p) in params.iter().enumerate() {
            self.print(*p, false, true, 0);
            if i < len - 1 {
                self.token_char(44);
                self.space(false);
            }
        }
        self.token_char(41);
        self.no_line_terminator_after_node = old;
        self.no_line_terminator = no_line_terminator;
    }

    fn method_head(&mut self, node: Id) {
        let a = self.ast;
        let kind = a.str(node, "kind").unwrap_or("method");
        if kind == "get" || kind == "set" {
            self.word(kind, false);
            self.space(false);
        }
        if a.flag(node, "async") {
            self.word("async", true);
            self.space(false);
        }
        if (kind == "method" || kind == "init") && a.flag(node, "generator") {
            self.token_char(42);
        }
        let key = self.n(node, "key");
        if a.flag(node, "computed") {
            self.token_char(91);
            self.print(key, false, false, 0);
            self.token_char(93);
        } else {
            self.print(key, false, false, 0);
        }
        self.params(node, false);
    }

    fn should_print_arrow_params_parens(&self, node: Id) -> bool {
        let params = self.ast.list(node, "params");
        if params.len() != 1 {
            return true;
        }
        let Some(first) = params[0] else { return true };
        let n = &self.ast.nodes[first];
        n.ty != "Identifier" || n.leading.as_ref().map_or(false, |l| !l.is_empty()) || n.trailing.as_ref().map_or(false, |t| !t.is_empty())
    }
}

fn comma_separator(p: &mut Printer, last: bool) {
    p.token_char(44);
    if !last {
        p.space(false);
    }
}

fn comma_separator_with_newline(p: &mut Printer, _last: bool) {
    p.token_char(44);
    p.newline(1);
}

fn replace_all(re: &regress::Regex, s: &str, with: &str) -> String {
    let mut out = String::new();
    let mut last = 0;
    for m in re.find_iter(s) {
        out.push_str(&s[last..m.start()]);
        out.push_str(with);
        last = m.end();
    }
    out.push_str(&s[last..]);
    out
}
