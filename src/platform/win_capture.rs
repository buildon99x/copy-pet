//! Bounded FIFO preparation of already-authorized clipboard snapshots.
//! No clipboard handles or UI state cross this boundary. Image normalization,
//! thumbnails and cold icon extraction run after the clipboard is closed.
use crate::{clip_image::PreparedImage, clipboard::RichFormats, render::Badge};
use std::sync::{atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering}, mpsc, Arc};

const MAX_JOBS: usize = 8;
const MAX_BYTES: usize = 192 * 1024 * 1024;
// Canonical PNG/base64 (<= 22 MiB), preview, badge and captured metadata.
// Reserve this in addition to the raw formats, before any large UI-thread copy.
pub(super) const IMAGE_OUTPUT_ALLOWANCE: usize = 24 * 1024 * 1024;
pub(super) const TEXT_ALLOWANCE: usize = 4 * 1024 * 1024;

pub(super) enum ImageBytes {
    Png(Vec<u8>),
    Dib(Vec<u8>),
}

pub(super) struct Snapshot {
    pub images: Vec<ImageBytes>,
    pub text: Option<(String, Option<RichFormats>)>,
}

pub(super) enum Content {
    Text(String, Option<RichFormats>),
    Image(PreparedImage),
}

impl Snapshot {
    #[cfg(test)]
    fn reservation_bytes(&self) -> usize {
        let images: usize = self.images.iter().map(|image| match image {
            ImageBytes::Png(bytes) | ImageBytes::Dib(bytes) => bytes.len(),
        }).sum();
        images + TEXT_ALLOWANCE + if self.images.is_empty() { 0 } else { IMAGE_OUTPUT_ALLOWANCE }
    }

    pub(super) fn decode(self) -> Option<Content> {
        for image in self.images {
            let prepared = match image {
                ImageBytes::Png(bytes) => PreparedImage::from_png(&bytes),
                ImageBytes::Dib(bytes) => PreparedImage::from_dib(&bytes),
            };
            if let Some(image) = prepared { return Some(Content::Image(image)); }
        }
        self.text.map(|(text, rich)| Content::Text(text, rich))
    }
}

pub(super) struct Request {
    pub epoch: u64,
    pub observed_at: u64,
    pub source: Option<String>,
    pub path: Option<String>,
    pub snapshot: Snapshot,
}

pub(super) struct Completed {
    pub epoch: u64,
    pub observed_at: u64,
    pub source: Option<String>,
    pub badge: Badge,
    pub content: Content,
    _permit: Permit,
}

#[derive(Default)]
struct Budget {
    bytes: AtomicUsize,
    jobs: AtomicUsize,
}

pub(super) struct Permit { budget: Arc<Budget>, bytes: usize }
impl Permit {
    fn reserve(budget: &Arc<Budget>, bytes: usize) -> Option<Self> {
        budget.jobs.fetch_update(Ordering::AcqRel, Ordering::Acquire,
            |n| (n < MAX_JOBS).then_some(n + 1)).ok()?;
        if budget.bytes.fetch_update(Ordering::AcqRel, Ordering::Acquire,
            |n| n.checked_add(bytes).filter(|total| *total <= MAX_BYTES)).is_err() {
            budget.jobs.fetch_sub(1, Ordering::AcqRel);
            return None;
        }
        Some(Self { budget: budget.clone(), bytes })
    }
}
impl Drop for Permit {
    fn drop(&mut self) {
        self.budget.bytes.fetch_sub(self.bytes, Ordering::AcqRel);
        self.budget.jobs.fetch_sub(1, Ordering::AcqRel);
    }
}

struct Queued { request: Request, _permit: Permit }

pub(super) struct Worker {
    sender: Option<mpsc::SyncSender<Queued>>,
    receiver: mpsc::Receiver<Completed>,
    budget: Arc<Budget>,
    cancel: Arc<AtomicBool>,
    epoch: Arc<AtomicU64>,
}

impl Worker {
    pub fn new(epoch: Arc<AtomicU64>) -> Self {
        let (sender, requests) = mpsc::sync_channel::<Queued>(MAX_JOBS - 1);
        let (results, receiver) = mpsc::sync_channel(1);
        let budget = Arc::new(Budget::default());
        let cancel = Arc::new(AtomicBool::new(false));
        let stopping = cancel.clone();
        let worker_epoch = epoch.clone();
        std::thread::spawn(move || {
            let mut icons = std::collections::HashMap::new();
            while let Ok(queued) = requests.recv() {
                let Request { epoch: saved, observed_at, source, path, snapshot } = queued.request;
                if stopping.load(Ordering::Acquire) { break; }
                if epoch.load(Ordering::Acquire) != saved { continue; }
                let Some(content) = snapshot.decode() else { continue };
                if stopping.load(Ordering::Acquire) || epoch.load(Ordering::Acquire) != saved { continue; }
                if icons.len() >= 128 { icons.clear(); }
                // Only captured source metadata is used; never sample a later
                // foreground window after asynchronous conversion.
                let badge = unsafe { super::windows::badge_for_source(&mut icons, path.as_deref(), source.as_deref()) };
                if epoch.load(Ordering::Acquire) != saved { continue; }
                if results.send(Completed { epoch: saved, observed_at, source, badge, content,
                    _permit: queued._permit }).is_err() { break; }
            }
        });
        Self { sender: Some(sender), receiver, budget, cancel, epoch: worker_epoch }
    }

    pub fn has_room(&self) -> bool {
        self.budget.jobs.load(Ordering::Acquire) < MAX_JOBS
            && self.budget.bytes.load(Ordering::Acquire) <= MAX_BYTES - TEXT_ALLOWANCE
    }

    pub fn is_idle(&self) -> bool { self.budget.jobs.load(Ordering::Acquire) == 0 }

    pub fn reserve(&self, bytes: usize) -> Option<Permit> { Permit::reserve(&self.budget, bytes) }

    #[cfg(test)]
    pub fn submit(&self, request: Request) -> Result<(), ()> {
        let Some(permit) = self.reserve(request.snapshot.reservation_bytes()) else { return Err(()) };
        self.submit_reserved(request, permit)
    }

    pub fn submit_reserved(&self, request: Request, permit: Permit) -> Result<(), ()> {
        let queued = Queued { request, _permit: permit };
        match self.sender.as_ref().unwrap().try_send(queued) {
            Ok(()) => Ok(()),
            Err(_) => Err(()),
        }
    }

    pub fn poll(&self) -> Option<Completed> {
        for _ in 0..MAX_JOBS {
            let result = self.receiver.try_recv().ok()?;
            if let Some(result) = self.current_result(result) { return Some(result); }
        }
        None
    }

    fn current_result(&self, result: Completed) -> Option<Completed> {
        (result.epoch == self.epoch.load(Ordering::Acquire)).then_some(result)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        self.sender.take();
        // Closing this receiver releases a blocked worker send. The worker
        // owns only Rust data and cleans up off-thread; no UI-thread join.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn text(epoch: u64, value: &str) -> Request {
        Request { epoch, observed_at: 1, source: None, path: None,
            snapshot: Snapshot { images: Vec::new(), text: Some((value.into(), None)) } }
    }

    #[test]
    fn compressed_input_also_reserves_canonical_output_until_delivery() {
        let worker = Worker::new(Arc::new(AtomicU64::new(0)));
        let mut request = text(0, "fallback");
        let png = tiny_skia::Pixmap::new(1000, 1000).unwrap().encode_png().unwrap();
        let raw_bytes = png.len();
        request.snapshot.images.push(ImageBytes::Png(png));
        assert!(worker.submit(request).is_ok());
        let completed = worker.receiver.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        assert!(worker.budget.bytes.load(Ordering::Acquire) >= raw_bytes + IMAGE_OUTPUT_ALLOWANCE);
        assert!(!worker.is_idle(), "completed captures are still outstanding until delivery");
        drop(completed);
        assert!(worker.is_idle());
        assert_eq!(worker.budget.bytes.load(Ordering::Acquire), 0);
    }

    #[test]
    fn malformed_image_candidates_keep_text_fallback() {
        let snapshot = Snapshot { images: vec![ImageBytes::Png(vec![0; 32]), ImageBytes::Dib(vec![0; 40])],
            text: Some(("fallback".into(), None)) };
        assert!(matches!(snapshot.decode(), Some(Content::Text(text, None)) if text == "fallback"));
    }

    #[test]
    fn accepted_captures_keep_fifo_order() {
        let epoch = Arc::new(AtomicU64::new(0));
        let worker = Worker::new(epoch);
        assert!(worker.submit(text(0, "first")).is_ok());
        assert!(worker.submit(text(0, "second")).is_ok());
        for expected in ["first", "second"] {
            let result = worker.receiver.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
            assert!(matches!(result.content, Content::Text(value, None) if value == expected));
        }
    }

    #[test]
    fn a_following_text_cannot_overtake_image_conversion() {
        let epoch = Arc::new(AtomicU64::new(0));
        let worker = Worker::new(epoch);
        let pixels = tiny_skia::Pixmap::new(120, 90).unwrap();
        let mut image = text(0, "fallback");
        image.snapshot.images.push(ImageBytes::Png(pixels.encode_png().unwrap()));
        assert!(worker.submit(image).is_ok());
        assert!(worker.submit(text(0, "following")).is_ok());
        let first = worker.receiver.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        assert!(matches!(first.content, Content::Image(_)));
        let second = worker.receiver.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        assert!(matches!(second.content, Content::Text(value, None) if value == "following"));
    }

    #[test]
    fn privacy_change_also_revokes_an_already_completed_capture() {
        let epoch = Arc::new(AtomicU64::new(0));
        let worker = Worker::new(epoch.clone());
        assert!(worker.submit(text(0, "completed but revoked")).is_ok());
        let completed = worker.receiver.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        epoch.store(2, Ordering::Release);
        assert!(worker.current_result(completed).is_none());
        assert!(worker.poll().is_none());
        assert!(worker.submit(text(2, "current")).is_ok());
        let current = worker.receiver.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        assert!(matches!(current.content, Content::Text(value, None) if value == "current"));
    }

    #[test]
    fn budget_covers_active_and_queued_snapshots_until_release() {
        let budget = Arc::new(Budget::default());
        let permit = Permit::reserve(&budget, MAX_BYTES).unwrap();
        assert!(Permit::reserve(&budget, 1).is_none());
        assert_eq!(budget.jobs.load(Ordering::Acquire), 1);
        drop(permit);
        let permits: Vec<_> = (0..MAX_JOBS).map(|_| Permit::reserve(&budget, 1).unwrap()).collect();
        assert!(Permit::reserve(&budget, 1).is_none());
        drop(permits);
        assert_eq!(budget.bytes.load(Ordering::Acquire), 0);
        assert_eq!(budget.jobs.load(Ordering::Acquire), 0);
    }

    #[test]
    fn old_epoch_work_cannot_precede_new_epoch_text() {
        let epoch = Arc::new(AtomicU64::new(1));
        let worker = Worker::new(epoch);
        assert!(worker.submit(text(0, "revoked")).is_ok());
        assert!(worker.submit(text(1, "allowed")).is_ok());
        let result = worker.receiver.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        assert!(matches!(result.content, Content::Text(value, None) if value == "allowed"));
        assert!(worker.poll().is_none());
    }
}
