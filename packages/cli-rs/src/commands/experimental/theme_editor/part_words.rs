//! The plain words for parts that Core's catalog cannot give (`_part-words.mjs`):
//! the phrase table (OVERRIDES, as regex source, flags and the part or group
//! it names), the part one plain word names (`partForWord`) and the single
//! words the table reads as a part (`partWords`).

use super::jsr;
use indexmap::IndexMap;

/// `OVERRIDES`: (pattern, flags, on), in the table's order.
pub const OVERRIDES: &[(&str, &str, &str)] = &[
    ("\\bunderline[- ]?navs?\\b", "", "tab"),
    ("\\b(?:navigation|nav) rails?\\b", "", "side-nav"),
    ("\\bpage (?:titles?|headings?|headers?)\\b", "", "heading"),
    ("\\b(?:dividers?|separators?)\\b", "", "divider"),
    ("(?<!\\bcalls? to )\\bactions?(?:\\s+buttons?\\b|(?=\\s*(?:$|[,.;:!?)])))", "", "button"),
    ("\\b(?:main\\s+)?content\\s+(?:area|panel|region|pane)s?\\b|\\bmain\\s+(?:area|panel|pane)s?\\b", "", "layout-content"),
    ("\\baccordions? (headers?|triggers?|titles?|headings?)\\b", "", "collapsible-trigger"),
    ("\\baccordions?\\b", "", "collapsible"),
    ("\\bcombo ?box(es)?\\b", "", "complex-selector"),
    ("\\b(?:calendar\\s+)?range\\s+preview(?:\\s+bands?)?\\b|\\bpreview\\s+bands?\\b", "", "calendar-range-preview"),
    ("\\b(?:calendar\\s+)?range\\s+bands?\\b", "", "calendar-range"),
    ("\\b(?:notifications?|snack ?bars?)\\b", "", "toast"),
    ("\\b(focus (ring|outline)s?)\\b", "", "focus-ring"),
    ("\\b((modal |dialog )?(overlay|scrim|backdrop))\\b", "", "overlay"),
    ("\\bicons?\\b", "", "icons"),
    ("\\b(table header rows?|header rows?|table headers?|column headers?|table headings?)\\b", "", "table-header-cell"),
    ("\\b(tabs? (underline|indicator)s?|underline (of|on|under) (the )?tabs?)\\b", "", "tab-indicator"),
    ("\\b(status dots?)\\b", "", "status-dot"),
    ("\\b(progress( bars?)?( fill| indicators?)?|loading bar)\\b", "", "progress-bar-fill"),
    ("\\b((side ?nav|sidebar)( nav(igation)?)? (links?|items?))\\b", "", "side-nav-item"),
    ("\\b((dropdown |context )?menu (items?|options?|entries)|dropdown items?)\\b", "", "dropdown-menu-item"),
    ("\\b((?:top )?(?:nav(igation)?(?: ?bar)?|navbar) (links?|items?))\\b", "", "top-nav-item"),
    ("\\b(context ?menus?|right[- ]click menus?)\\b", "", "context-menu"),
    ("\\b(?<!dropdown )menus\\b", "", "menus"),
    ("\\b((dropdown )?menus?)\\b", "", "dropdown-menu"),
    ("(?<!\\b(?:dialog|modal|card|drawer|sheet|popover|panel|section|table|menu)s? )\\bfooters?\\b", "", "layout-footer"),
    ("\\b(side ?nav|sidebar|side ?panel)\\b", "", "side-nav"),
    ("\\b(app (name|title)|logo|site title|product name)\\b", "", "top-nav-heading"),
    ("(?<!\\b(?:dialog|modal|card|drawer|sheet|popover|panel|section|table|menu)s? )\\b(header|top ?bar|title ?bar|nav(?:igation)? ?bar|app ?bar|masthead)\\b", "", "app-shell-header"),
    ("\\b(page|app background|whole background|body background)\\b", "", "page"),
    ("\\bradio( button)?s?'?\\s+dots?\\b", "", "radio-indicator-dot"),
    ("\\b(radio( buttons?)?|radios)\\b", "", "radio-indicator"),
    ("\\b(primary|main|accent) buttons?\\b|\\b(?:ctas?|calls? to action)(?: buttons?)?\\b", "", "button"),
    ("\\bsecondary buttons?\\b", "", "button"),
    ("\\bghost buttons?\\b", "", "button"),
    ("\\b(danger|destructive|delete) (buttons?|ones?|variant)\\b", "", "button"),
    ("\\b(panels?|windows?(?!\\s+(?:\\d|xp\\b|vista\\b))|boxes|tiles?|containers?)\\b", "", "containers"),
    ("\\b(banners?|alerts?|notices?|announcements?)\\b", "", "banner"),
    ("(?<!\\bstyle[\\s-]?)\\b(?:bottom[\\s-]?)?sheets?\\b", "", "bottom-sheet"),
    ("\\b(text ?areas?|multi-?line (inputs?|fields?))\\b", "", "text-area"),
    ("\\b(select (dropdowns?|menus?|box(es)?|inputs?)|selects|dropdowns?|pickers?|select(?! (the|a|an|all|any|one|which|what|it|them)\\b))\\b", "", "selector"),
    ("\\b(skeletons?( loaders?)?|loading placeholders?)\\b", "", "skeleton"),
    ("\\b(inputs?|text ?box(es)?|text ?fields?|form (fields?|controls?|elements?)|fields?)\\b", "", "inputs"),
    ("\\b(?:checkbox(?:es)?\\s+)?(?:check ?marks?|ticks?)\\b", "", "checkbox-indicator-check"),
    ("\\b(checkbox(es)?)\\b", "", "checkbox-indicator"),
    ("\\b(?:check(?:box)?\\s+and\\s+radio\\s+)?indicators?\\b", "", "checks"),
    ("\\b(?:toggle|switch)(?:e?s)?(?:'s)?\\s+(?:thumbs?|knobs?|handles?)\\b", "", "switch-thumb"),
    ("\\btoggle[- ]?(?:button[- ]?)?groups?(?:'s|s'|’s)?\\s+(?:buttons?|items?|options?)\\b", "", "toggle-button"),
    ("\\btoggle[- ]?(?:button[- ]?)?groups?\\b", "", "toggle-button-group"),
    ("\\btoggle[- ]?buttons?\\b", "", "toggle-button"),
    ("\\b(toggles?|switch(?:e?s)?(?! (?:off|on(?![- ](?:colou?r|state|look)\\b)|to|the|out|it|them|over|back|from)\\b))\\b", "", "switch"),
    ("\\b((table )?cells?)\\b", "", "table-cell"),
    ("\\b(table rows?|rows?|tables?)\\b", "", "table-row"),
    ("\\b(kbds?|keyboard (keys?|shortcuts?|chips?)|key ?(chips?|caps?)|shortcut keys?)\\b", "", "kbd"),
    ("\\bkey badges?\\b", "", "kbd-key"),
    ("\\b(badges?|chips?|tags?|lozenges?)\\b", "", "badge"),
    ("\\bh([1-6])\\b", "", "heading"),
    ("\\blarge titles?\\b", "", "heading"),
    ("\\bdisplay (?:headings?|titles?|text)\\b", "", "heading"),
    ("\\b(headings?|titles?)\\b", "", "heading"),
    ("\\b(modals?|popups?)\\b", "", "dialog"),
    ("\\bcode\\b", "", "code"),
    ("\\b((?:small|secondary|supporting|helper|hint|caption|muted) (?:text|copy)|fine print|captions?|footnotes?)\\b", "", "body"),
    ("\\bbody( text)?\\b", "", "body"),
];

/// `partForWord(word)`: the part or group a plain word names.
pub fn part_for_word(word: &str) -> Option<&'static str> {
    let w = jsr::trim(word).to_lowercase();
    if w.is_empty() {
        return None;
    }
    OVERRIDES.iter().find(|(re, flags, _)| jsr::test(re, flags, &w)).map(|(_, _, on)| *on)
}

thread_local! {
    static WORDS: std::cell::OnceCell<IndexMap<String, &'static str>> = const { std::cell::OnceCell::new() };
}

/// `partWords()`: each word of three letters or more in the table (a
/// plural's singular too) that names a part, with that part.
pub fn part_words() -> IndexMap<String, &'static str> {
    WORDS.with(|w| {
        w.get_or_init(|| {
            let mut out: IndexMap<String, &'static str> = IndexMap::new();
            for (re, _, _) in OVERRIDES {
                for m in jsr::match_all(r"[a-z]{3,}(\?)?", "g", re) {
                    let whole = m[0].clone().unwrap_or_default();
                    let w = whole.trim_end_matches('?').to_string();
                    let each: Vec<String> = if m[1].is_some() { vec![w.clone(), w[..w.len() - 1].to_string()] } else { vec![w] };
                    for e in each {
                        if let Some(on) = part_for_word(&e) {
                            out.entry(e).or_insert(on);
                        }
                    }
                }
            }
            out
        })
        .clone()
    })
}
