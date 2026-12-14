//! Background list transfers. All operations consume an immutable search
//! snapshot and own no AppKit pointers. Incoming catalogs are ready to swap.
use all_locale::tr;
use all_search::{catalog::Catalog, lists, search::Results};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
};
pub enum Outcome {
    Opened(Arc<Catalog>),
    Saved(usize, PathBuf),
    Cancelled,
}

#[derive(Default)]
struct Progress {
    stop: AtomicBool,
    count: AtomicUsize,
}
impl Progress {
    fn checkpoint(&self, n: usize) -> bool {
        if n.is_multiple_of(64) {
            self.count.store(n, Ordering::Relaxed)
        }
        !self.stop.load(Ordering::Relaxed)
    }
}
pub struct ListJob {
    progress: Arc<Progress>,
    worker: JoinHandle<Result<Outcome, String>>,
    expected: Option<usize>,
}
impl ListJob {
    fn start(
        expected: Option<usize>,
        work: impl FnOnce(&Progress) -> Result<Outcome, String> + Send + 'static,
    ) -> Result<Self, String> {
        let progress = Arc::new(Progress::default());
        let shared = progress.clone();
        let worker = thread::Builder::new()
            .name("list-io".into())
            .spawn(move || {
                fsearch::no_materialize();
                match work(&shared) {
                    // A completed rename has already committed, even if Cancel
                    // was clicked between the rename and this worker returning.
                    ok @ Ok(Outcome::Saved(..)) => ok,
                    _ if shared.stop.load(Ordering::Relaxed) => Ok(Outcome::Cancelled),
                    result => result,
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { progress, worker, expected })
    }
    pub fn open(path: PathBuf) -> Result<Self, String> {
        Self::start(None, move |state| {
            let rows = lists::load_with(&path, |n| state.checkpoint(n))?;
            Ok(Outcome::Opened(Arc::new(Catalog::rows(rows))))
        })
    }
    pub fn export(path: PathBuf, rows: Arc<Results>, selected: Option<Vec<usize>>) -> Result<Self, String> {
        let expected = selected.as_ref().map_or_else(|| rows.len(), Vec::len);
        Self::start(Some(expected), move |state| {
            let keep = |n| state.checkpoint(n);
            let written = match selected {
                None => lists::export_results(&path, rows.rows(), keep),
                Some(ids) => lists::export_results(&path, ids.into_iter().filter_map(|i| rows.row(i)), keep),
            }?;
            Ok(Outcome::Saved(written, path))
        })
    }
    pub fn cancel(&self) {
        self.progress.stop.store(true, Ordering::Relaxed)
    }
    pub fn finished(&self) -> bool {
        self.worker.is_finished()
    }
    pub fn status(&self) -> String {
        let n = self.progress.count.load(Ordering::Relaxed);
        if self.progress.stop.load(Ordering::Relaxed) {
            return tr!(Cancelling).into();
        }
        if let Some(m) = self.expected { tr!(ExportProgress, n, m) } else { tr!(ReadProgress, n) }
    }
    pub fn finish(self) -> Result<Outcome, String> {
        self.worker.join().map_err(|_| tr!(TransferFailed).to_string())?
    }
    pub fn shutdown(self) {
        self.cancel();
        // A writer must remove its private partial file before process exit.
        // A reader has not changed anything on disk.
        if self.expected.is_some() {
            let _ = self.finish();
        }
    }
}
