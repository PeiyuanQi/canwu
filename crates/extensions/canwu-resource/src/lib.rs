//! Conserved resource accounts, deterministic allocation, transfer escrow,
//! fulfillment evidence, and holder-relative reporting for Canwu.
//!
//! The extension owns physical resource truth. It deliberately does not own
//! production recipes, markets, prices, military readiness, or historical
//! capability content.

#![allow(clippy::missing_errors_doc, clippy::module_name_repetitions)]
#![allow(
    clippy::assigning_clones,
    clippy::large_enum_variant,
    clippy::map_unwrap_or,
    clippy::match_same_arms,
    clippy::missing_panics_doc,
    clippy::needless_pass_by_value,
    clippy::too_many_lines,
    clippy::unnecessary_wraps,
    clippy::wildcard_imports
)]

mod archive;
mod filter;
mod horizon;
mod horizon_step;
#[cfg(test)]
mod horizon_tests;
mod lease;
mod model;
mod plugin;
mod query;
mod reserved_tally;
mod root;
mod root_bytes;
mod running_bytes;
mod runtime;
mod settle;
#[cfg(test)]
mod settle_tests;
mod skip;
mod undo;

pub use archive::*;
pub use filter::{
    MAX_RESOURCE_ARCHIVE_FILTER_DEPTH, MAX_RESOURCE_ARCHIVE_FILTER_LEAF_ENTRIES,
    MAX_RESOURCE_ARCHIVE_FILTER_PAGE_BYTES, PreparedResourceArchiveFilterV1,
    RESOURCE_ARCHIVE_FILTER_PAGE_NAMESPACE, ResourceArchiveFilterInteriorV1,
    ResourceArchiveFilterLeafV1, ResourceArchiveFilterPageV1, extend_resource_archive_filter,
    resource_archive_filter_entry,
};
pub use horizon::*;
pub use lease::*;
pub use model::*;
pub use plugin::*;
pub use query::*;
pub use root::*;
pub use runtime::*;
pub use settle::{
    RESOURCE_SETTLE_FALLBACK_DIAGNOSTIC, RESOURCE_SETTLE_INDEX_MISMATCH_DIAGNOSTIC,
    RESOURCE_SETTLE_TALLY_MISMATCH_DIAGNOSTIC, ResourceSettleFallback,
    resource_settle_fallback_count, resource_settle_fallbacks,
};
pub use skip::*;

/// Persisted plugin identity.
pub const PLUGIN_NAME: &str = "canwu-resource";
/// Namespace used by resource domain and holder-relative knowledge records.
pub const PLUGIN_NAMESPACE: &str = "canwu.resource";
