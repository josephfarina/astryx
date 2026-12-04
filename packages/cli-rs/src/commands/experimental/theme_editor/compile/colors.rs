//! The color readers compileTheme uses (`_color.mjs`, the palette
//! generator's color math), over the shared CSS color reader.

use crate::commands::experimental::theme_editor::css_color::{self, Rgb};
use crate::commands::experimental::theme_editor::jsr;
use crate::commands::theme_build::palette::color as pc;
use crate::json::Value;

/// `String(value ?? '')`.
fn text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        v => super::js::js_str(v),
    }
}

/// `alphaOf(value)` of a JSON value.
pub fn alpha_of_value(value: Option<&Value>) -> f64 {
    css_color::alpha_of(&text(value))
}

pub use css_color::{alpha_of, hex, is_color_value, parse_color};

/// `contrastRatio(a, b)` of two hex colors.
pub fn contrast_ratio(a: &str, b: &str) -> f64 {
    let x = pc::luminance(a);
    let y = pc::luminance(b);
    (pc::js_max(x, y) + 0.05) / (pc::js_min(x, y) + 0.05)
}

/// `ratio(a, b)`: the WCAG contrast ratio of two colors.
pub fn ratio(a: &Rgb, b: &Rgb) -> f64 {
    contrast_ratio(&hex(a), &hex(b))
}

/// `compositeOver(over, alpha, under)`.
pub fn composite_over(over: &Rgb, alpha: f64, under: &Rgb) -> Rgb {
    [over[0] * alpha + under[0] * (1.0 - alpha), over[1] * alpha + under[1] * (1.0 - alpha), over[2] * alpha + under[2] * (1.0 - alpha)]
}

/// `oklabCoordinates(hex)`.
pub fn oklab_coordinates(h: &str) -> [f64; 3] {
    pc::oklab_coordinates(h)
}

/// `oklabCoordinatesToHex(c)`.
pub fn oklab_coordinates_to_hex(c: [f64; 3]) -> String {
    pc::oklab_coordinates_to_hex(c)
}

/// `hexToOklch(hex)`: L, C, H.
pub fn hex_to_oklch(h: &str) -> (f64, f64, f64) {
    let o = pc::hex_to_oklch(h);
    (o.l, o.c, o.h)
}

/// `oklchClampedHex(l, c, h)`.
pub fn oklch_clamped_hex(l: f64, c: f64, h: f64) -> String {
    pc::oklch_clamped_hex(l, c, h)
}

/// `withoutCssEscapes(v)`.
pub fn without_css_escapes(v: &str) -> String {
    jsr::replace(r"\\(?:[0-9a-fA-F]{1,6}[ \t]?|[^\n\r\f0-9a-fA-F])", "g", v, "x")
}

/// `isSafeValue(v)`.
pub fn is_safe_value(v: &str) -> bool {
    if jsr::test(r"\\[09]\s*$", "", v) {
        return false;
    }
    if jsr::test(r"<\/|[\u0000-\u0008\u000a-\u001f\u007f]|\/\*|!important|(^|\s)#(\s|$)", "i", v) {
        return false;
    }
    let outside = jsr::replace(r#""(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'"#, "g", &without_css_escapes(v), r#""""#);
    let outside = jsr::replace(r#"url\(data:[^\s"'()\\]*\)"#, "gi", &outside, "url()");
    if jsr::test(r"[;{}\\<>]", "", &outside) {
        return false;
    }
    let mut depth: i64 = 0;
    for c in outside.replace("\"\"", "").chars() {
        if c == '"' || c == '\'' {
            return false;
        }
        if c == '(' {
            depth += 1;
        }
        if c == ')' {
            depth -= 1;
            if depth < 0 {
                return false;
            }
        }
    }
    depth == 0
}
