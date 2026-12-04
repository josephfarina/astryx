//! The theme editor's shared data (`_settings.mjs` typedefs): a theme's
//! settings file and one setting, as the JS reads and writes them. A
//! setting and the compiled theme stay JSON maps, field for field as the
//! JS objects are, so each port reads and writes them as the JS does.

use crate::json::{Map, Value};

/// `Setting`: `{thing, value, source, on?, when?, state?, mode?, only?,
/// narrowed?, axis?, note?, stateNote?, sides?}`, in the JS object's key
/// order.
pub type Setting = Map<String, Value>;

/// `ThemeData`: the settings file.
#[derive(Debug, Clone, Default)]
pub struct ThemeData {
    pub name: String,
    /// The built-in theme it builds on.
    pub like: Option<String>,
    /// `both`, `light-only` or `dark-only`.
    pub mode: String,
    pub settings: Vec<Setting>,
    /// Variant keys the last build repeated a part setting on.
    pub lifted: Option<Vec<String>>,
    /// The hash of the palette.config.json the editor last wrote.
    pub palette: Option<String>,
}

/// What a build step writes, recorded for a rollback (`ctx.wrote`): each
/// file and what it held before (None: it was not there).
pub type Wrote = indexmap::IndexMap<std::path::PathBuf, Option<Vec<u8>>>;

/// The base theme as `baseResolved` gives it: `{light, dark, components,
/// onDark}`, each token map name to value.
pub type Base = Value;
