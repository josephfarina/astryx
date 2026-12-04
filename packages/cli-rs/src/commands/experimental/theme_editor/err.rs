//! The editor's refusals (`AstryxError`), and the marker for a path of the
//! JS editor this clone does not run yet.

use crate::cli::command::Suggestion;

/// `new AstryxError(message, suggestions, code)`.
pub use crate::commands::template::ApiError as AErr;

impl From<AErr> for Fail {
    fn from(e: AErr) -> Fail {
        Fail::A(e)
    }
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

pub use crate::commands::experimental::theme::context::{Extra, Run};

/// `refuse(code, message, extra)`.
pub fn refuse(code: &str, message: &str, extra: Extra) -> Fail {
    Fail::A(crate::commands::experimental::theme::context::refuse(code, message, extra))
}

/// A plain `Error` (not an AstryxError), as the CLI prints one: its message
/// alone.
pub fn plain(message: impl Into<String>) -> Fail {
    Fail::A(AErr::with(&message.into(), vec![], ""))
}
