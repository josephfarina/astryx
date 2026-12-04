//! The closed, append-only list of platform steps a base can serve
//! (foundation/bases/steps.mjs).

use crate::json::Value;

/// Every step, as `<capability>.<step>` (`BASE_STEPS`).
pub const BASE_STEPS: [&str; 12] = [
    "themes.targets",
    "themes.compile",
    "themes.appModule",
    "themes.template",
    "themes.scaffold",
    "themes.checks",
    "templates.skeleton",
    "templates.standalonePage",
    "render.page",
    "render.reverse",
    "icons.appModule",
    "setup.guide",
];

/// `capabilityOf(step)`.
pub fn capability_of(step: &str) -> &str {
    step.split('.').next().unwrap_or(step)
}

/// `BASE_CAPABILITIES`: the capabilities, in list order.
pub fn base_capabilities() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for step in BASE_STEPS {
        let c = capability_of(step);
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// `exportOf(step)`: the function name an adapter module exports for a step.
pub fn export_of(step: &str) -> &str {
    step.find('.').map_or(step, |i| &step[i + 1..])
}

/// `unknownCapabilityKeys(manifest)`: the keys of a raw manifest's
/// `base.adapters` that name no capability this CLI knows, as
/// `base.adapters.<capability>`.
pub fn unknown_capability_keys(manifest: &Value) -> Vec<String> {
    let Some(Value::Object(adapters)) = manifest.get("base").and_then(|b| b.get("adapters")) else { return Vec::new() };
    let known = base_capabilities();
    adapters.keys().filter(|k| !known.contains(&k.as_str())).map(|k| format!("base.adapters.{k}")).collect()
}
