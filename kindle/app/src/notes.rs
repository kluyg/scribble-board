//! The notes, kept as files that can be read without this app.
//!
//! Each note is `<id>.json`. A handwritten one also has its picture next to it
//! in `<id>.png`, in black and white. The file `last-opened` has the id of the
//! note that was opened last.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use slint_backend_kindle::Drawing;

/// Width and height of a handwritten note, in pixels.
pub const DRAWING_SIDE: usize = 1760;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Content {
    Typed { text: String },
    Drawn,
    /// Can be empty once everything on it was checked and cleared.
    List { items: Vec<Item> },
}

/// A line of a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub text: String,
    pub done: bool,
}

/// The items as text, one on each line.
pub fn to_lines(items: &[Item]) -> String {
    items.iter().map(|item| item.text.as_str()).collect::<Vec<_>>().join("\n")
}

/// The items in a text with one on each line. Those with the same text as one from
/// `before` stay checked. A changed one counts as new, so that nothing is missed.
pub fn from_lines(text: &str, before: &[Item]) -> Vec<Item> {
    let mut left: Vec<&Item> = before.iter().collect();
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| Item {
            text: line.to_owned(),
            done: left
                .iter()
                .position(|item| item.text.trim() == line)
                .is_some_and(|index| left.remove(index).done),
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: String,
    /// Milliseconds since 1970, in UTC.
    pub created: u64,
    pub updated: u64,
    pub done: bool,
    #[serde(flatten)]
    pub content: Content,
}

const LAST_OPENED: &str = "last-opened";

pub struct Store {
    dir: PathBuf,
    notes: Vec<Note>,
    last_opened: Option<String>,
    /// Files that are there but couldn't be read. They are left alone.
    pub unreadable: usize,
    unreadable_ids: Vec<String>,
    changes: u64,
}

impl Store {
    pub fn open(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let mut store = Self {
            dir: dir.to_owned(),
            notes: Vec::new(),
            // Without it the newest note is shown, so it is no problem if it's gone.
            last_opened: fs::read_to_string(dir.join(LAST_OPENED)).ok(),
            unreadable: 0,
            unreadable_ids: Vec::new(),
            changes: 0,
        };
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            // A Mac leaves "._" files next to the ones it copies.
            let hidden = path.file_name().is_some_and(|n| n.as_encoded_bytes().starts_with(b"."));
            if hidden || path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            match read_note(&path) {
                Ok(note) => store.notes.push(note),
                Err(error) => {
                    log::error!("notes: can't read {}: {error}", path.display());
                    store.unreadable += 1;
                    let id = path.file_stem().unwrap_or_default().to_string_lossy();
                    store.unreadable_ids.push(id.into_owned());
                }
            }
        }
        store.sort();
        Ok(store)
    }

    /// Open notes first, then the ones that are done, each newest first.
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    pub fn get(&self, id: &str) -> Option<&Note> {
        self.notes.iter().find(|note| note.id == id)
    }

    /// The note that was opened last, or the first one if that is gone.
    pub fn last_opened(&self) -> Option<&Note> {
        self.last_opened
            .as_deref()
            .and_then(|id| self.get(id))
            .or(self.notes.first())
    }

    /// Goes up with every change, also of which note was opened last.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// Whether there is a file for this note that couldn't be read, so that it isn't gone.
    pub fn is_unreadable(&self, id: &str) -> bool {
        self.unreadable_ids.iter().any(|other| other == id)
    }

    /// The file with the picture of a handwritten note.
    pub fn picture(&self, id: &str) -> io::Result<Vec<u8>> {
        fs::read(self.file(id, "png"))
    }

    /// Take over a note as it was written elsewhere. `picture` is needed for a handwritten
    /// one, unless the one that is here stays.
    pub fn put(&mut self, note: Note, picture: Option<&[u8]>) -> io::Result<()> {
        // It becomes a file name.
        if !is_id(&note.id) {
            return Err(invalid("not an id"));
        }
        if let Some(picture) = picture {
            read_drawing(picture)?;
            write_file(&self.file(&note.id, "png"), picture)?;
        } else if note.content == Content::Drawn && !self.file(&note.id, "png").exists() {
            return Err(invalid("without its picture"));
        }
        self.write(&note)?;
        self.notes.retain(|other| other.id != note.id);
        self.unreadable_ids.retain(|other| *other != note.id);
        self.notes.push(note);
        self.changes += 1;
        self.sort();
        Ok(())
    }

    /// Counts even if it can't be saved, until the app is closed.
    pub fn set_last_opened(&mut self, id: &str) -> io::Result<()> {
        if self.last_opened.as_deref() == Some(id) {
            return Ok(());
        }
        self.last_opened = Some(id.to_owned());
        self.changes += 1;
        write_file(&self.dir.join(LAST_OPENED), id.as_bytes())
    }

    pub fn add_typed(&mut self, text: &str) -> io::Result<String> {
        self.add(Content::Typed { text: text.to_owned() }, None)
    }

    pub fn add_drawn(&mut self, drawing: &Drawing) -> io::Result<String> {
        self.add(Content::Drawn, Some(drawing))
    }

    pub fn add_list(&mut self, items: Vec<Item>) -> io::Result<String> {
        self.add(Content::List { items }, None)
    }

    fn add(&mut self, content: Content, drawing: Option<&Drawing>) -> io::Result<String> {
        let now = now();
        // The Kindle's clock can jump back, so the time alone may be taken.
        let id = (now..)
            .map(|n| n.to_string())
            .find(|id| !self.file(id, "json").exists() && !self.file(id, "png").exists())
            .expect("there is always a later number");
        if let Some(drawing) = drawing {
            write_file(&self.file(&id, "png"), &encode(drawing)?)?;
        }
        let note = Note { id: id.clone(), created: now, updated: now, done: false, content };
        if let Err(error) = self.write(&note) {
            // Nothing would ever use the picture.
            let _ = fs::remove_file(self.file(&id, "png"));
            return Err(error);
        }
        self.notes.push(note);
        self.changes += 1;
        self.sort();
        Ok(id)
    }

    pub fn set_text(&mut self, id: &str, text: &str) -> io::Result<()> {
        self.change(id, |note| {
            note.content = Content::Typed { text: text.to_owned() };
            note.updated = now();
        })
    }

    pub fn set_items(&mut self, id: &str, items: Vec<Item>) -> io::Result<()> {
        self.change(id, |note| {
            note.content = Content::List { items };
            note.updated = now();
        })
    }

    pub fn set_drawing(&mut self, id: &str, drawing: &Drawing) -> io::Result<()> {
        write_file(&self.file(id, "png"), &encode(drawing)?)?;
        self.change(id, |note| note.updated = now())
    }

    pub fn set_done(&mut self, id: &str, done: bool) -> io::Result<()> {
        self.change(id, |note| {
            note.done = done;
            note.updated = now();
        })
    }

    pub fn drawing(&self, id: &str) -> io::Result<Drawing> {
        decode(&self.file(id, "png"))
    }

    pub fn delete(&mut self, id: &str) -> io::Result<()> {
        for extension in ["json", "png"] {
            match fs::remove_file(self.file(id, extension)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        self.notes.retain(|note| note.id != id);
        self.changes += 1;
        Ok(())
    }

    /// Changes the note only once the change is on disk.
    fn change(&mut self, id: &str, edit: impl FnOnce(&mut Note)) -> io::Result<()> {
        let index = self
            .notes
            .iter()
            .position(|note| note.id == id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "the note is gone"))?;
        let mut note = self.notes[index].clone();
        edit(&mut note);
        self.write(&note)?;
        self.notes[index] = note;
        self.changes += 1;
        self.sort();
        Ok(())
    }

    fn write(&self, note: &Note) -> io::Result<()> {
        write_file(&self.file(&note.id, "json"), &serde_json::to_vec_pretty(note)?)
    }

    fn sort(&mut self) {
        self.notes.sort_by(|a, b| {
            (a.done, b.created, &b.id).cmp(&(b.done, a.created, &a.id))
        });
    }

    fn file(&self, id: &str, extension: &str) -> PathBuf {
        self.dir.join(format!("{id}.{extension}"))
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as u64)
}

fn invalid(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

fn read_note(path: &Path) -> io::Result<Note> {
    let note: Note = serde_json::from_slice(&fs::read(path)?)?;
    // The id becomes a file name, so it has to be the one this came from.
    if path.file_stem().is_none_or(|stem| stem != note.id.as_str()) {
        return Err(invalid("its id doesn't match its file name"));
    }
    Ok(note)
}

/// Replaces the file in one step, so that a dead battery leaves either the old
/// version or the new one.
pub(crate) fn write_file(path: &Path, contents: &[u8]) -> io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".new");
    let write = || {
        let mut file = File::create(&temporary)?;
        file.write_all(contents)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)
    };
    let result = write();
    if result.is_err() {
        // Don't take up room, which may be what ran out.
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// In the file 1 is white, as usual for PNG. In a [`Drawing`] 1 is ink.
fn encode(drawing: &Drawing) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    let side = drawing.side() as u32;
    let mut encoder = png::Encoder::new(&mut out, side, side);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::One);
    let pixels: Vec<u8> = drawing.bits().iter().map(|byte| !byte).collect();
    let mut writer = encoder.write_header().map_err(invalid)?;
    writer.write_image_data(&pixels).map_err(invalid)?;
    writer.finish().map_err(invalid)?;
    Ok(out)
}

/// What the protocol allows as the id of a note.
pub fn is_id(id: &str) -> bool {
    (1..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn decode(path: &Path) -> io::Result<Drawing> {
    read_drawing(&fs::read(path)?)
}

fn read_drawing(file: &[u8]) -> io::Result<Drawing> {
    let mut decoder = png::Decoder::new(io::Cursor::new(file));
    decoder.set_transformations(png::Transformations::IDENTITY);
    let mut reader = decoder.read_info().map_err(invalid)?;
    let info = reader.info();
    if (info.width, info.height) != (DRAWING_SIDE as u32, DRAWING_SIDE as u32)
        || info.color_type != png::ColorType::Grayscale
        || info.bit_depth != png::BitDepth::One
    {
        return Err(invalid("not a drawing made by this app"));
    }
    let size = reader.output_buffer_size().ok_or_else(|| invalid("too large"))?;
    let mut pixels = vec![0; size];
    let frame = reader.next_frame(&mut pixels).map_err(invalid)?;
    pixels.truncate(frame.buffer_size());
    pixels.iter_mut().for_each(|byte| *byte = !*byte);
    Drawing::from_bits(DRAWING_SIDE, pixels).ok_or_else(|| invalid("wrong amount of data"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    #[test]
    fn everything_survives_reopening() {
        let dir = TempDir::new();
        let mut store = Store::open(&dir.0).unwrap();
        let milk = store.add_typed("Milk\n\"2\" liters \u{fc}").unwrap();
        let mut heart = Drawing::new(DRAWING_SIDE);
        heart.set(3, 7, true);
        heart.set(1759, 1759, true);
        let drawn = store.add_drawn(&heart).unwrap();
        assert_ne!(milk, drawn);
        store.set_done(&milk, true).unwrap();

        let store = Store::open(&dir.0).unwrap();
        assert_eq!(store.unreadable, 0);
        let ids: Vec<_> = store.notes().iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, [&drawn, &milk], "done notes go last");
        assert_eq!(
            store.get(&milk).unwrap().content,
            Content::Typed { text: "Milk\n\"2\" liters \u{fc}".into() }
        );
        assert_eq!(store.drawing(&drawn).unwrap(), heart);
    }

    #[test]
    fn newest_first() {
        let dir = TempDir::new();
        let mut store = Store::open(&dir.0).unwrap();
        let ids: Vec<_> = (0..5).map(|n| store.add_typed(&n.to_string()).unwrap()).collect();
        let shown: Vec<_> = store.notes().iter().map(|n| n.id.clone()).collect();
        assert!(shown.iter().eq(ids.iter().rev()), "{shown:?}");
    }

    #[test]
    fn remembers_the_last_opened_note() {
        let dir = TempDir::new();
        let mut store = Store::open(&dir.0).unwrap();
        assert_eq!(store.last_opened(), None);
        let ids: Vec<_> = (0..3).map(|n| store.add_typed(&n.to_string()).unwrap()).collect();
        assert_eq!(store.last_opened().unwrap().id, ids[2], "the newest to begin with");
        store.set_last_opened(&ids[0]).unwrap();
        store.set_done(&ids[0], true).unwrap();

        let mut store = Store::open(&dir.0).unwrap();
        assert_eq!((store.notes().len(), store.unreadable), (3, 0));
        assert_eq!(store.last_opened().unwrap().id, ids[0]);
        store.delete(&ids[0]).unwrap();
        assert_eq!(store.last_opened().unwrap().id, ids[2]);
    }

    fn item(text: &str, done: bool) -> Item {
        Item { text: text.into(), done }
    }

    #[test]
    fn lists_survive_reopening() {
        let dir = TempDir::new();
        let mut store = Store::open(&dir.0).unwrap();
        let id = store.add_list(vec![item("Milk", false), item("Eggs", false)]).unwrap();
        store.set_items(&id, vec![item("Milk", true), item("Eggs", false)]).unwrap();
        let empty = store.add_list(Vec::new()).unwrap();
        let store = Store::open(&dir.0).unwrap();
        assert_eq!(store.unreadable, 0);
        assert_eq!(
            store.get(&id).unwrap().content,
            Content::List { items: vec![item("Milk", true), item("Eggs", false)] }
        );
        assert_eq!(store.get(&empty).unwrap().content, Content::List { items: Vec::new() });
    }

    #[test]
    fn editing_a_list_keeps_what_is_checked() {
        let before = [item("Milk", true), item("Eggs", false), item("Bread", true)];
        assert_eq!(from_lines(&to_lines(&before), &before), before);
        assert_eq!(
            from_lines("\n Bread \n\nMilk\nMilk\nEggs, 12\n", &before),
            [item("Bread", true), item("Milk", true), item("Milk", false), item("Eggs, 12", false)]
        );
        assert_eq!(from_lines(" \n\n", &before), []);
    }

    #[test]
    fn edits_and_deletes_reach_the_disk() {
        let dir = TempDir::new();
        let mut store = Store::open(&dir.0).unwrap();
        let typed = store.add_typed("a").unwrap();
        let drawn = store.add_drawn(&Drawing::new(DRAWING_SIDE)).unwrap();
        store.set_text(&typed, "b").unwrap();
        store.delete(&drawn).unwrap();
        let store = Store::open(&dir.0).unwrap();
        assert_eq!(store.notes().len(), 1);
        assert_eq!(store.get(&typed).unwrap().content, Content::Typed { text: "b".into() });
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1, "no files left behind");
    }

    #[test]
    fn a_damaged_file_costs_only_that_note_and_is_kept() {
        let dir = TempDir::new();
        Store::open(&dir.0).unwrap().add_typed("fine").unwrap();
        fs::write(dir.0.join("5.json"), "{ half a no").unwrap();
        fs::write(dir.0.join("6.json"), r#"{"id":"../x","created":1,"updated":1,"done":false,"kind":"drawn"}"#).unwrap();
        fs::write(dir.0.join("._7.json"), "Mac").unwrap();
        fs::write(dir.0.join("8.json.new"), "interrupted").unwrap();
        let store = Store::open(&dir.0).unwrap();
        assert_eq!((store.notes().len(), store.unreadable), (1, 2));
        assert!(dir.0.join("5.json").exists());
    }

    #[test]
    fn a_failed_save_leaves_no_file_behind() {
        let dir = TempDir::new();
        let path = dir.0.join("note.json");
        fs::create_dir(&path).unwrap();
        assert!(write_file(&path, b"new").is_err());
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }

    #[test]
    fn a_failed_save_changes_nothing() {
        let dir = TempDir::new();
        let mut store = Store::open(&dir.0).unwrap();
        let id = store.add_typed("old").unwrap();
        fs::remove_dir_all(&dir.0).unwrap();
        assert!(store.set_text(&id, "new").is_err());
        assert!(store.add_typed("more").is_err());
        assert_eq!(store.notes().len(), 1);
        assert_eq!(store.get(&id).unwrap().content, Content::Typed { text: "old".into() });
    }
}
