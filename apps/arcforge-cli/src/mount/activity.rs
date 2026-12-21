//! Request lifetimes, independent of the cache and the FUSE reply channel.
//! Interrupts and unmounts must get through while a decoder holds the cache.
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use arcforge_core::archive::CancellationToken;
use fuser::Errno;

pub(super) struct Activity(Mutex<State>);

struct State {
    last: Instant,
    handles: usize,
    pending: HashMap<u64, CancellationToken>,
    stopped: bool,
}

impl Default for Activity {
    fn default() -> Self {
        Self(Mutex::new(State {
            last: Instant::now(),
            handles: 0,
            pending: HashMap::new(),
            stopped: false,
        }))
    }
}

pub(super) struct Request {
    activity: Arc<Activity>,
    pub id: u64,
    pub cancel: CancellationToken,
}

impl Drop for Request {
    fn drop(&mut self) {
        let mut state = self.activity.state();
        state.pending.remove(&self.id);
        state.last = Instant::now();
    }
}

impl Activity {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub fn touch(&self) -> Result<(), Errno> {
        let mut state = self.state();
        if state.stopped {
            return Err(Errno::ESTALE);
        }
        state.last = Instant::now();
        Ok(())
    }

    pub fn begin(self: &Arc<Self>, id: u64) -> Result<Request, Errno> {
        let mut state = self.state();
        if state.stopped {
            return Err(Errno::ESTALE);
        }
        let cancel = CancellationToken::new();
        state.pending.insert(id, cancel.clone());
        Ok(Request {
            activity: Arc::clone(self),
            id,
            cancel,
        })
    }

    pub fn interrupt(&self, id: u64) -> Result<(), Errno> {
        // FUSE can interrupt after dispatch but just before begin. Ask
        // fuser to deliver that interrupt again once the request exists.
        self.state().pending.get(&id).ok_or(Errno::EAGAIN)?.cancel();
        Ok(())
    }

    pub fn opened(&self) -> Result<(), Errno> {
        let mut state = self.state();
        if state.stopped {
            return Err(Errno::ESTALE);
        }
        state.handles += 1;
        Ok(())
    }

    pub fn released(&self) {
        let mut state = self.state();
        state.handles = state.handles.saturating_sub(1);
        state.last = Instant::now();
    }

    // Decide and close admission under one lock. A new open cannot race an
    // idle timeout that has already committed to unmounting.
    pub fn expire_if_idle(&self, now: Instant, delay: Duration) -> bool {
        let mut state = self.state();
        if state.handles == 0
            && state.pending.is_empty()
            && now.saturating_duration_since(state.last) >= delay
        {
            state.stopped = true;
            return true;
        }
        false
    }

    pub fn stop(&self) {
        let mut state = self.state();
        state.stopped = true;
        for token in state.pending.values() {
            token.cancel();
        }
    }
}
