//! Lossless PNG optimization.
//!
//! Zopfli is the default because icon PNGs are small and the extra search time
//! is acceptable for a one-shot build step. `--fast` drops to oxipng's normal
//! libdeflate path; `--no-optimize` bypasses oxipng entirely.

use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::progress::{CancelToken, Cancelled};

/// oxipng preset used when Zopfli is enabled.
const ZOPFLI_PRESET: u8 = 4;

/// oxipng preset used for `--fast`.
const FAST_PRESET: u8 = 2;

/// Which optimizer path to take.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum OptimizeMode {
    /// Write the encoder's output unchanged.
    Off,
    /// oxipng with libdeflate (no Zopfli).
    Fast,
    /// oxipng with the Zopfli deflater. The default.
    #[default]
    Zopfli,
}

impl OptimizeMode {
    /// Short label used in CLI reports.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "no optimization",
            Self::Fast => "fast",
            Self::Zopfli => "zopfli",
        }
    }
}

/// Reusable optimizer settings.
#[derive(Clone, Copy, Debug, Default)]
pub struct Optimize {
    mode: OptimizeMode,
}

impl Optimize {
    /// The default: oxipng + Zopfli.
    pub const fn zopfli() -> Self {
        return Self {
            mode: OptimizeMode::Zopfli,
        };
    }

    /// oxipng without Zopfli.
    pub const fn fast() -> Self {
        return Self {
            mode: OptimizeMode::Fast,
        };
    }

    /// No optimization at all.
    pub const fn off() -> Self {
        return Self {
            mode: OptimizeMode::Off,
        };
    }

    /// Build from the two CLI switches. `--fast` wins only when the caller has
    /// already rejected the conflicting combination.
    pub const fn from_flags(fast: bool, no_optimize: bool) -> Self {
        if no_optimize {
            return Self::off();
        }
        if fast {
            return Self::fast();
        }
        return Self::zopfli();
    }

    /// The active mode.
    pub const fn mode(self) -> OptimizeMode {
        return self.mode;
    }

    /// Optimize a PNG in memory, returning promptly when `cancel` is set.
    ///
    /// Zopfli has no cooperative cancellation hook. For Zopfli this runs the
    /// compression on a detached thread and stops waiting as soon as the
    /// token is cancelled; the in-flight compression may finish in the
    /// background and its result is discarded.
    pub fn process_with_cancel(self, png: &[u8], cancel: &CancelToken) -> Result<Vec<u8>> {
        if cancel.is_cancelled() {
            return Err(Cancelled.into());
        }
        if self.mode != OptimizeMode::Zopfli {
            let result = self.process(png)?;
            if cancel.is_cancelled() {
                return Err(Cancelled.into());
            }
            return Ok(result);
        }

        let (sender, receiver) = sync_channel(1);
        let bytes = png.to_vec();
        std::thread::Builder::new()
            .name("icopack-zopfli".to_owned())
            .spawn(move || {
                let _ = sender.send(self.process(&bytes));
            })
            .context("spawning Zopfli worker")?;

        loop {
            if cancel.is_cancelled() {
                return Err(Cancelled.into());
            }
            match receiver.recv_timeout(Duration::from_millis(50)) {
                Ok(result) => return result,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    bail!("Zopfli worker stopped without a result");
                }
            }
        }
    }

    /// Optimize a PNG in memory.
    pub fn process(self, png: &[u8]) -> Result<Vec<u8>> {
        if self.mode == OptimizeMode::Off {
            return Ok(png.to_vec());
        }

        let mut options = oxipng::Options::from_preset(match self.mode {
            OptimizeMode::Fast => FAST_PRESET,
            OptimizeMode::Zopfli => ZOPFLI_PRESET,
            OptimizeMode::Off => unreachable!("handled above"),
        });
        options.optimize_alpha = true;
        if self.mode == OptimizeMode::Zopfli {
            options.deflater = oxipng::Deflater::Zopfli(oxipng::ZopfliOptions::default());
        }

        return oxipng::optimize_from_memory(png, &options).context("optimizing PNG with oxipng");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_select_the_expected_mode() {
        assert_eq!(
            Optimize::from_flags(false, false).mode(),
            OptimizeMode::Zopfli
        );
        assert_eq!(Optimize::from_flags(true, false).mode(), OptimizeMode::Fast);
        assert_eq!(Optimize::from_flags(false, true).mode(), OptimizeMode::Off);
        assert_eq!(Optimize::from_flags(true, true).mode(), OptimizeMode::Off);
    }

    #[test]
    fn cancelled_before_zopfli_returns_cancelled() {
        let cancel = CancelToken::new();
        cancel.cancel();
        let error = Optimize::zopfli()
            .process_with_cancel(b"not a png", &cancel)
            .unwrap_err();
        assert!(error.downcast_ref::<Cancelled>().is_some());
    }

    #[test]
    fn off_returns_the_input_unchanged() {
        let data = b"not really a png".to_vec();
        assert_eq!(Optimize::off().process(&data).unwrap(), data);
    }
}
