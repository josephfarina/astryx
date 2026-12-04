//! A port of the parts of css-tree (the version the CLI pins) the theme
//! build's setting-effects check reads: its tokenizer, its stylesheet,
//! selector and at-rule prelude parser, and its generator.

pub mod generate;
pub mod parser;
pub mod tokenizer;
