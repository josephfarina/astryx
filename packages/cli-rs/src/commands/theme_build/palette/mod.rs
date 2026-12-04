//! `astryx theme palette generate`: the OKLCH palette candidate generator,
//! and the colors a palette maps and derives (the theme editor's).

pub mod color;
pub mod derive_look;
pub mod editor_look;
pub mod generate;
pub mod generator;
pub mod mapping;
pub mod preview;
pub mod shade;

#[cfg(test)]
pub mod oracle;
#[cfg(test)]
mod oracle_tests;
