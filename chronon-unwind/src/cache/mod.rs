//! Caches that reduce repeated remote-memory work during unwinding.
//!
//! Repeated sampling revisits the same code objects and often the same Python
//! frame chains. This module keeps the caches that make that fast:
//! `frame.rs` reuses previously seen stacks, the session `CodeTable` in
//! `chronon_python_engine::intern` memoizes parsed code-object metadata, and
//! `tlbc.rs` caches thread-local bytecode copies for free-threaded Python
//! runtimes.

mod frame;
mod python;
mod tlbc;

pub use chronon_python_engine::intern::{CodeTableStats, InternerStats};
pub(crate) use frame::{FrameCache, FrameCacheAnchor, Plan, ReusePlan, WalkOutput};
pub use frame::{FrameCacheConfig, FrameCacheStats, MissCause};
pub(crate) use python::PythonCaches;
pub use tlbc::TLBCCacheStats;
pub(crate) use tlbc::{TLBCCache, TLBCCacheEntry, MAX_TLBC_SIZE};
