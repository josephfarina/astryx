//! The run's base as every module reads it (foundation/bases/state.mjs): the
//! package `--base` names, and [`current_non_core_base`], which a Core reader
//! asks before it reads Core content.

use std::cell::Cell;
use std::sync::Mutex;

static REQUESTED: Mutex<Option<String>> = Mutex::new(None);

thread_local! {
    /// True while the resolver runs, so a lookup it makes reads no base.
    static RESOLVING: Cell<bool> = const { Cell::new(false) };
}

/// `setRequestedBase(name)`: the package `--base` names for this run; an
/// empty name names none.
pub fn set_requested_base(name: Option<&str>) {
    *REQUESTED.lock().unwrap() = name.filter(|n| !n.is_empty()).map(String::from);
}

/// `requestedBase()`.
pub fn requested_base() -> Option<String> {
    REQUESTED.lock().unwrap().clone()
}

/// A base other than Core, as a run's answers name it.
#[derive(Debug, Clone, PartialEq)]
pub struct NonCoreBase {
    pub name: String,
    pub version: Option<String>,
}

/// `currentNonCoreBase()`: the run's base when it resolves to a base other
/// than Core; None when the run reads Core or its base does not resolve.
pub fn current_non_core_base() -> Option<NonCoreBase> {
    if RESOLVING.with(|r| r.get()) {
        return None;
    }
    RESOLVING.with(|r| r.set(true));
    let run = super::run_base(None);
    RESOLVING.with(|r| r.set(false));
    match run {
        super::BaseResolution::Found(base) if !base.core => Some(NonCoreBase { name: base.name, version: base.version }),
        _ => None,
    }
}

/// Whether the run reads Core content (`!currentNonCoreBase()`).
pub fn on_core() -> bool {
    current_non_core_base().is_none()
}
