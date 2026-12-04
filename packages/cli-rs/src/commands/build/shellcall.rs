//! Whether an idea that build would start on the app shell still asks for a
//! whole page (`api/build/kit/shellcall.mjs`): a linear score over fixed
//! weights (`shell.weights.json`) of the idea's words and word pairs, its
//! kind, its length, and how strongly the ranker's best page matched.

use super::js::{self, re};
use super::rank::RankedPage;
use super::words::{IdeaKind, SHELL_FAMILY};
use indexmap::IndexSet;
use std::collections::HashMap;

/// The fixed word table of the shell-start check.
#[derive(Debug, Clone)]
pub struct ShellWeights {
    pub weights: HashMap<String, f64>,
}

impl ShellWeights {
    pub fn from_json(v: &serde_json::Value) -> Option<ShellWeights> {
        let m = v.get("weights")?.as_object()?;
        Some(ShellWeights { weights: m.iter().filter_map(|(k, x)| x.as_f64().map(|x| (k.clone(), x))).collect() })
    }
}

/// Words that mark a change to a page or app the builder already has.
fn edit() -> &'static js::Regex {
    re(
        r"\b(existing|current|my (page|app|dashboard|screen|site)|add (a |an |the )?\w* ?to|change|fix|move|rename|restyle|update|modify|replace|remove|tweak|adjust|improve|refactor|our (page|app))\b",
        "",
    )
}

/// Whether an idea carries an edit phrase.
pub fn has_edit_phrase(idea: &str) -> bool {
    js::test(&js::lower(idea), edit())
}

fn kind_name(kind: IdeaKind) -> &'static str {
    match kind {
        IdeaKind::Page => "page",
        IdeaKind::Part => "part",
        IdeaKind::Edit => "edit",
    }
}

/// The features the weights are keyed by.
fn features_of(text: &str, kind: IdeaKind, best: Option<&RankedPage>) -> IndexSet<String> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_ascii_lowercase())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    let mut f: IndexSet<String> = IndexSet::new();
    f.insert("bias".into());
    f.insert(format!("k:{}", kind_name(kind)));
    for (i, w) in words.iter().enumerate() {
        f.insert(format!("u:{w}"));
        if i > 0 {
            f.insert(format!("b:{}_{w}", words[i - 1]));
        }
    }
    if let Some(b) = best {
        f.insert(format!("s:{}", ((b.score / 5.0).floor()).min(6.0) as i64));
        f.insert(format!("h:{}", b.hits.min(4)));
        if b.family_named {
            f.insert("fam".into());
        }
        if b.base {
            f.insert("base".into());
        }
    }
    f.insert(format!("len:{}", (words.len() / 5).min(6)));
    f.insert(format!("commas:{}", text.matches(',').count().min(4)));
    f
}

/// The ranker's best page template that is not a shell.
pub fn best_page(ranked: &[RankedPage]) -> Option<&RankedPage> {
    ranked.iter().find(|r| r.family != SHELL_FAMILY && r.score > 0.0)
}

pub struct ShellCall {
    pub edit: bool,
    pub score: f64,
}

/// The text score without its threshold, and whether the edit rule fires.
pub fn shell_call_score(idea: &str, kind: IdeaKind, ranked: &[RankedPage], weights: Option<&ShellWeights>) -> Option<ShellCall> {
    let weights = weights?;
    let text = js::lower(idea);
    let best = best_page(ranked);
    let mut score = 0.0;
    for feature in features_of(&text, kind, best) {
        score += weights.weights.get(&feature).copied().unwrap_or(0.0);
    }
    Some(ShellCall { edit: js::test(&text, edit()), score })
}
