//! The parts of Scribble Board that also run without a Kindle.

pub mod board;
pub mod clock;
pub mod forecast;
mod lipc;
pub mod merge;
pub mod notes;
pub mod post;
pub mod power;
pub mod settings;
pub mod sync;
pub mod time;
pub mod watchdog;
pub mod weather;
pub mod wifi;

use slint::ComponentHandle;
use slint::platform::WindowEvent;

slint::include_modules!();

/// Send the on-screen keyboard's keys to whichever text field has focus.
pub fn connect_keyboard(app: &AppWindow) {
    let weak = app.as_weak();
    app.on_key(move |text| {
        let Some(app) = weak.upgrade() else { return };
        for event in [
            WindowEvent::KeyPressed { text: text.clone() },
            WindowEvent::KeyReleased { text },
        ] {
            if let Err(error) = app.window().dispatch_event_with_result(event) {
                log::error!("keyboard: {error}");
            }
        }
    });
}

#[doc(hidden)]
pub mod testing {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// An empty directory, removed again at the end of the test.
    pub struct TempDir(pub PathBuf);

    impl TempDir {
        #[allow(clippy::new_without_default)]
        pub fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let name = format!(
                "scribble-board-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let dir = std::env::temp_dir().join(name);
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
