//! Whether a build idea asks for a page, a part of a page, or a change to a
//! page the builder already has (`api/build/kit/kind.mjs`).

use super::js::{self, re};
use super::vocab::stem;
use super::words::{
    container_phrase, containers_of, family_words_of, head_end, phrase_end, place_phrase, terms, ComponentWords, IdeaKind,
    PageTemplate,
};
use indexmap::{IndexMap, IndexSet};

const PAGE_PIECES: usize = 3;

/// The page family a component category declares (`COMPONENT_CATEGORIES`'
/// `pageFamily`, authoring/doctypes/component/categories.mjs): such a
/// component holds the records a page of that family shows.
fn category_page_family(category: &str) -> Option<&'static str> {
    match category {
        "Chat" => Some("AI Chat"),
        "Table & List" => Some("Table"),
        _ => None,
    }
}

/// The word that opens an idea adding a piece to a page the builder already has.
fn adds() -> &'static js::Regex {
    re(r"^\s*add\b", "i")
}

/// Head-noun text: the head with overlay frames removed.
fn without_frames(head: &str) -> String {
    container_phrase().replace_all_with(head, |m| {
        let s = &head[m.range()];
        if !containers_of(s).is_empty() {
            " ".to_string()
        } else {
            s.to_string()
        }
    })
}

pub fn idea_kind(query: &str, pages: &[PageTemplate], components: &[ComponentWords]) -> IdeaKind {
    let text = query;
    let family_words = family_words_of(pages);
    if changes_existing_page(text, &family_words, components) {
        return IdeaKind::Edit;
    }
    if adds_to_page(text, &family_words, pages, components) {
        return IdeaKind::Edit;
    }
    let raw_head = js::split_first(text, head_end());
    let head = without_frames(&raw_head);
    let noun = last_noun(&head);
    if family_words.contains_key(&noun) {
        return IdeaKind::Page;
    }
    let holds_records = |word: &str| named_components(word, components).iter().any(|c| names_family(c, &family_words));
    if describes_one_part(text, &raw_head, &noun, &family_words, components) && !holds_records(&noun) {
        return IdeaKind::Part;
    }
    let pieces = text.matches(',').count() + 1;
    if pieces >= PAGE_PIECES {
        return IdeaKind::Page;
    }
    let names_part = |word: &str| components.iter().any(|c| component_terms(c).iter().any(|t| t == word));
    if !names_part(&noun) {
        return IdeaKind::Page;
    }
    // A component that holds records, followed by "of", is a page of those
    // records, unless what follows names a component or a page family.
    if !holds_records(&noun) || !ends_on_of(text) {
        return IdeaKind::Part;
    }
    let phrase = made_of(text);
    if terms(&phrase).iter().any(|t| family_words.contains_key(t)) || names_part(&last_noun(&phrase)) {
        IdeaKind::Part
    } else {
        IdeaKind::Page
    }
}

/// Whether an idea describes one part and its contents (`describesOnePart`).
fn describes_one_part(
    text: &str,
    head: &str,
    noun: &str,
    family_words: &IndexMap<String, String>,
    components: &[ComponentWords],
) -> bool {
    let rest = &text[head.len()..];
    let ends_on_word = re(r"^\s*([a-z]+)", "i").find(rest).is_some();
    ends_on_word
        && components.iter().any(|c| name_terms(c).iter().any(|t| t == noun))
        && !terms(text).iter().any(|t| family_words.contains_key(t))
}

/// The components a word names: the one whose whole name is the word, else
/// every component whose name holds it.
fn named_components<'a>(word: &str, components: &'a [ComponentWords]) -> Vec<&'a ComponentWords> {
    let whole: Vec<&ComponentWords> = components
        .iter()
        .filter(|c| {
            let n = name_terms(c);
            n.len() == 1 && n[0] == word
        })
        .collect();
    if !whole.is_empty() {
        return whole;
    }
    components.iter().filter(|c| name_terms(c).iter().any(|t| t == word)).collect()
}

/// Whether a component's category declares a page family the project has.
fn names_family(component: &ComponentWords, family_words: &IndexMap<String, String>) -> bool {
    match category_page_family(&component.category) {
        Some(f) => family_words.values().any(|v| v == f),
        None => false,
    }
}

/// The stem of a phrase's last word.
fn last_noun(phrase: &str) -> String {
    let words: Vec<String> = js::alnum_runs(&js::lower(phrase)).into_iter().filter(|w| w.len() >= 2).collect();
    stem(words.last().map(|s| s.as_str()).unwrap_or(""))
}

/// Whether an idea's head ends on "of".
fn ends_on_of(text: &str) -> bool {
    head_end().find(text).map(|m| js::lower(&text[m.range()]) == "of").unwrap_or(false)
}

/// What a head that ends on "of" is made of.
fn made_of(text: &str) -> String {
    let rest = match head_end().find(text) {
        Some(m) => &text[m.end()..],
        None => text,
    };
    without_frames(&js::split_first(rest, head_end()))
}

/// Whether an idea adds a piece to a page the builder already has
/// (`addsToPage`).
fn adds_to_page(text: &str, family_words: &IndexMap<String, String>, pages: &[PageTemplate], components: &[ComponentWords]) -> bool {
    if !js::test(text, adds()) {
        return false;
    }
    let Some(place) = place_phrase().find(text) else { return false };
    let piece = js::split_first(&text[..place.start()], head_end());
    let target = js::split_first(&text[place.end()..], head_end());
    let named: IndexSet<String> = terms(&target).into_iter().collect();
    let mut known: IndexSet<String> = family_words.keys().cloned().collect();
    for c in components {
        known.insert(name_terms(c).last().cloned().unwrap_or_default());
    }
    let names_template = pages.iter().any(|p| {
        let name = template_terms(p);
        !name.is_empty() && name.iter().all(|t| named.contains(t))
    });
    (named.iter().any(|t| known.contains(t)) || names_template)
        && !names_page(&piece, family_words, pages)
        && !asks_new_page(&js::split(&js::lower(text), phrase_end()), family_words)
}

/// Whether a phrase names a page (`namesPage`).
fn names_page(phrase: &str, family_words: &IndexMap<String, String>, pages: &[PageTemplate]) -> bool {
    let words = js::alnum_runs(&js::lower(phrase));
    let last = words.last().cloned().unwrap_or_default();
    if family_words.contains_key(&stem(&last)) || terms(&last).is_empty() {
        return true;
    }
    let named: IndexSet<String> = terms(phrase).into_iter().collect();
    let last_stem = stem(&last);
    pages.iter().any(|p| {
        let name = template_terms(p);
        !name.is_empty() && name.contains(&last_stem) && name.iter().all(|t| named.contains(t))
    })
}

/// The terms of a page template's own name: "kanban-board" is kanban, board.
fn template_terms(page: &PageTemplate) -> Vec<String> {
    terms(&page.name.replace('-', " "))
}

fn changes_existing_page(text: &str, family_words: &IndexMap<String, String>, components: &[ComponentWords]) -> bool {
    let component_words: IndexSet<String> = components.iter().flat_map(name_terms).collect();
    let phrases = js::split(&js::lower(text), phrase_end());
    if asks_new_page(&phrases, family_words) {
        return false;
    }
    let existing = re(r"\bexisting\b", "i");
    phrases.iter().any(|phrase| match js::search(phrase, existing) {
        Some(at) => terms(&phrase[at..]).iter().any(|t| family_words.contains_key(t) || component_words.contains(t)),
        None => false,
    })
}

fn asks_new_page(phrases: &[String], family_words: &IndexMap<String, String>) -> bool {
    let new = re(r"\bnew\b", "");
    phrases.iter().any(|phrase| match js::search(phrase, new) {
        None => false,
        Some(at) => {
            let after = terms(&phrase[at + 3..]);
            after.is_empty() || family_words.contains_key(&after[0])
        }
    })
}

pub fn asks_for_new_page(query: &str, pages: &[PageTemplate]) -> bool {
    asks_new_page(&js::split(&js::lower(query), phrase_end()), &family_words_of(pages))
}

/// "DateRangeInput" is date, range, input.
pub fn name_terms(component: &ComponentWords) -> Vec<String> {
    let spaced = re(r"([a-z0-9])([A-Z])", "").replace_all(&component.name, "$1 $2");
    terms(&spaced)
}

fn component_terms(component: &ComponentWords) -> Vec<String> {
    let mut v = name_terms(component);
    for k in &component.keywords {
        v.extend(terms(k));
    }
    v
}
