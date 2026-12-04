//! A concatenation whose characters are copied only when first read.

use crate::iter::CodePointsIter;
use crate::vtable::JsStringVTable;
use crate::{JsStr, JsString, JsStringKind};
use std::cell::{Cell, OnceCell, RefCell};
use std::process::abort;
use std::ptr::NonNull;

/// The concatenation of two strings. Building a long string piece by piece
/// (`s += part`) copies the whole string at every step when each result is
/// flat; a rope copies nothing until the characters are read, then copies
/// every piece once.
#[repr(C)]
pub(crate) struct RopeString {
    /// Embedded `VTable` - must be the first field for vtable dispatch.
    vtable: JsStringVTable,
    refcount: Cell<usize>,
    /// The two halves, until the rope is flattened.
    parts: RefCell<Option<(JsString, JsString)>>,
    /// The flat string, once read.
    flat: OnceCell<JsString>,
}

impl RopeString {
    /// The rope of `left` followed by `right`.
    pub(crate) fn new(left: JsString, right: JsString) -> JsString {
        let Some(len) = left.len().checked_add(right.len()) else {
            abort();
        };
        let rope = Box::new(RopeString {
            vtable: JsStringVTable {
                clone: rope_clone,
                drop: rope_drop,
                as_str: rope_as_str,
                code_points: rope_code_points,
                refcount: rope_refcount,
                len,
                kind: JsStringKind::Rope,
            },
            refcount: Cell::new(1),
            parts: RefCell::new(Some((left, right))),
            flat: OnceCell::new(),
        });
        // SAFETY: the pointer is to a `RopeString`, whose first field is its vtable.
        unsafe { JsString::from_ptr(NonNull::from(Box::leak(rope)).cast()) }
    }

    /// The flat string: the pieces copied in order, once.
    fn flat(&self) -> &JsString {
        self.flat.get_or_init(|| {
            let mut leaves: Vec<JsString> = Vec::new();
            let mut stack: Vec<JsString> = Vec::new();
            {
                let parts = self.parts.borrow();
                let (left, right) = parts.as_ref().expect("an unflattened rope has its parts");
                stack.push(right.clone());
                stack.push(left.clone());
            }
            while let Some(s) = stack.pop() {
                match as_unflattened_rope(&s) {
                    Some(rope) => {
                        let parts = rope.parts.borrow();
                        let (left, right) = parts.as_ref().expect("an unflattened rope has its parts");
                        stack.push(right.clone());
                        stack.push(left.clone());
                    }
                    None => leaves.push(s),
                }
            }
            let strs: Vec<JsStr<'_>> = leaves.iter().map(JsString::as_str).collect();
            JsString::concat_array(&strs)
        })
    }
}

/// `s` as a rope that has not been flattened yet.
fn as_unflattened_rope(s: &JsString) -> Option<&RopeString> {
    if s.kind() != JsStringKind::Rope {
        return None;
    }
    // SAFETY: the kind says `s` points to a `RopeString`.
    let rope: &RopeString = unsafe { s.as_inner() };
    rope.flat.get().is_none().then_some(rope)
}

/// Drops strings without recursing through ropes that only they hold, so a
/// long chain of concatenations cannot overflow the stack.
fn release(mut stack: Vec<JsString>) {
    while let Some(s) = stack.pop() {
        if s.kind() == JsStringKind::Rope && s.refcount() == Some(1) {
            // SAFETY: the kind says `s` points to a `RopeString`.
            let rope: &RopeString = unsafe { s.as_inner() };
            if let Some((left, right)) = rope.parts.borrow_mut().take() {
                stack.push(left);
                stack.push(right);
            }
        }
        drop(s);
    }
}

fn rope_clone(vtable: NonNull<JsStringVTable>) -> JsString {
    // SAFETY: This is part of the correct vtable which is validated on construction.
    let this: &RopeString = unsafe { vtable.cast().as_ref() };
    let Some(strong) = this.refcount.get().checked_add(1) else {
        abort();
    };
    this.refcount.set(strong);
    // SAFETY: validated the string outside this function.
    unsafe { JsString::from_ptr(vtable) }
}

fn rope_drop(vtable: NonNull<JsStringVTable>) {
    // SAFETY: This is part of the correct vtable which is validated on construction.
    let this: &RopeString = unsafe { vtable.cast().as_ref() };
    let Some(new) = this.refcount.get().checked_sub(1) else {
        abort();
    };
    this.refcount.set(new);
    if new != 0 {
        return;
    }
    // SAFETY: This is the last reference, so we can deallocate.
    let rope = unsafe { Box::from_raw(vtable.cast::<RopeString>().as_ptr()) };
    let parts = rope.parts.borrow_mut().take();
    drop(rope);
    if let Some((left, right)) = parts {
        release(vec![left, right]);
    }
}

fn rope_as_str(vtable: NonNull<JsStringVTable>) -> JsStr<'static> {
    // SAFETY: This is part of the correct vtable which is validated on construction.
    let this: &RopeString = unsafe { vtable.cast().as_ref() };
    let had_flat = this.flat.get().is_some();
    let flat = this.flat().as_str();
    if !had_flat {
        // The pieces are copied: let them go.
        if let Some((left, right)) = this.parts.borrow_mut().take() {
            release(vec![left, right]);
        }
    }
    // SAFETY: the flat string lives as long as the rope, which outlives the
    // `JsStr` (the `JsString` API ties it to the string).
    unsafe { flat.as_static() }
}

fn rope_code_points(vtable: NonNull<JsStringVTable>) -> CodePointsIter<'static> {
    CodePointsIter::new(rope_as_str(vtable))
}

#[allow(clippy::unnecessary_wraps)]
fn rope_refcount(vtable: NonNull<JsStringVTable>) -> Option<usize> {
    // SAFETY: This is part of the correct vtable which is validated on construction.
    let this: &RopeString = unsafe { vtable.cast().as_ref() };
    Some(this.refcount.get())
}
