//! Progress reporting and cooperative cancellation without pulling a UI
//! framework into the core.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::error::{Error, Result};

/// A coarse-grained progress event. UIs render it, the CLI prints it.
#[derive(Clone, Debug)]
pub enum Progress {
    /// A human readable step, already in English.
    Message(String),
    /// Bytes received while downloading.
    Download { received: u64, total: Option<u64> },
}

/// Callback used by the long-running operations.
pub type ProgressFn<'a> = &'a (dyn Fn(Progress) + Send + Sync);

/// A callback that ignores everything, for tests and one-shot calls.
pub fn silent(_: Progress) {}

pub fn message(progress: ProgressFn<'_>, text: impl Into<String>) {
    progress(Progress::Message(text.into()));
}

/// Cooperative cancellation token shared between the UI thread and a worker.
///
/// Operations poll it between steps (and during downloads/VirusTotal polls);
/// when set they return [`Error::Cancelled`] and keep any resumable
/// `.part` download so a retry can continue from where it stopped.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }

    /// Sleeps for `duration`, waking early with [`Error::Cancelled`] when the
    /// token is cancelled.
    pub fn sleep(&self, duration: Duration) -> Result<()> {
        let deadline = Instant::now() + duration;
        loop {
            self.check()?;
            let now = Instant::now();
            if now >= deadline {
                return Ok(());
            }
            std::thread::sleep((deadline - now).min(Duration::from_millis(100)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_token_interrupts_sleep() {
        let token = CancelToken::new();
        token.cancel();
        assert!(token.is_cancelled());
        assert!(matches!(
            token.sleep(Duration::from_secs(60)),
            Err(Error::Cancelled)
        ));
        assert!(matches!(token.check(), Err(Error::Cancelled)));
    }

    #[test]
    fn cancel_token_is_shared_between_clones() {
        let token = CancelToken::new();
        let clone = token.clone();
        assert!(token.check().is_ok());
        clone.cancel();
        assert!(token.is_cancelled());
        assert!(matches!(token.check(), Err(Error::Cancelled)));
    }
}
