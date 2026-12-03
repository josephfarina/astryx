//! Port of `foundation/discovery/replacement-aliases.mjs`: old names that
//! answer with the name that replaced them, followed as a chain.

/// Each old name, pointing at the name that replaced it.
#[derive(Debug, Clone, Default)]
pub struct ReplacementAliases {
    aliases: indexmap::IndexMap<String, String>,
}

impl ReplacementAliases {
    /// The number of old names.
    pub fn len(&self) -> usize {
        self.aliases.len()
    }

    pub fn is_empty(&self) -> bool {
        self.aliases.is_empty()
    }

    /// `record(replaced, replacement)`: a name that already pointed at
    /// `replaced` now points at `replacement`.
    pub fn record(&mut self, replaced: &str, replacement: &str) {
        if replaced == replacement {
            return;
        }
        self.aliases.insert(replaced.to_string(), replacement.to_string());
        for current in self.aliases.values_mut() {
            if current == replaced {
                *current = replacement.to_string();
            }
        }
    }

    /// `resolve(name, exists)`: follow a name's chain to the first key
    /// `exists` accepts, bounded by the number of old names.
    pub fn resolve(&self, name: &str, exists: impl Fn(&str) -> bool) -> Option<String> {
        let mut key = name.to_string();
        for _ in 0..=self.aliases.len() {
            if exists(&key) {
                return Some(key);
            }
            key = self.aliases.get(&key)?.clone();
        }
        None
    }

    /// `aliasesOf(name)`: every old name that now answers with `name`.
    pub fn aliases_of(&self, name: &str) -> Vec<String> {
        let mut found: indexmap::IndexSet<String> = indexmap::IndexSet::new();
        let mut next = vec![name.to_string()];
        while let Some(key) = next.pop() {
            for (old, current) in &self.aliases {
                if *current == key && !found.contains(old) && old != name {
                    found.insert(old.clone());
                    next.push(old.clone());
                }
            }
        }
        found.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chains() {
        let mut a = ReplacementAliases::default();
        a.record("a", "b");
        a.record("b", "c");
        assert_eq!(a.resolve("a", |k| k == "c").as_deref(), Some("c"));
        assert_eq!(a.resolve("x", |k| k == "c"), None);
        assert_eq!(a.aliases_of("c"), vec!["a".to_string(), "b".to_string()]);
    }
}
