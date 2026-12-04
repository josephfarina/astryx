//! The theme editor's shared data (`_settings.mjs` typedefs): a theme's
//! settings file and one setting, as the JS reads and writes them. A
//! setting and the compiled theme stay JSON maps, field for field as the
//! JS objects are, so each port reads and writes them as the JS does.

use crate::json::{Map, Value};

/// `Setting`: `fields` is the JS object (`{thing, value, source, on?,
/// when?, state?, mode?, only?, narrowed?, axis?, note?, stateNote?,
/// sides?}`, key order kept). The JS keeps two facts about a setting object
/// in WeakMaps keyed by the object: those are `saved_state` (SAVED_STATE,
/// the state as typed, set by loadTheme) and `loaded_state` (LOADED_STATE,
/// the state as loaded, set by readSavedStates). A clone is the same object
/// carried along (a JS filter or slice keeps it); `spread()` is a new
/// object (`{...s}`), which the WeakMaps do not know.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Setting {
    pub fields: Map<String, Value>,
    pub saved_state: Option<String>,
    pub loaded_state: Option<String>,
}

impl Setting {
    pub fn new(fields: Map<String, Value>) -> Self {
        Setting { fields, saved_state: None, loaded_state: None }
    }
    /// `{...s}`: the same fields in a new object.
    pub fn spread(&self) -> Self {
        Setting::new(self.fields.clone())
    }
    /// `s[key]` as a string, when it is one.
    pub fn str(&self, key: &str) -> Option<&str> {
        self.fields.get(key).and_then(|v| v.as_str())
    }
}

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
    /// ENTRY_NOTES: the notes the loader keeps for this data object (Some
    /// only when it set one); a new data object (`{...data}`) has none.
    pub entry_notes: Option<Vec<String>>,
    /// The JS object's own keys in order (the settings file keeps them in
    /// that order); empty for the editor's own order.
    pub order: Vec<String>,
    /// Top fields the editor does not read, kept as the file holds them.
    pub extra: Map<String, Value>,
}

/// What a run wrote (`ctx.wrote`): see `files::Wrote`.
pub type Wrote = super::files::Wrote;

/// The base theme as `baseResolved` gives it: `{light, dark, components,
/// onDark}`, each token map name to value.
pub type Base = Value;

/// `resolvedTokens(ctx, slug)`: the built theme's tokens in each mode, and
/// (not enumerable in the JS) the tokens each part sets for itself.
#[derive(Debug, Clone, Default)]
pub struct Resolved {
    pub light: indexmap::IndexMap<String, String>,
    pub dark: indexmap::IndexMap<String, String>,
    /// part -> {token: value}
    pub parts: indexmap::IndexMap<String, indexmap::IndexMap<String, String>>,
}

impl ThemeData {
    /// `data[key] = …` for a key the object may not hold yet: a new key
    /// goes last, as JS adds it.
    pub fn touch(&mut self, key: &str) {
        if !self.order.is_empty() && !self.order.iter().any(|k| k == key) {
            self.order.push(key.to_string());
        }
    }

    /// `modesOf(data)`: one mode for a one-mode theme, else light and dark.
    pub fn modes(&self) -> Vec<&'static str> {
        match self.mode.as_str() {
            "light-only" => vec!["light"],
            "dark-only" => vec!["dark"],
            _ => vec!["light", "dark"],
        }
    }
}
