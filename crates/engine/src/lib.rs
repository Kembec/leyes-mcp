//! Data file, index and query engine for Peruvian law.

pub mod answer;
pub mod authority;
pub mod citation;
pub mod container;
mod engine;
mod label;
pub mod layout;
pub mod lexicon;
pub mod model;
pub mod postings;
pub mod query;
mod read;
mod search;
pub mod text;
mod trace;

pub use engine::Engine;
pub use query::Filters;
pub use read::Range;
pub use search::MOST_WORDINGS;
