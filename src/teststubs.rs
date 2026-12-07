//! Test builds only: native file dialogs and the system browser are stand-ins, so tests
//! that click through the UI at random never block on a dialog or open a browser. A dialog
//! answers as if the person cancelled it.

pub mod rfd {
    use std::path::PathBuf;

    pub struct FileDialog;

    #[allow(clippy::new_without_default)]
    impl FileDialog {
        pub fn new() -> Self {
            Self
        }

        pub fn add_filter(self, _name: impl Into<String>, _extensions: &[impl ToString]) -> Self {
            self
        }

        pub fn set_file_name(self, _name: impl Into<String>) -> Self {
            self
        }

        pub fn set_directory(self, _dir: impl AsRef<std::path::Path>) -> Self {
            self
        }

        pub fn set_parent<W: ?Sized>(self, _parent: &W) -> Self {
            self
        }

        pub fn pick_file(self) -> Option<PathBuf> {
            None
        }

        pub fn pick_files(self) -> Option<Vec<PathBuf>> {
            None
        }

        pub fn pick_folder(self) -> Option<PathBuf> {
            None
        }

        pub fn save_file(self) -> Option<PathBuf> {
            None
        }
    }
}

pub mod open {
    pub fn that(_path: impl AsRef<std::ffi::OsStr>) -> std::io::Result<()> {
        Ok(())
    }
}
