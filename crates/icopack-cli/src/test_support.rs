//! Tiny temporary-directory helper used only by unit tests.
//!
//! This keeps the dependency tree free of a test-only tempdir crate. The
//! production path never creates temporary files; every image is assembled in
//! memory and written to its final destination once.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A directory under the system temp area that is removed on drop.
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    /// Create a unique temporary directory.
    pub fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "icopack-cli-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).expect("create temporary directory");
        return Self { path };
    }

    /// The directory path.
    pub fn path(&self) -> &Path {
        return &self.path;
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}
