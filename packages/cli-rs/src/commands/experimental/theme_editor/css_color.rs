//! Port of `foundation/color/css-color.mjs` (the CSS color reader: a CSS
//! color to RGB as CSS Color 4 reads it) and the color checks of
//! `api/theme-edit/_color.mjs` the editor reads values with.

use super::jsr;
use crate::js::jsmath;
use std::cell::Cell;

pub type Rgb = [f64; 3];

/// `Math.round(x)`.
pub fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// One CSS number, percentage or dimension (`cssNumber`), as the CSS
/// tokenizer reads one token: `{value, unit}` with the unit in lower case.
pub fn css_number(value: &str) -> Option<(f64, String)> {
    let v = jsr::trim(value);
    let m = jsr::exec(r"^([+-]?(?:\d+(?:\.\d+)?|\.\d+)(?:[eE][+-]?\d+)?)(%|-?(?:[a-zA-Z_]|[^\x00-\x7f])(?:[a-zA-Z0-9_-]|[^\x00-\x7f])*)?$", "", v)?;
    let n: f64 = m[1].as_deref()?.parse().ok()?;
    Some((n, m[2].clone().unwrap_or_default().to_lowercase()))
}

/// `splitTop(v, sep)`.
pub fn split_top(v: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth: i32 = 0;
    let mut cur = String::new();
    for c in v.chars() {
        if c == '(' {
            depth += 1;
        }
        if c == ')' {
            depth -= 1;
        }
        let hit = depth == 0 && if sep == ' ' { jsr::is_ws(c) } else { c == sep };
        if hit {
            if !jsr::trim(&cur).is_empty() || sep == ',' {
                out.push(std::mem::take(&mut cur));
            }
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    if !jsr::trim(&cur).is_empty() || sep == ',' {
        out.push(cur);
    }
    out.into_iter().filter(|x| sep == ',' || !jsr::trim(x).is_empty()).collect()
}

/// `hex(rgb)`.
pub fn hex(rgb: &Rgb) -> String {
    let mut s = String::from("#");
    for x in rgb {
        s.push_str(&format!("{:02x}", js_round(x.clamp(0.0, 255.0).max(0.0).min(255.0)) as i64));
    }
    s
}

pub const NAMED: [(&str, &str); 148] = [
    ("aliceblue", "#f0f8ff"), ("antiquewhite", "#faebd7"), ("aqua", "#00ffff"), ("aquamarine", "#7fffd4"), ("azure", "#f0ffff"), ("beige", "#f5f5dc"), ("bisque", "#ffe4c4"), ("black", "#000000"), ("blanchedalmond", "#ffebcd"), ("blue", "#0000ff"), ("blueviolet", "#8a2be2"), ("brown", "#a52a2a"), ("burlywood", "#deb887"), ("cadetblue", "#5f9ea0"), ("chartreuse", "#7fff00"), ("chocolate", "#d2691e"), ("coral", "#ff7f50"), ("cornflowerblue", "#6495ed"), ("cornsilk", "#fff8dc"), ("crimson", "#dc143c"), ("cyan", "#00ffff"), ("darkblue", "#00008b"), ("darkcyan", "#008b8b"), ("darkgoldenrod", "#b8860b"), ("darkgray", "#a9a9a9"), ("darkgreen", "#006400"), ("darkgrey", "#a9a9a9"), ("darkkhaki", "#bdb76b"), ("darkmagenta", "#8b008b"), ("darkolivegreen", "#556b2f"), ("darkorange", "#ff8c00"), ("darkorchid", "#9932cc"), ("darkred", "#8b0000"), ("darksalmon", "#e9967a"), ("darkseagreen", "#8fbc8f"), ("darkslateblue", "#483d8b"), ("darkslategray", "#2f4f4f"), ("darkslategrey", "#2f4f4f"), ("darkturquoise", "#00ced1"), ("darkviolet", "#9400d3"), ("deeppink", "#ff1493"), ("deepskyblue", "#00bfff"), ("dimgray", "#696969"), ("dimgrey", "#696969"), ("dodgerblue", "#1e90ff"), ("firebrick", "#b22222"), ("floralwhite", "#fffaf0"), ("forestgreen", "#228b22"), ("fuchsia", "#ff00ff"), ("gainsboro", "#dcdcdc"), ("ghostwhite", "#f8f8ff"), ("gold", "#ffd700"), ("goldenrod", "#daa520"), ("gray", "#808080"), ("green", "#008000"), ("greenyellow", "#adff2f"), ("grey", "#808080"), ("honeydew", "#f0fff0"), ("hotpink", "#ff69b4"), ("indianred", "#cd5c5c"), ("indigo", "#4b0082"), ("ivory", "#fffff0"), ("khaki", "#f0e68c"), ("lavender", "#e6e6fa"), ("lavenderblush", "#fff0f5"), ("lawngreen", "#7cfc00"), ("lemonchiffon", "#fffacd"), ("lightblue", "#add8e6"), ("lightcoral", "#f08080"), ("lightcyan", "#e0ffff"), ("lightgoldenrodyellow", "#fafad2"), ("lightgray", "#d3d3d3"), ("lightgreen", "#90ee90"), ("lightgrey", "#d3d3d3"), ("lightpink", "#ffb6c1"), ("lightsalmon", "#ffa07a"), ("lightseagreen", "#20b2aa"), ("lightskyblue", "#87cefa"), ("lightslategray", "#778899"), ("lightslategrey", "#778899"), ("lightsteelblue", "#b0c4de"), ("lightyellow", "#ffffe0"), ("lime", "#00ff00"), ("limegreen", "#32cd32"), ("linen", "#faf0e6"), ("magenta", "#ff00ff"), ("maroon", "#800000"), ("mediumaquamarine", "#66cdaa"), ("mediumblue", "#0000cd"), ("mediumorchid", "#ba55d3"), ("mediumpurple", "#9370db"), ("mediumseagreen", "#3cb371"), ("mediumslateblue", "#7b68ee"), ("mediumspringgreen", "#00fa9a"), ("mediumturquoise", "#48d1cc"), ("mediumvioletred", "#c71585"), ("midnightblue", "#191970"), ("mintcream", "#f5fffa"), ("mistyrose", "#ffe4e1"), ("moccasin", "#ffe4b5"), ("navajowhite", "#ffdead"), ("navy", "#000080"), ("oldlace", "#fdf5e6"), ("olive", "#808000"), ("olivedrab", "#6b8e23"), ("orange", "#ffa500"), ("orangered", "#ff4500"), ("orchid", "#da70d6"), ("palegoldenrod", "#eee8aa"), ("palegreen", "#98fb98"), ("paleturquoise", "#afeeee"), ("palevioletred", "#db7093"), ("papayawhip", "#ffefd5"), ("peachpuff", "#ffdab9"), ("peru", "#cd853f"), ("pink", "#ffc0cb"), ("plum", "#dda0dd"), ("powderblue", "#b0e0e6"), ("purple", "#800080"), ("rebeccapurple", "#663399"), ("red", "#ff0000"), ("rosybrown", "#bc8f8f"), ("royalblue", "#4169e1"), ("saddlebrown", "#8b4513"), ("salmon", "#fa8072"), ("sandybrown", "#f4a460"), ("seagreen", "#2e8b57"), ("seashell", "#fff5ee"), ("sienna", "#a0522d"), ("silver", "#c0c0c0"), ("skyblue", "#87ceeb"), ("slateblue", "#6a5acd"), ("slategray", "#708090"), ("slategrey", "#708090"), ("snow", "#fffafa"), ("springgreen", "#00ff7f"), ("steelblue", "#4682b4"), ("tan", "#d2b48c"), ("teal", "#008080"), ("thistle", "#d8bfd8"), ("tomato", "#ff6347"), ("turquoise", "#40e0d0"), ("violet", "#ee82ee"), ("wheat", "#f5deb3"), ("white", "#ffffff"), ("whitesmoke", "#f5f5f5"), ("yellow", "#ffff00"), ("yellowgreen", "#9acd32"),
];

/// `namedColorHex(name)`.
pub fn named_color_hex(name: &str) -> Option<&'static str> {
    NAMED.iter().find(|(n, _)| *n == name).map(|(_, h)| *h)
}

pub const CSS_WIDE: [&str; 5] = ["inherit", "initial", "unset", "revert", "revert-layer"];
pub const KEYWORDS: [&str; 7] = ["transparent", "currentcolor", "inherit", "initial", "unset", "revert", "revert-layer"];
pub const SYSTEM: [&str; 19] = ["accentcolor", "accentcolortext", "activetext", "buttonborder", "buttonface", "buttontext", "canvas", "canvastext", "field", "fieldtext", "graytext", "highlight", "highlighttext", "linktext", "mark", "marktext", "selecteditem", "selecteditemtext", "visitedtext"];
pub const FUNCTIONS: &str = r"^(rgb|rgba|hsl|hsla|hwb|lab|lch|oklab|oklch|color|color-mix|light-dark)\(.+\)$";
pub const FIXED: &str = r"^(rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)$";
pub const COLOR_SPACES: [&str; 9] = ["srgb", "srgb-linear", "display-p3", "a98-rgb", "prophoto-rgb", "rec2020", "xyz", "xyz-d50", "xyz-d65"];
pub const MIX_SPACES: [&str; 6] = ["srgb", "srgb-linear", "xyz", "xyz-d65", "oklab", "oklch"];

thread_local! {
    static CLIPPED: Cell<bool> = const { Cell::new(false) };
}

const GAMUT_SLACK: f64 = 0.0005;

fn from_linear(lin: [f64; 3]) -> Rgb {
    let mut out = [0.0; 3];
    for (i, c) in lin.iter().enumerate() {
        if *c < -GAMUT_SLACK || *c > 1.0 + GAMUT_SLACK {
            CLIPPED.with(|x| x.set(true));
        }
        let v = c.max(0.0).min(1.0);
        out[i] = 255.0 * if v <= 0.0031308 { 12.92 * v } else { 1.055 * jsmath::pow(v, 1.0 / 2.4) - 0.055 };
    }
    out
}

fn sign(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        v
    }
}

fn d50_to_d65(c: [f64; 3]) -> [f64; 3] {
    let [x, y, z] = c;
    [
        0.955473421488075 * x - 0.02309845494876471 * y + 0.06325924320057072 * z,
        -0.0283697093338637 * x + 1.0099953980813041 * y + 0.021041441191917323 * z,
        0.012314014864481998 * x - 0.020507649298898964 * y + 1.330365926242124 * z,
    ]
}

fn rgb_space(space: &str) -> Option<(fn(f64) -> f64, [[f64; 3]; 3], bool)> {
    fn p3(v: f64) -> f64 {
        if v.abs() <= 0.04045 {
            v / 12.92
        } else {
            sign(v) * jsmath::pow((v.abs() + 0.055) / 1.055, 2.4)
        }
    }
    fn a98(v: f64) -> f64 {
        sign(v) * jsmath::pow(v.abs(), 563.0 / 256.0)
    }
    fn rec(v: f64) -> f64 {
        let a = 1.09929682680944;
        let b = 0.018053968510807;
        if v.abs() < b * 4.5 {
            v / 4.5
        } else {
            sign(v) * jsmath::pow((v.abs() + a - 1.0) / a, 1.0 / 0.45)
        }
    }
    fn pro(v: f64) -> f64 {
        if v.abs() <= 16.0 / 512.0 {
            v / 16.0
        } else {
            sign(v) * jsmath::pow(v.abs(), 1.8)
        }
    }
    Some(match space {
        "display-p3" => (p3 as fn(f64) -> f64, [[0.4865709486482162, 0.26566769316909306, 0.1982172852343625], [0.2289745640697488, 0.6917385218365064, 0.079286914093745], [0.0, 0.04511338185890264, 1.043944368900976]], false),
        "a98-rgb" => (a98, [[0.5766690429101305, 0.1855582379065463, 0.1882286462349947], [0.29734497525053605, 0.6273635662554661, 0.0752914584939979], [0.02703136138641234, 0.07068885253582723, 0.9913375368376388]], false),
        "rec2020" => (rec, [[0.6369580483012914, 0.14461690358620832, 0.1688809751641721], [0.2627002120112671, 0.6779980715188708, 0.05930171646986196], [0.0, 0.028072693049087428, 1.060985057710791]], false),
        "prophoto-rgb" => (pro, [[0.7977604896723027, 0.13518583717574031, 0.0313493495815248], [0.2880711282292934, 0.7118432178101014, 0.00008565396060525902], [0.0, 0.0, 0.8251046025104601]], true),
        _ => return None,
    })
}

#[derive(Clone, Copy)]
struct Num {
    n: f64,
    unit: &'static str,
}

fn unit_of(u: &str) -> Option<&'static str> {
    Some(match u {
        "" => "",
        "%" => "%",
        "deg" => "deg",
        "grad" => "grad",
        "rad" => "rad",
        "turn" => "turn",
        _ => return None,
    })
}

fn num(part: &str, modern: bool) -> Option<Num> {
    if modern && part.to_lowercase() == "none" {
        return Some(Num { n: 0.0, unit: "" });
    }
    let (v, u) = css_number(part)?;
    Some(Num { n: v, unit: unit_of(&u)? })
}

fn args(f: &str, body: &str) -> Option<(Vec<Num>, f64)> {
    let legacy = body.contains(',');
    let channels: Vec<String>;
    let mut alpha: Option<String> = None;
    if legacy {
        if !jsr::test("^(rgba?|hsla?)$", "i", f) || body.contains('/') {
            return None;
        }
        let parts: Vec<String> = body.split(',').map(|x| jsr::trim(x).to_string()).collect();
        if parts.len() != 3 && parts.len() != 4 {
            return None;
        }
        if parts.iter().any(|x| x.is_empty() || jsr::test(r"\s", "", x)) {
            return None;
        }
        channels = parts[..3].to_vec();
        alpha = parts.get(3).cloned();
    } else {
        let pieces: Vec<&str> = body.split('/').collect();
        if pieces.len() > 2 {
            return None;
        }
        channels = jsr::split(r"\s+", "", jsr::trim(pieces[0])).into_iter().filter(|s| !s.is_empty()).collect();
        if let Some(r) = pieces.get(1) {
            let a = jsr::trim(r).to_string();
            if a.is_empty() || jsr::test(r"\s", "", &a) {
                return None;
            }
            alpha = Some(a);
        }
    }
    if channels.len() != 3 {
        return None;
    }
    let read: Vec<Num> = channels.iter().map(|x| num(x, !legacy)).collect::<Option<Vec<_>>>()?;
    if legacy {
        let units: Vec<&str> = read.iter().map(|x| x.unit).collect();
        let ok = if jsr::test("^rgba?$", "i", f) { units.iter().all(|u| u.is_empty()) || units.iter().all(|u| *u == "%") } else { ["", "deg", "grad", "rad", "turn"].contains(&units[0]) && units[1] == "%" && units[2] == "%" };
        if !ok {
            return None;
        }
    }
    let mut a = 1.0;
    if let Some(al) = alpha {
        let v = num(&al, !legacy)?;
        if !v.unit.is_empty() && v.unit != "%" {
            return None;
        }
        a = (if v.unit == "%" { v.n / 100.0 } else { v.n }).min(1.0).max(0.0);
    }
    Some((read, a))
}

fn degrees(h: Num) -> f64 {
    let d = match h.unit {
        "turn" => h.n * 360.0,
        "rad" => (h.n * 180.0) / std::f64::consts::PI,
        "grad" => h.n * 0.9,
        _ => h.n,
    };
    ((d % 360.0) + 360.0) % 360.0
}

fn amount(v: Num, full: f64) -> f64 {
    if v.unit == "%" {
        (v.n / 100.0) * full
    } else {
        v.n
    }
}

fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    lo.max(hi.min(v))
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> Rgb {
    let f = |n: f64| {
        let k = (n + h / 30.0) % 12.0;
        l - s * l.min(1.0 - l) * (-1.0f64).max((k - 3.0).min(9.0 - k).min(1.0))
    };
    [f(0.0) * 255.0, f(8.0) * 255.0, f(4.0) * 255.0]
}

fn lab_to_rgb(l: f64, a: f64, b: f64) -> Rgb {
    let fy = (l + 16.0) / 116.0;
    let fx = fy + a / 500.0;
    let fz = fy - b / 200.0;
    let e = 216.0 / 24389.0;
    let k = 24389.0 / 27.0;
    let x = ((if jsmath::pow(fx, 3.0) > e { jsmath::pow(fx, 3.0) } else { (116.0 * fx - 16.0) / k }) * 0.3457) / 0.3585;
    let y = if l > k * e { jsmath::pow(fy, 3.0) } else { l / k };
    let z = ((if jsmath::pow(fz, 3.0) > e { jsmath::pow(fz, 3.0) } else { (116.0 * fz - 16.0) / k }) * (1.0 - 0.3457 - 0.3585)) / 0.3585;
    from_linear([
        3.1341359569958707 * x - 1.6173863321612538 * y - 0.4906619460083532 * z,
        -0.978795502912089 * x + 1.916254567259524 * y + 0.03344273116131949 * z,
        0.07195537988411677 * x - 0.2289768264158322 * y + 1.405386058324125 * z,
    ])
}

/// `oklabToLinearRgb(l, a, b)`.
pub fn oklab_to_linear_rgb(lightness: f64, a: f64, b: f64) -> [f64; 3] {
    let l_root = lightness + 0.3963377774 * a + 0.2158037573 * b;
    let m_root = lightness - 0.1055613458 * a - 0.0638541728 * b;
    let s_root = lightness - 0.0894841775 * a - 1.291485548 * b;
    let l = jsmath::pow(l_root, 3.0);
    let m = jsmath::pow(m_root, 3.0);
    let s = jsmath::pow(s_root, 3.0);
    [4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s, -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s, -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s]
}

fn oklab_to_rgb(l: f64, a: f64, b: f64) -> Rgb {
    from_linear(oklab_to_linear_rgb(l, a, b))
}

fn color_space_to_rgb(space: &str, c: [f64; 3]) -> Rgb {
    if space == "srgb" {
        return [clamp(c[0], 0.0, 1.0) * 255.0, clamp(c[1], 0.0, 1.0) * 255.0, clamp(c[2], 0.0, 1.0) * 255.0];
    }
    if space == "srgb-linear" {
        return from_linear(c);
    }
    let xyz = if space == "xyz" || space == "xyz-d65" {
        c
    } else if space == "xyz-d50" {
        d50_to_d65(c)
    } else {
        let (lin_f, m, d50) = rgb_space(space).expect("rgb space");
        let lin = [lin_f(c[0]), lin_f(c[1]), lin_f(c[2])];
        let t = [m[0][0] * lin[0] + m[0][1] * lin[1] + m[0][2] * lin[2], m[1][0] * lin[0] + m[1][1] * lin[1] + m[1][2] * lin[2], m[2][0] * lin[0] + m[2][1] * lin[1] + m[2][2] * lin[2]];
        if d50 {
            d50_to_d65(t)
        } else {
            t
        }
    };
    let [x, y, z] = xyz;
    from_linear([
        3.2409699419045226 * x - 1.537383177570094 * y - 0.4986107602930034 * z,
        -0.9692436362808796 * x + 1.8759675015077202 * y + 0.04155505740717559 * z,
        0.05563007969699366 * x - 0.20397695888897652 * y + 1.0569715142428786 * z,
    ])
}

fn polar(c: f64, h: f64) -> (f64, f64) {
    (c * jsmath::cos((h * std::f64::consts::PI) / 180.0), c * jsmath::sin((h * std::f64::consts::PI) / 180.0))
}

/// `srgbToLinear(c)`.
pub fn srgb_to_linear(c: f64) -> f64 {
    let v = c / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        jsmath::pow((v + 0.055) / 1.055, 2.4)
    }
}

fn linear_to_oklab(lin: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = lin;
    let l = jsmath::cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
    let m = jsmath::cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
    let s = jsmath::cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
    [0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s, 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s]
}

/// `oklabOf(rgb)`.
pub fn oklab_of(rgb: &Rgb) -> [f64; 3] {
    linear_to_oklab([srgb_to_linear(rgb[0]), srgb_to_linear(rgb[1]), srgb_to_linear(rgb[2])])
}

/// `mixSide(side)`: the color and its share.
pub fn mix_side(side: &str) -> (String, Option<f64>) {
    let words = split_top(jsr::trim(side), ' ');
    let share = |w: Option<&String>| -> Option<f64> {
        let w = w?;
        let plain = jsr::group(r"^calc\(\s*(.*?)\s*\)$", "i", w, 1).unwrap_or_else(|| w.clone());
        if let Some((v, u)) = css_number(&plain) {
            return if u == "%" { Some(v) } else { None };
        }
        let m = jsr::exec(r"^(\S+)\s*([*/+-])\s*(\S+)$", "", &plain)?;
        let a = css_number(m[1].as_deref()?)?;
        let b = css_number(m[3].as_deref()?)?;
        let pct = |x: &(f64, String)| x.1 == "%";
        let pn = |x: &(f64, String)| x.1.is_empty();
        let op = m[2].as_deref()?;
        let r = if op == "+" || op == "-" {
            if pct(&a) && pct(&b) {
                Some(if op == "+" { a.0 + b.0 } else { a.0 - b.0 })
            } else {
                None
            }
        } else if op == "*" {
            if (pct(&a) && pn(&b)) || (pn(&a) && pct(&b)) {
                Some(a.0 * b.0)
            } else {
                None
            }
        } else if pct(&a) && pn(&b) && b.0 != 0.0 {
            Some(a.0 / b.0)
        } else {
            None
        };
        r.filter(|x| x.is_finite())
    };
    if words.len() < 2 {
        return (jsr::trim(side).to_string(), None);
    }
    if let Some(last) = share(words.last()) {
        return (words[..words.len() - 1].join(" "), Some(last));
    }
    if let Some(first) = share(words.first()) {
        return (words[1..].join(" "), Some(first));
    }
    (jsr::trim(side).to_string(), None)
}

/// `mixColor(inner, approx)`.
pub fn mix_color(inner: &str, approx: bool) -> Option<(Rgb, f64)> {
    let a: Vec<String> = split_top(inner, ',').iter().map(|x| jsr::trim(x).to_string()).collect();
    if a.len() != 3 {
        return None;
    }
    let sp = jsr::exec(r"^in\s+([a-z0-9-]+)(?:\s+(shorter|longer|increasing|decreasing)\s+hue)?$", "i", &a[0]);
    let space = sp.as_ref().and_then(|m| m[1].clone()).unwrap_or_default().to_lowercase();
    if !MIX_SPACES.contains(&space.as_str()) && !approx {
        return None;
    }
    let hue_way = sp.as_ref().and_then(|m| m[2].clone()).unwrap_or_else(|| "shorter".into()).to_lowercase();
    let mix_in = if MIX_SPACES.contains(&space.as_str()) { space.clone() } else { "oklab".into() };
    let sides: Vec<(Option<(Rgb, f64)>, Option<f64>)> = a[1..]
        .iter()
        .map(|x| {
            let (color, pct) = mix_side(x);
            (read_color(&color), pct)
        })
        .collect();
    if sides.iter().any(|x| x.1.map(|p| !(0.0..=100.0).contains(&p)).unwrap_or(false)) {
        return None;
    }
    if sides.iter().any(|x| x.0.is_none()) {
        return None;
    }
    let (mut p1, mut p2) = (sides[0].1, sides[1].1);
    match (p1, p2) {
        (None, None) => {
            p1 = Some(50.0);
            p2 = Some(50.0);
        }
        (None, Some(b)) => p1 = Some(100.0 - b),
        (Some(a1), None) => p2 = Some(100.0 - a1),
        _ => {}
    }
    let total = p1.unwrap() + p2.unwrap();
    if !(total > 0.0) {
        return None;
    }
    let w2 = p2.unwrap() / total;
    let w1 = 1.0 - w2;
    let (ca, cb) = (sides[0].0.unwrap(), sides[1].0.unwrap());
    let into = |rgb: &Rgb| -> [f64; 3] {
        if mix_in == "srgb" {
            return [rgb[0] / 255.0, rgb[1] / 255.0, rgb[2] / 255.0];
        }
        let lin = [srgb_to_linear(rgb[0]), srgb_to_linear(rgb[1]), srgb_to_linear(rgb[2])];
        if mix_in == "srgb-linear" {
            return lin;
        }
        if mix_in == "xyz" || mix_in == "xyz-d65" {
            return [
                0.41239079926595934 * lin[0] + 0.357584339383878 * lin[1] + 0.1804807884018343 * lin[2],
                0.21263900587151027 * lin[0] + 0.715168678767756 * lin[1] + 0.07219231536073371 * lin[2],
                0.01933081871559182 * lin[0] + 0.11919477979462598 * lin[1] + 0.9505321522496607 * lin[2],
            ];
        }
        let lab = linear_to_oklab(lin);
        if mix_in == "oklab" {
            return lab;
        }
        let c = jsmath::hypot(&[lab[1], lab[2]]);
        [lab[0], c, if c < 1e-6 { f64::NAN } else { (jsmath::atan2(lab[2], lab[1]) * 180.0) / std::f64::consts::PI }]
    };
    let back = |v: [f64; 3]| -> Rgb {
        match mix_in.as_str() {
            "srgb" => [clamp(v[0], 0.0, 1.0) * 255.0, clamp(v[1], 0.0, 1.0) * 255.0, clamp(v[2], 0.0, 1.0) * 255.0],
            "srgb-linear" => from_linear(v),
            "xyz" | "xyz-d65" => color_space_to_rgb("xyz-d65", v),
            "oklab" => oklab_to_rgb(v[0], v[1], v[2]),
            _ => {
                let h = (v[2] * std::f64::consts::PI) / 180.0;
                oklab_to_rgb(v[0], v[1] * jsmath::cos(h), v[1] * jsmath::sin(h))
            }
        }
    };
    let x = into(&ca.0);
    let y = into(&cb.0);
    let alpha = ca.1 * w1 + cb.1 * w2;
    let mut out = [0.0; 3];
    for i in 0..3 {
        if mix_in == "oklch" && i == 2 {
            let h1 = if x[2].is_nan() { y[2] } else { x[2] };
            let mut h2 = if y[2].is_nan() { x[2] } else { y[2] };
            if h1.is_nan() {
                out[i] = 0.0;
                continue;
            }
            let d = h2 - h1;
            if hue_way == "shorter" && d.abs() > 180.0 {
                h2 += if d > 0.0 { -360.0 } else { 360.0 };
            }
            if hue_way == "longer" && d.abs() < 180.0 && d != 0.0 {
                h2 += if d > 0.0 { -360.0 } else { 360.0 };
            }
            if hue_way == "increasing" && h2 < h1 {
                h2 += 360.0;
            }
            if hue_way == "decreasing" && h2 > h1 {
                h2 -= 360.0;
            }
            out[i] = h1 * w1 + h2 * w2;
            continue;
        }
        let mixed = x[i] * ca.1 * w1 + y[i] * cb.1 * w2;
        out[i] = if alpha > 0.0 { mixed / alpha } else { 0.0 };
    }
    Some((back(out), alpha * (total / 100.0).min(1.0)))
}

fn relative_channels(name: &str) -> Option<&'static str> {
    Some(match name {
        "rgb" | "rgba" => "r g b",
        "hsl" | "hsla" => "h s l",
        "hwb" => "h w b",
        "lab" | "oklab" => "l a b",
        "lch" | "oklch" => "l c h",
        _ => return None,
    })
}

/// `readColor(s)`: a fixed CSS color (`s` trimmed), or None.
pub fn read_color(s: &str) -> Option<(Rgb, f64)> {
    CLIPPED.with(|x| x.set(false));
    if let Some(m) = jsr::exec(r"^#([0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$", "i", s) {
        let mut h = m[1].clone().unwrap();
        if h.len() <= 4 {
            h = h.chars().flat_map(|c| [c, c]).collect();
        }
        let n = i64::from_str_radix(&h[..6], 16).ok()?;
        let alpha = if h.len() == 8 { i64::from_str_radix(&h[6..], 16).ok()? as f64 / 255.0 } else { 1.0 };
        return Some(([((n >> 16) & 255) as f64, ((n >> 8) & 255) as f64, (n & 255) as f64], alpha));
    }
    if let Some(named) = named_color_hex(&s.to_lowercase()) {
        return read_color(named);
    }
    let f = jsr::exec(r"^([a-z-]+)\((.*)\)$", "i", s);
    if let Some(f) = &f {
        let name = f[1].clone().unwrap().to_lowercase();
        let body = f[2].clone().unwrap_or_default();
        if name == "color-mix" {
            return mix_color(&body, false);
        }
        if name == "light-dark" {
            let halves: Vec<String> = split_top(&body, ',').iter().map(|x| jsr::trim(x).to_string()).collect();
            let reads: Vec<Option<(Rgb, f64)>> = halves.iter().map(|x| read_color(x)).collect();
            if halves.len() == 2 {
                if let (Some(a), Some(b)) = (reads[0], reads[1]) {
                    if hex(&a.0) == hex(&b.0) && a.1 == b.1 {
                        return Some(a);
                    }
                }
            }
            return None;
        }
        let rel = jsr::exec(r"^from\s+(.+?)\s+([a-z]+)\s+([a-z]+)\s+([a-z]+)(?:\s*\/\s*([a-z]+))?$", "i", jsr::trim(&body));
        if let (Some(rel), Some(keep)) = (rel, relative_channels(&name)) {
            let kept = [rel[2].clone().unwrap(), rel[3].clone().unwrap(), rel[4].clone().unwrap()].iter().map(|x| x.to_lowercase()).collect::<Vec<_>>().join(" ") == keep && rel[5].as_deref().map(|x| x.to_lowercase() == "alpha").unwrap_or(true);
            return if kept { read_color(rel[1].as_deref().unwrap()) } else { None };
        }
    }
    let f = f?;
    if !jsr::test(FIXED, "i", f[1].as_deref().unwrap()) {
        return None;
    }
    let name = f[1].clone().unwrap().to_lowercase();
    let body = f[2].clone().unwrap_or_default();
    if name == "color" {
        let cm = jsr::exec(r"^\s*([a-z0-9-]+)\s+(.*)$", "i", &body)?;
        let space = cm[1].clone().unwrap().to_lowercase();
        if !COLOR_SPACES.contains(&space.as_str()) {
            return None;
        }
        let (ch, alpha) = args("color", cm[2].as_deref().unwrap_or(""))?;
        if ch.iter().any(|c| !c.unit.is_empty() && c.unit != "%") {
            return None;
        }
        return Some((color_space_to_rgb(&space, [amount(ch[0], 1.0), amount(ch[1], 1.0), amount(ch[2], 1.0)]), alpha));
    }
    let (ch, alpha) = args(&name, &body)?;
    let (x, y, z) = (ch[0], ch[1], ch[2]);
    let rgb = match name.as_str() {
        "rgb" | "rgba" => [amount(x, 255.0), amount(y, 255.0), amount(z, 255.0)],
        "hsl" | "hsla" => hsl_to_rgb(degrees(x), clamp(amount(y, 100.0) / 100.0, 0.0, 1.0), clamp(amount(z, 100.0) / 100.0, 0.0, 1.0)),
        "hwb" => {
            let w = clamp(amount(y, 100.0) / 100.0, 0.0, 1.0);
            let b = clamp(amount(z, 100.0) / 100.0, 0.0, 1.0);
            if w + b >= 1.0 {
                let g = (w / (w + b)) * 255.0;
                [g, g, g]
            } else {
                let base = hsl_to_rgb(degrees(x), 1.0, 0.5);
                [(base[0] / 255.0) * (1.0 - w - b) * 255.0 + w * 255.0, (base[1] / 255.0) * (1.0 - w - b) * 255.0 + w * 255.0, (base[2] / 255.0) * (1.0 - w - b) * 255.0 + w * 255.0]
            }
        }
        "lab" => lab_to_rgb(clamp(amount(x, 100.0), 0.0, 100.0), amount(y, 125.0), amount(z, 125.0)),
        "lch" => {
            let (a, b) = polar(amount(y, 150.0).max(0.0), degrees(z));
            lab_to_rgb(clamp(amount(x, 100.0), 0.0, 100.0), a, b)
        }
        "oklab" => oklab_to_rgb(clamp(amount(x, 1.0), 0.0, 1.0), amount(y, 0.4), amount(z, 0.4)),
        _ => {
            let (a, b) = polar(amount(y, 0.4).max(0.0), degrees(z));
            oklab_to_rgb(clamp(amount(x, 1.0), 0.0, 1.0), a, b)
        }
    };
    Some((rgb, alpha))
}

/// `parseColor(value)`.
pub fn parse_color(value: &str) -> Option<Rgb> {
    read_color(jsr::trim(value)).map(|r| r.0)
}

/// `isClipped(value)`.
pub fn is_clipped(value: &str) -> bool {
    read_color(jsr::trim(value)).is_some() && CLIPPED.with(|x| x.get())
}

/// `alphaOf(value)`.
pub fn alpha_of(value: &str) -> f64 {
    let s = jsr::trim(value);
    if jsr::test("^transparent$", "i", s) {
        return 0.0;
    }
    if let Some(r) = read_color(s) {
        return r.1;
    }
    if let Some(h) = jsr::group(r"^#([0-9a-f]{4}|[0-9a-f]{8})$", "i", s, 1) {
        let a: String = if h.len() == 4 { h[3..].repeat(2) } else { h[6..].to_string() };
        return i64::from_str_radix(&a, 16).unwrap_or(0) as f64 / 255.0;
    }
    let m = jsr::exec(r"\/\s*(-?[\d.]+)(%?)\s*\)$", "", s).or_else(|| jsr::exec(r"^(?:rgba|hsla)\((?:[^,]*,){3}\s*(-?[\d.]+)(%?)\s*\)$", "i", s));
    let Some(m) = m else { return 1.0 };
    let n = js_number(m[1].as_deref().unwrap_or("")) / if m[2].as_deref().unwrap_or("").is_empty() { 1.0 } else { 100.0 };
    n.min(1.0).max(0.0)
}

/// A value no fixed color reads, said (`colorProblem(value)`'s result).
pub struct ColorProblem {
    pub kind: &'static str,
    pub message: String,
    pub opaque: Option<String>,
}

fn js_fixed3(x: f64) -> String {
    crate::json::js_number_to_string(js_round(x * 1000.0) / 1000.0)
}

/// `colorProblem(value)` (`_color.mjs`).
pub fn color_problem(value: &str) -> Option<ColorProblem> {
    let s = jsr::trim(value).to_string();
    let read = read_color(&s);
    if let Some((rgb, alpha)) = read {
        if alpha >= 1.0 {
            return None;
        }
        let a = js_round(alpha * 1000.0) / 1000.0;
        return Some(ColorProblem {
            kind: "translucent",
            message: format!("is {}, and a color needs to be opaque to generate shades from", if a >= 1.0 { "not fully opaque".to_string() } else { format!("see-through (opacity {})", js_fixed3(alpha)) }),
            opaque: Some(hex(&rgb)),
        });
    }
    let lower = s.to_lowercase();
    if SYSTEM.contains(&lower.as_str()) {
        return Some(ColorProblem { kind: "system", message: "is a system color: it follows the user's device, so no shades can be generated from it. Give a fixed color".into(), opaque: None });
    }
    let f = jsr::exec(r"^([a-z-]+)\((.*)\)$", "i", &s);
    if let Some(f) = &f {
        let name = f[1].clone().unwrap();
        let body = f[2].clone().unwrap_or_default();
        if name.to_lowercase() == "color" {
            let space = jsr::group(r"^\s*([a-z0-9-]+)\s", "i", &body, 1).map(|x| x.to_lowercase());
            if let Some(space) = space {
                if !COLOR_SPACES.contains(&space.as_str()) && !jsr::test(r"var\(|calc\(|\bfrom\b", "i", &body) {
                    return Some(ColorProblem { kind: "space", message: format!("uses the {space} color space, and color() is read in {} only", COLOR_SPACES.join(", ")), opaque: None });
                }
            }
        }
        if jsr::test(FIXED, "i", &name) && !jsr::test(r"var\(|calc\(|env\(|\bfrom\b", "i", &body) {
            return Some(ColorProblem { kind: "malformed", message: "is not a valid CSS color".into(), opaque: None });
        }
        if name.to_lowercase() == "color-mix" && !jsr::test(r"var\(|env\(", "i", &body) {
            let parts: Vec<String> = split_top(&body, ',').iter().map(|x| jsr::trim(x).to_string()).collect();
            let space = parts.first().cloned().unwrap_or_default();
            let sides: Vec<(String, Option<f64>)> = parts.iter().skip(1).map(|x| mix_side(x)).collect();
            if sides.iter().any(|x| x.1.map(|p| !(0.0..=100.0).contains(&p)).unwrap_or(false)) {
                let mut items = vec![space.clone()];
                for (c, p) in &sides {
                    items.push(match p {
                        None => c.clone(),
                        Some(p) => format!("{c} {}%", crate::json::js_number_to_string(p.min(100.0).max(0.0))),
                    });
                }
                let near = mix_color(&items.join(", "), false);
                return Some(ColorProblem { kind: "malformed", message: "has a color-mix() share outside 0% to 100%, which CSS does not take".into(), opaque: near.map(|n| hex(&n.0)) });
            }
            let near = mix_color(&body, true);
            return Some(ColorProblem {
                kind: "unfixed",
                message: format!(
                    "is a color-mix() this editor does not work out (it mixes in {}, from colors with fixed values){}: give the mixed color itself",
                    MIX_SPACES.join(", "),
                    near.map(|n| format!("; mixed in oklab it is about {}", hex(&n.0))).unwrap_or_default()
                ),
                opaque: near.map(|n| hex(&n.0)),
            });
        }
        if let Some(rel) = jsr::exec(r"^from\s+(.+?)\s+\S+\s+\S+\s+\S+(\s*\/.*)?$", "i", jsr::trim(&body)) {
            if !jsr::test(r"var\(|env\(", "i", &body) {
                let origin = read_color(rel[1].as_deref().unwrap_or(""));
                return Some(ColorProblem {
                    kind: "unfixed",
                    message: format!("is a relative color that changes its channels, which this editor does not work out{}: give the color itself", origin.map(|o| format!(" (it starts from {})", hex(&o.0))).unwrap_or_default()),
                    opaque: origin.map(|o| hex(&o.0)),
                });
            }
        }
    }
    if is_color_value(&s) {
        return Some(ColorProblem { kind: "unfixed", message: "has no fixed color, so no shades can be generated from it".into(), opaque: None });
    }
    Some(ColorProblem { kind: "unknown", message: "is not a CSS color".into(), opaque: None })
}

/// `isColorValue(v)`.
pub fn is_color_value(v: &str) -> bool {
    let s = jsr::trim(v);
    if let Some(f) = jsr::exec(r"^([a-z-]+)\((.*)\)$", "i", s) {
        let name = f[1].clone().unwrap();
        let body = f[2].clone().unwrap_or_default();
        if jsr::test(FIXED, "i", &name) && !jsr::test(r"var\(|calc\(|env\(|\bfrom\b", "i", &body) {
            return read_color(s).is_some() || (name.to_lowercase() == "color" && !COLOR_SPACES.contains(&jsr::group(r"^\s*([a-z0-9-]+)\s", "i", &body, 1).unwrap_or_default().to_lowercase().as_str()) && jsr::test(r"^\s*[a-z0-9-]+(\s+\S+){3}(\s*\/\s*\S+)?\s*$", "i", &body));
        }
    }
    let lower = s.to_lowercase();
    jsr::test(r"^#([0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$", "i", s)
        || jsr::test(FUNCTIONS, "i", s)
        || jsr::test(r"^var\(\s*--[a-z0-9-]+\s*\)$", "i", s)
        || jsr::exec(r"^var\(\s*--[a-z0-9-]+\s*,\s*(.+)\)$", "i", s).map(|m| is_color_value(m[1].as_deref().unwrap_or(""))).unwrap_or(false)
        || named_color_hex(&lower).is_some()
        || KEYWORDS.contains(&lower.as_str())
        || SYSTEM.contains(&lower.as_str())
}

/// `Number(text)` for a decimal written as the patterns here capture it.
fn js_number(text: &str) -> f64 {
    if text.is_empty() {
        return 0.0;
    }
    text.parse::<f64>().unwrap_or(f64::NAN)
}

/// `compositeOver(over, alpha, under)`.
pub fn composite_over(over: &Rgb, alpha: f64, under: &Rgb) -> Rgb {
    [0, 1, 2].map(|n| over[n] * alpha + under[n] * (1.0 - alpha))
}

/// `ratio(a, b)`: the WCAG contrast ratio of two colors.
pub fn ratio(a: &Rgb, b: &Rgb) -> f64 {
    use crate::commands::theme_build::palette::color::luminance;
    let (x, y) = (luminance(&hex(a)), luminance(&hex(b)));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// `withoutCssEscapes(v)`: each CSS escape as one plain character.
pub fn without_css_escapes(v: &str) -> String {
    jsr::replace(r"\\(?:[0-9a-fA-F]{1,6}[ \t]?|[^\n\r\f0-9a-fA-F])", "g", v, "x")
}
