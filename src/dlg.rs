//! File dialogs, windows of other programs and the end of the program – all of it does nothing
//! in automatic tests (`set_headless`).
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

static HEADLESS: AtomicBool = AtomicBool::new(false);
pub fn headless() -> bool {
    HEADLESS.load(Ordering::Relaxed)
}
#[cfg(test)]
pub fn set_headless() {
    HEADLESS.store(true, Ordering::Relaxed)
}

pub struct FileDialog(rfd::FileDialog);
pub fn file() -> FileDialog {
    FileDialog(rfd::FileDialog::new())
}
impl FileDialog {
    pub fn add_filter(self, name: &str, ext: &[impl ToString]) -> Self {
        FileDialog(self.0.add_filter(name, ext))
    }
    pub fn set_title(self, t: impl Into<String>) -> Self {
        FileDialog(self.0.set_title(t))
    }
    pub fn set_file_name(self, n: impl Into<String>) -> Self {
        FileDialog(self.0.set_file_name(n))
    }
    pub fn set_directory(self, p: impl AsRef<Path>) -> Self {
        FileDialog(self.0.set_directory(p))
    }
    pub fn pick_file(self) -> Option<PathBuf> {
        if headless() { None } else { self.0.pick_file() }
    }
    pub fn pick_files(self) -> Option<Vec<PathBuf>> {
        if headless() { None } else { self.0.pick_files() }
    }
    pub fn pick_folder(self) -> Option<PathBuf> {
        if headless() { None } else { self.0.pick_folder() }
    }
    pub fn save_file(self) -> Option<PathBuf> {
        if headless() { None } else { self.0.save_file() }
    }
}
