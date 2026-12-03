//! The dial value readers `new` and `set` share: `dialValueFits`,
//! `dialNumber`, `dialTakesText` (`_settings.mjs`) and `modeDialValue`
//! (`_check.mjs`).

use super::css_color::color_problem;
use super::jsr;
use super::normal::mode_word;
use super::tables;

/// `dialTakesText(dial)`.
pub fn dial_takes_text(dial: &str) -> bool {
    tables::dial(dial).map(|d| d.values.contains('<')).unwrap_or(false)
}

/// `dialNumber(dial, value)`.
pub fn dial_number(dial: &str, value: &str) -> String {
    let Some(unit) = tables::dial(dial).and_then(|d| d.unit.clone()) else { return value.to_string() };
    match jsr::exec(&format!(r"^\s*([+]?\d*\.?\d+)\s*{unit}\s*$"), "i", value) {
        Some(m) => jsr::replace(r"^\+", "", m[1].as_deref().unwrap_or(""), ""),
        None => value.to_string(),
    }
}

/// `dialValueFits(dial, value)`.
pub fn dial_value_fits(dial: &str, value: &str) -> bool {
    let Some(spec) = tables::dial(dial).map(|d| d.values.clone()) else { return false };
    let v = dial_number(dial, jsr::trim(value));
    if v.is_empty() {
        return false;
    }
    spec.split('|').any(|option| {
        if !option.starts_with('<') && !option.starts_with('"') {
            return option == v.to_lowercase();
        }
        if option.starts_with('"') {
            return true;
        }
        if option.contains("size") {
            return jsr::test(r"^\d*\.?\d+(px|rem|em)$", "", &v);
        }
        if option == "<color>" {
            return color_problem(&v).is_none();
        }
        if option == "<0-100>" {
            return jsr::test(r"^\d{1,3}$", "", &v) && v.parse::<f64>().map(|n| n <= 100.0).unwrap_or(false);
        }
        if option == "<number>" {
            return jsr::test(r"^\d*\.?\d+$", "", &v);
        }
        false
    })
}

/// `modeDialValue(v)`.
pub fn mode_dial_value(v: &str) -> Option<String> {
    let lower = jsr::replace(r"^mode\s*[=:]\s*", "", &jsr::trim(v).to_lowercase(), "");
    if ["both", "light-only", "dark-only"].contains(&lower.as_str()) {
        return Some(lower);
    }
    let word = match lower.as_str() {
        "auto" | "system" | "default" => Some("both"),
        "light" => Some("light-only"),
        "dark" => Some("dark-only"),
        _ => None,
    };
    if let Some(w) = word {
        return Some(w.into());
    }
    mode_word(&lower).map(|m| format!("{m}-only"))
}
