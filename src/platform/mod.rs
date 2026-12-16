//! OS layer: hotkey, window capture, OCR, focus and key input.
//! Real implementation is Windows-only; other OSes get stubs so the
//! rest of the code can still be compiled and unit-tested.

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::*;

#[cfg(not(windows))]
mod stub;
#[cfg(not(windows))]
pub use stub::*;

/// Downloads folder for saved tables.
pub fn downloads_dir() -> std::path::PathBuf {
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".into());
    std::path::Path::new(&home).join("Downloads")
}
