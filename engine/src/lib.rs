//! Whole-disk file search for macOS: a fuzzy name index over every entry on
//! disk, kept live from FSEvents, plus a trigram content index for text
//! files. `Engine` runs it all in-process; the `fsearch` binary wraps one in
//! a daemon with a JSON-lines socket.
use all_locale::tr;

pub mod alloc;
pub mod content;
mod engine;
mod fsevents;
pub mod index;
pub mod live;
pub mod query;
pub mod roots;
pub mod walk;

pub use content::{Case, FileMatches, Grep, GrepResult, Hit};
pub use engine::{Engine, Found, Options, Status, default_dir, gated, has_full_disk_access, no_materialize};
pub use query::{GrepMode, Query};

pub mod sizes;

pub mod volumes;

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
/// A monotonically increasing request generation, shared by name and content searches.
#[derive(Clone, Default)]
pub struct Cancel {
    seq: Arc<AtomicU64>,
    id: u64,
}
impl Cancel {
    pub fn next(&self) -> Self {
        let id = self.seq.fetch_add(1, Ordering::AcqRel) + 1;
        Self { seq: self.seq.clone(), id }
    }
    pub fn stale(&self) -> bool {
        self.seq.load(Ordering::Acquire) != self.id
    }
    pub fn check(&self) -> Result<(), String> {
        if self.stale() { Err(tr!(Cancelled).into()) } else { Ok(()) }
    }
}
