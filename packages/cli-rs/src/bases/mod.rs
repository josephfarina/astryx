//! The run's base (foundation/bases): which base library a run reads, Core or
//! an installed package whose integration manifest declares `base`, and
//! which integrations contribute to it.
//!
//! - [`steps`]: the closed list of platform steps a base can serve.
//! - [`state`]: the `--base` a run names, and [`current_non_core_base`], which
//!   every Core reader asks before it reads Core content.
//! - [`resolve`]: the resolution itself, and the split of a project's
//!   integrations into the ones that build on the base and the ones left out.
//! - [`requirements`]: the check that a base serves the steps a command declares.
//! - [`core_docs`]: the docs a run on Core reads and a run on another base leaves out.

pub mod core_docs;
pub mod requirements;
pub mod resolve;
pub mod state;
pub mod steps;

pub use resolve::{run_base, ActiveBase, BaseResolution};
pub use state::{current_non_core_base, requested_base, set_requested_base, NonCoreBase};

/// Core's package name (`CORE_BASE_NAME`).
pub const CORE_BASE_NAME: &str = "@astryxdesign/core";

/// `coreBase()`: Core as a resolved base. Its version is read only when a
/// caller asks for it.
pub fn core_base() -> ActiveBase {
    ActiveBase {
        name: CORE_BASE_NAME.into(),
        core: true,
        dir: None,
        version: None,
        adapters: Vec::new(),
        steps: steps::BASE_STEPS.iter().map(|s| s.to_string()).collect(),
    }
}
