//! The CSS color reader: a CSS color to RGB as CSS Color 4 reads it, and
//! its relative luminance (port of `foundation/color/css-color.mjs`, the
//! part a render reads: `parseColor`, `alphaOf`, `relativeLuminance`).

use crate::js::jsmath;

pub type Rgb = [f64; 3];

/// One CSS number, percentage or dimension, read as the browser's
/// tokenizer reads it (`1.5e0`, `+1.5`, `15E-1`, `1.5EM`; never `50.%`).
pub fn css_number(value: &str) -> Option<(f64, String)> {
    let v = crate::commands::gap_report::api::js_trim(value);
    let b = v.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let int_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut digits = i > int_start;
    if i + 1 < b.len() && b[i] == b'.' && b[i + 1].is_ascii_digit() {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        digits = true;
    }
    if !digits {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        if j < b.len() && b[j].is_ascii_digit() {
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            i = j;
        }
    }
    let number: f64 = v[..i].parse().ok()?;
    let rest = &v[i..];
    if rest.is_empty() {
        return Some((number, String::new()));
    }
    if rest == "%" {
        return Some((number, "%".into()));
    }
    let unit = regress::Regex::new(r"^-?[A-Za-z_][A-Za-z0-9_-]*$").unwrap();
    if unit.find(rest).is_some() {
        return Some((number, rest.to_lowercase()));
    }
    None
}

/// A value split at `sep` outside brackets.
pub fn split_top(v: &str, sep: char) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in v.chars() {
        if c == '(' {
            depth += 1;
        }
        if c == ')' {
            depth -= 1;
        }
        let splits = if sep == ' ' { c.is_whitespace() } else { c == sep };
        if depth == 0 && splits {
            if !cur.trim().is_empty() || sep == ',' {
                out.push(cur.clone());
            }
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    if !cur.trim().is_empty() || sep == ',' {
        out.push(cur);
    }
    out.into_iter().filter(|x| sep == ',' || !x.trim().is_empty()).collect()
}

fn oklab_to_linear_rgb(lightness: f64, a: f64, b: f64) -> Rgb {
    let l_root = lightness + 0.3963377774 * a + 0.2158037573 * b;
    let m_root = lightness - 0.1055613458 * a - 0.0638541728 * b;
    let s_root = lightness - 0.0894841775 * a - 1.291485548 * b;
    let l = jsmath::pow(l_root, 3.0);
    let m = jsmath::pow(m_root, 3.0);
    let s = jsmath::pow(s_root, 3.0);
    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
    ]
}

/// An sRGB channel (0..255) in linear light.
pub fn srgb_to_linear(c: f64) -> f64 {
    let v = c / 255.0;
    if v <= 0.04045 { v / 12.92 } else { jsmath::pow((v + 0.055) / 1.055, 2.4) }
}

/// The WCAG relative luminance of an sRGB color, from 0 to 1.
pub fn relative_luminance(rgb: Rgb) -> f64 {
    0.2126 * srgb_to_linear(rgb[0]) + 0.7152 * srgb_to_linear(rgb[1]) + 0.0722 * srgb_to_linear(rgb[2])
}

fn hex(rgb: Rgb) -> String {
    format!("#{}", rgb.iter().map(|x| format!("{:02x}", crate::commands::theme_build::palette::color::js_round(x.clamp(0.0, 255.0)) as i64)).collect::<String>())
}

const NAMED: [(&str, &str); 148] = [
    ("aliceblue", "#f0f8ff"),
    ("antiquewhite", "#faebd7"),
    ("aqua", "#00ffff"),
    ("aquamarine", "#7fffd4"),
    ("azure", "#f0ffff"),
    ("beige", "#f5f5dc"),
    ("bisque", "#ffe4c4"),
    ("black", "#000000"),
    ("blanchedalmond", "#ffebcd"),
    ("blue", "#0000ff"),
    ("blueviolet", "#8a2be2"),
    ("brown", "#a52a2a"),
    ("burlywood", "#deb887"),
    ("cadetblue", "#5f9ea0"),
    ("chartreuse", "#7fff00"),
    ("chocolate", "#d2691e"),
    ("coral", "#ff7f50"),
    ("cornflowerblue", "#6495ed"),
    ("cornsilk", "#fff8dc"),
    ("crimson", "#dc143c"),
    ("cyan", "#00ffff"),
    ("darkblue", "#00008b"),
    ("darkcyan", "#008b8b"),
    ("darkgoldenrod", "#b8860b"),
    ("darkgray", "#a9a9a9"),
    ("darkgreen", "#006400"),
    ("darkgrey", "#a9a9a9"),
    ("darkkhaki", "#bdb76b"),
    ("darkmagenta", "#8b008b"),
    ("darkolivegreen", "#556b2f"),
    ("darkorange", "#ff8c00"),
    ("darkorchid", "#9932cc"),
    ("darkred", "#8b0000"),
    ("darksalmon", "#e9967a"),
    ("darkseagreen", "#8fbc8f"),
    ("darkslateblue", "#483d8b"),
    ("darkslategray", "#2f4f4f"),
    ("darkslategrey", "#2f4f4f"),
    ("darkturquoise", "#00ced1"),
    ("darkviolet", "#9400d3"),
    ("deeppink", "#ff1493"),
    ("deepskyblue", "#00bfff"),
    ("dimgray", "#696969"),
    ("dimgrey", "#696969"),
    ("dodgerblue", "#1e90ff"),
    ("firebrick", "#b22222"),
    ("floralwhite", "#fffaf0"),
    ("forestgreen", "#228b22"),
    ("fuchsia", "#ff00ff"),
    ("gainsboro", "#dcdcdc"),
    ("ghostwhite", "#f8f8ff"),
    ("gold", "#ffd700"),
    ("goldenrod", "#daa520"),
    ("gray", "#808080"),
    ("green", "#008000"),
    ("greenyellow", "#adff2f"),
    ("grey", "#808080"),
    ("honeydew", "#f0fff0"),
    ("hotpink", "#ff69b4"),
    ("indianred", "#cd5c5c"),
    ("indigo", "#4b0082"),
    ("ivory", "#fffff0"),
    ("khaki", "#f0e68c"),
    ("lavender", "#e6e6fa"),
    ("lavenderblush", "#fff0f5"),
    ("lawngreen", "#7cfc00"),
    ("lemonchiffon", "#fffacd"),
    ("lightblue", "#add8e6"),
    ("lightcoral", "#f08080"),
    ("lightcyan", "#e0ffff"),
    ("lightgoldenrodyellow", "#fafad2"),
    ("lightgray", "#d3d3d3"),
    ("lightgreen", "#90ee90"),
    ("lightgrey", "#d3d3d3"),
    ("lightpink", "#ffb6c1"),
    ("lightsalmon", "#ffa07a"),
    ("lightseagreen", "#20b2aa"),
    ("lightskyblue", "#87cefa"),
    ("lightslategray", "#778899"),
    ("lightslategrey", "#778899"),
    ("lightsteelblue", "#b0c4de"),
    ("lightyellow", "#ffffe0"),
    ("lime", "#00ff00"),
    ("limegreen", "#32cd32"),
    ("linen", "#faf0e6"),
    ("magenta", "#ff00ff"),
    ("maroon", "#800000"),
    ("mediumaquamarine", "#66cdaa"),
    ("mediumblue", "#0000cd"),
    ("mediumorchid", "#ba55d3"),
    ("mediumpurple", "#9370db"),
    ("mediumseagreen", "#3cb371"),
    ("mediumslateblue", "#7b68ee"),
    ("mediumspringgreen", "#00fa9a"),
    ("mediumturquoise", "#48d1cc"),
    ("mediumvioletred", "#c71585"),
    ("midnightblue", "#191970"),
    ("mintcream", "#f5fffa"),
    ("mistyrose", "#ffe4e1"),
    ("moccasin", "#ffe4b5"),
    ("navajowhite", "#ffdead"),
    ("navy", "#000080"),
    ("oldlace", "#fdf5e6"),
    ("olive", "#808000"),
    ("olivedrab", "#6b8e23"),
    ("orange", "#ffa500"),
    ("orangered", "#ff4500"),
    ("orchid", "#da70d6"),
    ("palegoldenrod", "#eee8aa"),
    ("palegreen", "#98fb98"),
    ("paleturquoise", "#afeeee"),
    ("palevioletred", "#db7093"),
    ("papayawhip", "#ffefd5"),
    ("peachpuff", "#ffdab9"),
    ("peru", "#cd853f"),
    ("pink", "#ffc0cb"),
    ("plum", "#dda0dd"),
    ("powderblue", "#b0e0e6"),
    ("purple", "#800080"),
    ("rebeccapurple", "#663399"),
    ("red", "#ff0000"),
    ("rosybrown", "#bc8f8f"),
    ("royalblue", "#4169e1"),
    ("saddlebrown", "#8b4513"),
    ("salmon", "#fa8072"),
    ("sandybrown", "#f4a460"),
    ("seagreen", "#2e8b57"),
    ("seashell", "#fff5ee"),
    ("sienna", "#a0522d"),
    ("silver", "#c0c0c0"),
    ("skyblue", "#87ceeb"),
    ("slateblue", "#6a5acd"),
    ("slategray", "#708090"),
    ("slategrey", "#708090"),
    ("snow", "#fffafa"),
    ("springgreen", "#00ff7f"),
    ("steelblue", "#4682b4"),
    ("tan", "#d2b48c"),
    ("teal", "#008080"),
    ("thistle", "#d8bfd8"),
    ("tomato", "#ff6347"),
    ("turquoise", "#40e0d0"),
    ("violet", "#ee82ee"),
    ("wheat", "#f5deb3"),
    ("white", "#ffffff"),
    ("whitesmoke", "#f5f5f5"),
    ("yellow", "#ffff00"),
    ("yellowgreen", "#9acd32"),
];
const FIXED: [&str; 10] = ["rgb", "rgba", "hsl", "hsla", "hwb", "lab", "lch", "oklab", "oklch", "color"];
const COLOR_SPACES: [&str; 9] = ["srgb", "srgb-linear", "display-p3", "a98-rgb", "prophoto-rgb", "rec2020", "xyz", "xyz-d50", "xyz-d65"];
const MIX_SPACES: [&str; 6] = ["srgb", "srgb-linear", "xyz", "xyz-d65", "oklab", "oklch"];

#[derive(Clone, Copy)]
struct Num {
    n: f64,
    unit: &'static str,
}

fn num(part: &str, modern: bool) -> Option<Num> {
    if modern && part.eq_ignore_ascii_case("none") {
        return Some(Num { n: 0.0, unit: "" });
    }
    let (value, unit) = css_number(part)?;
    let unit: &'static str = match unit.as_str() {
        "" => "",
        "%" => "%",
        "deg" => "deg",
        "grad" => "grad",
        "rad" => "rad",
        "turn" => "turn",
        _ => return None,
    };
    Some(Num { n: value, unit })
}

fn args(f: &str, body: &str) -> Option<(Vec<Num>, f64)> {
    let legacy = body.contains(',');
    let channels: Vec<String>;
    let mut alpha: Option<String> = None;
    let rgb_or_hsl = ["rgb", "rgba", "hsl", "hsla"].contains(&f.to_lowercase().as_str());
    if legacy {
        if !rgb_or_hsl || body.contains('/') {
            return None;
        }
        let parts: Vec<String> = body.split(',').map(|x| x.trim().to_string()).collect();
        if parts.len() != 3 && parts.len() != 4 {
            return None;
        }
        if parts.iter().any(|x| x.is_empty() || x.chars().any(char::is_whitespace)) {
            return None;
        }
        channels = parts[..3].to_vec();
        alpha = parts.get(3).cloned();
    } else {
        let pieces: Vec<&str> = body.split('/').collect();
        if pieces.len() > 2 {
            return None;
        }
        channels = pieces[0].split_whitespace().map(String::from).collect();
        if let Some(right) = pieces.get(1) {
            let a = right.trim().to_string();
            if a.is_empty() || a.chars().any(char::is_whitespace) {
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
        let ok = if f.to_lowercase().starts_with("rgb") {
            units.iter().all(|u| u.is_empty()) || units.iter().all(|u| *u == "%")
        } else {
            ["", "deg", "grad", "rad", "turn"].contains(&units[0]) && units[1] == "%" && units[2] == "%"
        };
        if !ok {
            return None;
        }
    }
    let mut a = 1.0;
    if let Some(alpha) = alpha {
        let v = num(&alpha, !legacy)?;
        if !v.unit.is_empty() && v.unit != "%" {
            return None;
        }
        a = (if v.unit == "%" { v.n / 100.0 } else { v.n }).clamp(0.0, 1.0);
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
    if v.unit == "%" { (v.n / 100.0) * full } else { v.n }
}

fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    lo.max(hi.min(v))
}

fn from_linear(lin: Rgb) -> Rgb {
    lin.map(|c| {
        let v = clamp(c, 0.0, 1.0);
        255.0 * (if v <= 0.0031308 { 12.92 * v } else { 1.055 * jsmath::pow(v, 1.0 / 2.4) - 0.055 })
    })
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

fn oklab_to_rgb(l: f64, a: f64, b: f64) -> Rgb {
    from_linear(oklab_to_linear_rgb(l, a, b))
}

fn d50_to_d65(c: Rgb) -> Rgb {
    let [x, y, z] = c;
    [
        0.955473421488075 * x - 0.02309845494876471 * y + 0.06325924320057072 * z,
        -0.0283697093338637 * x + 1.0099953980813041 * y + 0.021041441191917323 * z,
        0.012314014864481998 * x - 0.020507649298898964 * y + 1.330365926242124 * z,
    ]
}

fn color_space_to_rgb(space: &str, c: Rgb) -> Rgb {
    if space == "srgb" {
        return c.map(|v| clamp(v, 0.0, 1.0) * 255.0);
    }
    if space == "srgb-linear" {
        return from_linear(c);
    }
    let sign = |v: f64| if v > 0.0 { 1.0 } else if v < 0.0 { -1.0 } else { v };
    let xyz: Rgb = match space {
        "xyz" | "xyz-d65" => c,
        "xyz-d50" => d50_to_d65(c),
        _ => {
            let (lin, m, d50): (Box<dyn Fn(f64) -> f64>, [[f64; 3]; 3], bool) = match space {
                "display-p3" => (
                    Box::new(move |v: f64| if v.abs() <= 0.04045 { v / 12.92 } else { sign(v) * jsmath::pow((v.abs() + 0.055) / 1.055, 2.4) }),
                    [[0.4865709486482162, 0.26566769316909306, 0.1982172852343625], [0.2289745640697488, 0.6917385218365064, 0.079286914093745], [0.0, 0.04511338185890264, 1.043944368900976]],
                    false,
                ),
                "a98-rgb" => (
                    Box::new(move |v: f64| sign(v) * jsmath::pow(v.abs(), 563.0 / 256.0)),
                    [[0.5766690429101305, 0.1855582379065463, 0.1882286462349947], [0.29734497525053605, 0.6273635662554661, 0.0752914584939979], [0.02703136138641234, 0.07068885253582723, 0.9913375368376388]],
                    false,
                ),
                "rec2020" => (
                    Box::new(move |v: f64| {
                        let a = 1.09929682680944;
                        let b = 0.018053968510807;
                        if v.abs() < b * 4.5 { v / 4.5 } else { sign(v) * jsmath::pow((v.abs() + a - 1.0) / a, 1.0 / 0.45) }
                    }),
                    [[0.6369580483012914, 0.14461690358620832, 0.1688809751641721], [0.2627002120112671, 0.6779980715188708, 0.05930171646986196], [0.0, 0.028072693049087428, 1.060985057710791]],
                    false,
                ),
                _ => (
                    Box::new(move |v: f64| if v.abs() <= 16.0 / 512.0 { v / 16.0 } else { sign(v) * jsmath::pow(v.abs(), 1.8) }),
                    [[0.7977604896723027, 0.13518583717574031, 0.0313493495815248], [0.2880711282292934, 0.7118432178101014, 0.00008565396060525902], [0.0, 0.0, 0.8251046025104601]],
                    true,
                ),
            };
            let l = c.map(|v| lin(v));
            let t = m.map(|r| r[0] * l[0] + r[1] * l[1] + r[2] * l[2]);
            if d50 { d50_to_d65(t) } else { t }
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

fn linear_to_oklab(c: Rgb) -> Rgb {
    let [r, g, b] = c;
    let l = jsmath::cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
    let m = jsmath::cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
    let s = jsmath::cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
    [
        0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
    ]
}

/// `mixSide(side)`: the color, and the share written beside it.
fn mix_side(side: &str) -> (String, Option<f64>) {
    let words = split_top(side.trim(), ' ');
    let share = |w: Option<&String>| -> Option<f64> {
        let w = w?;
        let calc = regress::Regex::with_flags(r"^calc\(\s*(.*?)\s*\)$", "i").unwrap();
        let plain = calc.find(w).and_then(|m| m.group(1).map(|r| w[r].to_string())).unwrap_or(w.clone());
        if let Some((v, u)) = css_number(&plain) {
            return if u == "%" { Some(v) } else { None };
        }
        let re = regress::Regex::new(r"^(\S+)\s*([*/+-])\s*(\S+)$").unwrap();
        let m = re.find(&plain)?;
        let a = css_number(&plain[m.group(1).unwrap()])?;
        let b = css_number(&plain[m.group(3).unwrap()])?;
        let op = &plain[m.group(2).unwrap()];
        let pct = |x: &(f64, String)| x.1 == "%";
        let plain_num = |x: &(f64, String)| x.1.is_empty();
        let r = match op {
            "+" | "-" => {
                if pct(&a) && pct(&b) {
                    Some(if op == "+" { a.0 + b.0 } else { a.0 - b.0 })
                } else {
                    None
                }
            }
            "*" => {
                if (pct(&a) && plain_num(&b)) || (plain_num(&a) && pct(&b)) {
                    Some(a.0 * b.0)
                } else {
                    None
                }
            }
            _ => {
                if pct(&a) && plain_num(&b) && b.0 != 0.0 {
                    Some(a.0 / b.0)
                } else {
                    None
                }
            }
        };
        r.filter(|x| x.is_finite())
    };
    if words.len() < 2 {
        return (side.trim().to_string(), None);
    }
    if let Some(last) = share(words.last()) {
        return (words[..words.len() - 1].join(" "), Some(last));
    }
    if let Some(first) = share(words.first()) {
        return (words[1..].join(" "), Some(first));
    }
    (side.trim().to_string(), None)
}

/// `mixColor(inner)`.
fn mix_color(inner: &str) -> Option<(Rgb, f64)> {
    let args: Vec<String> = split_top(inner, ',').iter().map(|x| x.trim().to_string()).collect();
    if args.len() != 3 {
        return None;
    }
    let sp = regress::Regex::with_flags(r"^in\s+([a-z0-9-]+)(?:\s+(shorter|longer|increasing|decreasing)\s+hue)?$", "i").unwrap();
    let m = sp.find(&args[0]);
    let space = m.as_ref().and_then(|m| m.group(1)).map(|r| args[0][r].to_lowercase()).unwrap_or_default();
    if !MIX_SPACES.contains(&space.as_str()) {
        return None;
    }
    let hue_way = m.as_ref().and_then(|m| m.group(2)).map(|r| args[0][r].to_lowercase()).unwrap_or("shorter".into());
    let mix_in = space.as_str();
    let sides: Vec<(Option<(Rgb, f64)>, Option<f64>)> = args[1..].iter().map(|a| {
        let (color, pct) = mix_side(a);
        (read_color(&color), pct)
    }).collect();
    if sides.iter().any(|x| x.1.is_some_and(|p| !(0.0..=100.0).contains(&p))) {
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
        (Some(a), None) => p2 = Some(100.0 - a),
        _ => {}
    }
    let (p1, p2) = (p1.unwrap(), p2.unwrap());
    let total = p1 + p2;
    if !(total > 0.0) {
        return None;
    }
    let w2 = p2 / total;
    let w1 = 1.0 - w2;
    let a = sides[0].0.unwrap();
    let b = sides[1].0.unwrap();
    let into = |rgb: Rgb| -> Rgb {
        if mix_in == "srgb" {
            return rgb.map(|c| c / 255.0);
        }
        let lin = rgb.map(srgb_to_linear);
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
    let back = |v: Rgb| -> Rgb {
        match mix_in {
            "srgb" => v.map(|c| clamp(c, 0.0, 1.0) * 255.0),
            "srgb-linear" => from_linear(v),
            "xyz" | "xyz-d65" => color_space_to_rgb("xyz-d65", v),
            "oklab" => oklab_to_rgb(v[0], v[1], v[2]),
            _ => {
                let h = (v[2] * std::f64::consts::PI) / 180.0;
                oklab_to_rgb(v[0], v[1] * jsmath::cos(h), v[1] * jsmath::sin(h))
            }
        }
    };
    let x = into(a.0);
    let y = into(b.0);
    let alpha = a.1 * w1 + b.1 * w2;
    let mut out = [0.0; 3];
    for i in 0..3 {
        out[i] = if mix_in == "oklch" && i == 2 {
            let h1 = if x[2].is_nan() { y[2] } else { x[2] };
            let mut h2 = if y[2].is_nan() { x[2] } else { y[2] };
            if h1.is_nan() {
                0.0
            } else {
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
                h1 * w1 + h2 * w2
            }
        } else {
            let mixed = x[i] * a.1 * w1 + y[i] * b.1 * w2;
            if alpha > 0.0 { mixed / alpha } else { 0.0 }
        };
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

/// `readColor(s)`: a fixed CSS color as RGB and alpha.
pub fn read_color(s: &str) -> Option<(Rgb, f64)> {
    let hex_re = regress::Regex::with_flags(r"^#([0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$", "i").unwrap();
    if let Some(m) = hex_re.find(s) {
        let mut h = s[m.group(1).unwrap()].to_string();
        if h.len() <= 4 {
            h = h.chars().flat_map(|c| [c, c]).collect();
        }
        let n = i64::from_str_radix(&h[..6], 16).ok()?;
        let alpha = if h.len() == 8 { i64::from_str_radix(&h[6..], 16).ok()? as f64 / 255.0 } else { 1.0 };
        return Some(([((n >> 16) & 255) as f64, ((n >> 8) & 255) as f64, (n & 255) as f64], alpha));
    }
    let lower = s.to_lowercase();
    if let Some((_, named)) = NAMED.iter().find(|(n, _)| *n == lower) {
        return read_color(named);
    }
    let fn_re = regress::Regex::with_flags(r"^([a-z-]+)\((.*)\)$", "is").unwrap();
    let fm = fn_re.find(s);
    let fname = fm.as_ref().map(|m| s[m.group(1).unwrap()].to_string());
    let body = fm.as_ref().map(|m| s[m.group(2).unwrap()].to_string()).unwrap_or_default();
    if let Some(name) = &fname {
        let name = name.to_lowercase();
        if name == "color-mix" {
            return mix_color(&body);
        }
        if name == "light-dark" {
            let halves: Vec<String> = split_top(&body, ',').iter().map(|x| x.trim().to_string()).collect();
            if halves.len() != 2 {
                return None;
            }
            let a = read_color(&halves[0])?;
            let b = read_color(&halves[1])?;
            return if hex(a.0) == hex(b.0) && a.1 == b.1 { Some(a) } else { None };
        }
        let rel = regress::Regex::with_flags(r"^from\s+(.+?)\s+([a-z]+)\s+([a-z]+)\s+([a-z]+)(?:\s*\/\s*([a-z]+))?$", "i").unwrap();
        let trimmed = body.trim().to_string();
        if let (Some(m), Some(keep)) = (rel.find(&trimmed), relative_channels(&name)) {
            let g = |i: usize| m.group(i).map(|r| trimmed[r].to_string());
            let kept = [g(2).unwrap(), g(3).unwrap(), g(4).unwrap()].iter().map(|x| x.to_lowercase()).collect::<Vec<_>>().join(" ") == keep
                && g(5).map_or(true, |a| a.eq_ignore_ascii_case("alpha"));
            return if kept { read_color(&g(1).unwrap()) } else { None };
        }
    }
    let name = fname?.to_lowercase();
    if !FIXED.contains(&name.as_str()) {
        return None;
    }
    if name == "color" {
        let cm = regress::Regex::with_flags(r"^\s*([a-z0-9-]+)\s+(.*)$", "is").unwrap();
        let m = cm.find(&body)?;
        let space = body[m.group(1).unwrap()].to_lowercase();
        if !COLOR_SPACES.contains(&space.as_str()) {
            return None;
        }
        let (channels, alpha) = args("color", &body[m.group(2).unwrap()])?;
        if channels.iter().any(|c| !c.unit.is_empty() && c.unit != "%") {
            return None;
        }
        return Some((color_space_to_rgb(&space, [amount(channels[0], 1.0), amount(channels[1], 1.0), amount(channels[2], 1.0)]), alpha));
    }
    let (channels, alpha) = args(&name, &body)?;
    let (x, y, z) = (channels[0], channels[1], channels[2]);
    let rgb: Rgb = match name.as_str() {
        "rgb" | "rgba" => [amount(x, 255.0), amount(y, 255.0), amount(z, 255.0)],
        "hsl" | "hsla" => hsl_to_rgb(degrees(x), clamp(amount(y, 100.0) / 100.0, 0.0, 1.0), clamp(amount(z, 100.0) / 100.0, 0.0, 1.0)),
        "hwb" => {
            let w = clamp(amount(y, 100.0) / 100.0, 0.0, 1.0);
            let b = clamp(amount(z, 100.0) / 100.0, 0.0, 1.0);
            if w + b >= 1.0 {
                let g = (w / (w + b)) * 255.0;
                [g, g, g]
            } else {
                hsl_to_rgb(degrees(x), 1.0, 0.5).map(|c| (c / 255.0) * (1.0 - w - b) * 255.0 + w * 255.0)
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

/// `parseColor(value)`: the RGB of a fixed CSS color.
pub fn parse_color(value: &str) -> Option<Rgb> {
    read_color(value.trim()).map(|c| c.0)
}

/// `alphaOf(value)`: the opacity of a CSS color, 0 to 1.
pub fn alpha_of(value: &str) -> f64 {
    let s = value.trim();
    if s.eq_ignore_ascii_case("transparent") {
        return 0.0;
    }
    if let Some((_, a)) = read_color(s) {
        return a;
    }
    let h = regress::Regex::with_flags(r"^#([0-9a-f]{4}|[0-9a-f]{8})$", "i").unwrap();
    if let Some(m) = h.find(s) {
        let g = &s[m.group(1).unwrap()];
        let a = if g.len() == 4 { g[3..4].repeat(2) } else { g[6..].to_string() };
        return i64::from_str_radix(&a, 16).unwrap_or(0) as f64 / 255.0;
    }
    let slash = regress::Regex::new(r"\/\s*(-?[\d.]+)(%?)\s*\)$").unwrap();
    let comma = regress::Regex::with_flags(r"^(?:rgba|hsla)\((?:[^,]*,){3}\s*(-?[\d.]+)(%?)\s*\)$", "i").unwrap();
    let Some(m) = slash.find(s).or_else(|| comma.find(s)) else { return 1.0 };
    let n: f64 = s[m.group(1).unwrap()].parse::<f64>().unwrap_or(f64::NAN) / if m.group(2).map_or(false, |r| !r.is_empty()) { 100.0 } else { 1.0 };
    n.clamp(0.0, 1.0)
}
