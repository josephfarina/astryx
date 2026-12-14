//! Experimental Rust clone of the Astryx CLI.
//!
//! Every command must print what the JavaScript CLI prints, byte for byte, and
//! accept and reject the same input. The conformance suite under
//! `conformance/` proves it. See `CONTRACT.md` for how the code is split.

pub mod bases;
pub mod cli;
pub mod commands;
pub mod css;
pub mod discovery;
pub mod host;
pub mod js;
pub mod json;
#[cfg(test)]
pub(crate) mod recorded;
pub mod route;
pub mod suggest;
pub mod text;
pub mod zlib;
