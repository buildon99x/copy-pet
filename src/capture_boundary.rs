//! Publish a revocation epoch together with the clipboard generation at its
//! action boundary. Backends supply generation-only readers; no payload or OS
//! API lives here. One mutex prevents readers from seeing a mismatched pair.
use std::sync::{atomic::{AtomicU64, Ordering}, Arc, Mutex};

#[derive(Default)]
pub(crate) struct CaptureBoundary(Mutex<Boundary>);
#[derive(Default)]
struct Boundary {
    reader: Option<Arc<dyn Fn() -> isize + Send + Sync>>,
    cutover: Option<(u64, isize)>,
}
impl CaptureBoundary {
    #[cfg(any(windows, target_os = "macos", test))]
    pub fn install(&self, epoch: &AtomicU64, reader: impl Fn() -> isize + Send + Sync + 'static) {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        state.cutover = Some((epoch.load(Ordering::Acquire), reader()));
        state.reader = Some(Arc::new(reader));
    }
    pub fn advance(&self, epoch: &AtomicU64, delta: u64) {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let generation = state.reader.as_ref().map(|read| read());
        let next = epoch.fetch_add(delta, Ordering::AcqRel).wrapping_add(delta);
        state.cutover = generation.map(|generation| (next, generation));
    }
    #[cfg(any(windows, target_os = "macos", test))]
    pub fn generation(&self, epoch: u64) -> Option<isize> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).cutover
            .filter(|(saved, _)| *saved == epoch).map(|(_, generation)| generation)
    }
}
