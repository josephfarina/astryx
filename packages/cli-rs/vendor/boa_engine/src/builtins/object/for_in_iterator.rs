//! This module implements the `ForInIterator` object.
//!
//! More information:
//!  - [ECMAScript reference][spec]
//!
//! [spec]: https://tc39.es/ecma262/#sec-for-in-iterator-objects

use crate::{
    Context, JsData, JsResult, JsString, JsValue, NativeFunction,
    builtins::iterable::create_iter_result_object,
    error::JsNativeError,
    js_string,
    object::{FunctionObjectBuilder, JsObject, internal_methods::InternalMethodPropertyContext},
    property::PropertyKey,
};
use boa_gc::{Finalize, Trace};
use rustc_hash::FxHashSet;
use std::collections::VecDeque;

/// The `ForInIterator` object represents an iteration over some specific object.
/// It implements the iterator protocol.
///
/// More information:
///  - [ECMAScript reference][spec]
///
/// [spec]: https://tc39.es/ecma262/#sec-for-in-iterator-objects
#[derive(Debug, Clone, Finalize, Trace, JsData)]
pub(crate) struct ForInIterator {
    object: JsValue,
    visited_keys: FxHashSet<JsString>,
    remaining_keys: VecDeque<JsString>,
    object_was_visited: bool,
}

impl ForInIterator {
    fn new(object: JsValue) -> Self {
        Self {
            object,
            visited_keys: FxHashSet::default(),
            remaining_keys: VecDeque::default(),
            object_was_visited: false,
        }
    }

    /// `CreateForInIterator( object )`
    ///
    /// Creates a new iterator over the given object.
    ///
    /// Returns the iterator object and its `next` method as a pair,
    /// avoiding the need to look up `next` through the prototype chain.
    ///
    /// More information:
    ///  - [ECMA reference][spec]
    ///
    /// [spec]: https://tc39.es/ecma262/#sec-createforiniterator
    pub(crate) fn create_for_in_iterator(
        object: JsValue,
        context: &Context,
    ) -> (JsObject, JsValue) {
        let iterator = JsObject::from_proto_and_data_with_shared_shape(
            context.root_shape(),
            context.intrinsics().constructors().iterator().prototype(),
            Self::new(object),
        )
        .upcast();

        let next_method = if let Some(next) = context.intrinsics().objects().for_in_next() {
            next
        } else {
            let next: JsObject =
                FunctionObjectBuilder::new(context.realm(), NativeFunction::from_fn_ptr(Self::next))
                    .name(js_string!("next"))
                    .length(0)
                    .build()
                    .into();
            context.intrinsics().objects().set_for_in_next(next.clone());
            next
        };

        (iterator, next_method.into())
    }

    /// %ForInIteratorPrototype%.next( )
    ///
    /// Gets the next result in the object.
    ///
    /// More information:
    ///  - [ECMA reference][spec]
    ///
    /// [spec]: https://tc39.es/ecma262/#sec-%foriniteratorprototype%.next
    pub(crate) fn next(this: &JsValue, _: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
        Ok(match Self::step(this, context)? {
            Some(key) => create_iter_result_object(key, false, context),
            None => create_iter_result_object(JsValue::undefined(), true, context),
        })
    }

    /// `next` without its result object: the next key, or `None` when done
    /// (see `IteratorRecord::step`).
    pub(crate) fn step(this: &JsValue, context: &mut Context) -> JsResult<Option<JsValue>> {
        let object = this.as_object();
        let mut iterator = object
            .as_ref()
            .and_then(|o| o.downcast_mut::<Self>())
            .ok_or_else(|| JsNativeError::typ().with_message("`this` is not a ForInIterator"))?;
        let mut object = iterator.object.to_object(context)?;
        loop {
            if !iterator.object_was_visited {
                let keys = object
                    .__own_property_keys__(&mut InternalMethodPropertyContext::new(context))?;
                for k in keys {
                    match k {
                        PropertyKey::String(ref k) => {
                            iterator.remaining_keys.push_back(k.clone());
                        }
                        PropertyKey::Index(i) => {
                            iterator.remaining_keys.push_back(i.get().into());
                        }
                        PropertyKey::Symbol(_) => {}
                    }
                }
                iterator.object_was_visited = true;
            }
            while let Some(r) = iterator.remaining_keys.pop_front() {
                if !iterator.visited_keys.contains(&r)
                    && let Some(desc) = object.__get_own_property__(
                        &PropertyKey::from(r.clone()),
                        &mut InternalMethodPropertyContext::new(context),
                    )?
                {
                    iterator.visited_keys.insert(r.clone());
                    if desc.expect_enumerable() {
                        return Ok(Some(JsValue::new(r)));
                    }
                }
            }
            let proto = object.prototype().clone();
            match proto {
                Some(o) if ends_enumeration(&o) => {
                    // The last object of the chain, with nothing to list
                    // (most often `Object.prototype`): done, without listing
                    // and checking each of its keys.
                    iterator.object = JsValue::new(o);
                    iterator.object_was_visited = true;
                    return Ok(None);
                }
                Some(o) => {
                    object = o;
                }
                _ => {
                    return Ok(None);
                }
            }
            iterator.object = JsValue::new(object.clone());
            iterator.object_was_visited = false;
        }
    }
}

/// Whether `object` ends a `for…in` enumeration: an ordinary object with no
/// prototype and no enumerable own property, so it can list nothing and
/// hide nothing after it.
fn ends_enumeration(object: &JsObject) -> bool {
    use crate::object::internal_methods::ORDINARY_INTERNAL_METHODS;
    let vtable = object.vtable();
    if vtable.__own_property_keys__ as usize != ORDINARY_INTERNAL_METHODS.__own_property_keys__ as usize
        || vtable.__get_own_property__ as usize != ORDINARY_INTERNAL_METHODS.__get_own_property__ as usize
    {
        return false;
    }
    let o = object.borrow();
    o.prototype().is_none()
        && o.properties().index_property_keys().next().is_none()
        && !o.properties().shape.has_enumerable_string_key()
}
