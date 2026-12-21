//! Core inspection logic for installed npm packages.
//!
//! This crate has no Node.js dependency so a standalone CLI can reuse it later.

mod analyze_esm;
mod detect;
mod error;
mod graph;
mod list;
mod package_json;
mod resolve;
mod size;
mod types;

pub use analyze_esm::analyze_package_module_type;
pub use error::{Error, Result};
pub use graph::populate_raw_result;
pub use list::list_package_dependencies;
pub use resolve::resolve_package;
pub use size::{get_package_install_size, guess_file_category};
pub use types::*;
