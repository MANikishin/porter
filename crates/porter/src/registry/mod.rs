//! Registry v2: the YAML file that books ports and describes how services
//! start (spec §5). `model` is the data, `parse` turns text into it, `rules`
//! and `check` say whether it makes sense.

pub mod adopt;
pub mod book;
pub mod check;
pub mod doc;
pub mod history;
pub mod migrate;
pub mod model;
pub mod parse;
pub mod rules;
pub mod service;
pub mod writer;
