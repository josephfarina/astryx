use crate::bytecompiler::{Access, ByteCompiler, FunctionSpec, MethodKind, Register};
use boa_ast::{
    Expression,
    expression::literal::{ObjectLiteral, ObjectMethodDefinition, PropertyDefinition},
    property::{MethodDefinitionKind, PropertyName},
};
use boa_interner::Sym;
use thin_vec::ThinVec;

impl ByteCompiler<'_> {
    pub(crate) fn compile_object_literal(&mut self, literal: &ObjectLiteral, dst: &Register) {
        self.bytecode.emit_store_empty_object(dst.variable());

        // V8 (spec deviations the clone copies), in a literal that starts
        // with a spread, for the properties with literal names that follow
        // it up to the first computed name or spread (the static run):
        // - a property that a later one of the literal with the same name
        //   overrides (`v8_emit_store`) is not defined; a data value is still
        //   evaluated;
        // - its getters and setters are defined after the run's other
        //   properties, one key at a time in first-seen order.
        let leading_spread = matches!(literal.properties().first(), Some(PropertyDefinition::SpreadObject(_)));
        let emit = if leading_spread { v8_emit_store(literal.properties()) } else { Vec::new() };
        let mut static_run = leading_spread;
        let mut deferred: Vec<(Sym, Option<&ObjectMethodDefinition>, Option<&ObjectMethodDefinition>)> = Vec::new();
        for (i, property) in literal.properties().iter().enumerate() {
            if static_run && i > 0 {
                let computed = match property {
                    PropertyDefinition::SpreadObject(_) => true,
                    PropertyDefinition::Property(PropertyName::Computed(_), _) => true,
                    PropertyDefinition::MethodDefinition(m) => matches!(m.name(), PropertyName::Computed(_)),
                    _ => false,
                };
                if computed {
                    static_run = false;
                    self.define_deferred_accessors(std::mem::take(&mut deferred), dst);
                } else if !emit[i] {
                    let value = self.register_allocator.alloc();
                    match property {
                        PropertyDefinition::IdentifierReference(ident) => {
                            self.access_get(Access::Variable { name: *ident }, &value);
                        }
                        PropertyDefinition::Property(_, expr) => self.compile_expr(expr, &value),
                        _ => {}
                    }
                    self.register_allocator.dealloc(value);
                    continue;
                } else if let PropertyDefinition::MethodDefinition(m) = property {
                    if let (PropertyName::Literal(name), MethodDefinitionKind::Get | MethodDefinitionKind::Set) = (m.name(), m.kind()) {
                        let key = name.sym();
                        let at = match deferred.iter().position(|(n, _, _)| *n == key) {
                            Some(at) => at,
                            None => {
                                deferred.push((key, None, None));
                                deferred.len() - 1
                            }
                        };
                        if matches!(m.kind(), MethodDefinitionKind::Get) {
                            deferred[at].1 = Some(m);
                        } else {
                            deferred[at].2 = Some(m);
                        }
                        continue;
                    }
                }
            }
            match property {
                PropertyDefinition::IdentifierReference(ident) => {
                    let value = self.register_allocator.alloc();
                    self.access_get(Access::Variable { name: *ident }, &value);
                    let index = self.get_or_insert_name(ident.sym());
                    self.bytecode.emit_define_own_property_by_name(
                        dst.variable(),
                        value.variable(),
                        index.into(),
                    );
                    self.register_allocator.dealloc(value);
                }
                PropertyDefinition::Property(name, expr) => match name {
                    PropertyName::Literal(name) => {
                        let value = self.register_allocator.alloc();
                        self.compile_expr(expr, &value);
                        if *name == Sym::__PROTO__ && !self.json_parse {
                            self.bytecode
                                .emit_set_prototype(dst.variable(), value.variable());
                        } else {
                            let index = self.get_or_insert_name(name.sym());
                            self.bytecode.emit_define_own_property_by_name(
                                dst.variable(),
                                value.variable(),
                                index.into(),
                            );
                        }
                        self.register_allocator.dealloc(value);
                    }
                    PropertyName::Computed(name_node) => {
                        let key = self.register_allocator.alloc();
                        self.compile_expr(name_node, &key);
                        self.bytecode
                            .emit_to_property_key(key.variable(), key.variable());
                        let function = self.register_allocator.alloc();
                        self.compile_expr(expr, &function);
                        if expr.is_anonymous_function_definition() {
                            self.bytecode.emit_set_function_name(
                                function.variable(),
                                key.variable(),
                                0u32.into(),
                            );
                        }
                        self.bytecode.emit_define_own_property_by_value(
                            function.variable(),
                            key.variable(),
                            dst.variable(),
                        );
                        self.register_allocator.dealloc(key);
                        self.register_allocator.dealloc(function);
                    }
                },
                PropertyDefinition::MethodDefinition(m) => {
                    let kind = match m.kind() {
                        MethodDefinitionKind::Get => MethodKind::Get,
                        MethodDefinitionKind::Set => MethodKind::Set,
                        _ => MethodKind::Ordinary,
                    };
                    match m.name() {
                        PropertyName::Literal(name) => {
                            let method = self.object_method(m.into(), kind);
                            self.bytecode
                                .emit_set_home_object(method.variable(), dst.variable());
                            let index = self.get_or_insert_name(name.sym());
                            match kind {
                                MethodKind::Get => self.bytecode.emit_set_property_getter_by_name(
                                    dst.variable(),
                                    method.variable(),
                                    index.into(),
                                ),
                                MethodKind::Set => self.bytecode.emit_set_property_setter_by_name(
                                    dst.variable(),
                                    method.variable(),
                                    index.into(),
                                ),
                                MethodKind::Ordinary => {
                                    self.bytecode.emit_define_own_property_by_name(
                                        dst.variable(),
                                        method.variable(),
                                        index.into(),
                                    );
                                }
                            }
                            self.register_allocator.dealloc(method);
                        }
                        PropertyName::Computed(name_node) => {
                            self.compile_object_literal_computed_method(
                                name_node,
                                m.into(),
                                kind,
                                dst,
                            );
                        }
                    }
                }
                PropertyDefinition::SpreadObject(expr) => {
                    let source = self.register_allocator.alloc();
                    self.compile_expr(expr, &source);
                    self.bytecode.emit_copy_data_properties(
                        dst.variable(),
                        source.variable(),
                        ThinVec::new(),
                    );
                    self.register_allocator.dealloc(source);
                }
                PropertyDefinition::CoverInitializedName(_, _) => {
                    unreachable!("invalid assignment pattern in object literal")
                }
            }
        }
        self.define_deferred_accessors(deferred, dst);
    }

    /// Defines the accessors an object literal deferred (see
    /// `compile_object_literal`): each key's getter, then its setter.
    fn define_deferred_accessors(
        &mut self,
        deferred: Vec<(Sym, Option<&ObjectMethodDefinition>, Option<&ObjectMethodDefinition>)>,
        dst: &Register,
    ) {
        for (name, getter, setter) in deferred {
            let index = self.get_or_insert_name(name);
            for (m, kind) in [(getter, MethodKind::Get), (setter, MethodKind::Set)] {
                let Some(m) = m else { continue };
                let method = self.object_method(m.into(), kind);
                self.bytecode.emit_set_home_object(method.variable(), dst.variable());
                if matches!(kind, MethodKind::Get) {
                    self.bytecode.emit_set_property_getter_by_name(dst.variable(), method.variable(), index.into());
                } else {
                    self.bytecode.emit_set_property_setter_by_name(dst.variable(), method.variable(), index.into());
                }
                self.register_allocator.dealloc(method);
            }
        }
    }

    fn compile_object_literal_computed_method(
        &mut self,
        expr: &Expression,
        function: FunctionSpec<'_>,
        kind: MethodKind,
        object: &Register,
    ) {
        let key = self.register_allocator.alloc();
        self.compile_expr(expr, &key);

        self.bytecode
            .emit_to_property_key(key.variable(), key.variable());

        let method = self.object_method(function, kind);
        let value: u32 = match kind {
            MethodKind::Get => 1,
            MethodKind::Set => 2,
            MethodKind::Ordinary => 0,
        };

        self.bytecode
            .emit_set_function_name(method.variable(), key.variable(), value.into());
        self.bytecode
            .emit_set_home_object(method.variable(), object.variable());

        match kind {
            MethodKind::Get => self.bytecode.emit_set_property_getter_by_value(
                method.variable(),
                key.variable(),
                object.variable(),
            ),
            MethodKind::Set => self.bytecode.emit_set_property_setter_by_value(
                method.variable(),
                key.variable(),
                object.variable(),
            ),
            MethodKind::Ordinary => self.bytecode.emit_define_own_property_by_value(
                method.variable(),
                key.variable(),
                object.variable(),
            ),
        }

        self.register_allocator.dealloc(key);
        self.register_allocator.dealloc(method);
    }
}

/// V8's `ObjectLiteral::CalculateEmitStore`: for each property, whether it is
/// stored. Of the properties with one literal name, only the last is, except
/// that a getter and a setter of a later pair both are.
fn v8_emit_store(properties: &[PropertyDefinition]) -> Vec<bool> {
    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        Data,
        Get,
        Set,
    }
    let mut emit = vec![true; properties.len()];
    let mut later: std::collections::HashMap<Sym, Kind> = std::collections::HashMap::new();
    for (i, property) in properties.iter().enumerate().rev() {
        let (key, kind) = match property {
            PropertyDefinition::IdentifierReference(ident) => (ident.sym(), Kind::Data),
            PropertyDefinition::Property(PropertyName::Literal(name), _) => {
                if name.sym() == Sym::__PROTO__ {
                    continue;
                }
                (name.sym(), Kind::Data)
            }
            PropertyDefinition::MethodDefinition(m) => match m.name() {
                PropertyName::Literal(name) => (
                    name.sym(),
                    match m.kind() {
                        MethodDefinitionKind::Get => Kind::Get,
                        MethodDefinitionKind::Set => Kind::Set,
                        _ => Kind::Data,
                    },
                ),
                PropertyName::Computed(_) => continue,
            },
            _ => continue,
        };
        match later.get(&key).copied() {
            None => {
                later.insert(key, kind);
            }
            Some(after) => {
                let complementary = matches!((kind, after), (Kind::Get, Kind::Set) | (Kind::Set, Kind::Get));
                if !complementary {
                    emit[i] = false;
                    if after != Kind::Data {
                        later.insert(key, kind);
                    }
                }
            }
        }
    }
    emit
}
