//! The editor's refusals (`AstryxError`), and the marker for a path of the
//! JS editor this clone does not run yet.

use crate::cli::command::Suggestion;

/// `new AstryxError(message, suggestions, code)`.
#[derive(Debug, Clone)]
pub struct AErr {
    pub message: String,
    pub suggestions: Vec<Suggestion>,
    pub code: String,
}

/// Why an editor call did not return.
#[derive(Debug, Clone)]
pub enum Fail {
    /// A refusal: the CLI error envelope.
    A(AErr),
    /// A path of the JS editor not cloned yet, named.
    NotCloned(String),
}

pub type R<T> = Result<T, Fail>;

impl Fail {
    pub fn astryx(&self) -> Option<&AErr> {
        match self {
            Fail::A(e) => Some(e),
            Fail::NotCloned(_) => None,
        }
    }
    pub fn code(&self) -> Option<&str> {
        self.astryx().map(|e| e.code.as_str())
    }
}

pub fn aerr(message: impl Into<String>, suggestions: Vec<Suggestion>, code: &str) -> Fail {
    Fail::A(AErr { message: message.into(), suggestions, code: code.to_string() })
}

pub fn not_cloned<T>(what: &str) -> R<T> {
    Err(Fail::NotCloned(what.to_string()))
}

pub fn sugg(name: impl Into<String>, reason: impl Into<String>) -> Suggestion {
    Suggestion::new(name, reason)
}

/// One `run` entry of `refuse`: a line (with an optional `  # comment`), or
/// a suggestion kept as it is.
pub enum Run {
    Line(String),
    Sugg(Suggestion),
}

impl From<String> for Run {
    fn from(s: String) -> Run {
        Run::Line(s)
    }
}
impl From<&str> for Run {
    fn from(s: &str) -> Run {
        Run::Line(s.to_string())
    }
}
impl From<Suggestion> for Run {
    fn from(s: Suggestion) -> Run {
        Run::Sugg(s)
    }
}

/// `refuse`'s extras.
#[derive(Default)]
pub struct Extra {
    pub run: Vec<Run>,
    pub did_you_mean: Vec<String>,
    pub fix: Option<String>,
    pub also: Vec<String>,
}

impl Extra {
    pub fn run<I: IntoIterator<Item = T>, T: Into<Run>>(items: I) -> Extra {
        Extra { run: items.into_iter().map(Into::into).collect(), ..Default::default() }
    }
}

/// `refuse(code, message, extra)`: nothing was changed, and the
/// suggestions lead with the command that does what the person wanted.
pub fn refuse(code: &str, message: &str, extra: Extra) -> Fail {
    let mut suggestions = Vec::new();
    for r in extra.run {
        match r {
            Run::Sugg(s) => suggestions.push(s),
            Run::Line(line) => {
                let parts = super::jsr::split(r"\s{2,}#\s*", "", &line);
                let cmd = parts[0].clone();
                let reason = match parts.get(1) {
                    Some(c) if !c.is_empty() => format!("do this instead: {}", super::jsr::trim(c)),
                    _ => "do this instead".to_string(),
                };
                suggestions.push(Suggestion::new(super::jsr::trim(&cmd).to_string(), reason));
            }
        }
    }
    for d in extra.did_you_mean {
        suggestions.push(Suggestion::new(d, "did you mean"));
    }
    let mut tail: Vec<String> = Vec::new();
    if let Some(f) = extra.fix.filter(|f| !f.is_empty()) {
        tail.push(format!("Fix: {f}."));
    }
    for a in extra.also {
        tail.push(format!("{}.", a.strip_suffix('.').unwrap_or(&a)));
    }
    tail.push("Nothing was changed.".to_string());
    let tail: Vec<String> = tail.into_iter().filter(|t| !t.is_empty()).collect();
    aerr(format!("{message} {}", tail.join(" ")), suggestions, code)
}
