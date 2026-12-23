//! The parts of the test app that don't depend on Kindle hardware.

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
