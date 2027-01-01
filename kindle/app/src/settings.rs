//! What can be changed in the Settings app, kept in a file next to the notes.

use std::cell::Cell;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use slint::ComponentHandle;

use crate::board::Panel;
use crate::notes::write_file;
use crate::{AppWindow, Screen};

/// Settings missing from the file, such as new ones, keep their default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Values {
    twelve_hour: bool,
    /// Until this is chosen, it depends on the town for the weather.
    fahrenheit: Option<bool>,
}

pub struct Settings {
    path: PathBuf,
    values: Cell<Values>,
}

impl Settings {
    /// Without a readable file, everything has its default.
    pub fn open(path: &Path) -> Self {
        let values = std::fs::read(path)
            .and_then(|json| Ok(serde_json::from_slice(&json)?))
            .unwrap_or_else(|error| {
                if error.kind() != io::ErrorKind::NotFound {
                    log::error!("settings: can't read {}: {error}", path.display());
                }
                Values::default()
            });
        log::info!("settings: {values:?}");
        Self { path: path.to_owned(), values: Cell::new(values) }
    }

    /// Whether times are shown like "6:05 PM" instead of "18:05".
    pub fn twelve_hour(&self) -> bool {
        self.values.get().twelve_hour
    }

    /// Changes the setting only once it is on disk.
    pub fn set_twelve_hour(&self, twelve_hour: bool) -> io::Result<()> {
        self.save(Values { twelve_hour, ..self.values.get() })
    }

    /// Whether temperatures are shown in °F instead of °C.
    pub fn fahrenheit(&self) -> bool {
        self.values.get().fahrenheit.unwrap_or(false)
    }

    pub fn set_fahrenheit(&self, fahrenheit: bool) -> io::Result<()> {
        self.save(Values { fahrenheit: Some(fahrenheit), ..self.values.get() })
    }

    /// Unless someone has chosen already.
    pub fn suggest_fahrenheit(&self, fahrenheit: bool) -> io::Result<()> {
        match self.values.get().fahrenheit {
            Some(_) => Ok(()),
            None => self.set_fahrenheit(fahrenheit),
        }
    }

    fn save(&self, values: Values) -> io::Result<()> {
        if values != self.values.get() {
            write_file(&self.path, &serde_json::to_vec_pretty(&values)?)?;
            self.values.set(values);
        }
        Ok(())
    }
}

/// Let the Settings app change them.
pub fn connect(app: &AppWindow, panel: Rc<dyn Panel>, settings: Rc<Settings>) {
    app.set_twelve_hour(settings.twelve_hour());
    app.on_open_settings({
        let (app, panel) = (app.as_weak(), panel);
        move || {
            let Some(app) = app.upgrade() else { return };
            app.set_problem("".into());
            app.set_screen(Screen::Settings);
            panel.refresh();
        }
    });
    app.set_fahrenheit(settings.fahrenheit());
    app.on_choose_fahrenheit({
        let (app, settings) = (app.as_weak(), settings.clone());
        move |fahrenheit| {
            let Some(app) = app.upgrade() else { return };
            app.set_problem(match settings.set_fahrenheit(fahrenheit) {
                Ok(()) => "".into(),
                Err(error) => {
                    log::error!("settings: can't save: {error}");
                    format!("Couldn't save this setting: {error}").into()
                }
            });
            app.set_fahrenheit(settings.fahrenheit());
            app.invoke_update_weather();
        }
    });
    app.on_choose_twelve_hour({
        let app = app.as_weak();
        move |twelve_hour| {
            let Some(app) = app.upgrade() else { return };
            app.set_problem(match settings.set_twelve_hour(twelve_hour) {
                Ok(()) => "".into(),
                Err(error) => {
                    log::error!("settings: can't save: {error}");
                    format!("Couldn't save this setting: {error}").into()
                }
            });
            app.set_twelve_hour(settings.twelve_hour());
            app.invoke_update_clock();
            app.invoke_update_weather();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    #[test]
    fn keeps_the_setting_and_survives_a_damaged_file() {
        let dir = TempDir::new();
        let path = dir.0.join("settings.json");
        let settings = Settings::open(&path);
        assert!(!settings.twelve_hour(), "24 hours unless chosen");
        settings.set_twelve_hour(true).unwrap();
        assert!(Settings::open(&path).twelve_hour());

        // The one setting leaves the other alone, and a guess doesn't change a choice.
        settings.suggest_fahrenheit(true).unwrap();
        assert!(settings.fahrenheit() && settings.twelve_hour());
        settings.set_fahrenheit(false).unwrap();
        settings.suggest_fahrenheit(true).unwrap();
        let again = Settings::open(&path);
        assert!(!again.fahrenheit() && again.twelve_hour());

        std::fs::write(&path, "{}").unwrap();
        assert!(!Settings::open(&path).twelve_hour());
        std::fs::write(&path, "{\"twelve_h").unwrap();
        let settings = Settings::open(&path);
        assert!(!settings.twelve_hour());
        settings.set_twelve_hour(true).unwrap();
        assert!(Settings::open(&path).twelve_hour());

        std::fs::remove_dir_all(&dir.0).unwrap();
        assert!(settings.set_twelve_hour(false).is_err());
        assert!(settings.twelve_hour(), "a failed save changes nothing");
    }
}
