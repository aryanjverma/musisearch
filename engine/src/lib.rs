//! musisearch engine: monophonic melody search over piano sheet music.
//! See docs/DESIGN.md for the specification.

pub mod api;
pub mod catalog;
pub mod config;
pub mod features;
pub mod index;
pub mod ingest;
pub mod model;
pub mod search;
pub mod themes;

pub use catalog::Catalog;
pub use search::{Mode, SearchOptions, SearchRequest, search};
