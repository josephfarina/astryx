//! Port of `foundation/render/srcset.mjs` and `image-attributes.mjs`.

use super::html_reader::{js_space, js_trim};

/// One candidate of a `srcset`.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub url: String,
    pub descriptor: String,
}

/// `parseSrcset(value)`.
pub fn parse_srcset(value: &str) -> Vec<Candidate> {
    let chars: Vec<char> = value.chars().collect();
    let n = chars.len();
    let mut out = vec![];
    let mut i = 0;
    while i < n {
        while i < n && (js_space(chars[i]) || chars[i] == ',') {
            i += 1;
        }
        if i >= n {
            break;
        }
        let start = i;
        while i < n && !js_space(chars[i]) {
            i += 1;
        }
        let mut url: String = chars[start..i].iter().collect();
        let mut descriptor = String::new();
        if url.ends_with(',') {
            url = url.trim_end_matches(',').to_string();
        } else {
            let mut depth = 0usize;
            let begin = i;
            while i < n {
                let c = chars[i];
                if c == '(' {
                    depth += 1;
                } else if c == ')' {
                    depth = depth.saturating_sub(1);
                } else if c == ',' && depth == 0 {
                    break;
                }
                i += 1;
            }
            descriptor = js_trim(&chars[begin..i].iter().collect::<String>()).to_string();
            if i < n && chars[i] == ',' {
                i += 1;
            }
        }
        if !url.is_empty() {
            out.push(Candidate { url, descriptor });
        }
    }
    out
}

/// `formatSrcset(candidates)`.
pub fn format_srcset(candidates: &[Candidate]) -> String {
    candidates
        .iter()
        .map(|c| if c.descriptor.is_empty() { c.url.clone() } else { format!("{} {}", c.url, c.descriptor) })
        .collect::<Vec<_>>()
        .join(", ")
}

/// `showsImage(tag, attr)`.
pub fn shows_image(tag: &str, attr: &str) -> bool {
    (attr == "src" && (tag == "img" || tag == "input")) || (attr == "srcset" && (tag == "img" || tag == "source")) || (attr == "poster" && tag == "video")
}
