//! A port of css-tree (the version the CLI pins): its tokenizer, its parser
//! (stylesheets, selectors, at-rule preludes and values), its generator, the
//! value definition syntax (`definitionSyntax`) and the lexer that matches
//! a value against a property's or a type's grammar.

pub mod generate;
pub mod lexer;
pub mod parser;
pub mod syntax;
pub mod tokenizer;

#[cfg(test)]
mod tests;
