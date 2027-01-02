//! Main window pages and settings.
use crate::apps::{self, Class};
use crate::backdrop;
use crate::probe;
use crate::setup;
use crate::shared::*;
use crate::store::{self, AcceptKey, Effect, GameMode, LayoutKey, Settings, Spaces, Theme, UiLang, UndoKey, WELCOME};
use crate::tr;
use crate::ui::{L, QUICK, Rect, SOFT, Ui, id, rect};
use crate::window::{Act, PRACTICE, TRAINING};
use crate::worker;
use std::sync::atomic::Ordering::*;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Page {
    Home,
    Train,
    Text,
    Keys,
    Sounds,
    Programs,
    Design,
    Settings,
}

#[cfg(test)]
#[path = "capture.rs"]
mod capture;
#[path = "design.rs"]
mod design;
#[path = "find.rs"]
mod find;
#[path = "news.rs"]
mod news;
#[path = "train.rs"]
mod train;
#[path = "welcome.rs"]
mod welcome;
#[path = "words.rs"]
mod words;

const SIDE: f32 = 236.0;
/// Around the side panel and between the cards, as the person set it.
fn space() -> f32 {
    SPACE.get()
}
/// The first item of the side panel: the search field stands above it.
const NAV: f32 = 140.0;

/// The window has been closed: give back what was gathered for it alone.
pub fn closed() {
    train::forget();
}

pub struct Pages {
    page: Page,
    /// Where the practice line has its cursor: x, y, height.
    pub caret: Option<(f32, f32, f32)>,
    scroll: f32,
    height: f32,
    practice: String,
    /// The practice line as last cut to the room: the text, the room and where the shown end begins.
    fitted: (String, [u32; 3], usize),
    confirm: Option<Instant>,
    cache: Cache,
    autostart: bool,
    /// Lines being typed on the page of words and in the first questions.
    drafts: words::Drafts,
    welcome: Option<welcome::Welcome>,
    /// The sheet "What's new?" over the window.
    news: Option<news::News>,
    /// The search over the settings.
    find: find::Search,
    /// The search was open a frame ago.
    searched: bool,
    trainer: train::Trainer,
    folds: Folds,
    reveal_updates: bool,
    /// Why the last pressed combination was not taken.
    refused: Option<crate::hotkey::Refuse>,
    /// The scroll before and after a finished test was brought into view.
    revealed: Option<(f32, f32)>,
    /// The settings as they are in use and the copy the page changes: copied only when they change.
    kept: Option<(Settings, Settings)>,
    /// Changed settings not yet written down: the mouse is still held.
    unsaved: bool,
    /// The combination being chosen is the one for capitals.
    for_caps: bool,
    /// When the picture of the counts was copied.
    copied: Option<Instant>,
    /// The name being typed for a look, whether it has the cursor, and whether the list is full.
    look: (String, bool, bool),
    /// When the reset of the whole look was pressed once.
    sure: design::Sure,
    /// The group just unfolded is being brought into view.
    unfolding: bool,
    /// Where the slider being dragged was when it was taken.
    grip: Option<f32>,
}

/// The effect on a sample word, kept while the window is open.
struct Sample {
    key: (i32, i32, bool, bool),
    before: Vec<u32>,
    after: crate::fx::Photo,
    word: crate::fx::Word,
    /// Where its loop began.
    start: Instant,
}

thread_local! {
    static SAMPLE: std::cell::RefCell<Option<Sample>> = const { std::cell::RefCell::new(None) };
    /// When a page that stands still wants its next frame.
    static WAKE: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    /// The space between the cards, for this frame.
    static SPACE: std::cell::Cell<f32> = const { std::cell::Cell::new(14.0) };
}

impl Drop for Pages {
    fn drop(&mut self) {
        // Closed in the middle of a drag.
        if self.unsaved
            && let Some(s) = SHARED.get()
        {
            let _ = s.worker.send(Job::Save);
        }
        SAMPLE.with_borrow_mut(|s| *s = None);
        find::forget();
        WAKE.set(None);
    }
}

/// Things that are too heavy to collect every frame.
#[derive(Default)]
struct Cache {
    at: Option<Instant>,
    sessions: u32,
    helped: u32,
    progress: f32,
    ram: u64,
}

/// Which section of a page is open, and how tall each one is.
#[derive(Default)]
struct Folds {
    open: Option<&'static str>,
    tall: std::collections::HashMap<&'static str, f32>,
}

impl Pages {
    /// Something runs against the clock.
    pub fn busy(&self) -> bool {
        self.page == Page::Train && self.trainer.busy() || find::moving() || self.find.stale()
    }

    /// Nothing on the page changes by itself: no cursor blinks, no picture of keys.
    pub fn still(&self) -> bool {
        // Behind other work pictures come 200 ms apart: the last flash of a key must still be wiped off.
        let flash = if crate::window::FOCUSED.load(std::sync::atomic::Ordering::Relaxed) { 400 } else { 600 };
        let live = SHARED.get().is_some_and(|s| lock(&s.live).pressed.is_some_and(|p| p.1.elapsed() < Duration::from_millis(flash)));
        self.caret.is_none() && self.welcome.is_none() && !self.find.open && !self.drafts.typing() && !self.look.1 && !live
    }

    pub fn wake(&self) -> Option<Instant> {
        WAKE.get()
    }

    pub fn shows_keyboard(&self) -> bool {
        self.page == Page::Home
    }

    pub fn new(page: Page) -> Pages {
        Pages {
            page,
            caret: None,
            scroll: 0.0,
            height: 0.0,
            practice: String::new(),
            fitted: Default::default(),
            confirm: None,
            cache: Cache::default(),
            autostart: setup::autostart(),
            drafts: Default::default(),
            welcome: None,
            news: None,
            find: Default::default(),
            searched: false,
            trainer: Default::default(),
            folds: Default::default(),
            reveal_updates: false,
            refused: None,
            revealed: None,
            kept: None,
            unsaved: false,
            for_caps: false,
            copied: None,
            look: Default::default(),
            sure: None,
            unfolding: false,
            grip: None,
        }
    }

    /// A short window cuts off the result of a test: scroll to it once, and back for the next text.
    fn reveal_result(&mut self, ui: &mut Ui, shown: f32) {
        match self.trainer.result_bottom().filter(|_| self.page == Page::Train) {
            Some(bottom) if self.revealed.is_none() => {
                let need = bottom + shown + 8.0 - ui.h;
                let to = self.scroll.max(need);
                self.revealed = Some((self.scroll, to));
                ui.moving |= to != self.scroll;
                self.scroll = to;
            }
            Some(_) => {}
            None => {
                if let Some((was, to)) = self.revealed.take()
                    && was != to
                    && (self.scroll - to).abs() < 1.0
                {
                    self.scroll = was;
                    ui.moving = true;
                }
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui) -> Act {
        self.caret = None;
        WAKE.set(None);
        SPACE.set(ui.skin.gap);
        let s = shared();
        let down = ui.e.down;
        // `old` is what is in use now, `set` the copy the page may change.
        let (old, mut set) = match self.kept.take() {
            Some((old, set)) if old == *read(&s.settings) => (old, set),
            _ => {
                let now = read(&s.settings).clone();
                (now.clone(), now)
            }
        };
        // A picture chosen in the dialog of Windows has arrived.
        if backdrop::take_new() {
            set.background = "own".into();
        }
        // And a look from a file, wherever the person has gone in the meantime.
        if let Some(v) = crate::viewfile::take_new() {
            self.look.2 = !crate::views::bring(&mut set.views, v.clone());
            if !self.look.2 {
                v.put_on(&mut set, backdrop::exists());
            }
        }
        if set.welcomed < WELCOME && self.welcome.is_none() && self.page == Page::Home {
            self.welcome = Some(Default::default());
        }
        // While the questions are open, the page under them sees neither mouse nor keys.
        let events = self.welcome.is_some().then(|| {
            let away = crate::ui::Events { mouse: [-1000.0; 2], ..Default::default() };
            std::mem::replace(&mut ui.e, away)
        });
        let mut act = window_buttons(ui);
        if ui.e.escape && !self.escape() {
            act = Act::Close;
        }
        // The same for the list of versions.
        let under = self.news.is_some().then(|| {
            let away = crate::ui::Events { mouse: [-1000.0; 2], ..Default::default() };
            std::mem::replace(&mut ui.e, away)
        });
        // The open search takes the mouse and the keys from everything under it.
        let behind = self.find.open.then(|| {
            let away = crate::ui::Events { mouse: [-1000.0; 2], ..Default::default() };
            std::mem::replace(&mut ui.e, away)
        });
        self.refresh();
        self.side(ui, &set);
        find::begin();

        // A new page rises a little and fades in.
        let k = ui.spring_from(id(("page", self.page)), 1.0, 480.0, 0.0);
        let x = SIDE + space() * 2.0;
        let w = (ui.w - x - space() - 6.0).min(860.0);
        let x = x + ((ui.w - x - space()) - w) / 2.0;
        ui.clip = rect(SIDE, 40.0, ui.w - SIDE, ui.h - 40.0);
        let room = (self.height - (ui.h - 40.0)).max(0.0);
        self.scroll = (self.scroll - ui.e.wheel * 90.0).clamp(0.0, room);
        let sc = ui.spring_from(id(("scroll", self.page)), self.scroll, 600.0, self.scroll);
        ui.alpha = k.clamp(0.0, 1.0);
        let mut c = Col { x, y: 58.0 - sc, w, k, cards: 0 };
        let top = c.y;
        match self.page {
            Page::Home => self.home(ui, &mut c, &mut set),
            Page::Train => self.trainer.page(ui, &mut c, &mut set),
            Page::Text => self.text(ui, &mut c, &mut set),
            Page::Keys => self.keys(ui, &mut c, &mut set),
            Page::Sounds => sounds(ui, &mut c, &mut set),
            Page::Programs => {
                title(ui, &mut c, tr("Программы", "Programs"), tr("Где исправлять, а где молчать", "Where to correct and where to keep silent"));
                let mut k = Card::new(ui, &mut c);
                programs(ui, &mut k, &mut set);
                k.end(ui, &mut c);
            }
            Page::Design => self.design(ui, &mut c, &mut set, sc),
            Page::Settings => self.settings(ui, &mut c, &mut set, sc),
        }
        self.height = c.y - top + 34.0;
        self.reveal_result(ui, sc);
        // A slider that changes spaces or heights moves its own row: the page follows, so that the row
        // stays under the pointer.
        self.grip = ui.held_at.map(|now| self.grip.unwrap_or(now));
        if let (Some(was), Some(now)) = (self.grip, ui.held_at)
            && (now - was).abs() > 0.3
        {
            self.scroll = (sc + now - was).max(0.0);
            ui.set_spring(id(("scroll", self.page)), self.scroll);
            ui.moving = true;
        }
        ui.alpha = 1.0;
        if !matches!(self.page, Page::Home | Page::Train) {
            PRACTICE.store(false, SeqCst);
        }
        if room > 1.0 {
            let view = ui.h - 64.0;
            let len = (view * view / (view + room)).max(40.0);
            let col = ui.ink(0.2);
            ui.fill(L::Ink, rect(ui.w - 9.0, 50.0 + (view - len) * (sc / room).clamp(0.0, 1.0), 4.0, len), 2.0, col);
        }
        if let Some(behind) = behind {
            ui.e = behind;
        }
        if let Some(to) = find::light(ui, sc, (self.height - (ui.h - 40.0)).max(0.0))
            && (to - self.scroll).abs() > 0.5
        {
            self.scroll = to;
        }
        let (picked, opened) = self.find.show(ui, rect(space() + 10.0, 86.0, SIDE - space() - 20.0, 40.0));
        if opened {
            self.hush();
        }
        if let Some(e) = picked {
            self.jump(ui, e);
        }
        // A test that was stopped begins anew under the search and asks for corrections again:
        // they must not touch what is typed into the field. Closing gives them back to the test.
        if self.find.open {
            PRACTICE.store(false, SeqCst);
            TRAINING.store(false, SeqCst);
        }
        if std::mem::replace(&mut self.searched, self.find.open) && !self.find.open {
            self.trainer.help_again(&set.drill);
        }
        if let Some(n) = &mut self.news {
            if let Some(e) = under {
                ui.e = e;
            }
            if !n.show(ui) {
                self.news = None;
            }
        }
        if let (Some(e), Some(w)) = (events, &mut self.welcome) {
            ui.e = e;
            match w.show(ui, &mut set, &mut self.drafts) {
                welcome::Step::Stay => {}
                welcome::Step::Minimize => act = Act::Minimize,
                welcome::Step::Done => {
                    set.welcomed = WELCOME;
                    self.welcome = None;
                }
            }
        }
        // Opened in any way, the list counts as seen.
        if self.news.is_some() {
            set.news_seen = news::latest().into();
        }
        if set != old {
            let apps = set.apps != old.apps || set.paused != old.paused || set.full_screen != old.full_screen
                || set.keys_on != old.keys_on || set.game_sound != old.game_sound || set.games != old.games
                || set.game_modes != old.game_modes || set.game_overlay != old.game_overlay;
            if set.lists != old.lists {
                lock(&s.engine).set_lists(&set.lists);
            }
            crate::set_lang(set.lang);
            let (switched, keys) = (set.paused != old.paused, set.hotkey != old.hotkey || set.caps_hotkey != old.caps_hotkey);
            {
                let mut current = write(&s.settings);
                set.track_training_transition(&current);
                *current = set.clone();
            }
            self.unsaved = true;
            if keys {
                crate::hotkey::apply();
            }
            if switched {
                crate::switched();
            }
            if set.atoll != old.atoll {
                crate::signal::switched(set.atoll);
            }
            if apps {
                probe::refresh(false);
            }
            let old = set.clone();
            self.kept = Some((old, set));
        } else {
            self.kept = Some((old, set));
        }
        if self.unsaved && !down {
            self.unsaved = false;
            let _ = s.worker.send(Job::Save);
        }
        act
    }

    /// Escape first ends what is going on in the window. False when nothing was.
    fn escape(&mut self) -> bool {
        if self.news.take().is_some() || self.find.escape() {
            return true;
        }
        if crate::hotkey::RECORDING.load(SeqCst) {
            crate::hotkey::record(false);
            return true;
        }
        if self.page == Page::Train {
            // It stops a test or a game, but a key hit twice must not close the window.
            self.trainer.stop();
            return true;
        }
        PRACTICE.swap(false, SeqCst) || self.drafts.leave() || std::mem::take(&mut self.look.1) || self.folds.open.take().is_some()
    }

    fn refresh(&mut self) {
        if self.cache.at.is_some_and(|t| t.elapsed() < Duration::from_millis(900)) {
            return;
        }
        let s = shared();
        // Never make typing wait for the window.
        let Ok(me) = s.me.try_read() else { return };
        let h = &me.habits;
        self.cache.sessions = h.sessions.len() as u32;
        self.cache.helped = h.sessions.iter().filter(|s| s.2).count() as u32;
        self.cache.progress = h.progress();
        self.cache.ram = setup::memory_mb();
        self.cache.at = Some(Instant::now());
    }

    fn navigate(&mut self, ui: &mut Ui, page: Page) {
        find::forget();
        self.page = page;
        self.scroll = 0.0;
        self.refused = None;
        crate::hotkey::record(false);
        (self.confirm, self.sure) = (None, None);
        self.drafts.leave();
        self.look.1 = false;
        crate::viewfile::forget();
        // The general page is short: its one group stands open.
        self.folds.open = (page == Page::Settings).then_some("about");
        self.reveal_updates = false;
        self.trainer = Default::default();
        TRAINING.store(false, SeqCst);
        PRACTICE.store(false, SeqCst);
        ui.set_spring(id(("page", page)), 0.0);
        ui.set_spring(id(("scroll", page)), 0.0);
    }

    pub fn open_updates(&mut self, ui: &mut Ui) {
        if self.page != Page::Settings {
            self.navigate(ui, Page::Settings);
        }
        self.welcome = None;
        self.news = None;
        self.find = Default::default();
        self.folds.open = Some("about");
        self.reveal_updates = true;
    }

    fn side(&mut self, ui: &mut Ui, set: &Settings) {
        ui.pane(rect(space(), space(), SIDE - space(), ui.h - space() * 2.0), 26.0);
        logo(ui, rect(32.0, 34.0, 34.0, 34.0));
        ui.text(L::Ink, "Axel Keys", 78.0, 49.0, 17.0, 650.0, 1.0);
        let on = !set.paused;
        let c = ui.ink(if on { 0.8 } else { 0.35 });
        ui.fill(L::Ink, rect(78.0, 58.5, 6.0, 6.0), 3.0, c);
        let state = if on { tr("работает", "working") } else { tr("выключено", "switched off") };
        ui.text(L::Ink, state, 89.0, 66.0, 12.0, 450.0, 0.66);

        let items = [
            (Page::Home, '\u{E80F}', tr("Главная", "Home")),
            (Page::Train, '\u{E765}', tr("Тренировка", "Training")),
            (Page::Text, '\u{E8D2}', tr("Исправление", "Correction")),
            (Page::Keys, '\u{E75F}', tr("Клавиши", "Keys")),
            (Page::Sounds, '\u{E767}', tr("Звуки", "Sounds")),
            (Page::Programs, '\u{E71D}', tr("Программы", "Programs")),
            (Page::Design, '\u{E8A1}', tr("Интерфейс", "Interface")),
            (Page::Settings, '\u{E713}', tr("Общие", "General")),
        ];
        let (x, w, h, y0) = (space() + 10.0, SIDE - space() - 20.0, 42.0, NAV);
        let mut now = items.iter().position(|i| i.0 == self.page).unwrap_or(0);
        let mut held_any = false;
        // Where the drop of the chosen item is now: once a frame, before the items are drawn.
        let y = ui.spring(id("nav drop"), y0 + now as f32 * (h + 2.0), 700.0);
        let tail = ui.spring(id("nav tail"), y0 + now as f32 * (h + 2.0), 360.0);
        if ui.tinted() {
            // The highlight colour over the glass, under the names: full and bright.
            let c = ui.accent(1.0);
            ui.fill(L::Top, rect(x, y, w, h), h / 2.0, c);
        }
        for (i, it) in items.iter().enumerate() {
            let r = rect(x, y0 + i as f32 * (h + 2.0), w, h);
            let (held, click) = ui.press(id(("nav", i)), r);
            held_any |= held;
            if click && now != i {
                now = i;
                self.navigate(ui, it.0);
            }
            let over = ui.hover(r);
            let a = ui.spring(
                id(("nav text", i)),
                if i == now {
                    1.0
                } else if over {
                    0.9
                } else {
                    0.64
                },
                QUICK,
            );
            // Under the highlight colour the chosen item turns readable on it.
            let m = if ui.tinted() { (1.0 - (r.y - y).abs() / h).clamp(0.0, 1.0) } else { 0.0 };
            let (ink, on) = (ui.ink(a), ui.on_accent(1.0));
            let c: [f32; 4] = std::array::from_fn(|q| ink[q] * (1.0 - m) + on[q] * m);
            ui.icon(L::Top, it.1, x + 24.0, r.y + h / 2.0, 16.0, c);
            ui.text_c(L::Top, it.2, x + 44.0, r.y + h / 2.0 + 4.8, 14.0, 520.0, c);
        }
        // One drop of glass flows between the items.
        let to = y0 + now as f32 * (h + 2.0);
        let p = ui.spring(id("nav press"), if held_any { 1.0 } else { 0.0 }, QUICK);
        let far = ((y - to).abs() / 50.0).min(1.0);
        let head = rect(x - p * 2.0 + far * 5.0, y - p * 2.0 - far * 3.0, w + p * 4.0 - far * 10.0, h + p * 4.0 + far * 6.0);
        ui.flow(L::Lens, head, rect(head.x, tail - p * 2.0 - far * 3.0, head.w, head.h), 1.15, p);

        if telegram(ui, rect(x, ui.h - 118.0, w, 42.0)) {
            setup::open_channel();
        }
        let news = tr("Что нового?", "What's new?");
        if side_button(ui, id("news button"), rect(x, ui.h - 70.0, w, 42.0), '\u{E789}', news) {
            self.open_news(ui);
        }
        if set.news_seen != news::latest() {
            // A dot on the corner of the button until the list has been opened.
            let dot = rect(x + w - 13.0, ui.h - 73.0, 11.0, 11.0);
            ui.fill(L::Top, dot, 5.5, [1.0, 0.27, 0.23, 1.0]);
        }
    }

    /// Nothing under a sheet goes on: no game, no line being typed, no corrections.
    fn hush(&mut self) {
        if self.page == Page::Train && self.trainer.busy() {
            self.trainer.stop();
        }
        PRACTICE.store(false, SeqCst);
        TRAINING.store(false, SeqCst);
        self.drafts.leave();
        self.look.1 = false;
        crate::hotkey::record(false);
    }

    /// To a setting found by the search: its page, its section, its row.
    fn jump(&mut self, ui: &mut Ui, e: &find::Entry) {
        self.navigate(ui, e.page);
        if !e.fold.is_empty() {
            self.folds.open = Some(e.fold);
        }
        if e.gear {
            self.trainer.open_gear();
        }
        find::seek(e);
        ui.moving = true;
    }

    fn open_news(&mut self, ui: &mut Ui) {
        if self.page == Page::Train {
            self.trainer.stop();
        }
        self.hush();
        self.news = Some(Default::default());
        ui.set_spring(id("news"), 0.0);
        ui.set_spring(id("news scroll"), 0.0);
    }

    // ----- home -----

    fn home(&mut self, ui: &mut Ui, c: &mut Col, set: &mut Settings) {
        let top = c.y;
        title(ui, c, tr("Главная", "Home"), "");
        let s = shared();
        if let Some(why) = silent(set) {
            let size = fit(ui, &why, c.w - 150.0, 13.0);
            let w = ui.width(&why, size, 450.0);
            ui.text(L::Ink, &why, c.x + c.w - w - 4.0, top + 24.0, size, 450.0, 0.7);
        }
        let (t, days) = {
            let st = lock(&s.stats);
            let today = store::today();
            let days: Vec<u32> = (0..14).map(|i| st.days.get(&(today - 13 + i)).map_or(0, |d| d.fixed)).collect();
            (st.total(), days)
        };
        let all = t.fixed + t.undone;
        let tiles = [
            (tr("Исправлено слов", "Words fixed"), t.fixed as f32, "", true),
            (tr("Сэкономлено нажатий", "Key presses saved"), t.saved as f32, "", true),
            (tr("Принято подсказок", "Suggestions taken"), t.completed as f32, "", true),
            (tr("Исправлений оставлено", "Fixes you kept"), t.fixed as f32 * 100.0 / all.max(1) as f32, "%", all > 0),
        ];
        let w = (c.w - space() * 3.0) / 4.0;
        for (i, (name, v, unit, known)) in tiles.into_iter().enumerate() {
            let (a, shift) = c.arrive();
            ui.alpha = a;
            let r = rect(c.x + i as f32 * (w + space()), c.y + shift, w, 96.0);
            ui.pane(r, 22.0);
            let shown = ui.spring_from(id(("tile", i)), v, 34.0, 0.0);
            let text = if known { format!("{}{unit}", number(shown.round().max(0.0) as u32)) } else { "–".into() };
            ui.text(L::Ink, &text, r.x + 18.0, r.y + 47.0, 29.0, 620.0, 1.0);
            let size = 12.5 * ((w - 36.0) / ui.width(name, 12.5, 480.0)).clamp(0.7, 1.0);
            ui.text(L::Ink, name, r.x + 18.0, r.y + 73.0, size, 480.0, 0.7);
        }
        c.y += 96.0 + space();
        self.practice(ui, c, set);
        if !ui.eco {
            keyboard(ui, c);
        }
        if chart(ui, c, &days, t.fixed > 0, self.copied.is_some_and(|at| at.elapsed() < Duration::from_secs(2))) {
            let days = lock(&s.stats).days.len() as u32;
            let picture = crate::card::draw_counts(&mut ui.t, &crate::card::Counts { fixed: t.fixed, saved: t.saved, completed: t.completed, days });
            if crate::card::copy(&picture) {
                self.copied = Some(Instant::now());
            }
        }
        if self.copied.is_some_and(|at| at.elapsed() < Duration::from_secs(2)) {
            WAKE.set(self.copied.map(|at| at + Duration::from_secs(2)));
        }
    }

    fn practice(&mut self, ui: &mut Ui, c: &mut Col, set: &Settings) {
        let (a, shift) = c.arrive();
        ui.alpha = a;
        let r = rect(c.x, c.y + shift, c.w, 62.0);
        ui.pane(r, 22.0);
        let (_, click) = ui.press(id("practice"), r);
        if click {
            PRACTICE.store(true, SeqCst);
            crate::input::post(crate::input::MSG_LOSE);
        } else if ui.e.pressed && !ui.hover(r) {
            PRACTICE.store(false, SeqCst);
        }
        let on = PRACTICE.load(SeqCst);
        if on {
            for ch in std::mem::take(&mut ui.e.chars) {
                match ch {
                    '\u{8}' => {
                        self.practice.pop();
                    }
                    '\r' | '\n' => self.practice.clear(),
                    ch if !ch.is_control() => self.practice.push(ch),
                    _ => {}
                }
            }
        }
        let k = ui.spring(id("practice on"), if on { 1.0 } else { 0.0 }, QUICK);
        let col = ui.ink(0.34 * k);
        ui.line(L::Ink, r.grow(-1.0), 21.0, 1.5, col);
        let (x, base, size) = (r.x + 22.0, r.y + 38.0, 18.0);
        if self.practice.is_empty() && !on {
            let key = match set.accept {
                AcceptKey::Tab => "Tab",
                AcceptKey::Right => "→",
                AcceptKey::RightAlt => tr("правый Alt", "right Alt"),
            };
            let note = tr(
                "Нажмите и попробуйте: превет как дила. Клавиша подсказки:",
                "Click and try: helo how aer you. Take the suggestion with",
            );
            ui.text(L::Ink, &format!("{note} {key}"), x, base - 1.0, 14.5, 450.0, 0.62);
        }
        // Keep the end of a long line in view.
        let room = [r.w - 60.0, ui.style(size, 450.0).px, ui.scale].map(f32::to_bits);
        if self.fitted.0 != self.practice || self.fitted.1 != room {
            let mut shown = self.practice.as_str();
            let style = ui.style(size, 450.0);
            while ui.t.layout(shown, style, |_, _| {}) / ui.scale > r.w - 60.0 {
                let n = shown.chars().next().map_or(0, char::len_utf8);
                shown = &shown[n..];
            }
            self.fitted = (self.practice.clone(), room, self.practice.len() - shown.len());
        }
        let shown = self.practice[self.fitted.2..].to_string();
        let w = ui.text(L::Ink, &shown, x, base, size, 450.0, 1.0);
        if on {
            let blink = if ui.eco { 1.0 } else { ((ui.time * 4.2).sin() * 2.0 + 0.8).clamp(0.0, 1.0) };
            let col = ui.ink(blink);
            let cx = ui.spring(id("cursor"), x + w + 1.0, 1600.0);
            ui.fill(L::Ink, rect(cx, r.y + 19.0, 2.0, 24.0), 1.0, col);
            self.caret = Some((x + w + 1.0, r.y + 19.0, 24.0));
        }
        c.y += r.h + space();
    }

    // ----- learning -----

    fn learn(&mut self, ui: &mut Ui, k: &mut Card, set: &mut Settings) {
        let mut tune = set.local_tuning();
        if k.toggle(
            ui,
            tr("Дообучать подсказки", "Train suggestions"),
            tr(
                "Короткие фразы из известных слов ждут обучения в зашифрованном виде. Не меняет автозамену. Автообучение не работает на батарее или в играх.",
                "Short phrases of known words wait encrypted. Does not change autocorrect. Automatic training pauses on battery or in games.",
            ),
            &mut tune,
        ) {
            set.learn = tune;
            set.tune = tune;
        }
        let pending = worker::PENDING.load(Relaxed);
        let busy = worker::TUNING.load(Relaxed);
        let last = *lock(&worker::LAST_TUNE);
        let name = format!(
            "{} {}",
            number(pending),
            plural(
                pending,
                ["фраза ждёт обучения", "фразы ждут обучения", "фраз ждут обучения"],
                ["phrase is waiting", "phrases are waiting"]
            )
        );
        // The same phrases cannot become enough by pressing again.
        let few = pending > 0 && pending <= worker::TOO_FEW.load(Relaxed);
        let about = if !tune {
            tr("Автозамена работает без дообучения. Подсказки используют только встроенную модель.", "Autocorrect does not need training. Suggestions use the built-in model only.").to_string()
        } else if set.paused {
            tr("Дообучение стоит, пока автоисправление выключено.", "Training waits while autocorrect is off.").to_string()
        } else if set.eco {
            tr("Дообучение приостановлено в эконом-режиме.", "Training is paused in Economy mode.").to_string()
        } else if busy {
            tr("Обучение идёт…", "Training…").to_string()
        } else if few {
            tr(
                "Пока мало слов для обучения. Попишите ещё, и кнопка вернётся.",
                "Too few words to train on yet. Write some more and the button will be back.",
            )
            .to_string()
        } else if self.cache.sessions > 0 {
            let (n, good) = (self.cache.sessions, self.cache.helped);
            let gain = (1.0 - self.cache.progress) * 100.0;
            let first = format!(
                "{} {}, {} {}.",
                tr("Обучений:", "Sessions:"),
                number(n),
                tr("помогли:", "helped:"),
                number(good)
            );
            let last = if last.is_some_and(|l| !l.kept) {
                tr(
                    " Последнее не помогло на проверочных фразах и отброшено.",
                    " The last one did not help on test phrases and was dropped.",
                )
            } else {
                ""
            };
            if good > 0 {
                format!(
                    "{first} {} {gain:.1}%.{last}",
                    tr(
                        "Ошибка угадывания вашего следующего слова снизилась на",
                        "The error in guessing your next word fell by"
                    )
                )
            } else {
                format!("{first}{last}")
            }
        } else if pending == 0 {
            tr(
                "Само начнётся, когда фраз станет 30 и вы сделаете паузу",
                "It starts by itself at 30 phrases, when you take a break",
            )
            .to_string()
        } else {
            tr(
                "Нажмите «Обучить», чтобы начать сейчас. Само начнётся, когда фраз станет 30 и вы сделаете паузу",
                "Press Train now to start at once. It starts by itself at 30 phrases, when you take a break",
            )
            .to_string()
        };
        // Slips learned from training texts typed without the program's help.
        let slips: u32 = read(&shared().me).habits.slips.values().map(|&n| n as u32).sum();
        let about = if slips > 0 && tune {
            format!(
                "{about} {} {}.",
                tr("Ваших опечаток изучено:", "Your slips learned:"),
                number(slips)
            )
        } else {
            about
        };
        let r = k.row(ui, &name, &about, 130.0);
        if set.training_allowed() && busy {
            spinner(ui, r.right() - 30.0, r.y + r.h / 2.0);
        } else if set.training_allowed() && pending > 0 && !few {
            let label = tr("Обучить", "Train now");
            let w = ui.button_width(label);
            if ui.button(id("tune"), r.right() - w, r.y + r.h / 2.0, label, true) {
                let _ = shared().worker.send(Job::TuneNow);
            }
        }
        let about = tr(
            "Удалятся фразы, дообучение и старые данные обучения. Вернуть нельзя.",
            "Phrases, suggestion tuning, and old learning data are deleted. This cannot be undone.",
        );
        let r = k.row(ui, tr("Забыть всё", "Forget everything"), about, 190.0);
        // The first click only arms the button.
        let sure = self.confirm.is_some_and(|t| t.elapsed() < Duration::from_secs(4));
        let label = if sure { tr("Точно забыть?", "Really forget?") } else { tr("Забыть", "Forget") };
        let w = ui.button_width(label);
        if ui.button(id("forget"), r.right() - w, r.y + r.h / 2.0, label, sure) {
            if sure {
                let _ = shared().worker.send(Job::Forget);
                self.confirm = None;
                self.cache.at = None;
            } else {
                self.confirm = Some(Instant::now());
            }
        }
    }

    // ----- text -----

    fn text(&mut self, ui: &mut Ui, c: &mut Col, set: &mut Settings) {
        title(ui, c, tr("Исправление", "Correction"), "");
        let mut k = Card::new(ui, c);
        let mut on = !set.paused;
        let about = tr(
            "Выключенное ничего не читает и не меняет: ни исправлений, ни подсказок, ни звуков клавиш",
            "Off, nothing is read or changed: no corrections, no suggestions, no key sounds",
        );
        if k.toggle(ui, tr("Автоисправление", "Autocorrect"), about, &mut on) {
            set.paused = !on;
        }
        let names = [tr("Бережно", "Careful"), tr("Баланс", "Balanced"), tr("Смело", "Bold")];
        let b = set.options.boldness;
        let mut mode = if b < 0.12 { 0 } else if b < 0.4 { 1 } else { 2 };
        let about = [
            tr("Только явные опечатки", "Clear typos only"),
            tr("Подходит почти всем", "Right for most people"),
            tr("Исправляет больше, но чаще придётся отменять", "Corrects more, but you will undo more often"),
        ][mode];
        let width = ui.choice_width(&names);
        let row = k.row(ui, tr("Как исправлять", "How to correct"), about, width);
        if ui.choice(id("correction preset"), row.right() - width, row.y + row.h / 2., &names, &mut mode) {
            set.options.boldness = [0.05, 0.25, 0.6][mode];
        }
        k.toggle(
            ui,
            tr("Подсказки у курсора", "Suggestions at the cursor"),
            tr("Дописывают слово, когда продолжение почти очевидно", "Finish the word when the rest is almost certain"),
            &mut set.suggest,
        );
        k.end(ui, c);
        let mut folds = std::mem::take(&mut self.folds);
        let f = &mut folds;
        section(ui, c, f, "typos", '\u{E8FB}', tr("Что исправлять", "What to correct"), tr("Опечатки, раскладка, пробелы", "Typos, layout, spaces"), |ui, k| {
            typos(ui, k, set)
        });
        section(ui, c, f, "signs", '\u{E8E9}', tr("Знаки и заглавные", "Signs and capitals"), tr("Запятые, имена, буква ё, окончания", "Commas, names, endings"), |ui, k| {
            signs(ui, k, set)
        });
        let d = &mut self.drafts;
        section(ui, c, f, "words", '\u{E734}', tr("Мои слова", "My words"), tr("Свой словарь, сокращения и чёрный список", "Own words, shortcuts and a blacklist"), |ui, k| {
            words::page(ui, k, set, d)
        });
        section(ui, c, f, "suggest", '\u{E945}', tr("Подсказки", "Suggestions"), tr("Задержка, длина", "Delay, length"), |ui, k| {
            suggest(ui, k, set)
        });
        section(ui, c, f, "undo", '\u{E7A7}', tr("Отмена и подтверждение", "Undo and confirm"), tr("Backspace, Enter, вопрос перед заменой", "Backspace, Enter, asking first"), |ui, k| {
            undo(ui, k, set)
        });
        section(ui, c, f, "learn", '\u{E7BE}', tr("Дообучение подсказок", "Learning"), tr("Подстраиваются под вас на этом компьютере", "Suggestions adapt to you on this computer"), |ui, k| {
            self.learn(ui, k, set)
        });
        self.folds = folds;
    }

    // ----- keys -----

    /// Every key that tells the program something, in one place.
    fn keys(&mut self, ui: &mut Ui, c: &mut Col, set: &mut Settings) {
        use crate::hotkey::{self, USUAL};
        title(ui, c, tr("Клавиши", "Keys"), "");
        let mut k = Card::new(ui, c);
        let names = ["Tab", "→", tr("Правый Alt", "Right Alt")];
        k.choice(
            ui,
            tr("Принять подсказку", "Take a suggestion"),
            tr("Когда подсказки нет, клавиша работает как обычно", "Without a suggestion the key works as usual"),
            &names,
            &[AcceptKey::Tab, AcceptKey::Right, AcceptKey::RightAlt],
            &mut set.accept,
        );
        let names = [tr("Двойной Shift", "Double Shift"), "Ctrl+Alt+Z", "Ctrl+Alt+Backspace", tr("Нет", "None")];
        k.choice(
            ui,
            tr("Своё слово или исправленное", "Your word or the corrected one"),
            tr("Первый раз вернёт ваше слово, второй раз исправленное", "Once brings your word back, twice the corrected one"),
            &names,
            &[UndoKey::DoubleShift, UndoKey::CtrlAltZ, UndoKey::CtrlAltBackspace, UndoKey::Off],
            &mut set.undo,
        );
        k.end(ui, c);
        let mut k = Card::new(ui, c);
        let taken = hotkey::TAKEN.load(SeqCst);
        let about = tr("Включает и выключает автоисправление в любой программе", "Switches autocorrect on and off in every program");
        self.chord_row(ui, &mut k, false, tr("Сочетание клавиш", "Key combination"), about, taken, &mut set.hotkey, Some(USUAL), set.caps_hotkey);
        let taken = hotkey::CAPS_TAKEN.load(SeqCst);
        let about = tr(
            "Выделенное или последнее слово в КАПС и обратно",
            "The selection or the last word to CAPITALS and back",
        );
        self.chord_row(ui, &mut k, true, tr("КАПС по сочетанию", "Capitals by combination"), about, taken, &mut set.caps_hotkey, None, set.hotkey);
        k.choice(
            ui,
            tr("Раскладка одной клавишей", "Layout by one key"),
            tr(
                "Короткое нажатие без других клавиш переключает язык",
                "A short tap on its own switches the language",
            ),
            &[tr("Выключено", "Off"), tr("Левый Ctrl", "Left Ctrl"), tr("Правый Ctrl", "Right Ctrl")],
            &[LayoutKey::Off, LayoutKey::LeftCtrl, LayoutKey::RightCtrl],
            &mut set.layout_key,
        );
        k.end(ui, c);
    }

    // ----- interface -----

    fn design(&mut self, ui: &mut Ui, c: &mut Col, set: &mut Settings, sc: f32) {
        title(ui, c, tr("Интерфейс", "Interface"), "");
        let mut k = Card::new(ui, c);
        design::head(ui, &mut k, set, &mut self.sure);
        k.end(ui, c);
        if let Some(at) = self.sure {
            // The armed button lets go by itself.
            WAKE.set(Some(at + Duration::from_secs(4)));
        }
        let f = &mut self.folds;
        let was = f.open;
        let mut heads = vec![];
        let look = &mut self.look;
        type Shelf = (&'static str, char, (&'static str, &'static str), (&'static str, &'static str));
        let shelves: [Shelf; 9] = [
            ("glass", '\u{E81E}', ("Настройка стекла", "Setting up the glass"), ("Преломление, кромка, матовость, свет", "Bending, edge, frost, light")),
            ("near", '\u{E8B0}', ("Подсветка у мыши", "Light at the pointer"), ("Цвет и яркость кромок рядом с курсором", "Colour and brightness of the rims near it")),
            ("shape", '\u{E9E9}', ("Форма и размер", "Shape and size"), ("Углы, отступы, текст, масштаб", "Corners, spaces, text, scale")),
            ("colors", '\u{E771}', ("Цвета", "Colours"), ("Выделение и текст", "Highlights and text")),
            ("back", '\u{E91B}', ("Фон", "Background"), ("Шёлк, цвета, своя картинка, яркость, скорость", "Silk, colours, own picture, brightness, speed")),
            ("motion", '\u{E916}', ("Движение", "Movement"), ("Скорость и упругость анимаций", "Speed and springiness of the animations")),
            ("look", '\u{E790}', ("Анимация исправления", "Correction effect"), ("Вид, цвет, скорость", "Look, colour, speed")),
            ("power", '\u{EC4A}', ("Качество и нагрузка", "Quality and load"), ("Для слабых компьютеров", "For weak computers")),
            ("views", '\u{E74E}', ("Свои виды", "Your own looks"), ("Сохранить, переключить, поделиться", "Keep, switch, share")),
        ];
        for (key, icon, name, about) in shelves {
            heads.push((key, c.y));
            section(ui, c, f, key, icon, tr(name.0, name.1), tr(about.0, about.1), |ui, k| match key {
                "glass" => design::glass(ui, k, set),
                "near" => design::near(ui, k, set),
                "shape" => design::shape(ui, k, set),
                "colors" => design::colours(ui, k, set),
                "back" => background(ui, k, set),
                "motion" => design::motion(ui, k, set),
                "look" => self::look(ui, k, set),
                "power" => design::power(ui, k, set),
                _ => design::own(ui, k, set, &mut look.0, &mut look.1, &mut look.2),
            });
        }
        if f.open != Some("views") {
            look.1 = false;
        }
        // A group unfolded low on the page rises, so that what it holds can be seen.
        self.unfolding = f.open.is_some() && (f.open != was || self.unfolding) && ui.e.wheel == 0.0 && !ui.e.down;
        if self.unfolding
            && let Some((key, top)) = heads.into_iter().find(|h| Some(h.0) == f.open)
        {
            let tall = f.tall.get(key).copied().unwrap_or(0.0) + 74.0;
            let to = (top + tall + 16.0 - ui.h).min(top - 58.0).max(0.0);
            // The other group may still be folding away above it.
            self.unfolding = ui.moving && f.tall.contains_key(key);
            if to > 1.0 {
                self.scroll = sc + to;
                ui.moving = true;
            }
        }
    }

    // ----- settings -----

    fn settings(&mut self, ui: &mut Ui, c: &mut Col, set: &mut Settings, sc: f32) {
        title(ui, c, tr("Общие", "General"), "");
        let mut k = Card::new(ui, c);
        k.choice(
            ui,
            tr("Язык", "Language"),
            "",
            &[tr("Как в Windows", "As Windows"), "Русский", "English"],
            &[UiLang::Auto, UiLang::Ru, UiLang::En],
            &mut set.lang,
        );
        let was = self.autostart;
        k.pairs(
            ui,
            &mut [
                (
                    tr("Запускать вместе с Windows", "Start with Windows"),
                    tr("Работает в трее", "Runs in the tray"),
                    &mut self.autostart,
                ),
                (
                    tr("Эконом-режим", "Economy mode"),
                    tr("Без стекла, анимаций и фонового обучения", "No glass, animations or background training"),
                    &mut set.eco,
                ),
            ],
        );
        if self.autostart != was {
            setup::set_autostart(self.autostart);
        }
        k.end(ui, c);
        let mut folds = std::mem::take(&mut self.folds);
        let f = &mut folds;
        section(ui, c, f, "atoll", '\u{E71B}', tr("Работает с Atoll", "Works with Atoll"), tr("Исправления видны на островке вверху экрана", "Corrections show on the island at the top of the screen"), |ui, k| {
            atoll(ui, k, set)
        });
        let was_open = f.open == Some("about");
        let about_y = c.y;
        section(ui, c, f, "about", '\u{E946}', tr("О программе", "About"), concat!("Axel Keys ", env!("CARGO_PKG_VERSION")), |ui, k| {
            self.about(ui, k)
        });
        // On a short screen the last section opens partly below the fold. Keep its first
        // row in view, including when the menu or a manual update brought us here.
        if f.open != Some("about") || ui.e.wheel != 0.0 {
            self.reveal_updates = false;
        } else if self.reveal_updates || !was_open {
            let delta = about_y + 150.0 - ui.h;
            self.reveal_updates = delta > 1.0 || about_y < 42.0;
            if self.reveal_updates {
                self.scroll = (sc + if delta > 1.0 { delta } else { about_y - 58.0 }).max(0.0);
                ui.moving = true;
            }
        }
        self.folds = folds;
    }

    /// A combination of keys to be chosen: for switching off, or for capitals.
    #[allow(clippy::too_many_arguments)]
    fn chord_row(
        &mut self,
        ui: &mut Ui,
        k: &mut Card,
        caps: bool,
        name: &str,
        about: &str,
        taken: bool,
        now: &mut Option<crate::hotkey::Chord>,
        usual: Option<crate::hotkey::Chord>,
        other: Option<crate::hotkey::Chord>,
    ) {
        use crate::hotkey::{self, Chord};
        let mine = self.for_caps == caps;
        let recording = hotkey::RECORDING.load(SeqCst) && mine;
        if recording && let Some((mods, key)) = ui.e.chord.take() {
            let chord = Chord { mods, key };
            // The two must not be the same keys.
            let checked = hotkey::check(chord, hotkey::types_a_character)
                .and_then(|()| if other == Some(chord) { Err(hotkey::Refuse::Twice) } else { Ok(()) });
            match checked {
                Ok(()) => {
                    *now = Some(chord);
                    self.refused = None;
                    hotkey::record(false);
                    // The next frame tells whether Windows gave us the combination.
                    ui.moving = true;
                }
                Err(why) => self.refused = Some(why),
            }
        }
        let recording = hotkey::RECORDING.load(SeqCst) && mine;
        let main = match *now {
            _ if recording => tr("Нажмите клавиши…", "Press the keys…").to_string(),
            Some(c) => c.name(),
            None => tr("Задать", "Set").to_string(),
        };
        let mut buttons = vec![(0, main)];
        if usual.is_some() && *now != usual {
            buttons.push((1, tr("Сбросить", "Reset").to_string()));
        }
        if now.is_some() {
            buttons.push((2, tr("Убрать", "Remove").to_string()));
        }
        let widths: Vec<f32> = buttons.iter().map(|b| ui.button_width(&b.1)).collect();
        let all = widths.iter().sum::<f32>() + 8.0 * (widths.len() - 1) as f32;
        let about = match self.refused.filter(|_| mine) {
            Some(why) => why.text(),
            None if recording => tr("Esc: оставить как было", "Esc keeps the old one"),
            None if now.is_some() && taken => {
                tr("Это сочетание занято другой программой. Выберите другое", "Another program has this combination. Choose another")
            }
            None => about,
        };
        let r = k.row(ui, name, about, all);
        let mut x = r.right() - all;
        for ((which, label), w) in buttons.iter().zip(widths) {
            if ui.button(id(("hotkey", caps, *which)), x, r.y + r.h / 2.0, label, *which == 0 && recording) {
                self.refused = None;
                match which {
                    0 => {
                        // Recording starts over when it moves to the other row.
                        hotkey::record(false);
                        self.for_caps = caps;
                        hotkey::record(!recording);
                    }
                    other => {
                        *now = usual.filter(|_| *other == 1);
                        hotkey::record(false);
                    }
                }
            }
            x += w + 8.0;
        }
    }

    fn about(&mut self, ui: &mut Ui, k: &mut Card) {
        let label = crate::update::label();
        let w = ui.button_width(label);
        let r = k.row(ui, concat!("Axel Keys ", env!("CARGO_PKG_VERSION")), &crate::update::status(), w);
        find::mark(tr("Проверить обновления", "Check for updates"), r);
        if ui.button(id("check updates"), r.right() - w, r.y + r.h / 2.0, label, false) {
            crate::update::request();
        }
        let label = tr("Настроить", "Set up");
        let w = ui.button_width(label);
        let r = k.row(ui, tr("Настроить под себя", "Set it up for me"), tr("Пять коротких вопросов", "Five short questions"), w);
        if ui.button(id("welcome again"), r.right() - w, r.y + r.h / 2.0, label, false) {
            self.welcome = Some(Default::default());
        }
        let r = k.row(ui, tr("Память сейчас", "Memory in use"), tr("Вместе с этим окном", "Including this window"), 110.0);
        let t = format!("{} {}", number(self.cache.ram as u32), tr("МБ", "MB"));
        let w = ui.width(&t, 15.0, 600.0);
        ui.text(L::Ink, &t, r.right() - w, r.y + r.h / 2.0 + 5.0, 15.0, 600.0, 1.0);
        k.row(ui, tr("Что программа не делает", "What the program does not do"), tr("Не отправляет ваш текст: в сеть выходит только за обновлениями и ставит их сама. Не читает пароли. На диск пишет только настройки, счётчики и зашифрованные данные обучения", "It never sends your text: it goes online only for updates, which it installs by itself. It does not read passwords. It stores only settings, counters and encrypted learning data"), 0.0);
        let label = tr("Открыть", "Open");
        let w = ui.button_width(label);
        let r = k.row(ui, tr("Где лежат данные", "Where the data is"), &store::dir().display().to_string(), w);
        if ui.button(id("folder"), r.right() - w, r.y + r.h / 2.0, label, false) {
            setup::open_folder(&store::dir());
        }
        k.row(ui, tr("Удаление", "Removal"), tr("Параметры Windows → Приложения → Axel Keys → Удалить", "Windows Settings → Apps → Axel Keys → Uninstall"), 0.0);
    }

}

// ----- pages without their own state -----

/// The island of another author that shows our corrections, see `signal.rs`.
fn atoll(ui: &mut Ui, k: &mut Card, set: &mut Settings) {
    use crate::signal;
    k.toggle(
        ui,
        tr("Показывать исправления на островке", "Show corrections on the island"),
        tr(
            "Передаётся только номер: что исправлено (опечатка, раскладка, пробел или другое) и включена ли помощь. Сам текст не передаётся",
            "Only a number is passed on: what was corrected (a slip, the layout, a space or other) and whether the help is on. Never the text",
        ),
        &mut set.atoll,
    );
    let (site, channel) = (tr("Сайт", "Website"), "Telegram");
    let (a, b) = (ui.button_width(site), ui.button_width(channel));
    let r = k.row(
        ui,
        "Atoll",
        tr(
            "Бесплатный островок для Windows: музыка, таймеры, уведомления. Автор Fuwni. Ставится отдельно",
            "A free island for Windows: music, timers, notifications. By Fuwni. Installed separately",
        ),
        a + b + 8.0,
    );
    let y = r.y + r.h / 2.0;
    if ui.button(id("atoll site"), r.right() - a - b - 8.0, y, site, false) {
        setup::open_url(signal::SITE);
    }
    if ui.button(id("atoll channel"), r.right() - b, y, channel, false) {
        setup::open_url(signal::CHANNEL);
    }
}

fn sounds(ui: &mut Ui, c: &mut Col, set: &mut Settings) {
    title(ui, c, tr("Звуки", "Sounds"), "");
    let mut k = Card::new(ui, c);
    let was = (set.keys_on, set.sound);
    k.pairs(
        ui,
        &mut [
            (
                tr("Звук клавиш", "Key sounds"),
                tr("Во всех программах и играх", "In every program and game"),
                &mut set.keys_on,
            ),
            (tr("Звук исправления", "Sound of a fix"), tr("Стеклянный звон, когда слово исправлено", "A glassy chime when a word is corrected"), &mut set.sound),
        ],
    );
    if (set.keys_on || set.sound)
        && let Some(why) = crate::keysound::trouble()
    {
        k.row(ui, tr("Звука сейчас нет", "No sound just now"), why, 0.0);
    }
    let mut hear = set.keys_on && !was.0;
    if !set.keys_on && was.0 {
        crate::ownsound::clear();
    } else if hear && set.keys_set as usize == crate::keysound::SETS {
        crate::ownsound::load(set.keys_raw);
    }
    if set.sound && !was.1 {
        crate::sound::play();
    }
    let u = Settings::default();
    let percent = design::percent;
    design::line(ui, &mut k, tr("Громкость", "Volume"), "", &mut set.keys_volume, 0.05, 1.0, u.keys_volume, percent);
    design::line(ui, &mut k, tr("Высота звука", "Pitch"), "", &mut set.keys_tone, 0.6, 1.5, u.keys_tone, percent);
    design::line(ui, &mut k, tr("Длина звука", "Length"), "", &mut set.keys_length, 0.15, 1.0, u.keys_length, percent);
    design::line(ui, &mut k, tr("Живость: насколько нажатия разные", "Liveliness: how much presses differ"), "", &mut set.keys_vary, 0.0, 1.0, u.keys_vary, percent);
    k.toggle(ui, tr("Пробел и Enter звучат ниже", "Space and Enter sound lower"), "", &mut set.keys_large);
    k.end(ui, c);

    let w = (c.w - space()) / 2.0;
    for (i, (name, about)) in crate::keysound::names().into_iter().enumerate() {
        if i % 2 == 0 {
            let (a, _) = c.arrive();
            ui.alpha = a;
        }
        let r = rect(c.x + (i % 2) as f32 * (w + space()), c.y + (i / 2) as f32 * 72.0, w, 60.0);
        let key = id(("key set", i));
        let on = set.keys_set as usize == i;
        let (held, click) = ui.press(key, r);
        if click {
            set.keys_set = i as u8;
            crate::ownsound::clear();
            hear = true;
        }
        let k = ui.spring(key, if on { 1.0 } else { 0.0 }, SOFT).clamp(0.0, 1.0);
        let o = ui.spring(key ^ 2, if ui.hover(r) { 1.0 } else { 0.0 }, SOFT).clamp(0.0, 1.0);
        let p = ui.spring(key ^ 4, if held { 1.0 } else { 0.0 }, QUICK);
        let b = r.grow(o - 2.5 * p);
        if i == 0 {
            find::mark(tr("Набор звуков клавиш", "Key sound set"), rect(c.x, r.y, c.w, 5.0 * 72.0 - 12.0));
        }
        ui.pane(b, 20.0);
        let (off, lit) = (ui.ink(0.05 * o), ui.accent(0.95));
        let col: [f32; 4] = std::array::from_fn(|n| off[n] * (1.0 - k) + lit[n] * k);
        ui.fill(L::Ink, b.grow(-1.5), 19.0, col);
        let (ink, paper) = (ui.ink(1.0), ui.on_accent(1.0));
        let col: [f32; 4] = std::array::from_fn(|n| ink[n] * (1.0 - k) + paper[n] * k);
        ui.icon(L::Ink, if on { '\u{E73E}' } else { '\u{E768}' }, r.x + 32.0, r.y + 30.0, 14.0, col);
        ui.text_c(L::Ink, name, r.x + 58.0, r.y + 26.0, 14.5, 620.0, col);
        ui.text_c(L::Ink, about, r.x + 58.0, r.y + 44.0, 12.5, 450.0, [col[0], col[1], col[2], 0.7]);
    }
    c.y += 5.0 * 72.0;
    // Their own sound, under the ready ones.
    let own = crate::keysound::SETS as u8;
    if let Some((name, raw)) = crate::ownsound::new_name() {
        (set.keys_own, set.keys_set, set.keys_raw) = (name, own, raw);
        hear = true;
    }
    let state = crate::ownsound::STATE.load(SeqCst);
    ui.moving |= state == 1;
    let r = rect(c.x, c.y, c.w, 64.0);
    let on = set.keys_set == own;
    let there = !set.keys_own.is_empty();
    let label = if there { tr("Заменить", "Replace") } else { tr("Загрузить", "Load") };
    let bw = ui.button_width(label);
    let (_, click) = ui.press(id("own keys"), rect(r.x, r.y, r.w - bw - 30.0, r.h));
    if click && there {
        crate::ownsound::load(set.keys_raw);
        set.keys_set = own;
        hear = true;
    }
    let k = ui.spring(id("own keys on"), if on { 1.0 } else { 0.0 }, SOFT).clamp(0.0, 1.0);
    ui.pane(r, 20.0);
    find::mark(tr("Свой звук", "Your own sound"), r);
    let col = ui.accent(0.95 * k);
    ui.fill(L::Ink, r.grow(-1.5), 19.0, col);
    let (ink, paper) = (ui.ink(1.0), ui.on_accent(1.0));
    let col: [f32; 4] = std::array::from_fn(|n| ink[n] * (1.0 - k) + paper[n] * k);
    ui.icon(L::Ink, if on { '\u{E73E}' } else { '\u{E8B7}' }, r.x + 32.0, r.y + 32.0, 14.0, col);
    let name = if there { format!("{}: {}", tr("Свой звук", "Your own sound"), set.keys_own) } else { tr("Свой звук", "Your own sound").into() };
    ui.text_c(L::Ink, &name, r.x + 58.0, r.y + 28.0, 14.5, 620.0, col);
    let about = match state {
        1 => tr("Выберите файл…", "Choose a file…"),
        3 => tr("Не получилось прочитать этот файл", "This file could not be read"),
        _ if there && set.keys_raw => tr("Звучит как в файле", "Sounds as in the file"),
        _ => tr("WAV, MP3, M4A, FLAC. Обрежется и выровняется сам", "WAV, MP3, M4A, FLAC. Cut and levelled for you"),
    };
    ui.text_c(L::Ink, about, r.x + 58.0, r.y + 46.0, 12.5, 450.0, [col[0], col[1], col[2], 0.7]);
    let bx = r.right() - 16.0 - bw;
    let load = if on { ui.button_on_fill(id("own load"), bx, r.y + 32.0, label) } else { ui.button(id("own load"), bx, r.y + 32.0, label, true) };
    if load {
        crate::ownsound::choose(set.keys_raw);
    }
    c.y += 64.0 + space();
    if there {
        let mut k = Card::new(ui, c);
        let was = set.keys_raw;
        let about = if was || crate::ownsound::has_whole() {
            tr("Ничего не обрезается и не меняется, работает только громкость", "Nothing is cut or changed, only the volume works")
        } else {
            tr("Ничего не обрезается и не меняется. Файл нужно выбрать ещё раз", "Nothing is cut or changed. The file has to be chosen once more")
        };
        k.toggle(ui, tr("Мой звук без изменений", "My sound unchanged"), about, &mut set.keys_raw);
        k.end(ui, c);
        if set.keys_raw != was {
            if set.keys_raw && !crate::ownsound::has_whole() {
                // Only the cut version was kept: the switch turns on when the file is there.
                set.keys_raw = false;
                crate::ownsound::choose(true);
            } else {
                crate::ownsound::load(set.keys_raw);
                set.keys_set = own;
                hear = true;
            }
        }
    }
    ui.alpha = 1.0;
    if hear {
        // The new choice has to be in the settings before the sound asks for it.
        {
            let mut s = write(&shared().settings);
            (s.keys_set, s.keys_raw) = (set.keys_set, set.keys_raw);
        }
        // A whole recording may be long: once is enough.
        for i in 0..if set.keys_set == own && set.keys_raw { 1 } else { 3 } {
            crate::keysound::later(i * 110, i == 2);
        }
    }
}

fn typos(ui: &mut Ui, k: &mut Card, set: &mut Settings) {
    let o = &mut set.options;
    k.pairs(
        ui,
        &mut [
            (tr("Опечатки", "Typos"), "превет → привет, teh → the", &mut o.typos),
            (tr("Забытая раскладка", "Wrong layout"), "ghbdtn → привет", &mut o.layout),
            (tr("Раскладка внутри слова", "Layout mid-word"), tr("приdtn → привет", "рудlo → hello"), &mut o.mixed_layout),
            (tr("Пробелы", "Spaces"), tr("какдела → как дела, пр ивет → привет", "ofthe → of the, hel lo → hello"), &mut o.split),
            (tr("Второй взгляд", "Second look"), tr("я е знаю → я не знаю", "Rereads a word once the next is known"), &mut o.second_look),
            (tr("Не трогать украинские слова", "Leave Ukrainian words alone"), tr("«дякую» не станет «дикую»", "Ukrainian in Russian letters stays"), &mut o.ukrainian),
            (
                tr("Не трогать незнакомые имена", "Keep unfamiliar names"),
                tr("Слова с заглавной внутри фразы", "Capitalized words inside sentences"),
                &mut o.protect_names,
            ),
        ],
    );
}

fn signs(ui: &mut Ui, k: &mut Card, set: &mut Settings) {
    let o = &mut set.options;
    k.pairs(
        ui,
        &mut [
            (tr("Имена и города", "Names and cities"), tr("саша → Саша, в москве → в Москве", "london → London"), &mut o.names),
            (tr("Начало предложения", "Start of a sentence"), tr("С большой буквы, в том числе после точки", "With a capital letter"), &mut o.capitals),
            (tr("Две заглавные", "Two capitals"), "ПРивет → Привет", &mut o.caps_slip),
            (tr("Запятые", "Commas"), tr("Перед но, а, что, если, который", "In Russian text, where certain"), &mut o.commas),
            (tr("Окончания", "Endings"), tr("он приехала → он приехал, ихний → их", "In Russian text"), &mut o.grammar),
            (tr("Английская грамматика", "English grammar"), tr("В английском тексте: a apple → an apple", "a apple → an apple, their is → there is"), &mut o.english_grammar),
            (tr("Буква ё", "The letter ё"), tr("еще → ещё, зеленый → зелёный", "In Russian text: еще → ещё"), &mut o.yo),
            (tr("Слово дважды", "A word typed twice"), tr("в в магазин → в магазин", "in the the → in the"), &mut o.doubles),
            (tr("Дефисы", "Hyphens"), tr("кто то → кто-то, во первых → во-первых", "In Russian text: кто то → кто-то"), &mut o.hyphens),
        ],
    );
    k.choice(
        ui,
        tr("Два пробела подряд", "Two spaces in a row"),
        "",
        &[tr("Один пробел", "One space"), tr("Точка", "Full stop"), tr("Оставить", "Keep")],
        &[Spaces::One, Spaces::Stop, Spaces::Keep],
        &mut set.spaces,
    );
}

fn undo(ui: &mut Ui, k: &mut Card, set: &mut Settings) {
    let key = match set.accept {
        AcceptKey::Tab => "Tab",
        AcceptKey::Right => "→",
        AcceptKey::RightAlt => tr("правый Alt", "right Alt"),
    };
    let ask = format!("{} {key}", tr("Менять слово только по клавише", "Change a word only on"));
    k.pairs(
        ui,
        &mut [
            (
                tr("Backspace отменяет исправление", "Backspace undoes a fix"),
                tr("Сразу после него. Иначе просто стирает", "Right after it. Otherwise it just erases"),
                &mut set.undo_on_backspace,
            ),
            (
                tr("Проверять слово при Enter", "Check the word on Enter"),
                tr("Сообщение уйдёт уже исправленным", "A message is sent already corrected"),
                &mut set.fix_on_enter,
            ),
            (tr("Спрашивать перед заменой", "Ask before a change"), &ask, &mut set.confirm_fixes),
        ],
    );
    let u = Settings::default();
    design::line(ui, k, tr("Чувствительность", "Sensitivity"), "", &mut set.options.boldness, 0.0, 1.0, u.options.boldness, design::percent);
}

fn suggest(ui: &mut Ui, k: &mut Card, set: &mut Settings) {
    k.toggle(
        ui,
        tr("Несколько слов сразу", "Several words at once"),
        tr("Когда программа уверена и в следующих словах", "When the next words are certain too"),
        &mut set.options.phrases,
    );
    let about = format!("{:.0} {}", set.suggest_delay, tr("мс после последней клавиши", "ms after the last key"));
    let r = k.row(ui, tr("Задержка", "Delay"), &about, 250.0);
    ui.slider(id("delay"), rect(r.right() - 220.0, r.y, 205.0, r.h), &mut set.suggest_delay, 5.0, 500.0);
}

fn programs(ui: &mut Ui, k: &mut Card, set: &mut Settings) {
    k.toggle(
        ui,
        tr("Работать на полном экране", "Work in full screen"),
        tr(
            "Браузер, редактор или чат во весь экран остаются с автозаменой",
            "A browser, an editor or a chat on the whole screen keeps autocorrect",
        ),
        &mut set.full_screen,
    );
    let modes = [tr("Выключено", "Off"), tr("Только звук", "Sound only"), tr("Чат", "Chat")];
    let values = [GameMode::Off, GameMode::Sound, GameMode::Chat];
    k.choice(
        ui,
        tr("Игры", "Games"),
        tr(
            "Для всех игр. «Чат»: исправляется только открытый чат (открывают Enter, T, Y, U, /)",
            "For every game. Chat: only the open chat is corrected (Enter, T, Y, U, / open it)",
        ),
        &modes,
        &values,
        &mut set.games,
    );
    k.toggle(
        ui,
        tr("Подсказки и эффекты поверх игр", "Suggestions and effects over games"),
        tr(
            "Выключено: программа не рисует в играх и не снимает экран. Может снижать FPS",
            "Off, nothing is drawn over games and the screen is not photographed. May cost FPS",
        ),
        &mut set.game_overlay,
    );
    let mut seen = lock(&probe::SEEN).clone();
    for n in set.apps.keys().chain(set.game_modes.keys()).chain(&set.game_sound) {
        if !seen.iter().any(|s| s.0 == *n) {
            let game = set.game_modes.contains_key(n) || set.game_sound.contains(n);
            seen.push((n.clone(), if game { Class::Game } else { apps::classify(n, false) }));
        }
    }
    seen.retain(|n| n.0 != "axelkeys");
    // Games first, the newest first among them: they are the ones looked for.
    seen.sort_by_key(|n| n.1 != Class::Game);
    if seen.is_empty() {
        k.row(
            ui,
            tr("Пока пусто", "Nothing yet"),
            tr("Откройте любую программу и вернитесь сюда", "Open any program and come back"),
            0.0,
        );
    }
    let names: Vec<String> = seen.iter().map(|s| s.0.clone()).collect();
    let icons = crate::icons::of(&names);
    ui.icon_strip(&icons);
    for (i, (n, class)) in seen.iter().enumerate() {
        k.icon = Some(match &icons[i] {
            Some(_) if i < crate::ui::STRIP_MOST => Lead::Icon(i),
            _ => Lead::Letter(pretty(n).chars().next().unwrap_or('?')),
        });
        let about = match class {
            Class::Normal => tr("Обычная программа", "Ordinary program"),
            Class::Code => tr(
                "Редактор кода или терминал: сначала выключено, чтобы не портить код",
                "Code editor or terminal: off at first, so code stays intact",
            ),
            Class::Passwords => tr("Менеджер паролей: всегда выключено", "Password manager: always off"),
            Class::Remote => tr("Удалённый рабочий стол: сначала выключено", "Remote desktop: off at first"),
            Class::Game => tr("Игра", "Game"),
        };
        if *class == Class::Passwords {
            k.row(ui, &pretty(n), about, 0.0);
            continue;
        }
        if *class == Class::Game {
            let was = set.game_mode(n);
            let mut now = was;
            k.choice(ui, &pretty(n), about, &modes, &values, &mut now);
            if now != was {
                set.game_sound.retain(|x| x != n);
                set.apps.remove(n);
                // Kept also when it is what all games do: the program stays known as a game when
                // it runs in a window.
                set.game_modes.insert(n.clone(), now);
            }
            continue;
        }
        let by_default = apps::on_by_default(*class);
        let mut on = set.apps.get(n).copied().unwrap_or(by_default);
        if k.toggle(ui, &pretty(n), about, &mut on) {
            if on == by_default {
                set.apps.remove(n);
            } else {
                set.apps.insert(n.clone(), on);
            }
        }
    }
}

fn look(ui: &mut Ui, k: &mut Card, set: &mut Settings) {
    let names = [
        tr("Сияние", "Aurora"),
        tr("Росчерк", "Flourish"),
        tr("Акварель", "Watercolour"),
        tr("Эхо", "Echo"),
        tr("Нет", "None"),
    ];
    k.choice(
        ui,
        tr("Когда слово исправлено", "When a word is fixed"),
        "",
        &names,
        &[Effect::Aurora, Effect::Flourish, Effect::Watercolor, Effect::Echo, Effect::Off],
        &mut set.effect,
    );
    if set.effect != Effect::Off && !set.eco {
        let about = format!(
            "{:.2} {}",
            crate::fx::length(set.effect) / set.effect_speed,
            tr(
                "секунды. Само исправление мгновенное, анимация его не задерживает",
                "seconds. The fix itself is instant, the animation never holds it back"
            )
        );
        preview(ui, k, set);
        colours(ui, k, set);
        use design::{line, percent};
        let u = Settings::default();
        let signed = |v: f32| if v.abs() < 0.005 { percent(0.0) } else { format!("{:+.0} %", v * 100.0) };
        line(ui, k, tr("Насыщенность", "Saturation"), "", &mut set.effect_sat, 0.0, 1.0, u.effect_sat, percent);
        let many = tr("В середине один цвет, к краям он уходит в соседние", "One colour in the middle, neighbouring ones to the sides");
        line(ui, k, tr("Перелив", "Colour change"), many, &mut set.effect_shift, -1.0, 1.0, u.effect_shift, signed);
        line(ui, k, tr("Скорость", "Speed"), &about, &mut set.effect_speed, 0.5, 4.0, u.effect_speed, percent);
        line(ui, k, tr("Размер", "Size"), "", &mut set.effect_size, 0.6, 1.5, u.effect_size, percent);
        line(ui, k, tr("Яркость", "Brightness"), "", &mut set.effect_bright, 0.2, 1.0, u.effect_bright, percent);
        line(ui, k, tr("Свечение букв", "Glow of the letters"), "", &mut set.effect_glow, 0.0, 2.0, u.effect_glow, percent);
        let (trail, density) = match set.effect {
            Effect::Flourish => (tr("Как долго остаётся", "How long it stays"), tr("Толщина пера", "Width of the pen")),
            Effect::Watercolor => (tr("Как долго сохнет", "How long it dries"), tr("Густота краски", "Thickness of the paint")),
            Effect::Echo => (tr("Как далеко расходится", "How far it spreads"), tr("Сколько линий", "Number of lines")),
            _ => (tr("Как долго горит", "How long it shines"), tr("Частота перелива", "Stripes of colour")),
        };
        let r = line(ui, k, trail, "", &mut set.effect_trail, 0.3, 2.0, u.effect_trail, percent);
        find::mark(tr("Длительность следа", "Trail"), r);
        let r = line(ui, k, density, "", &mut set.effect_density, 0.3, 2.0, u.effect_density, percent);
        find::mark(tr("Густота следа", "Density"), r);
        let look = |s: &Settings| [s.effect_hue, s.effect_sat, s.effect_shift, s.effect_speed, s.effect_size, s.effect_bright, s.effect_glow, s.effect_trail, s.effect_density];
        if design::back(ui, k, "look", look(set) != look(&u)) {
            [
                set.effect_hue, set.effect_sat, set.effect_shift, set.effect_speed, set.effect_size, set.effect_bright, set.effect_glow,
                set.effect_trail, set.effect_density,
            ] = look(&u);
        }
    }
}

/// What lies behind the panes.
fn background(ui: &mut Ui, k: &mut Card, set: &mut Settings) {
    const KINDS: [&str; 4] = ["", "builtin:flat", "builtin:gradient", "own"];
    let names = [tr("Шёлк", "Silk"), tr("Однотонный", "Flat"), tr("Градиент", "Gradient"), tr("Своя картинка", "Own picture")];
    let was = KINDS.iter().position(|k| *k == set.background).unwrap_or(0);
    let mut now = was;
    let width = ui.choice_width(&names);
    let about = if set.eco { tr("В эконом-режиме фон ровный, без шёлка и движения", "Economy mode: a plain background, no silk and no motion") } else { "" };
    let r = k.row(ui, tr("Фон", "Background"), about, width);
    if ui.choice(id("background"), r.right() - width, r.y + r.h / 2.0, &names, &mut now) && now != was {
        // Without a copy the picture has to be chosen first.
        if KINDS[now] == "own" && !backdrop::exists() {
            backdrop::choose();
        } else {
            set.background = KINDS[now].into();
        }
    }

    if set.background != "own" {
        silk_colours(ui, k, set);
    }

    let own = set.background == "own";
    let pick = tr("Выбрать картинку…", "Choose a picture…");
    let drop = tr("Убрать", "Remove");
    let there = backdrop::exists();
    let (pw, dw) = (ui.button_width(pick), if there { ui.button_width(drop) + 8.0 } else { 0.0 });
    let about = match backdrop::state() {
        1 => tr("Выберите файл…", "Choose a file…"),
        3 => tr("Не получилось прочитать этот файл", "This file could not be read"),
        _ => tr("JPG, PNG, BMP, WEBP, GIF", "JPG, PNG, BMP, WEBP, GIF"),
    };
    let r = k.row(ui, tr("Картинка", "Picture"), about, pw + dw);
    if ui.button(id("pick background"), r.right() - pw, r.y + r.h / 2.0, pick, false) {
        backdrop::choose();
    }
    if there && ui.button(id("drop background"), r.right() - pw - dw, r.y + r.h / 2.0, drop, false) {
        backdrop::remove();
        set.background.clear();
    }
    if own {
        let u = Settings::default();
        design::line(ui, k, tr("Затемнение", "Dimming"), "", &mut set.bg_dim, 0.0, 0.9, u.bg_dim, design::percent);
        design::line(ui, k, tr("Размытие", "Blur"), "", &mut set.bg_blur, 0.0, 1.0, u.bg_blur, design::percent);
    }

    design::background(ui, k, set);
}

/// Colours of the silk and of the base under it: ready pairs, then each one by itself.
fn silk_colours(ui: &mut Ui, k: &mut Card, set: &mut Settings) {
    let all = backdrop::PAIRS.len() + 1;
    let about = tr("Для чтения текста в тёмной теме фон остаётся тёмным, в светлой бледным", "To keep text readable the dark theme holds it dark, the light theme pale");
    let r = k.row(ui, tr("Цвета фона", "Background colours"), about, all as f32 * 34.0);
    for i in 0..all {
        let pair = i.checked_sub(1).map(|n| backdrop::PAIRS[n]);
        // A black base is the usual one: the light theme then keeps its paper white.
        let value = (pair.map(|p| backdrop::rgb(p.0)).filter(|c| *c != [0; 3]), pair.map(|p| backdrop::rgb(p.1)));
        let label = pair.map_or(tr("Чёрный и белый", "Black and white"), |p| tr(p.2, p.3));
        let (cx, cy) = (r.right() - 17.0 - (all - 1 - i) as f32 * 34.0, r.y + r.h / 2.0);
        let key = id(("pair", i));
        let spot = rect(cx - 13.0, cy - 13.0, 26.0, 26.0);
        let (_, click) = ui.press(key, spot.grow(4.0));
        if click {
            (set.bg_base, set.bg_silk) = value;
        }
        let p = ui.spring(key, if (set.bg_base, set.bg_silk) == value { 1.0 } else { 0.0 }, QUICK).clamp(0.0, 1.2);
        let o = ui.spring(key ^ 2, if ui.hover(spot) { 1.0 } else { 0.0 }, QUICK).clamp(0.0, 1.0);
        // The base with the silk in the middle of it.
        let dot = spot.grow(-4.0 + o);
        for (share, c) in [(0.0, value.0.unwrap_or([0, 0, 0])), (0.24, value.1.unwrap_or([255; 3]))] {
            let part = dot.grow(-dot.w * share);
            ui.fill(L::Ink, part, part.h / 2.0, [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, 1.0]);
        }
        let edge = ui.ink(0.42);
        ui.line(L::Ink, dot, dot.h / 2.0, 1.0, edge);
        if p > 0.02 {
            let c = ui.ink(p.min(1.0));
            ui.line(L::Ink, spot.grow(1.0 - 2.0 * (1.0 - p)), 14.0, 1.6, c);
        }
        if o > 0.5 {
            ui.tip(label.to_string(), cx, cy - 12.0);
        }
    }
    let silk = set.background != "builtin:flat";
    if silk {
        swatches(ui, k, "silk", tr("Цвет шёлка", "Silk colour"), (tr("Белый", "White"), [1.0; 3]), &backdrop::ACCENTS, &mut set.bg_silk);
        let names = [tr("Шёлк: оттенок", "Silk: hue"), tr("Шёлк: насыщенность", "Silk: saturation"), tr("Шёлк: яркость", "Silk: brightness")];
        mixer(ui, k, 0, names, [255; 3], &mut set.bg_silk);
    }
    swatches(ui, k, "base", tr("Основной цвет", "Base colour"), (tr("Чёрный", "Black"), [0.0; 3]), &backdrop::BASES, &mut set.bg_base);
    let names = [tr("Основа: оттенок", "Base: hue"), tr("Основа: насыщенность", "Base: saturation"), tr("Основа: яркость", "Base: brightness")];
    mixer(ui, k, 1, names, [0; 3], &mut set.bg_base);
}

/// Sliders for any colour at all; `usual` is what stands while none is chosen.
fn mixer(ui: &mut Ui, k: &mut Card, which: usize, names: [&str; 3], usual: [u8; 3], now: &mut Option<[u8; 3]>) {
    // Black has no hue and grey no fullness: the sliders remember theirs while the colour stays.
    thread_local!(static KEPT: std::cell::Cell<[[f32; 3]; 2]> = const { std::cell::Cell::new([[0.0; 3]; 2]) });
    let colour = now.unwrap_or(usual);
    let mut all = KEPT.get();
    if backdrop::from_hsv(all[which]) != colour {
        all[which] = backdrop::to_hsv(colour);
    }
    let was = all[which];
    let mut hsv = was;
    for (n, name) in names.into_iter().enumerate() {
        let r = k.row(ui, name, "", 250.0);
        let at = rect(r.right() - 220.0, r.y, 205.0, r.h);
        let top = if n == 0 { 360.0 } else { 1.0 };
        let [h, s, v] = hsv;
        let paint = move |x: f32| {
            let shown = match n {
                0 => [x * 360.0, 0.85, 1.0],
                1 => [h, x, v.max(0.6)],
                _ => [h, s, x],
            };
            backdrop::from_hsv(shown).map(|c| c as f32 / 255.0)
        };
        ui.slide(id(("mixer", which, n)), at, &mut hsv[n], 0.0, top, Some(&paint));
    }
    if hsv != was {
        // A slider must never seem dead: hue and fullness give black and grey something to show.
        if hsv[0] != was[0] && hsv[1] < 0.05 {
            hsv[1] = 0.8;
        }
        if (hsv[0] != was[0] || hsv[1] != was[1]) && hsv[2] < 0.15 {
            hsv[2] = 0.6;
        }
        all[which] = hsv;
        *now = Some(backdrop::from_hsv(hsv));
    }
    KEPT.set(all);
}

/// Round samples of colour; the first one stands for no colour of one's own.
fn swatches(
    ui: &mut Ui,
    k: &mut Card,
    kind: &str,
    name: &str,
    first: (&str, [f32; 3]),
    ready: &[(u32, &'static str, &'static str)],
    now: &mut Option<[u8; 3]>,
) {
    let all = ready.len() + 1;
    let row: u8 = match kind {
        "accent" => 0,
        "tint" => 1,
        "silk" => 2,
        "glass" => 4,
        "near" => 5,
        _ => 3,
    };
    if let Some(c) = backdrop::take_colour(row) {
        *now = Some(c);
    }
    let r = k.row(ui, name, "", (all + 1) as f32 * 34.0);
    // The last spot: any colour of the palette. It shows the colour once one is chosen.
    let own = now.filter(|c| !ready.iter().any(|x| backdrop::rgb(x.0) == *c));
    {
        let (cx, cy) = (r.right() - 17.0, r.y + r.h / 2.0);
        let key = id(("swatch own", kind));
        let spot = rect(cx - 13.0, cy - 13.0, 26.0, 26.0);
        let (_, click) = ui.press(key, spot.grow(4.0));
        if click {
            backdrop::pick_colour(row, now.unwrap_or([0x0a, 0x84, 0xff]));
        }
        let p = ui.spring(key, if own.is_some() { 1.0 } else { 0.0 }, QUICK).clamp(0.0, 1.2);
        let o = ui.spring(key ^ 2, if ui.hover(spot) { 1.0 } else { 0.0 }, QUICK).clamp(0.0, 1.0);
        let dot = spot.grow(-4.0 + o);
        match own {
            Some(c) => ui.fill(L::Ink, dot, dot.h / 2.0, [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, 1.0]),
            None => {
                // A ring of colours: the palette.
                for (n, hex) in [0xff453au32, 0xff9f0a, 0x30d158, 0x64d2ff, 0x0a84ff, 0xbf5af2].iter().enumerate() {
                    let c = backdrop::rgb(*hex).map(|v| v as f32 / 255.0);
                    let a = n as f32 / 6.0 * std::f32::consts::TAU;
                    let (x, y) = (cx + a.cos() * dot.w * 0.27, cy + a.sin() * dot.h * 0.27);
                    let d = dot.w * 0.36;
                    ui.fill(L::Ink, rect(x - d / 2.0, y - d / 2.0, d, d), d / 2.0, [c[0], c[1], c[2], 1.0]);
                }
            }
        }
        let edge = ui.ink(0.42);
        ui.line(L::Ink, dot, dot.h / 2.0, 1.0, edge);
        if p > 0.02 {
            let c = ui.ink(p.min(1.0));
            ui.line(L::Ink, spot.grow(1.0 - 2.0 * (1.0 - p)), 14.0, 1.6, c);
        }
        if o > 0.5 {
            ui.tip(tr("Свой цвет из палитры", "Any colour from the palette").to_string(), cx, cy - 12.0);
        }
    }
    let r = rect(r.x, r.y, r.w - 34.0, r.h);
    for i in 0..all {
        let (value, shown, label) = match i.checked_sub(1) {
            None => (None, first.1, first.0),
            Some(n) => {
                let (hex, ru, en) = ready[n];
                let c = backdrop::rgb(hex);
                (Some(c), c.map(|v| v as f32 / 255.0), tr(ru, en))
            }
        };
        let (cx, cy) = (r.right() - 17.0 - (all - 1 - i) as f32 * 34.0, r.y + r.h / 2.0);
        let key = id(("swatch", kind, i));
        let spot = rect(cx - 13.0, cy - 13.0, 26.0, 26.0);
        let (_, click) = ui.press(key, spot.grow(4.0));
        if click {
            *now = value;
        }
        let p = ui.spring(key, if *now == value { 1.0 } else { 0.0 }, QUICK).clamp(0.0, 1.2);
        let o = ui.spring(key ^ 2, if ui.hover(spot) { 1.0 } else { 0.0 }, QUICK).clamp(0.0, 1.0);
        let dot = spot.grow(-4.0 + o);
        ui.fill(L::Ink, dot, dot.h / 2.0, [shown[0], shown[1], shown[2], 1.0]);
        let edge = ui.ink(0.42);
        ui.line(L::Ink, dot, dot.h / 2.0, 1.0, edge);
        if p > 0.02 {
            let c = ui.ink(p.min(1.0));
            ui.line(L::Ink, spot.grow(1.0 - 2.0 * (1.0 - p)), 14.0, 1.6, c);
        }
        if o > 0.5 {
            ui.tip(label.to_string(), cx, cy - 12.0);
        }
    }
}

/// Ready colours, and a slider for any other.
fn colours(ui: &mut Ui, k: &mut Card, set: &mut Settings) {
    // Hue, fullness, change along the trace.
    let ready: [(f32, f32, f32, &str); 8] = [
        (196.0, 1.0, 1.0, tr("Лёд", "Ice")),
        (265.0, 1.0, 0.7, tr("Фиалка", "Violet")),
        (328.0, 0.95, -0.6, tr("Сакура", "Sakura")),
        (4.0, 1.0, -0.4, tr("Рубин", "Ruby")),
        (44.0, 1.0, -0.65, tr("Огонь", "Fire")),
        (95.0, 1.0, 0.7, tr("Лайм", "Lime")),
        (158.0, 1.0, 0.5, tr("Изумруд", "Emerald")),
        (210.0, 0.0, 0.0, tr("Серебро", "Silver")),
    ];
    let r = k.row(ui, tr("Цвет", "Colour"), "", ready.len() as f32 * 38.0);
    for (i, (hue, sat, shift, name)) in ready.into_iter().enumerate() {
        let (cx, cy) = (r.right() - 34.0 - (ready.len() - 1 - i) as f32 * 38.0 + 14.0, r.y + r.h / 2.0);
        let key = id(("colour", i));
        let spot = rect(cx - 14.0, cy - 14.0, 28.0, 28.0);
        let (_, click) = ui.press(key, spot.grow(4.0));
        if click {
            (set.effect_hue, set.effect_sat, set.effect_shift) = (hue, sat, shift);
        }
        let same = |a: f32, b: f32| (a - b).abs() < 0.01;
        let on = same(set.effect_hue, hue) && same(set.effect_sat, sat) && same(set.effect_shift, shift);
        let p = ui.spring(key, if on { 1.0 } else { 0.0 }, QUICK).clamp(0.0, 1.2);
        let o = ui.spring(key ^ 2, if ui.hover(spot) { 1.0 } else { 0.0 }, QUICK).clamp(0.0, 1.0);
        let tone = |turn: f32, full: f32| {
            let [a, b, c] = crate::fx::rgb(hue + turn * shift, sat * full);
            [a, b, c, 1.0]
        };
        let dot = spot.grow(-4.0 + o);
        if ui.light < 0.5 {
            let [a, b, c, _] = tone(0.0, 0.8);
            ui.glow(L::Ink, dot, dot.h / 2.0, 7.0, [a, b, c, 0.25 + 0.25 * p.min(1.0)]);
        }
        ui.shade(L::Ink, dot, dot.h / 2.0, tone(0.0, 0.7), tone(63.0, 0.85));
        if p > 0.02 {
            let c = ui.ink(p.min(1.0));
            ui.line(L::Ink, spot.grow(1.0 - 2.0 * (1.0 - p)), 15.0, 1.6, c);
        }
        if o > 0.5 {
            ui.tip(name.to_string(), cx, cy - 12.0);
        }
    }
    let r = k.row(ui, tr("Свой цвет", "Own colour"), "", 250.0);
    let at = rect(r.right() - 220.0, r.y, 205.0, r.h);
    if ui.slide(id("hue"), at, &mut set.effect_hue, 0.0, 360.0, Some(&|x| crate::fx::rgb(x * 360.0, 0.8)))
        && set.effect_sat < 0.05
    {
        // After silver the slider would otherwise seem dead.
        set.effect_sat = 1.0;
    }
}

/// The chosen effect on a sample word, drawn by the same code as over other programs.
fn preview(ui: &mut Ui, k: &mut Card, set: &Settings) {
    use crate::fx::{self, Canvas, Photo, Word};
    let r = rect(k.x + 18.0, k.y + 4.0, k.w - 36.0, 116.0);
    let light = ui.light > 0.5;
    let (w, h) = ((r.w * ui.scale).round() as i32, (r.h * ui.scale).round() as i32);
    let key = (w, h, light, crate::is_ru());
    let len = fx::length(set.effect) / set.effect_speed;
    SAMPLE.with_borrow_mut(|s| {
        if s.as_ref().is_none_or(|s| s.key != key) {
            let st = ui.style(30.0, 450.0);
            let (line, base) = (40.0 * ui.scale, h as f32 / 2.0 + 10.5 * ui.scale);
            let mut page = |word: &str| {
                let (paper, ink) = if light { (0.97, 0.06) } else { (0.055, 0.95) };
                let mut c = Canvas::new(w, h);
                c.px.fill([paper, paper, paper, 1.0]);
                let wide = ui.t.width(word, st);
                let x = (w as f32 / 2.0 - wide / 2.0).round();
                c.text(&mut ui.t, word, st, x, base, [ink; 3], 1.0);
                (c, x, wide)
            };
            let before = page(tr("прекрсано", "beutiful")).0.bytes();
            let (c, x, wide) = page(tr("прекрасно", "beautiful"));
            let after = Photo::new(w, h, c.px.iter().map(|p| [p[0], p[1], p[2]]).collect());
            let word = Word::new(&after, x, h as f32 / 2.0 - line / 2.0, wide, line);
            *s = Some(Sample { key, before, after, word, start: Instant::now() });
        }
        let Some(s) = s else { return };
        // One loop: the typo, the effect, the right word at rest.
        let turn = s.start.elapsed().as_secs_f32() % (len + 2.0);
        let at = turn - 0.8;
        // Frames follow each other only while the effect plays; otherwise one when it is due.
        if (0.0..len).contains(&at) {
            ui.moving = true;
        } else {
            let left = if at < 0.0 { -at } else { len + 2.0 - turn };
            WAKE.set(Some(Instant::now() + Duration::from_secs_f32(left.max(0.0))));
        }
        if at < 0.0 {
            ui.picture(L::Ink, r, 16.0, w, h, &s.before);
            return;
        }
        let mut c = Canvas::new(w, h);
        if at < len {
            fx::draw(set.effect, &mut c, &s.after, &s.word, at / len, &fx::Look::new(set));
        }
        for (p, q) in c.px.iter_mut().zip(&s.after.sharp) {
            let a = 1.0 - p[3];
            *p = [p[0] + q[0] * a, p[1] + q[1] * a, p[2] + q[2] * a, 1.0];
        }
        ui.picture(L::Ink, r, 16.0, w, h, &c.bytes());
    });
    k.y += 132.0;
}

// ----- home page pictures -----

fn keyboard(ui: &mut Ui, c: &mut Col) {
    let live = lock(&shared().live).clone();
    let ru = live.ru || live.next.is_empty() && crate::is_ru();
    let flash = live.pressed.map_or(0.0, |p| (1.0 - p.1.elapsed().as_secs_f32() * 3.2).max(0.0));
    ui.moving |= flash > 0.0;
    let note = if ui.light > 0.5 {
        tr("чем темнее клавиша, тем вероятнее следующая буква", "the darker a key, the likelier the next letter")
    } else {
        tr("чем ярче клавиша, тем вероятнее следующая буква", "the brighter a key, the likelier the next letter")
    };
    keys(ui, c, tr("Живая клавиатура", "Live keyboard"), note, ru, |ui, ch| {
        let p = live.next.iter().find(|n| n.0 == ch).map_or(0.0, |n| n.1);
        let v = ui.spring(id(("key", ch)), p.clamp(0.0, 1.0).powf(0.55), SOFT).clamp(0.0, 1.0);
        let hit = if live.pressed.is_some_and(|x| x.0 == ch as u32) { flash } else { 0.0 };
        ((0.07 + 0.83 * v).max(hit * 0.95), ui.ink(1.0))
    });
}

/// A picture of the keyboard. `tone` tells how bright a key is and in what colour.
fn keys(ui: &mut Ui, c: &mut Col, name: &str, note: &str, ru: bool, mut tone: impl FnMut(&mut Ui, char) -> (f32, [f32; 4])) {
    let rows: [&str; 3] =
        if ru { ["йцукенгшщзхъ", "фывапролджэ", "ячсмитьбю"] } else { ["qwertyuiop", "asdfghjkl", "zxcvbnm"] };
    let (a, shift) = c.arrive();
    ui.alpha = a;
    let r = rect(c.x, c.y + shift, c.w, 252.0);
    ui.pane(r, 26.0);
    ui.text(L::Ink, name, r.x + 20.0, r.y + 30.0, 14.5, 600.0, 1.0);
    ui.text(L::Ink, note, r.x + 20.0, r.y + 50.0, 12.5, 450.0, 0.68);
    let (kw, kh, gap) = (((r.w - 60.0) / 12.6 - 6.0).min(54.0), 38.0, 6.0);
    let mut key = |ui: &mut Ui, ch: char, r: Rect| {
        let (a, [x, y, z, _]) = tone(ui, ch);
        if a > 0.3 {
            ui.glow(L::Ink, r, 10.0, 9.0, [x, y, z, 0.22 * a]);
        }
        ui.shade(L::Ink, r, 10.0, [x, y, z, (a + 0.03).min(1.0)], [x, y, z, a]);
        let edge = ui.ink(0.10);
        ui.line(L::Ink, r, 10.0, 1.0, edge);
        if ch != ' ' {
            // The letter turns to the other colour once its key is bright.
            let m = if x == y { ((a - 0.46) * 60.0).clamp(0.0, 1.0) } else { 0.0 };
            let (i, p) = (ui.ink(0.9), ui.paper(1.0));
            let col = std::array::from_fn(|k| i[k] * (1.0 - m) + p[k] * m);
            ui.center(L::Ink, &ch.to_uppercase().to_string(), r.x + r.w / 2.0, r.y + r.h / 2.0 + 5.2, 14.5, 560.0, col);
        }
    };
    for (j, row) in rows.iter().enumerate() {
        let n = row.chars().count() as f32;
        let x = r.x + r.w / 2.0 - (n * kw + (n - 1.0) * gap) / 2.0;
        for (i, ch) in row.chars().enumerate() {
            key(ui, ch, rect(x + i as f32 * (kw + gap), r.y + 66.0 + j as f32 * (kh + gap), kw, kh));
        }
    }
    key(ui, ' ', rect(r.x + r.w / 2.0 - 150.0, r.y + 66.0 + 3.0 * (kh + gap), 300.0, 34.0));
    c.y += r.h + space();
}

/// Why the help keeps silent in the program that was in front last; None when it works there.
fn silent(set: &Settings) -> Option<String> {
    if set.paused {
        let off = tr("Автоисправление выключено", "Autocorrect is off");
        return Some(match set.hotkey {
            Some(c) => format!("{off}: {}", c.name()),
            None => off.to_string(),
        });
    }
    let (name, why) = lock(&shared().front).clone();
    let what = match why {
        Why::Working => return None,
        Why::Passwords => tr("менеджер паролей, программа молчит", "a password manager, silent"),
        Why::Off => tr("выключено для этой программы", "switched off for this program"),
        Why::OffByDefault => tr("код или терминал: сначала выключено", "code or a terminal: off at first"),
        Why::GameSound => tr("игра: только звук клавиш", "a game: key sounds only"),
        Why::GameOff => tr("игра: выключено", "a game: off"),
        Why::GameChat => tr("игра: исправляется только открытый чат", "a game: only the open chat is corrected"),
        Why::FullScreen => tr("выключено на полном экране", "off in full screen"),
        Why::Admin => tr("запущена от администратора: Windows прячет клавиши", "runs as administrator: Windows hides its keys"),
    };
    Some(format!("{}: {what}", pretty(&name)))
}

/// Fixes per day for two weeks: one series, so one ink and no legend. True when the person asks
/// for the picture of their counts.
fn chart(ui: &mut Ui, c: &mut Col, days: &[u32], any: bool, copied: bool) -> bool {
    let (a, shift) = c.arrive();
    ui.alpha = a;
    let r = rect(c.x, c.y + shift, c.w, 210.0);
    ui.pane(r, 26.0);
    ui.text(L::Ink, tr("Исправлений в день", "Fixes per day"), r.x + 20.0, r.y + 30.0, 14.5, 600.0, 1.0);
    let mut share = false;
    if any {
        let label = if copied { tr("Картинка скопирована", "Picture copied") } else { tr("Поделиться", "Share") };
        let w = ui.button_width(label);
        let at = rect(r.right() - 18.0 - w, r.y + 10.0, w, 34.0);
        find::mark(tr("Поделиться", "Share"), at);
        share = ui.button(id("share counts"), at.x, at.y + at.h / 2.0, label, false);
    }
    let top = days.iter().copied().max().unwrap_or(0);
    if top == 0 {
        ui.text(
            L::Ink,
            tr("Столбики появятся после первых исправлений", "Bars appear after the first fixes"),
            r.x + 20.0,
            r.y + 50.0,
            12.5,
            450.0,
            0.68,
        );
    }
    // A round number above the highest day.
    let nice = |v: u32| {
        let p = 10u32.pow(v.max(1).ilog10());
        [1, 2, 4, 6, 8, 10].into_iter().map(|m| m * p).find(|n| *n >= v).unwrap_or(v)
    };
    let max = nice(top.max(4));
    let (x0, x1) = (r.x + 60.0, r.right() - 20.0);
    let (y0, y1) = (r.y + 72.0, r.bottom() - 34.0);
    for (v, y) in [(max, y0), (max / 2, (y0 + y1) / 2.0), (0, y1)] {
        let col = ui.ink(if v == 0 { 0.26 } else { 0.10 });
        ui.fill(L::Ink, rect(x0, y - 0.5, x1 - x0, 1.0), 0.0, col);
        let t = number(v);
        let w = ui.width(&t, 11.5, 450.0);
        ui.text(L::Ink, &t, x0 - 10.0 - w, y + 4.0, 11.5, 450.0, 0.66);
    }
    let band = (x1 - x0) / days.len() as f32;
    let today = store::today();
    let best = days.iter().rposition(|&d| d == top && top > 0);
    for (i, &d) in days.iter().enumerate() {
        let cx = x0 + band * (i as f32 + 0.5);
        let w = (band - 2.0).min(24.0);
        let v = ui.spring_from(id(("day", i)), d as f32 / max as f32, 60.0 - i as f32 * 2.0, 0.0).max(0.0);
        let over = ui.hover(rect(cx - band / 2.0, y0 - 14.0, band, y1 - y0 + 40.0));
        let o = ui.spring(id(("day over", i)), if over { 1.0 } else { 0.0 }, QUICK).clamp(0.0, 1.0);
        let y = y1 - v * (y1 - y0);
        if d > 0 {
            let col = ui.accent(0.82 + 0.18 * o);
            ui.column(cx - w / 2.0, w, y, y1, col);
        }
        if Some(i) == best && !over {
            let col = ui.ink(0.95);
            ui.center(L::Ink, &number(d), cx, y - 7.0, 12.0, 600.0, col);
        }
        let last = i + 1 == days.len();
        let name = if last { tr("сегодня", "today").to_string() } else { date(today - 13 + i as u32) };
        if last || i % 3 == 1 {
            let col = ui.ink(0.66);
            ui.center(L::Ink, &name, cx, r.bottom() - 14.0, 11.5, 450.0, col);
        }
        if over {
            let n = plural(d, ["исправление", "исправления", "исправлений"], ["fix", "fixes"]);
            ui.tip(format!("{} {n}\n{name}", number(d)), cx, y.min(y1 - 4.0));
        }
    }
    c.y += r.h + space();
    share
}

// ----- layout helpers -----

/// A column of cards.
struct Col {
    x: f32,
    y: f32,
    w: f32,
    /// How far the page has come in, and how many pieces it has so far: they arrive one by one.
    k: f32,
    cards: u32,
}
impl Col {
    /// Transparency and shift of the next piece.
    fn arrive(&mut self) -> (f32, f32) {
        let late = self.cards.min(7) as f32 * 0.035;
        self.cards += 1;
        if self.k >= 1.0 {
            return (1.0, (1.0 - self.k) * 30.0);
        }
        let k = ((self.k - late) / (1.0 - late)).clamp(0.0, 1.0);
        (k, (1.0 - k) * 38.0)
    }
}

fn title(ui: &mut Ui, c: &mut Col, name: &str, about: &str) {
    (ui.alpha, _) = c.arrive();
    if ui.halo > 0.0 {
        // The title lies on the background itself: a bright one gets a soft shade under it.
        let w = ui.width(name, 30.0, 660.0);
        let shade = ui.paper(ui.halo);
        ui.glow(L::Pane, rect(c.x - 8.0, c.y - 4.0, w + 24.0, 38.0), 19.0, 22.0, shade);
    }
    ui.text(L::Ink, name, c.x + 4.0, c.y + 24.0, 30.0, 660.0, 1.0);
    c.y += 40.0;
    if !about.is_empty() {
        ui.text(L::Ink, about, c.x + 5.0, c.y + 10.0, 14.0, 450.0, 0.75);
        c.y += 22.0;
    }
    c.y += 12.0;
}

/// A glass sheet with rows; its height is known only at the end, which is fine because sheets are
/// drawn in their own layer.
struct Card {
    x: f32,
    top: f32,
    y: f32,
    w: f32,
    rows: u32,
    shift: f32,
    /// An icon for the next row, and the room it takes on its left.
    icon: Option<Lead>,
}

/// What stands before the name of a row: its cell in the strip of icons, or the first letter.
#[derive(Clone, Copy)]
enum Lead {
    Icon(usize),
    Letter(char),
}
const LEAD: f32 = 42.0;
impl Card {
    fn new(ui: &mut Ui, c: &mut Col) -> Card {
        let (a, shift) = c.arrive();
        ui.alpha = a;
        Card { x: c.x, top: c.y + shift, y: c.y + shift + 6.0, w: c.w, rows: 0, shift, icon: None }
    }
    /// Name and explanation on the left; returns the place for a control on the right.
    fn row(&mut self, ui: &mut Ui, name: &str, about: &str, control: f32) -> Rect {
        let lead = self.icon.take();
        let inset = if lead.is_some() { LEAD } else { 0.0 };
        let width = self.w - 36.0 - inset - if control > 0.0 { control + 16.0 } else { 0.0 };
        let y = self.y;
        let lines = if about.is_empty() { vec![] } else { ui.wrap(about, width, 12.8, 450.0) };
        // Larger letters take more room, and rows may be asked to be higher or lower.
        let (pad, more, step) = ((ui.skin.rows - 1.0) * 24.0, ui.skin.text - 1.0, 18.0 * ui.skin.text);
        let h = pad * 2.0 + if about.is_empty() { 52.0 + more * 14.0 } else { lines.len() as f32 * step + 40.0 + more * 20.0 };
        // The row under the mouse lights up a little.
        let here = rect(self.x + 6.0, y, self.w - 12.0, h);
        let o = ui.spring(id(("row", name)), if control > 0.0 && ui.hover(here) { 1.0 } else { 0.0 }, SOFT);
        if o > 0.01 {
            let c = ui.ink(0.05 * o.clamp(0.0, 1.0));
            ui.fill(L::Ink, here, 18.0, c);
        }
        if self.rows > 0 {
            let c = ui.ink(0.09);
            ui.fill(L::Ink, rect(self.x + 18.0, y - 0.5, self.w - 36.0, 1.0), 0.0, c);
        }
        self.rows += 1;
        let base = y + pad + if about.is_empty() { 31.0 + more * 7.0 } else { 26.0 + more * 5.0 };
        ui.text(L::Ink, name, self.x + 18.0 + inset, base, 14.5, 560.0, 1.0);
        for (i, line) in lines.iter().enumerate() {
            ui.text(L::Ink, line, self.x + 18.0 + inset, y + pad + 46.0 + more * 18.0 + i as f32 * step, 12.8, 450.0, 0.72);
        }
        if let Some(lead) = lead {
            let at = rect(self.x + 18.0, y + (h - 30.0) / 2.0, 30.0, 30.0);
            match lead {
                Lead::Icon(cell) => ui.icon_cell(L::Ink, at, cell),
                Lead::Letter(c) => {
                    let col = ui.ink(0.10);
                    ui.fill(L::Ink, at, 9.0, col);
                    let s = c.to_string();
                    let (col, wide) = (ui.ink(0.85), ui.width(&s, 15.0, 600.0));
                    ui.text_c(L::Ink, &s, at.x + (30.0 - wide) / 2.0, at.y + 20.5, 15.0, 600.0, col);
                }
            }
        }
        self.y += h;
        find::mark(name, rect(self.x + 18.0, y, self.w - 36.0, h));
        rect(self.x + 18.0, y, self.w - 36.0, h)
    }
    fn toggle(&mut self, ui: &mut Ui, name: &str, about: &str, on: &mut bool) -> bool {
        let r = self.row(ui, name, about, 60.0);
        ui.toggle(id(("toggle", name)), r.right() - 46.0, r.y + r.h / 2.0, on)
    }
    /// Switches side by side, two in a row when there is room.
    fn pairs(&mut self, ui: &mut Ui, items: &mut [(&str, &str, &mut bool)]) {
        let many = if self.w > 620.0 { 2 } else { 1 };
        let w = (self.w - 36.0) / many as f32;
        for row in items.chunks_mut(many) {
            if self.rows > 0 {
                let c = ui.ink(0.09);
                ui.fill(L::Ink, rect(self.x + 18.0, self.y - 0.5, self.w - 36.0, 1.0), 0.0, c);
            }
            self.rows += 1;
            let texts: Vec<Vec<String>> = row.iter().map(|x| ui.wrap(x.1, w - 84.0, 12.5, 450.0)).collect();
            let (pad, more, step) = ((ui.skin.rows - 1.0) * 24.0, ui.skin.text - 1.0, 17.0 * ui.skin.text);
            let h = pad * 2.0 + 38.0 + more * 20.0 + step * texts.iter().map(Vec::len).max().unwrap_or(1) as f32;
            for (i, ((name, _, on), lines)) in row.iter_mut().zip(texts).enumerate() {
                let x = self.x + 18.0 + i as f32 * w;
                ui.text(L::Ink, name, x, self.y + pad + 25.0 + more * 5.0, 14.2, 560.0, 1.0);
                for (j, line) in lines.iter().enumerate() {
                    ui.text(L::Ink, line, x, self.y + pad + 43.0 + more * 18.0 + j as f32 * step, 12.5, 450.0, 0.70);
                }
                let edge = if i + 1 == many { 46.0 } else { 70.0 };
                find::mark(name, rect(x, self.y, if i + 1 == many { w } else { w - 18.0 }, h));
                ui.toggle(id(("toggle", *name)), x + w - edge, self.y + h / 2.0, on);
            }
            self.y += h;
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn choice<T: PartialEq + Copy>(
        &mut self,
        ui: &mut Ui,
        name: &str,
        about: &str,
        names: &[&str],
        values: &[T],
        now: &mut T,
    ) {
        let w = ui.choice_width(names);
        let r = self.row(ui, name, about, w);
        // A value between the choices, from a file for one: none of them is lit.
        let mut i = values.iter().position(|v| v == now).unwrap_or(usize::MAX);
        if ui.choice(
            id(("choice", values.len(), self.rows, self.top as i32 > 0, name)),
            r.right() - w,
            r.y + r.h / 2.0,
            names,
            &mut i,
        ) {
            *now = values[i];
        }
    }
    fn end(self, ui: &mut Ui, c: &mut Col) {
        ui.pane(rect(self.x, self.top, self.w, self.y - self.top + 6.0), 24.0);
        c.y = self.y - self.shift + 6.0 + space();
    }
}

/// A sheet that unfolds under its heading. One is open at a time.
#[allow(clippy::too_many_arguments)]
fn section(
    ui: &mut Ui,
    c: &mut Col,
    f: &mut Folds,
    key: &'static str,
    icon: char,
    name: &str,
    about: &str,
    body: impl FnOnce(&mut Ui, &mut Card),
) {
    let mut k = Card::new(ui, c);
    let head = rect(k.x + 6.0, k.y, k.w - 12.0, 54.0);
    let (_, click) = ui.press(id(("section", key)), head);
    if click {
        f.open = if f.open == Some(key) { None } else { Some(key) };
    }
    let open = f.open == Some(key);
    find::mark(name, head);
    let o = ui.spring(id(("section over", key)), if ui.hover(head) { 1.0 } else { 0.0 }, SOFT).clamp(0.0, 1.0);
    let t = ui.spring(id(("section open", key)), if open { 1.0 } else { 0.0 }, SOFT).clamp(0.0, 1.0);
    let col = ui.ink(0.06 * o);
    ui.fill(L::Ink, head, 18.0, col);
    let col = ui.ink(0.10);
    ui.fill(L::Ink, rect(k.x + 18.0, k.y + 8.0, 38.0, 38.0), 12.0, col);
    let col = ui.ink(0.95);
    ui.icon(L::Ink, icon, k.x + 37.0, k.y + 27.0, 17.0, col);
    ui.text(L::Ink, name, k.x + 70.0, k.y + 24.0, 14.5, 600.0, 1.0);
    ui.text(L::Ink, about, k.x + 70.0, k.y + 42.0, 12.5, 450.0, 0.68);
    let col = ui.ink(0.5 + 0.5 * o);
    ui.icon(L::Ink, if open { '\u{E70E}' } else { '\u{E70D}' }, k.x + k.w - 34.0, k.y + 27.0, 12.0, col);
    k.y += 54.0;
    if t > 0.004 {
        let (top, clip, alpha) = (k.y, ui.clip, ui.alpha);
        let tall = f.tall.get(key).copied().unwrap_or(0.0);
        ui.clip.h = (top + tall * t).min(clip.bottom()) - clip.y;
        ui.alpha *= t;
        k.rows = 1;
        body(ui, &mut k);
        let now = k.y - top;
        if f.tall.insert(key, now) != Some(now) {
            ui.moving = true;
        }
        (ui.clip, ui.alpha) = (clip, alpha);
        k.y = top + now * t;
    }
    k.end(ui, c);
}

/// The largest size up to `size` at which the text fits.
fn fit(ui: &mut Ui, s: &str, width: f32, size: f32) -> f32 {
    size * (width / ui.width(s, size, 450.0)).clamp(0.66, 1.0)
}

/// The way to the author's channel: a paper plane that takes off a little under the mouse.
fn telegram(ui: &mut Ui, r: Rect) -> bool {
    let key = id(("telegram", ui.lifted));
    let click = side_button(ui, key, r, '\u{E724}', tr("Telegram-канал", "Telegram channel"));
    if ui.hover(r) {
        ui.tip("t.me/AxelTech9".into(), r.x + r.w / 2.0, r.y);
    }
    click
}

/// A wide button of glass with an icon, as at the bottom of the side panel.
fn side_button(ui: &mut Ui, key: u64, r: Rect, icon: char, label: &str) -> bool {
    let (held, click) = ui.press(key, r);
    let o = ui.spring(key, if ui.hover(r) { 1.0 } else { 0.0 }, SOFT);
    let p = ui.spring(key ^ 2, if held { 1.0 } else { 0.0 }, QUICK);
    let (gx, gy) = (1.5 * o + 2.5 * p, 1.5 * o - 2.0 * p);
    let b = rect(r.x - gx, r.y - gy, r.w + gx * 2.0, r.h + gy * 2.0);
    // The same glass as every other button: one look, and one set of settings changes them all.
    ui.drop_held(L::Lens, b, 1.0, p);
    let c = ui.ink(0.75 + 0.25 * o.clamp(0.0, 1.0));
    ui.icon(L::Top, icon, r.x + 24.0 + 3.0 * o, r.y + r.h / 2.0 - 1.5 * o, 16.0, c);
    let y = r.y + r.h / 2.0 + 4.8;
    ui.text_c(L::Top, label, r.x + 44.0, y, 14.0, 560.0, c);
    click
}

fn window_buttons(ui: &mut Ui) -> Act {
    let mut act = Act::None;
    let size = if crate::window::is_large() { '\u{E923}' } else { '\u{E922}' };
    let buttons = [('\u{E8BB}', Act::Close), (size, Act::Resize), ('\u{E921}', Act::Minimize)];
    if ui.halo > 0.0 {
        // On a bright picture the signs need something to stand on, as the titles do.
        let shade = ui.paper(ui.halo);
        ui.glow(L::Pane, rect(ui.w - 134.0, 8.0, 126.0, 28.0), 14.0, 13.0, shade);
    }
    for (i, (icon, a)) in buttons.into_iter().enumerate() {
        let r = rect(ui.w - 46.0 - i as f32 * 44.0, 6.0, 38.0, 32.0);
        let key = id(("window", i));
        let (_, click) = ui.press(key, r);
        let o = ui.spring(key, if ui.hover(r) { 1.0 } else { 0.0 }, QUICK).clamp(0.0, 1.0);
        if o > 0.01 {
            ui.alpha = o;
            ui.drop(L::Lens, r, 0.8);
            ui.alpha = 1.0;
        }
        let c = ui.ink(0.65 + 0.35 * o);
        ui.icon(L::Top, icon, r.x + r.w / 2.0, r.y + r.h / 2.0, 10.0, c);
        if click {
            act = a;
        }
    }
    act
}

/// The key cap from the program's icon.
fn logo(ui: &mut Ui, r: Rect) {
    let k = r.w / 34.0;
    let (a, b) = (ui.ink(1.0), ui.ink(0.82));
    ui.shade(L::Ink, r, 10.0 * k, a, b);
    let c = ui.paper(1.0);
    ui.center(L::Ink, "A", r.x + r.w / 2.0, r.y + r.h / 2.0 + 6.4 * k, 20.0 * k, 700.0, c);
    let c = ui.paper(0.9);
    ui.fill(L::Ink, rect(r.x + 10.0 * k, r.bottom() - 6.4 * k, 14.0 * k, 1.8 * k), 0.9 * k, c);
}

fn spinner(ui: &mut Ui, cx: f32, cy: f32) {
    ui.moving |= !ui.eco;
    for i in 0..8 {
        let t = i as f32 / 8.0;
        let a = t * std::f32::consts::TAU + if ui.eco { 0.0 } else { ui.time * 4.0 };
        let c = ui.ink(0.15 + 0.8 * t);
        ui.fill(L::Ink, rect(cx + a.cos() * 10.0 - 2.0, cy + a.sin() * 10.0 - 2.0, 4.0, 4.0), 2.0, c);
    }
}

// ----- words -----

/// 12345 -> `12 345`
fn number(v: u32) -> String {
    let s = v.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 && s.len() > 4 {
            out.push('\u{a0}');
        }
        out.push(c);
    }
    out
}

fn plural(n: u32, ru: [&'static str; 3], en: [&'static str; 2]) -> &'static str {
    if !crate::is_ru() {
        return en[(n != 1) as usize];
    }
    match (n % 10, n % 100) {
        (1, x) if x != 11 => ru[0],
        (2..=4, x) if !(12..=14).contains(&x) => ru[1],
        _ => ru[2],
    }
}

/// `telegram` -> `Telegram`
fn pretty(n: &str) -> String {
    let mut c = n.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// Day and month from days since 1970.
fn date(days: u32) -> String {
    let z = days as i64 + 719468;
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if crate::is_ru() { format!("{d:02}.{m:02}") } else { format!("{m}/{d}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn words_and_dates() {
        assert_eq!(number(12345), "12\u{a0}345");
        assert_eq!(number(999), "999");
        crate::set_lang(UiLang::Ru);
        assert_eq!(plural(21, ["а", "б", "в"], ["", ""]), "а");
        assert_eq!(plural(12, ["а", "б", "в"], ["", ""]), "в");
        assert_eq!(plural(3, ["а", "б", "в"], ["", ""]), "б");
        assert_eq!(date(0), "01.01");
        assert_eq!(date(20805), "18.12");
    }
}
