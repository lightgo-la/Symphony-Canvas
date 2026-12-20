//! Test builds only: native file dialogs are stand-ins, so tests that click through the UI
//! at random never block on a dialog. A dialog answers as if the person cancelled it. Links,
//! files and folders open through `gui::open_external`, which starts no program in a test
//! (a stand-in here had to be imported by each file, and the share page's was not).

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
