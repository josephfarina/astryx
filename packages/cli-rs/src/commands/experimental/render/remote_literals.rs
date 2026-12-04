//! The https image addresses a page's own files name in code, which the
//! first paint may not show (`noteRemoteLiteral`, `imageLiteralKind` and
//! `builtAddress` of the page worker's plugin).

use oxc::allocator::Allocator;
use oxc::ast::ast::{Expression, JSXAttributeName, JSXAttributeValue, JSXElementName, PropertyKey};
use oxc::ast::AstKind;
use oxc::parser::Parser;
use oxc::semantic::{NodeId, Semantic, SemanticBuilder};
use oxc::span::{GetSpan, SourceType, Span};

/// What a module's code names.
#[derive(Default, Clone, Debug)]
pub struct Literals {
    /// Each https image address written whole, in order.
    pub remote: Vec<String>,
    /// Those that count only because a name says they are images.
    pub named_only: Vec<String>,
    /// Those that count by their path or an element that shows them.
    pub placed: Vec<String>,
    /// Each address built in code where an image goes: its text and line.
    pub built: Vec<(String, String, usize)>,
}

const IMAGE_WORDS: [&str; 13] = ["avatar", "image", "img", "photo", "picture", "thumbnail", "thumb", "logo", "icon", "cover", "banner", "poster", "background"];

/// `namesImage(name)`.
fn names_image(name: &str) -> bool {
    let a = regress::Regex::new(r"([a-z0-9])([A-Z])").unwrap();
    let b = regress::Regex::new(r"([A-Z]+)([A-Z][a-z])").unwrap();
    let rep = |re: &regress::Regex, s: &str| {
        let mut out = String::new();
        let mut at = 0;
        for m in re.find_iter(s) {
            out.push_str(&s[at..m.start()]);
            out.push_str(&s[m.group(1).unwrap()]);
            out.push(' ');
            out.push_str(&s[m.group(2).unwrap()]);
            at = m.end();
        }
        out.push_str(&s[at..]);
        out
    };
    let spaced = rep(&b, &rep(&a, name));
    spaced.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| {
        let lower = word.to_lowercase();
        IMAGE_WORDS.contains(&lower.as_str()) || (lower.ends_with('s') && IMAGE_WORDS.contains(&&lower[..lower.len() - 1]))
    })
}

fn src_attr(name: &str) -> bool {
    matches!(name.to_lowercase().as_str(), "src" | "srcset" | "poster")
}

fn link_attr(name: &str) -> bool {
    matches!(name.to_lowercase().as_str(), "href" | "xlinkhref")
}

fn not_an_image(path: &str) -> bool {
    regress::Regex::with_flags(r"\.(woff2?|ttf|otf|eot|mp4|webm|mov|mp3|wav|ogg|css|[cm]?js|json|html?|pdf|txt|xml)$", "i").unwrap().find(path).is_some()
}

fn https(s: &str) -> bool {
    regress::Regex::with_flags(r"^https:\/\/", "i").unwrap().find(s).is_some()
}

struct Named {
    name: String,
    jsx: bool,
    element: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Place {
    Shown,
    Name,
    Other,
}

struct Reader<'s, 'a> {
    semantic: &'s Semantic<'a>,
}

impl<'s, 'a> Reader<'s, 'a> {
    fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.semantic.nodes().ancestor_ids(id).next()
    }

    fn span(&self, id: NodeId) -> Span {
        self.semantic.nodes().kind(id).span()
    }

    /// Climb the expressions that only choose or wrap a value; None when the
    /// value is a condition's test.
    fn climb(&self, id: NodeId, through_container: bool) -> Option<NodeId> {
        let nodes = self.semantic.nodes();
        let mut at = id;
        while let Some(parent) = self.parent(at) {
            match nodes.kind(parent) {
                AstKind::ConditionalExpression(c) => {
                    if c.test.span() == self.span(at) {
                        return None;
                    }
                }
                AstKind::LogicalExpression(_) | AstKind::ParenthesizedExpression(_) | AstKind::TSAsExpression(_) | AstKind::TSSatisfiesExpression(_) => {}
                AstKind::JSXExpressionContainer(_) if through_container => {}
                _ => break,
            }
            at = parent;
        }
        Some(at)
    }

    /// `nameOfValue(p)`.
    fn name_of_value(&self, id: NodeId) -> Option<Named> {
        let nodes = self.semantic.nodes();
        let at = self.climb(id, true)?;
        let holder = self.parent(at)?;
        let at_span = self.span(at);
        match nodes.kind(holder) {
            AstKind::JSXAttribute(attr) => {
                let is_value = match &attr.value {
                    Some(JSXAttributeValue::StringLiteral(s)) => s.span == at_span,
                    Some(JSXAttributeValue::ExpressionContainer(c)) => c.span == at_span,
                    Some(other) => other.span() == at_span,
                    None => false,
                };
                if !is_value {
                    return None;
                }
                let name = match &attr.name {
                    JSXAttributeName::Identifier(i) => i.name.to_string(),
                    JSXAttributeName::NamespacedName(n) => n.name.name.to_string(),
                };
                let element = self.parent(holder).and_then(|o| match nodes.kind(o) {
                    AstKind::JSXOpeningElement(e) => match &e.name {
                        JSXElementName::Identifier(i) => Some(i.name.to_string()),
                        _ => None,
                    },
                    _ => None,
                });
                Some(Named { name, jsx: true, element })
            }
            AstKind::ObjectProperty(p) => {
                if p.value.span() != at_span || p.computed {
                    return None;
                }
                let name = match &p.key {
                    PropertyKey::StaticIdentifier(i) => i.name.to_string(),
                    PropertyKey::StringLiteral(s) => s.value.as_str()?.to_string(),
                    _ => return None,
                };
                Some(Named { name, jsx: false, element: None })
            }
            _ => None,
        }
    }

    /// `readsOf(p)`: the reads of the variable a literal is the value of.
    fn reads_of(&self, id: NodeId) -> Vec<NodeId> {
        let nodes = self.semantic.nodes();
        let Some(at) = self.climb(id, false) else { return vec![] };
        let Some(declarator) = self.parent(at) else { return vec![] };
        let AstKind::VariableDeclarator(d) = nodes.kind(declarator) else { return vec![] };
        if d.init.as_ref().map(|i| i.span()) != Some(self.span(at)) {
            return vec![];
        }
        let Some(binding) = d.id.get_binding_identifier() else { return vec![] };
        let Some(symbol) = binding.symbol_id.get() else { return vec![] };
        self.semantic.scoping().get_resolved_references(symbol).map(|r| r.node_id()).collect()
    }

    /// `placeOf(p)`.
    fn place_of(&self, id: NodeId) -> (Option<Place>, bool) {
        let own = self.name_of_value(id);
        if let Some(named) = &own {
            if let Some(place) = image_place(named) {
                return (Some(place), named.name.eq_ignore_ascii_case("srcset"));
            }
        }
        let reads: Vec<(Option<Place>, bool)> = self
            .reads_of(id)
            .into_iter()
            .map(|r| {
                let named = self.name_of_value(r);
                (named.as_ref().and_then(image_place), named.as_ref().is_some_and(|n| n.name.eq_ignore_ascii_case("srcset")))
            })
            .collect();
        for want in [Place::Shown, Place::Name, Place::Other] {
            if let Some(r) = reads.iter().find(|r| r.0 == Some(want)) {
                return *r;
            }
        }
        (None, false)
    }

    /// `reachesLink(p)`.
    fn reaches_link(&self, id: NodeId) -> bool {
        self.reads_of(id).into_iter().any(|r| self.name_of_value(r).is_some_and(|n| link_attr(&n.name)))
    }

    /// `imageLiteralKind(value, p)`: (srcset, byName), or None.
    fn image_literal_kind(&self, value: &str, id: NodeId) -> Option<(bool, bool)> {
        let (place, srcset) = self.place_of(id);
        if srcset {
            if !super::srcset::parse_srcset(value).iter().any(|c| https(&c.url)) {
                return None;
            }
        } else if !https(value) {
            return None;
        }
        let named = self.name_of_value(id);
        let image = matches!(place, Some(Place::Shown) | Some(Place::Name));
        if named.as_ref().is_some_and(|n| link_attr(&n.name)) || (self.reaches_link(id) && !image) {
            return None;
        }
        if place == Some(Place::Other) {
            return None;
        }
        if srcset {
            return Some((true, place == Some(Place::Name)));
        }
        let pathname = url::Url::parse(value).ok()?.path().to_string();
        if not_an_image(&pathname) {
            return None;
        }
        if regress::Regex::with_flags(r"\.(png|jpe?g|gif|webp|avif|svg|ico)$", "i").unwrap().find(&pathname).is_some() {
            return Some((false, false));
        }
        if image { Some((false, place == Some(Place::Name))) } else { None }
    }
}

/// `imagePlace(named)`.
fn image_place(named: &Named) -> Option<Place> {
    if named.jsx {
        if let Some(element) = &named.element {
            if element.starts_with(|c: char| c.is_ascii_lowercase()) && src_attr(&named.name) {
                return Some(if super::srcset::shows_image(element, &named.name.to_lowercase()) { Place::Shown } else { Place::Other });
            }
        }
    }
    if src_attr(&named.name) || names_image(&named.name) { Some(Place::Name) } else { None }
}

/// `builtSkeleton(node)`.
fn built_skeleton(e: &Expression) -> String {
    match e {
        Expression::StringLiteral(s) => s.value.as_str().unwrap_or("").to_string(),
        Expression::TemplateLiteral(t) => t.quasis.iter().map(|q| q.value.cooked.as_ref().and_then(|c| c.as_str()).unwrap_or("").to_string()).collect::<Vec<_>>().join("x"),
        Expression::BinaryExpression(b) if b.operator.as_str() == "+" => built_skeleton(&b.left) + &built_skeleton(&b.right),
        _ => "x".into(),
    }
}

fn line_of(source: &str, offset: u32) -> usize {
    source[..offset as usize].matches('\n').count() + 1
}

/// The https image literals and built addresses a module names.
pub fn remote_literals(source: &str, file: &str, out: &mut Literals) {
    let alloc = Allocator::default();
    let st = SourceType::from_path(file).unwrap_or_else(|_| SourceType::tsx()).with_jsx(true);
    let ret = Parser::new(&alloc, source, st).parse();
    if ret.fatal_error || !ret.diagnostics.is_empty() {
        return;
    }
    let program = alloc.alloc(ret.program);
    let semantic = SemanticBuilder::new().with_build_nodes(true).build(program).semantic;
    let reader = Reader { semantic: &semantic };
    let nodes = semantic.nodes();
    let mut note = |value: &str, why: Option<(bool, bool)>, out: &mut Literals| {
        let Some((srcset, by_name)) = why else { return };
        let urls: Vec<String> = if srcset {
            super::srcset::parse_srcset(value)
                .into_iter()
                .map(|c| c.url)
                .filter(|u| https(u) && !url::Url::parse(u).map_or(false, |p| not_an_image(p.path())))
                .collect()
        } else {
            vec![value.to_string()]
        };
        for url in urls {
            if !out.remote.contains(&url) {
                out.remote.push(url.clone());
            }
            let list = if by_name { &mut out.named_only } else { &mut out.placed };
            if !list.contains(&url) {
                list.push(url);
            }
        }
    };
    let plus_parent = |id: NodeId| matches!(reader.parent(id).map(|p| nodes.kind(p)), Some(AstKind::BinaryExpression(b)) if b.operator.as_str() == "+");
    for node in nodes.iter() {
        let id = node.id();
        match node.kind() {
            AstKind::StringLiteral(s) => {
                let parent = reader.parent(id).map(|p| nodes.kind(p));
                if matches!(parent, Some(AstKind::ImportDeclaration(_)) | Some(AstKind::ExportAllDeclaration(_)) | Some(AstKind::ExportFromDeclaration(_)) | Some(AstKind::Directive(_))) {
                    continue;
                }
                if plus_parent(id) {
                    continue;
                }
                let Some(value) = s.value.as_str() else { continue };
                let why = reader.image_literal_kind(value, id);
                note(value, why, out);
            }
            AstKind::TemplateLiteral(t) => {
                if matches!(reader.parent(id).map(|p| nodes.kind(p)), Some(AstKind::TaggedTemplateExpression(_))) {
                    continue;
                }
                if t.expressions.is_empty() {
                    if plus_parent(id) {
                        continue;
                    }
                    let value = t.quasis.first().and_then(|q| q.value.cooked.as_ref()).and_then(|c| c.as_str()).unwrap_or("").to_string();
                    let why = reader.image_literal_kind(&value, id);
                    note(&value, why, out);
                    continue;
                }
                if plus_parent(id) {
                    continue;
                }
                let skeleton = t.quasis.iter().map(|q| q.value.cooked.as_ref().and_then(|c| c.as_str()).unwrap_or("").to_string()).collect::<Vec<_>>().join("x");
                if reader.image_literal_kind(&skeleton, id).is_some() {
                    out.built.push((source[t.span.start as usize..t.span.end as usize].to_string(), file.to_string(), line_of(source, t.span.start)));
                }
            }
            AstKind::BinaryExpression(b) => {
                if b.operator.as_str() != "+" || plus_parent(id) {
                    continue;
                }
                let skeleton = built_skeleton(&b.left) + &built_skeleton(&b.right);
                if reader.image_literal_kind(&skeleton, id).is_some() {
                    out.built.push((source[b.span.start as usize..b.span.end as usize].to_string(), file.to_string(), line_of(source, b.span.start)));
                }
            }
            _ => {}
        }
    }
}
