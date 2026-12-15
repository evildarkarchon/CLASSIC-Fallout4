//! Stateless `Articles` workspace: renders the 3×3 curated Fallout 4 modding/support card grid
//! sourced directly from `classic-web-core::curated_articles`.
//!
//! Deliberately carries no state struct or reducer — card clicks invoke the caller's URL callback
//! directly.

pub mod view;

pub use view::view;
