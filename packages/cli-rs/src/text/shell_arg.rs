//! Port of `foundation/text/shell-arg.mjs`.

/// `shellArg(value)`: the value as one POSIX shell word, quoted only when it
/// needs to be.
pub fn shell_arg(v: &str) -> String {
    if !v.is_empty() && v.chars().all(|c| c.is_ascii_alphanumeric() || "@/._-".contains(c)) {
        v.to_string()
    } else {
        format!("'{}'", v.replace('\'', "'\\''"))
    }
}
