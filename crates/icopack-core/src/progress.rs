//! Progress reporting and cooperative cancellation.
//!
//! The CLI renders these events as terminal bars; the GUI renders the same
//! events in its status panel. Core conversion code never prints.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The current phase of a conversion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stage {
    /// Reading or parsing the source.
    Reading,
    /// Rasterizing an SVG or decoding an input image.
    Rendering,
    /// Running oxipng/Zopfli or encoding a container.
    Optimizing,
    /// Writing final files.
    Writing,
}

impl Stage {
    /// Short human-readable label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Reading => "Reading",
            Self::Rendering => "Rendering",
            Self::Optimizing => "Optimizing",
            Self::Writing => "Writing",
        }
    }
}

/// One progress update.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProgressEvent {
    /// Current phase.
    pub stage: Stage,
    /// Completed units within this stage.
    pub done: u32,
    /// Total units, when known.
    pub total: Option<u32>,
    /// What is happening right now, e.g. `optimizing 48x48`.
    pub label: String,
}

impl ProgressEvent {
    /// Completion fraction in `0.0..=1.0`, when a total is known.
    pub fn fraction(&self) -> Option<f32> {
        let total = self.total.filter(|total| *total > 0)?;
        return Some((self.done.min(total) as f32 / total as f32).clamp(0.0, 1.0));
    }
}

/// Receives progress events. Implementations must be cheap and non-blocking;
/// the GUI sink forwards to a channel.
pub trait ProgressSink: Send {
    /// Handle one update.
    fn update(&mut self, event: &ProgressEvent);

    /// Handle a non-fatal warning.
    fn warning(&mut self, _message: &str) {}
}

/// A sink that discards everything.
#[derive(Debug, Default)]
pub struct NoopSink;

impl ProgressSink for NoopSink {
    fn update(&mut self, _event: &ProgressEvent) {}
}

/// Shared cancellation flag.
#[derive(Clone, Debug, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    /// Create a fresh token.
    pub fn new() -> Self {
        return Self::default();
    }

    /// Request cancellation. Cooperative: the current size/file is allowed to
    /// finish before the next check aborts the run. Uncancellable work such as
    /// an in-flight Zopfli pass may continue in the background.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Whether cancellation has been requested.
    pub fn is_cancelled(&self) -> bool {
        return self.cancelled.load(Ordering::Relaxed);
    }
}

/// Returned when a [`Progress`] observes cancellation.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Cancelled;

impl fmt::Display for Cancelled {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        return formatter.write_str("conversion cancelled");
    }
}

impl std::error::Error for Cancelled {}

/// Progress sink plus cancellation state passed through a conversion.
pub struct Progress {
    sink: Option<Box<dyn ProgressSink>>,
    cancel: CancelToken,
}

impl Progress {
    /// A progress handle that discards events and never cancels.
    pub fn quiet() -> Self {
        return Self {
            sink: None,
            cancel: CancelToken::new(),
        };
    }

    /// A progress handle backed by `sink` and the shared `cancel` token.
    pub fn new(sink: Box<dyn ProgressSink>, cancel: CancelToken) -> Self {
        return Self {
            sink: Some(sink),
            cancel,
        };
    }

    /// The shared cancellation token.
    pub fn cancel_token(&self) -> &CancelToken {
        return &self.cancel;
    }

    /// Abort if cancellation was requested.
    pub fn check_cancelled(&self) -> std::result::Result<(), Cancelled> {
        if self.cancel.is_cancelled() {
            return Err(Cancelled);
        }
        return Ok(());
    }

    /// Emit a progress update.
    pub fn update(
        &mut self,
        stage: Stage,
        done: u32,
        total: Option<u32>,
        label: impl Into<String>,
    ) {
        let Some(sink) = self.sink.as_mut() else {
            return;
        };
        sink.update(&ProgressEvent {
            stage,
            done,
            total,
            label: label.into(),
        });
    }

    /// Emit a warning.
    pub fn warning(&mut self, message: impl AsRef<str>) {
        let Some(sink) = self.sink.as_mut() else {
            return;
        };
        sink.warning(message.as_ref());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_is_shared() {
        let token = CancelToken::new();
        let clone = token.clone();
        assert!(!token.is_cancelled());
        clone.cancel();
        assert!(token.is_cancelled());
        assert!(Progress::quiet().check_cancelled().is_ok());
    }

    #[test]
    fn fraction_is_clamped() {
        let event = ProgressEvent {
            stage: Stage::Rendering,
            done: 2,
            total: Some(4),
            label: String::new(),
        };
        assert_eq!(event.fraction(), Some(0.5));
        let event = ProgressEvent {
            done: 9,
            total: Some(4),
            ..event
        };
        assert_eq!(event.fraction(), Some(1.0));
        assert_eq!(
            ProgressEvent {
                total: None,
                ..event
            }
            .fraction(),
            None
        );
    }
}
