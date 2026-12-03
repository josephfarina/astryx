//! build.help: the "how to build a page" playbook (`api/build/help/help.mjs`).

use crate::json::Value;
use serde_json::json;
use super::theme_wiring::{AppThemeWiring, WiringState};

/// The rule that wires the app's theme, for one project's theme state.
pub fn theme_rule(w: &AppThemeWiring) -> String {
    let module = match &w.state {
        WiringState::Wired { module_path, .. } => format!("the generated {module_path}"),
        _ => "the astryx-themes module the theme step writes".to_string(),
    };
    let not_a_name = "The theme prop takes that theme object, never a name such as \"light\".";
    let names = |markup: &str| {
        if markup.contains("themeModes[") {
            "themes, defaultThemeSlug, themeModes"
        } else {
            "themes, defaultThemeSlug"
        }
    };
    if let Some(p) = &w.provider {
        return format!(
            "Pass the theme to the app's {e}, which wires it: {line} (import {{{e}}} from '{from}', and {{{n}}} from {module}), and import core reset.css + astryx.css. {not_a_name}",
            e = p.export,
            line = p.line,
            from = p.from,
            n = names(&p.line),
        );
    }
    let modes = match &w.state {
        WiringState::Wired { has_modes, .. } | WiringState::Installed { has_modes, .. } => *has_modes,
        WiringState::None { .. } => false,
    };
    let mode = if modes { " mode={themeModes[defaultThemeSlug] ?? 'system'}" } else { "" };
    format!(
        "Wrap the app in <Theme theme={{themes[defaultThemeSlug]}}{mode}> (import {{Theme}} from '@astryxdesign/core/theme', and {{{}}} from {module}) and import core reset.css + astryx.css. {not_a_name}",
        names(mode)
    )
}

/// The step that adds the app's theme, when the project has none added yet.
pub fn theme_step(w: &AppThemeWiring) -> Option<Value> {
    let (title, slug) = match &w.state {
        WiringState::Wired { .. } => return None,
        WiringState::None { slug, package } => (format!("Install {package}, then add it as the app's theme (once)"), slug),
        WiringState::Installed { slug, .. } => ("Add your installed theme as the app's theme (once)".to_string(), slug),
    };
    Some(json!({
        "title": title,
        "commands": [{
            "command": format!("theme add {slug}"),
            "purpose": "write the astryx-themes module the app root takes its theme from"
        }]
    }))
}

pub fn build_help(wiring: &AppThemeWiring) -> Value {
    let mut v = json!({
        "type": "build.help",
        "data": {
            "playbook": true,
            "title": "How to build a page with Astryx",
            "steps": [
                {
                    "title": "Find the page template to start from",
                    "commands": [{"command": "build \"<what you're building>\""}],
                    "returns": "the [page] template to start from (always one: the closest match, or the app shell when nothing matches), the next two templates, the [component]s for the parts it lacks, and [block] examples to read"
                },
                {
                    "title": "Scaffold that template into your project",
                    "commands": [
                        {"command": "template <name> <path>", "purpose": "write the page template to <path>"}
                    ]
                },
                {
                    "title": "Adapt it: keep its frame and spacing, replace its content",
                    "commands": [
                        {"command": "template <BlockName>", "purpose": "read a block example for a part the template lacks, then write that part in the template's style"},
                        {"command": "component <Name>", "purpose": "read props before you change a component"}
                    ]
                }
            ],
            "rules": [
                "Start every page from a page template. Never lay out a page from scratch.",
                "Changing a page you already have? Keep it. Add components inside its sections; read a block example when it helps.",
                "Keep the template's page frame, gap, and padding values. Replace its data, copy, and sections.",
                "No <div>/raw HTML for layout \u{2014} use VStack/HStack/Grid/Stack/Card etc.",
                "No style={{}} \u{2014} use component props, and design tokens for values.",
                theme_rule(wiring)
            ],
            "related": [
                {"command": "template --list --type page", "purpose": "every page template"},
                {"command": "docs tokens", "purpose": "the design tokens"},
                {"command": "search <query>", "purpose": "a neutral lookup of any component, doc, or template"}
            ]
        }
    });
    if let Some(step) = theme_step(wiring) {
        v["data"]["steps"].as_array_mut().unwrap().push(step);
    }
    v
}
