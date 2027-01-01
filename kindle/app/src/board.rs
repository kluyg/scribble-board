//! What the buttons do: moves notes between the files, the board and the pen.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use slint::{ComponentHandle, Image, Model, ModelRc, Rgb8Pixel, SharedPixelBuffer, Timer, VecModel, Weak};
use slint_backend_kindle::{Drawing, KindleBackend, PenTool};

use crate::notes::{Content, DRAWING_SIDE, Item, Note, Store, from_lines, to_lines};
use crate::settings::Settings;
use crate::time::Local;
use crate::{AppWindow, Card, Confirm, ListItem, Screen, Tool};

/// The parts of the Kindle that the board needs. Tests use a stand-in.
pub trait Panel {
    fn load(&self, drawing: Drawing);
    fn drawing(&self) -> Drawing;
    fn place(&self, corner: Option<(f32, f32)>);
    fn set_tool(&self, tool: PenTool);
    fn undo(&self);
    fn clear(&self);
    /// Redraw everything without leaving ghosts of earlier pictures.
    fn refresh(&self);
    fn set_asleep(&self, asleep: bool);
}

impl Panel for KindleBackend {
    fn load(&self, drawing: Drawing) {
        self.load_drawing(drawing);
    }
    fn drawing(&self) -> Drawing {
        KindleBackend::drawing(self)
    }
    fn place(&self, corner: Option<(f32, f32)>) {
        self.place_drawing(corner);
    }
    fn set_tool(&self, tool: PenTool) {
        self.set_pen_tool(tool);
    }
    fn undo(&self) {
        self.undo_ink();
    }
    fn clear(&self) {
        self.clear_ink();
    }
    fn refresh(&self) {
        self.refresh_screen();
    }
    fn set_asleep(&self, asleep: bool) {
        KindleBackend::set_asleep(self, asleep);
    }
}

/// The note being edited. A new one has no id until it is saved.
struct Open {
    id: Option<String>,
    before: Before,
}

enum Before {
    Typed(String),
    Drawn(Drawing),
    /// `adding` starts on a new line, and ends where the new items are.
    List { items: Vec<Item>, adding: bool },
}

/// Memory for small copies of drawings, in bytes. Enough for the home screen and the
/// notes in one orientation, so that going back and forth is quick.
const THUMBNAIL_MEMORY: usize = 32 << 20;

/// How long powerd gets to say that the power button woke the Kindle.
const WAKE_LIMIT: Duration = Duration::from_secs(3);

struct Thumbnail {
    id: String,
    side: u32,
    done: bool,
    image: Image,
}

impl Thumbnail {
    fn bytes(&self) -> usize {
        self.side as usize * self.side as usize * size_of::<Rgb8Pixel>()
    }
}

/// The last used one is last.
#[derive(Default)]
struct Thumbnails(Vec<Thumbnail>);

impl Thumbnails {
    fn get(&mut self, id: &str, side: u32, done: bool) -> Option<Image> {
        let index = self.0.iter().position(|t| (t.id.as_str(), t.side, t.done) == (id, side, done))?;
        let known = self.0.remove(index);
        let image = known.image.clone();
        self.0.push(known);
        Some(image)
    }

    /// Makes room by forgetting those that weren't used for longest.
    fn add(&mut self, new: Thumbnail) {
        self.0.retain(|t| t.id != new.id || t.done == new.done);
        self.0.push(new);
        let mut total: usize = self.0.iter().map(Thumbnail::bytes).sum();
        while total > THUMBNAIL_MEMORY && self.0.len() > 1 {
            total -= self.0.remove(0).bytes();
        }
    }

    fn forget(&mut self, id: &str) {
        self.0.retain(|t| t.id != id);
    }
}

pub struct Board {
    app: Weak<AppWindow>,
    panel: Rc<dyn Panel>,
    settings: Rc<Settings>,
    store: RefCell<Store>,
    open: RefCell<Option<Open>>,
    /// Where to go once the open note is done: the home screen or the board.
    back: Cell<Screen>,
    page: Cell<usize>,
    thumbnails: RefCell<Thumbnails>,
    /// What is on the big note, if that is a list. Checking one off changes only its row,
    /// so that only that is drawn again.
    items: RefCell<Rc<VecModel<ListItem>>>,
    /// Notes from a phone that nobody has touched here yet.
    fresh: RefCell<HashSet<String>>,
    /// The sizes and the number of small notes that the cards were last made for.
    cards_fit: Cell<(f32, f32, i32)>,
    fell_asleep: Cell<Option<SystemTime>>,
    second_refresh: Timer,
    /// Runs while powerd should be waking up.
    overdue: slint::Timer,
}

impl Board {
    pub fn new(
        app: &AppWindow,
        panel: Rc<dyn Panel>,
        store: Store,
        settings: Rc<Settings>,
    ) -> Rc<Self> {
        if store.unreadable > 0 {
            app.set_problem(
                format!("{} saved note(s) couldn't be read", store.unreadable).into(),
            );
        }
        let board = Rc::new(Self {
            app: app.as_weak(),
            panel,
            settings,
            store: RefCell::new(store),
            open: RefCell::new(None),
            back: Cell::new(Screen::Home),
            page: Cell::new(0),
            thumbnails: RefCell::default(),
            items: RefCell::default(),
            fresh: RefCell::default(),
            cards_fit: Cell::default(),
            fell_asleep: Cell::new(None),
            second_refresh: Timer::default(),
            overdue: slint::Timer::default(),
        });
        board.connect(app);
        board.show_cards();
        board
    }

    fn connect(self: &Rc<Self>, app: &AppWindow) {
        macro_rules! on {
            ($connect:ident, |$board:ident $(, $arg:ident)*| $body:expr) => {
                app.$connect({
                    let $board = Rc::downgrade(self);
                    move |$($arg),*| {
                        if let Some($board) = $board.upgrade() {
                            $body;
                        }
                    }
                })
            };
        }
        on!(on_open_notes, |board| {
            board.page.set(0);
            board.show(Screen::Board);
        });
        on!(on_open_notes_at, |board, id| {
            board.page.set(0);
            board.opened(&id);
            board.show(Screen::Board);
        });
        on!(on_go_home, |board| board.go_home());
        on!(on_put_away, |board| board.put_away());
        on!(on_new_typed, |board| board.edit(None, Before::Typed(String::new())));
        on!(on_new_drawn, |board| board.edit(None, Before::Drawn(Drawing::new(DRAWING_SIDE))));
        on!(on_new_list, |board| {
            board.edit(None, Before::List { items: Vec::new(), adding: false });
        });
        on!(on_add_items, |board, id| board.open(&id, true));
        on!(on_toggle_item, |board, id, index| board.toggle_item(&id, index as usize));
        on!(on_clear_checked, |board, id| board.clear_checked(&id));
        on!(on_show_big, |board, id| {
            board.opened(&id);
            board.show_cards();
            board.panel.refresh();
        });
        on!(on_open, |board, id| board.open(&id, false));
        on!(on_toggle_done, |board, id| board.toggle_done(&id));
        on!(on_turn_page, |board, by| board.turn_page(by));
        on!(on_finish, |board| board.finish(board.back.get()));
        on!(on_delete_note, |board| board.delete());
        on!(on_choose_tool, |board, tool| board.panel.set_tool(match tool {
            Tool::Pen => PenTool::Pen,
            Tool::Marker => PenTool::Marker,
            Tool::Eraser => PenTool::Eraser,
        }));
        on!(on_undo, |board| board.panel.undo());
        on!(on_clear, |board| board.panel.clear());
        on!(on_layout_changed, |board| board.layout_changed());
        on!(on_power_changed, |board, asleep| if asleep {
            board.sleep()
        } else {
            board.wake()
        });
    }

    fn app(&self) -> AppWindow {
        self.app.upgrade().expect("the window outlives the event loop")
    }

    fn problem(&self, what: &str, error: &std::io::Error) {
        log::error!("{what}: {error}");
        self.app().set_problem(format!("{what}: {error}").into());
    }

    pub fn with_store<T>(&self, work: impl FnOnce(&mut Store) -> T) -> T {
        work(&mut self.store.borrow_mut())
    }

    /// Show what came from the phones: the notes that changed, each with whether it is new,
    /// and the one to make the big one. Not while a note is open. Returns whether there is
    /// another big note now.
    pub fn arrived(&self, changed: &[(String, bool)], big: Option<&str>) -> bool {
        for (id, new) in changed {
            self.thumbnails.borrow_mut().forget(id);
            if *new {
                self.fresh.borrow_mut().insert(id.clone());
            }
        }
        let big = big.filter(|big| {
            let store = self.store.borrow();
            store.get(big).is_some() && store.last_opened().is_none_or(|note| note.id != *big)
        });
        if let Some(big) = big {
            self.keep_big(big);
        }
        if changed.is_empty() && big.is_none() {
            return false;
        }
        self.show_cards();
        if matches!(self.app().get_screen(), Screen::Home | Screen::Board) {
            self.panel.refresh();
        }
        big.is_some()
    }

    /// Someone opened this note here.
    fn opened(&self, id: &str) {
        self.fresh.borrow_mut().remove(id);
        self.keep_big(id);
    }

    /// Make this the big note on the board.
    fn keep_big(&self, id: &str) {
        if let Err(error) = self.store.borrow_mut().set_last_opened(id) {
            log::error!("can't save which note was opened last: {error}");
        }
    }

    /// `adding` only matters for a list.
    fn open(&self, id: &str, adding: bool) {
        self.fresh.borrow_mut().remove(id);
        let content = self.store.borrow().get(id).map(|note| note.content.clone());
        let before = match content {
            None => return,
            Some(Content::Typed { text }) => Before::Typed(text),
            Some(Content::List { items }) => Before::List { items, adding },
            Some(Content::Drawn) => {
                let drawing = self.store.borrow().drawing(id);
                match drawing {
                    Ok(drawing) => Before::Drawn(drawing),
                    Err(error) => return self.problem("Couldn't open this drawing", &error),
                }
            }
        };
        self.edit(Some(id.to_owned()), before);
    }

    fn edit(&self, id: Option<String>, before: Before) {
        let app = self.app();
        app.set_problem("".into());
        let home = app.get_screen() == Screen::Home;
        self.back.set(if home { Screen::Home } else { Screen::Board });
        match &before {
            Before::Typed(text) => {
                app.set_draft(text.into());
                app.set_typing_list(false);
                app.set_new_line(text.is_empty());
                app.set_screen(Screen::Typing);
            }
            Before::List { items, adding } => {
                let mut text = to_lines(items);
                if *adding && !items.is_empty() {
                    text.push('\n');
                }
                app.set_draft(text.into());
                app.set_typing_list(true);
                app.set_new_line(*adding || items.is_empty());
                app.set_screen(Screen::Typing);
            }
            Before::Drawn(drawing) => {
                app.set_tool(Tool::Pen);
                self.panel.set_tool(PenTool::Pen);
                self.panel.load(drawing.clone());
                app.set_screen(Screen::Drawing);
            }
        }
        *self.open.borrow_mut() = Some(Open { id, before });
        self.place_drawing();
        self.panel.refresh();
    }

    /// Save the open note. An empty one is removed instead. Without an open note
    /// there is nothing to do, which also counts as success.
    fn save(&self) -> std::io::Result<()> {
        if let Some(id) = self.save_open()? {
            self.page.set(0);
            self.opened(&id);
        }
        Ok(())
    }

    /// Returns the id if this made a new note.
    fn save_open(&self) -> std::io::Result<Option<String>> {
        let mut open = self.open.borrow_mut();
        let Some(Open { id, before }) = open.as_mut() else {
            return Ok(None);
        };
        let mut store = self.store.borrow_mut();
        let saved = match before {
            Before::Typed(before) => {
                let text = self.app().get_draft();
                match id.as_deref() {
                    None if text.trim().is_empty() => Ok(None),
                    None => store.add_typed(&text).map(Some),
                    Some(id) if text.trim().is_empty() => store.delete(id).map(|()| None),
                    Some(_) if text == before.as_str() => Ok(None),
                    Some(id) => store.set_text(id, &text).map(|()| None),
                }
            }
            Before::List { items: before, .. } => {
                let items = from_lines(&self.app().get_draft(), before);
                match id.as_deref() {
                    None if items.is_empty() => Ok(None),
                    None => store.add_list(items).map(Some),
                    Some(_) if items == *before => Ok(None),
                    // Also without any items, as more can be added later.
                    Some(id) => store.set_items(id, items).map(|()| None),
                }
            }
            Before::Drawn(before) => {
                let drawing = self.panel.drawing();
                match id.as_deref() {
                    None if drawing.is_blank() => Ok(None),
                    None => store.add_drawn(&drawing).map(Some),
                    Some(id) if drawing.is_blank() => {
                        self.thumbnails.borrow_mut().forget(id);
                        store.delete(id).map(|()| None)
                    }
                    Some(_) if drawing == *before => Ok(None),
                    Some(id) => {
                        self.thumbnails.borrow_mut().forget(id);
                        store.set_drawing(id, &drawing).map(|()| None)
                    }
                }
            }
        };
        let new = saved?;
        *open = None;
        Ok(new)
    }

    /// Save the open note, if any, and go to this screen. If saving fails the note
    /// stays open, so that nothing is lost.
    fn finish(&self, then: Screen) {
        let was_open = self.open.borrow().is_some();
        let adding = matches!(
            *self.open.borrow(),
            Some(Open { before: Before::List { adding: true, .. }, .. })
        );
        match self.save() {
            Ok(()) => {
                if was_open {
                    self.app().set_problem("".into());
                }
                self.show(then);
                if adding {
                    // The last one, where the new items are.
                    self.app().set_list_page(i32::MAX);
                }
            }
            Err(error) => self.problem("Couldn't save this note", &error),
        }
    }

    fn go_home(&self) {
        self.page.set(0);
        self.show(Screen::Home);
    }

    /// Nobody is using the app any more: save, and go back to the home screen. The
    /// Clock app stays open, as it is there to be looked at.
    fn put_away(&self) {
        let app = self.app();
        app.set_confirm(Confirm::Nothing);
        if !matches!(app.get_screen(), Screen::Home | Screen::Clock) {
            self.page.set(0);
            self.finish(Screen::Home);
        }
        app.set_list_page(0);
    }

    fn delete(&self) {
        let id = self.open.borrow().as_ref().and_then(|open| open.id.clone());
        if let Some(id) = id {
            let deleted = self.store.borrow_mut().delete(&id);
            if let Err(error) = deleted {
                return self.problem("Couldn't delete this note", &error);
            }
            self.thumbnails.borrow_mut().forget(&id);
        }
        *self.open.borrow_mut() = None;
        self.show(self.back.get());
    }

    fn toggle_done(&self, id: &str) {
        let Some(done) = self.store.borrow().get(id).map(|note| note.done) else {
            return;
        };
        self.fresh.borrow_mut().remove(id);
        let result = self.store.borrow_mut().set_done(id, !done);
        match result {
            Ok(()) => self.show_cards(),
            Err(error) => self.problem("Couldn't save this", &error),
        }
    }

    fn items(&self, id: &str) -> Option<Vec<Item>> {
        match &self.store.borrow().get(id)?.content {
            Content::List { items } => Some(items.clone()),
            _ => None,
        }
    }

    /// Check off an item on the big note, or uncheck it.
    fn toggle_item(&self, id: &str, index: usize) {
        self.fresh.borrow_mut().remove(id);
        let Some(mut items) = self.items(id) else { return };
        let Some(item) = items.get_mut(index) else { return };
        item.done = !item.done;
        let row = ListItem { text: item.text.as_str().into(), done: item.done };
        let any_checked = items.iter().any(|item| item.done);
        let result = self.store.borrow_mut().set_items(id, items);
        match result {
            Ok(()) => {
                self.items.borrow().set_row_data(index, row);
                self.app().set_any_checked(any_checked);
            }
            Err(error) => self.problem("Couldn't save this", &error),
        }
    }

    /// Take everything that is checked off this list.
    fn clear_checked(&self, id: &str) {
        let Some(mut items) = self.items(id) else { return };
        items.retain(|item| !item.done);
        let result = self.store.borrow_mut().set_items(id, items);
        match result {
            Ok(()) => {
                self.show_cards();
                self.panel.refresh();
            }
            Err(error) => self.problem("Couldn't save this", &error),
        }
    }

    fn turn_page(&self, by: i32) {
        self.page.set(self.page.get().saturating_add_signed(by as isize));
        self.show_cards();
        self.panel.refresh();
    }

    /// The home screen or the board.
    fn show(&self, screen: Screen) {
        self.panel.place(None);
        self.app().set_screen(screen);
        self.app().set_list_page(0);
        self.show_cards();
        self.panel.refresh();
    }

    /// Fill the board, or the notes on the home screen, from the saved notes.
    fn show_cards(&self) {
        let app = self.app();
        // At the start the window has no size yet. `layout_changed` is called once it has.
        if app.get_big_picture_side() <= 0.0 {
            return;
        }
        self.cards_fit.set(cards_fit(&app));
        let store = self.store.borrow();
        let big = store.last_opened();
        if big.is_none_or(|big| app.get_big_card().id != big.id.as_str()) {
            app.set_list_page(0);
        }
        let items: &[Item] = match big.map(|big| &big.content) {
            Some(Content::List { items }) => items,
            _ => &[],
        };
        app.set_any_checked(items.iter().any(|item| item.done));
        let rows = items
            .iter()
            .map(|item| ListItem { text: item.text.as_str().into(), done: item.done });
        let rows = Rc::new(rows.collect::<VecModel<_>>());
        app.set_big_items(rows.clone().into());
        *self.items.borrow_mut() = rows;
        app.set_big_card(match big {
            Some(note) => self.card(&store, note, app.get_big_picture_side()),
            None => Card::default(),
        });
        let others: Vec<&Note> = store
            .notes()
            .iter()
            .filter(|note| big.is_none_or(|big| big.id != note.id))
            .collect();
        let per_page = app.get_cards_per_page().max(1) as usize;
        let pages = others.len().div_ceil(per_page).max(1);
        self.page.set(self.page.get().min(pages - 1));
        let cards: Vec<Card> = others
            .iter()
            .skip(self.page.get() * per_page)
            .take(per_page)
            .map(|note| self.card(&store, note, app.get_picture_side()))
            .collect();
        app.set_cards(ModelRc::new(VecModel::from(cards)));
        app.set_page(self.page.get() as i32);
        app.set_pages(pages as i32);
    }

    fn card(&self, store: &Store, note: &Note, picture_side: f32) -> Card {
        let mut card = Card {
            id: note.id.as_str().into(),
            done: note.done,
            fresh: self.fresh.borrow().contains(&note.id),
            // The board can stay up for days without a change, so nothing like
            // "today" that goes stale.
            date: Local::new(UNIX_EPOCH + Duration::from_millis(note.created))
                .short(self.settings.twelve_hour())
                .into(),
            ..Default::default()
        };
        match &note.content {
            Content::Typed { text } => card.text = text.trim().into(),
            Content::List { items } => {
                card.list = true;
                card.text = summary(items).into();
            }
            Content::Drawn => match self.thumbnail(store, note, picture_side.max(1.0) as u32) {
                Ok(image) => {
                    card.drawn = true;
                    card.picture = image;
                }
                Err(error) => {
                    log::error!("can't read drawing {}: {error}", note.id);
                    card.text = "This drawing can't be read".into();
                }
            },
        }
        card
    }

    fn thumbnail(&self, store: &Store, note: &Note, side: u32) -> std::io::Result<Image> {
        let mut thumbnails = self.thumbnails.borrow_mut();
        if let Some(image) = thumbnails.get(&note.id, side, note.done) {
            return Ok(image);
        }
        let image = shrink(&store.drawing(&note.id)?, side, note.done);
        thumbnails.add(Thumbnail {
            id: note.id.clone(),
            side,
            done: note.done,
            image: image.clone(),
        });
        Ok(image)
    }

    /// A turn changes several sizes, and this is called for each. By then all of them
    /// are new, so making the cards once is enough.
    fn layout_changed(&self) {
        self.place_drawing();
        let app = self.app();
        if matches!(app.get_screen(), Screen::Home | Screen::Board)
            && self.cards_fit.get() != cards_fit(&app)
        {
            self.show_cards();
        }
    }

    fn place_drawing(&self) {
        let app = self.app();
        // Ink goes on top of everything, so it has to make way for a question.
        let shown = app.get_screen() == Screen::Drawing && app.get_confirm() == Confirm::Nothing;
        self.panel
            .place(shown.then(|| (app.get_canvas_x(), app.get_canvas_y())));
    }

    /// powerd is putting the Kindle to sleep, which it only does if it didn't keep out
    /// for the clock. Leave the notes up for as long as it sleeps.
    pub fn sleep(self: &Rc<Self>) {
        let app = self.app();
        if app.get_asleep() {
            return;
        }
        app.set_confirm(Confirm::Nothing);
        match app.get_screen() {
            Screen::Settings => {}
            // Not the home screen or the clock: the time would stop, and be wrong.
            _ => {
                self.page.set(0);
                self.finish(Screen::Board);
            }
        }
        app.invoke_stop_clock();
        app.set_asleep(true);
        self.fell_asleep.set(Some(SystemTime::now()));
        self.panel.set_asleep(true);
        self.panel.refresh();
        // Once more, in case the Kindle drew something of its own meanwhile. It
        // stays up for about a minute before it suspends.
        self.refresh_again(Duration::from_secs(3));
    }

    pub fn wake(self: &Rc<Self>) {
        let app = self.app();
        if !app.get_asleep() {
            return;
        }
        self.overdue.stop();
        app.set_asleep(false);
        self.panel.set_asleep(false);
        app.invoke_start_clock();
        self.put_away();
        self.panel.refresh();
        let slept = self.fell_asleep.take().and_then(|start| start.elapsed().ok());
        log::info!("slept for {slept:?}");
        // After an hour the Kindle hibernates, and shows a banner as it wakes.
        if slept.is_none_or(|slept| slept > Duration::from_secs(3600)) {
            self.refresh_again(Duration::from_secs(2));
        } else {
            self.second_refresh.stop();
        }
    }

    /// powerd wakes the Kindle when the power button is pressed, and then says so. If it
    /// doesn't, such as after USB was used, wake up without it: nothing else would.
    pub fn power_button(self: &Rc<Self>, pressed: bool) {
        if !pressed || !self.app().get_asleep() {
            return;
        }
        let board = Rc::downgrade(self);
        self.overdue.start(slint::TimerMode::SingleShot, WAKE_LIMIT, move || {
            if let Some(board) = board.upgrade()
                && board.app().get_asleep()
            {
                log::warn!("power: no word of waking up, so waking up without it");
                board.wake();
            }
        });
    }

    fn refresh_again(self: &Rc<Self>, after: Duration) {
        let board = Rc::downgrade(self);
        self.second_refresh.start(slint::TimerMode::SingleShot, after, move || {
            if let Some(board) = board.upgrade() {
                board.panel.refresh();
            }
        });
    }
}

/// What a list says as a small note: only what is left to do.
fn summary(items: &[Item]) -> String {
    let left: Vec<String> = items
        .iter()
        .filter(|item| !item.done)
        .map(|item| format!("\u{2022} {}", item.text))
        .collect();
    match (items.is_empty(), left.is_empty()) {
        (true, _) => "Empty list".into(),
        (false, true) => "All checked".into(),
        _ => left.join("\n"),
    }
}

/// Everything about the layout that the cards depend on.
fn cards_fit(app: &AppWindow) -> (f32, f32, i32) {
    (app.get_big_picture_side(), app.get_picture_side(), app.get_cards_per_page())
}

/// A smaller copy in shades of gray, so that thin lines stay visible.
fn shrink(drawing: &Drawing, side: u32, faded: bool) -> Image {
    let mut buffer = SharedPixelBuffer::<Rgb8Pixel>::new(side, side);
    let pixels = buffer.make_mut_slice();
    pixels.fill(Rgb8Pixel { r: 255, g: 255, b: 255 });
    let from = drawing.side();
    let to = side as usize;
    // Which of the drawing's rows or columns go into each one of the copy. Worked out
    // once, as the Scribe's processor is slow and a drawing has 3 million pixels.
    let parts: Vec<Range<usize>> = (0..to)
        .map(|n| {
            let start = n * from / to;
            start..((n + 1) * from / to).max(start + 1)
        })
        .collect();
    let row_bytes = from.div_ceil(8);
    // How much ink each of the drawing's columns has in the rows that are being added up.
    let mut inked = vec![0u16; row_bytes * 8];
    for (rows, line) in parts.iter().zip(pixels.chunks_exact_mut(to)) {
        // Most of a drawing is blank, so only look closer where there is ink.
        let mut blank = true;
        for row in drawing.bits()[rows.start * row_bytes..rows.end * row_bytes].chunks_exact(row_bytes) {
            for (index, &byte) in row.iter().enumerate().filter(|&(_, &byte)| byte != 0) {
                blank = false;
                for (bit, count) in inked[index * 8..][..8].iter_mut().enumerate() {
                    *count += u16::from(byte >> (7 - bit) & 1);
                }
            }
        }
        if blank {
            continue;
        }
        for (columns, pixel) in parts.iter().zip(line) {
            let ink: usize = inked[columns.clone()].iter().map(|&count| usize::from(count)).sum();
            if ink == 0 {
                continue;
            }
            // Lines come out thinner than a pixel, so count them for more.
            let darkness = (ink * 255 * 2 / (columns.len() * rows.len())).min(255);
            let darkness = if faded { darkness * 2 / 5 } else { darkness };
            let gray = 255 - darkness as u8;
            *pixel = Rgb8Pixel { r: gray, g: gray, b: gray };
        }
        inked.fill(0);
    }
    Image::from_rgb8(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thumbnail(id: &str, side: u32, done: bool) -> Thumbnail {
        Thumbnail { id: id.into(), side, done, image: Image::default() }
    }

    /// Compares with counting pixel by pixel.
    #[test]
    fn shrinking_counts_the_ink_under_each_pixel() {
        for (from, to) in [(61, 17), (64, 64), (61, 53), (17, 40)] {
            let mut drawing = Drawing::new(from);
            for y in 0..from {
                for x in 0..from {
                    // With blank rows, and ink up to the edges.
                    drawing.set(x, y, y % 9 < 4 && (x * 7 + y * 13) % 11 < 4);
                }
            }
            for faded in [false, true] {
                let small = shrink(&drawing, to as u32, faded).to_rgb8().unwrap();
                for (index, pixel) in small.as_slice().iter().enumerate() {
                    let part = |n: usize| {
                        let start = n * from / to;
                        start..((n + 1) * from / to).max(start + 1)
                    };
                    let (columns, rows) = (part(index % to), part(index / to));
                    let all = columns.len() * rows.len();
                    let ink = rows
                        .flat_map(|y| columns.clone().map(move |x| (x, y)))
                        .filter(|&(x, y)| drawing.is_inked(x, y))
                        .count();
                    let darkness = (ink * 510 / all).min(255);
                    let darkness = if faded { darkness * 2 / 5 } else { darkness };
                    assert_eq!(usize::from(pixel.r), 255 - darkness, "{from} to {to} at {index}");
                    assert!(pixel.r == pixel.g && pixel.g == pixel.b);
                }
            }
        }
    }

    #[test]
    fn thumbnails_stay_within_their_memory() {
        let mut known = Thumbnails::default();
        known.add(thumbnail("used", 1589, false));
        for n in 0..100 {
            known.add(thumbnail(&n.to_string(), 1589, false));
            assert!(known.0.iter().map(Thumbnail::bytes).sum::<usize>() <= THUMBNAIL_MEMORY);
            assert!(known.get("used", 1589, false).is_some());
        }
        assert!(known.get("99", 1589, false).is_some() && known.get("0", 1589, false).is_none());

        // A faded one takes the place of the others of that note.
        known.add(thumbnail("used", 400, true));
        assert!(known.get("used", 1589, false).is_none() && known.get("used", 400, true).is_some());
        known.forget("used");
        assert!(known.get("used", 400, true).is_none());
    }
}
