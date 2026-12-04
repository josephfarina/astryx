//! Port of `foundation/discovery/icon-set-theme-maps.mjs`: the export that
//! draws a set's built-in icons in each look it draws.

use crate::json::Value;

/// The export name a generated module gives its theme map.
pub const THEME_MAP_NAME: &str = "themeIcons";

/// `variantThemeMapName(variant)`: `themeIcons<Variant>`.
pub fn variant_theme_map_name(variant: &str) -> String {
    let suffix: String = variant
        .split('-')
        .map(|part| {
            let mut cs = part.chars();
            match cs.next() {
                Some(f) => format!("{}{}", f.to_uppercase(), cs.as_str()),
                None => String::new(),
            }
        })
        .collect();
    format!("{THEME_MAP_NAME}{suffix}")
}

fn drawn_variants(data: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for icon in data.get("icons").and_then(|v| v.as_array()).into_iter().flatten() {
        for each in icon.get("variants").and_then(|v| v.as_array()).into_iter().flatten() {
            if let Some(v) = each.get("variant").and_then(|v| v.as_str()) {
                if !out.iter().any(|o| o == v) {
                    out.push(v.to_string());
                }
            }
        }
    }
    out
}

fn default_variant(data: &Value) -> Option<&str> {
    data.get("default").and_then(|d| d.get("variant")).and_then(|v| v.as_str())
}

/// `variantThemeMaps(data)`: (variant, export name) for each other variant
/// an icon draws, when the generated module writes the theme map.
pub fn variant_theme_maps(data: &Value) -> Vec<(String, String)> {
    let generated = data.get("generated").and_then(|v| v.as_str()).is_some_and(|g| !g.is_empty());
    if !generated || data.get("themeMap").and_then(|v| v.as_str()) != Some(THEME_MAP_NAME) {
        return Vec::new();
    }
    let drawn = drawn_variants(data);
    data.get("variants")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .filter(|v| Some(*v) != default_variant(data) && drawn.iter().any(|d| d == v))
        .map(|v| (v.to_string(), variant_theme_map_name(v)))
        .collect()
}

/// `lookThemeMap(data, variant)`: the export that draws the built-in icons
/// in a look, None when the set has no map for it.
pub fn look_theme_map(data: &Value, variant: Option<&str>) -> Option<String> {
    let theme_map = data.get("themeMap").and_then(|v| v.as_str()).filter(|t| !t.is_empty())?;
    if variant.is_none() || variant == default_variant(data) {
        return Some(theme_map.to_string());
    }
    let variant = variant.unwrap();
    if let Some((_, name)) = variant_theme_maps(data).into_iter().find(|(v, _)| v == variant) {
        return Some(name);
    }
    if drawn_variants(data).iter().any(|d| d == variant) {
        None
    } else {
        Some(theme_map.to_string())
    }
}
