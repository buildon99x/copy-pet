//! A watcher must apply the policy from the start of its observation, even if
//! a menu changes that policy before source lookup, payload read or UI delivery.
use crate::clipboard::eq_ci;
use std::sync::{Arc, Mutex, Weak};

type GenerationReader = Arc<dyn Fn() -> isize + Send + Sync>;


#[derive(Clone)]
pub(crate) struct SourcePolicy(Arc<Mutex<Rules>>);

struct Rules {
    current: SourceEpoch,
    pending: Vec<Weak<Mutex<Vec<String>>>>,
    reader: Option<GenerationReader>,
    cutover: Option<(isize, SourceEpoch)>,
}

#[derive(Clone)]
pub(crate) struct SourceEpoch(Arc<Mutex<Vec<String>>>);

impl SourceEpoch {
    pub fn allows(&self, source: Option<&str>) -> bool {
        source.is_none_or(|name| {
            !self
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .any(|s| eq_ci(s, name))
        })
    }
}

impl SourcePolicy {
    pub fn new(excluded: &[String]) -> Self {
        Self(Arc::new(Mutex::new(Rules {
            current: SourceEpoch(Arc::new(Mutex::new(excluded.to_vec()))),
            pending: Vec::new(),
            reader: None,
            cutover: None,
        })))
    }

    #[cfg(any(windows, target_os = "macos", test))]
    pub fn set_generation_reader(&self, reader: impl Fn() -> isize + Send + Sync + 'static) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).reader = Some(Arc::new(reader));
    }

    #[cfg(any(windows, target_os = "macos", test))]
    pub fn snapshot_for(&self, generation: isize) -> SourceEpoch {
        let rules = self.0.lock().unwrap_or_else(|e| e.into_inner());
        rules.cutover.as_ref().filter(|(saved, _)| *saved == generation)
            .map_or_else(|| rules.current.clone(), |(_, policy)| policy.clone())
    }

    #[cfg(any(target_os = "linux", test))]
    pub fn snapshot(&self) -> SourceEpoch {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .current
            .clone()
    }

    pub fn update(&self, changed: &str, excluded: &[String]) {
        let mut rules = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let revoked = excluded.iter().any(|s| eq_ci(s, changed));
        if !revoked {
            if let Some(generation) = rules.reader.as_ref().map(|read| read()) {
                let old = rules.cutover.as_ref().filter(|(saved, _)| *saved == generation)
                    .map_or_else(|| rules.current.clone(), |(_, old)| old.clone());
                rules.cutover = Some((generation, old));
            }
        }
        let previous = Arc::downgrade(&rules.current.0);
        rules.pending.push(previous);
        rules.current = SourceEpoch(Arc::new(Mutex::new(excluded.to_vec())));
        rules.pending.retain(|weak| {
            let Some(epoch) = weak.upgrade() else {
                return false;
            };
            if revoked {
                let mut blocked = epoch.lock().unwrap_or_else(|e| e.into_inner());
                if !blocked.iter().any(|s| eq_ci(s, changed)) {
                    blocked.push(changed.to_owned());
                }
            }
            true
        });
    }
}
