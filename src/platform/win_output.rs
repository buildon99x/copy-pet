//! Prepare native image output without decoding on the message thread.
use crate::{clip_image::ClipImage, clipboard::b64_decode};
use std::sync::{Arc, Condvar, Mutex};

pub(super) struct Prepared {
    pub dib: Vec<u8>,
    pub png: Vec<u8>,
    #[cfg(test)]
    prepared_on: std::thread::ThreadId,
}
impl Prepared {
    fn image(image: ClipImage) -> Option<Self> {
        Some(Self {
            dib: image.to_dib()?,
            png: b64_decode(&image.png_b64)?,
            #[cfg(test)]
            prepared_on: std::thread::current().id(),
        })
    }
}

#[derive(Default)]
struct State {
    current: Option<u64>,
    pending: Option<(u64, ClipImage)>,
    result: Option<(u64, Option<Prepared>)>,
    stop: bool,
}

/// One active decoder and one replaceable pending image. A completed output
/// occupies the same slot as its request; a new request discards old results.
/// The maximum retained inputs are two bounded ClipImages (about 44 MiB),
/// plus one bounded PNG/DIB result and the active decoder's bounded scratch.
pub(super) struct Worker {
    state: Arc<(Mutex<State>, Condvar)>,
}
impl Default for Worker {
    fn default() -> Self {
        Self::start(Prepared::image)
    }
}
impl Worker {
    fn start(mut prepare: impl FnMut(ClipImage) -> Option<Prepared> + Send + 'static) -> Self {
        let state = Arc::new((Mutex::new(State::default()), Condvar::new()));
        let shared = state.clone();
        std::thread::spawn(move || loop {
            let (lock, wake) = &*shared;
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            while !state.stop && state.pending.is_none() {
                state = wake.wait(state).unwrap_or_else(|e| e.into_inner());
            }
            if state.stop {
                return;
            }
            let (id, image) = state.pending.take().unwrap();
            drop(state);
            let result = prepare(image);
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            if state.stop {
                return;
            }
            if state.current == Some(id) {
                state.result = Some((id, result));
            }
        });
        Self { state }
    }

    pub fn submit(&self, id: u64, image: ClipImage) {
        let (lock, wake) = &*self.state;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        state.current = Some(id);
        state.result = None;
        state.pending = Some((id, image));
        wake.notify_one();
    }

    pub fn cancel(&self) {
        let mut state = self.state.0.lock().unwrap_or_else(|e| e.into_inner());
        state.current = None;
        state.pending = None;
        state.result = None;
    }

    pub fn poll(&self) -> Option<(u64, Option<Prepared>)> {
        self.state
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .result
            .take()
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel();
        self.state.0.lock().unwrap_or_else(|e| e.into_inner()).stop = true;
        self.state.1.notify_one();
        // No join: an active decoder owns only Rust data, never UI/clipboard
        // handles, and drops its revoked result off-thread before exiting.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_conversion_runs_off_the_requesting_thread_and_preserves_formats() {
        let mut pixels = tiny_skia::Pixmap::new(3, 2).unwrap();
        pixels.fill(tiny_skia::Color::from_rgba8(30, 90, 180, 120));
        let image = ClipImage::from_pixmap(&pixels).unwrap();
        let worker = Worker::default();
        worker.submit(7, image.clone());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let result = loop {
            if let Some(result) = worker.poll() {
                break result;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        };
        let prepared = result.1.unwrap();
        assert_eq!(result.0, 7);
        assert_ne!(
            prepared.prepared_on,
            std::thread::current().id(),
            "PNG decoding and DIB conversion must not run on the UI thread"
        );
        assert_eq!(&prepared.png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(ClipImage::from_png(&prepared.png), Some(image));
        assert_eq!(
            i32::from_le_bytes(prepared.dib[4..8].try_into().unwrap()),
            3
        );
        assert_eq!(
            i32::from_le_bytes(prepared.dib[8..12].try_into().unwrap()),
            2
        );
    }

    fn image() -> ClipImage {
        ClipImage::from_pixmap(&tiny_skia::Pixmap::new(2, 2).unwrap()).unwrap()
    }

    #[test]
    fn replacing_pending_output_never_delivers_or_decodes_the_superseded_pick() {
        let (started, active) = std::sync::mpsc::channel();
        let (release, blocked) = std::sync::mpsc::channel();
        let mut first = true;
        let worker = Worker::start(move |image| {
            started.send(()).unwrap();
            if first {
                first = false;
                blocked.recv().unwrap();
            }
            Prepared::image(image)
        });
        worker.submit(1, image());
        active
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        worker.submit(2, image());
        worker.submit(3, image());
        release.send(()).unwrap();
        active
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let result = loop {
            if let Some(result) = worker.poll() {
                break result;
            }
            assert!(std::time::Instant::now() < until);
            std::thread::yield_now();
        };
        assert_eq!(result.0, 3);
        assert!(result.1.is_some());
        assert!(
            active.try_recv().is_err(),
            "only active and latest pending images may decode"
        );
    }

    #[test]
    fn cancellation_revokes_active_work_and_shutdown_does_not_wait_for_decoder() {
        let (started, active) = std::sync::mpsc::channel();
        let (release, blocked) = std::sync::mpsc::channel();
        let worker = Worker::start(move |image| {
            started.send(()).unwrap();
            blocked.recv().unwrap();
            Prepared::image(image)
        });
        worker.submit(1, image());
        active
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        worker.cancel();
        assert!(worker.poll().is_none());
        let (dropped, done) = std::sync::mpsc::channel();
        let dropper = std::thread::spawn(move || {
            drop(worker);
            dropped.send(()).unwrap();
        });
        done.recv_timeout(std::time::Duration::from_secs(2))
            .expect("shutdown joined a busy decoder");
        release.send(()).unwrap();
        dropper.join().unwrap();
    }

    #[test]
    fn cancellation_also_discards_already_prepared_bytes() {
        let worker = Worker::default();
        worker.submit(1, image());
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while worker.state.0.lock().unwrap().result.is_none() {
            assert!(std::time::Instant::now() < until);
            std::thread::yield_now();
        }
        worker.cancel();
        assert!(worker.poll().is_none());
        worker.submit(
            2,
            ClipImage {
                width: 0,
                height: 0,
                png_b64: "malformed".into(),
            },
        );
        let result = loop {
            if let Some(result) = worker.poll() {
                break result;
            }
            assert!(std::time::Instant::now() < until);
            std::thread::yield_now();
        };
        assert_eq!(result.0, 2);
        assert!(
            result.1.is_none(),
            "malformed input must not produce partial clipboard bytes"
        );
    }
}
