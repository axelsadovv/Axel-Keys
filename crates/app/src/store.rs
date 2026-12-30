//! Settings, statistics and everything learned. Personal data is encrypted for this Windows account.
use engine::{Lists, Options, Personal};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Theme {
    Dark,
    Light,
    System,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum UiLang {
    Auto,
    Ru,
    En,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Effect {
    /// Effects that are gone become this one.
    #[serde(
        alias = "Glint",
        alias = "GlintOld",
        alias = "Underline",
        alias = "Drop",
        alias = "Spirit",
        alias = "Wave",
        alias = "Sparks"
    )]
    Aurora,
    Flourish,
    Watercolor,
    Echo,
    Off,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum AcceptKey {
    Tab,
    Right,
    RightAlt,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum UndoKey {
    DoubleShift,
    CtrlAltZ,
    CtrlAltBackspace,
    Off,
}

/// What the program does in a game.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum GameMode {
    /// Nothing: the keyboard is not watched.
    Off,
    /// Keys sound, nothing is read or changed.
    #[default]
    Sound,
    /// Keys sound, and words are corrected while the chat of the game is open.
    Chat,
}

/// A single key that switches the layout when tapped on its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum LayoutKey {
    #[default]
    Off,
    LeftCtrl,
    RightCtrl,
}

/// What the second space in a row does.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Spaces {
    Keep,
    One,
    /// As on a phone: a full stop.
    Stop,
}

/// Raise when the first-run questions change enough to be asked again.
pub const WELCOME: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub options: Options,
    /// Own words, unwanted words, abbreviations.
    pub lists: Lists,
    pub spaces: Spaces,
    /// Work in ordinary programs on the whole screen too.
    pub full_screen: bool,
    /// The version of the first-run questions already answered or closed.
    pub welcomed: u32,
    /// The newest version whose "What's new?" has been opened.
    pub news_seen: String,
    pub suggest: bool,
    pub accept: AcceptKey,
    pub undo: UndoKey,
    /// Off since 1.5: erasing the space after a word must not bring the slip back.
    pub undo_on_backspace: bool,
    pub fix_on_enter: bool,
    pub confirm_fixes: bool,
    pub learn: bool,
    pub tune: bool,
    pub theme: Theme,
    pub lang: UiLang,
    pub eco: bool,
    /// Cancellation epoch for suggestion training, never persisted with user preferences.
    #[serde(skip)]
    training_revision: u64,
    pub effect: Effect,
    /// 0.5 = slow, 4 = almost instant
    pub effect_speed: f32,
    pub effect_bright: f32,
    pub effect_size: f32,
    /// Colour of the effect in degrees, how full it is, and how far it changes along the trace.
    pub effect_hue: f32,
    pub effect_sat: f32,
    pub effect_shift: f32,
    pub effect_trail: f32,
    pub effect_density: f32,
    pub effect_glow: f32,
    /// Milliseconds without a key press before a suggestion appears.
    pub suggest_delay: f32,
    pub sound: bool,
    /// The sound of every key: on, which set, how loud and how high.
    pub keys_on: bool,
    pub keys_set: u8,
    /// The file the person made their own set of.
    pub keys_own: String,
    /// It is played exactly as it is in the file.
    pub keys_raw: bool,
    pub keys_volume: f32,
    pub keys_tone: f32,
    /// How much of a press is heard, and how much presses differ from each other: 0 to 1.
    pub keys_length: f32,
    pub keys_vary: f32,
    /// Space, Enter and other large keys sound lower.
    pub keys_large: bool,
    /// The person's own choice per program; everything else follows the defaults.
    pub apps: BTreeMap<String, bool>,
    /// Games where only the keys sound, with no corrections: a typing game, for one.
    pub game_sound: Vec<String>,
    pub paused: bool,
    /// The combination that switches `paused`; none if the person wants none.
    pub hotkey: Option<crate::hotkey::Chord>,
    pub drill: DrillSet,
    /// Own colours: highlights and text. None is black and white.
    pub accent: Option<[u8; 3]>,
    pub tint: Option<[u8; 3]>,
    /// The picture behind the window: empty for the moving silk, `builtin:N`, or `own` for a copy
    /// of the person's picture next to the settings.
    pub background: String,
    pub bg_dim: f32,
    pub bg_blur: f32,
    /// Own colours of the background: the base and the silk on it. None is black and white.
    pub bg_base: Option<[u8; 3]>,
    pub bg_silk: Option<[u8; 3]>,
    /// Between full graphics and economy: less blur, fewer frames of the background.
    pub graphics_mid: bool,
    /// Glass, shapes, movement.
    pub skin: crate::skin::Skin,
    /// Looks of the person's own.
    #[serde(deserialize_with = "crate::views::kept")]
    pub views: Vec<crate::views::View>,
    /// On a slow computer the program makes its own window lighter by itself.
    pub auto_light: bool,
    /// Trainer results do not count when the program's clock falls behind the clock of Windows.
    pub clock_check: bool,
    /// What happens in a game the person has not decided about.
    pub games: GameMode,
    /// The person's choice for single games.
    pub game_modes: BTreeMap<String, GameMode>,
    /// Suggestions and correction effects are drawn over games too.
    pub game_overlay: bool,
    /// The combination that turns the last word or the selection into capitals and back.
    pub caps_hotkey: Option<crate::hotkey::Chord>,
    pub layout_key: LayoutKey,
    /// The island of Atoll is told that something was corrected: a number, never the text.
    pub atoll: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Settings {
            options: Options::default(),
            lists: Lists::default(),
            spaces: Spaces::One,
            full_screen: true,
            welcomed: 0,
            news_seen: String::new(),
            suggest: true,
            accept: AcceptKey::Tab,
            undo: UndoKey::DoubleShift,
            undo_on_backspace: false,
            fix_on_enter: true,
            confirm_fixes: false,
            learn: true,
            tune: true,
            theme: Theme::Dark,
            lang: UiLang::Auto,
            eco: false,
            training_revision: 0,
            effect: Effect::Aurora,
            effect_speed: 1.5,
            effect_bright: 0.8,
            effect_size: 1.0,
            effect_hue: 210.0,
            effect_sat: 0.0,
            effect_shift: 0.0,
            effect_trail: 1.0,
            effect_density: 1.0,
            effect_glow: 1.0,
            suggest_delay: 30.0,
            sound: false,
            keys_on: false,
            keys_set: 0,
            keys_own: String::new(),
            keys_raw: false,
            keys_volume: 0.6,
            keys_tone: 1.0,
            keys_length: 1.0,
            keys_vary: 0.3,
            keys_large: true,
            apps: BTreeMap::new(),
            game_sound: Vec::new(),
            paused: false,
            hotkey: Some(crate::hotkey::USUAL),
            drill: DrillSet::default(),
            accent: None,
            tint: None,
            background: String::new(),
            bg_dim: 0.45,
            bg_blur: 0.5,
            bg_base: None,
            bg_silk: None,
            graphics_mid: false,
            skin: Default::default(),
            views: Vec::new(),
            auto_light: false,
            clock_check: true,
            games: GameMode::Sound,
            game_modes: BTreeMap::new(),
            game_overlay: false,
            caps_hotkey: None,
            layout_key: LayoutKey::Off,
            atoll: true,
        }
    }
}

impl Settings {
    /// The mode of a game: the person's choice for it, or else what they chose before 1.7.3, or else
    /// the choice for all games.
    pub fn game_mode(&self, name: &str) -> GameMode {
        self.game_modes.get(name).copied().unwrap_or_else(|| match self.apps.get(name) {
            Some(true) => GameMode::Chat,
            Some(false) => GameMode::Off,
            None if self.game_sound.iter().any(|n| n == name) => GameMode::Sound,
            None => self.games,
        })
    }

    /// The window's colours and background as a new copy has them. The person's picture stays kept.
    pub fn usual_colours(&mut self) {
        let new = Settings::default();
        (self.accent, self.tint, self.background) = (new.accent, new.tint, new.background);
        (self.bg_base, self.bg_silk, self.bg_dim, self.bg_blur) = (new.bg_base, new.bg_silk, new.bg_dim, new.bg_blur);
        self.skin.take_back(&new.skin);
    }

    /// Keep either old opt-out when replacing two switches with a single suggestion-tuning option.
    pub fn local_tuning(&self) -> bool {
        self.learn && self.tune
    }

    pub fn training_allowed(&self) -> bool {
        self.local_tuning() && !self.eco && !self.paused
    }

    pub fn training_revision(&self) -> Option<u64> {
        self.training_allowed().then_some(self.training_revision)
    }

    /// Called with the settings write lock held when publishing a replacement.
    pub fn track_training_transition(&mut self, current: &Self) {
        self.training_revision = current.training_revision;
        if self.training_allowed() != current.training_allowed() {
            self.training_revision = self.training_revision.wrapping_add(1);
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct Day {
    pub fixed: u32,
    pub undone: u32,
    pub completed: u32,
    /// Key presses the person did not have to make.
    pub saved: u32,
    pub words: u32,
}
/// Only numbers, no text. Keyed by days since 1970 in local time.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Stats {
    pub days: BTreeMap<u32, Day>,
}
impl Stats {
    pub fn today(&mut self) -> &mut Day {
        self.days.entry(today()).or_default()
    }
    pub fn total(&self) -> Day {
        self.days.values().fold(Day::default(), |a, d| Day {
            fixed: a.fixed + d.fixed,
            undone: a.undone + d.undone,
            completed: a.completed + d.completed,
            saved: a.saved + d.saved,
            words: a.words + d.words,
        })
    }
}

pub fn today() -> u32 {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    // Days since 1970 from a civil date.
    let (y, m, d) = (t.wYear as i64, t.wMonth as i64, t.wDay as i64);
    let y = if m <= 2 { y - 1 } else { y };
    let yoe = y % 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    (y / 400 * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468) as u32
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum DrillMode {
    #[default]
    Time,
    Words,
    Sayings,
    Duel,
    Weak,
    Rain,
    /// Until the first slip.
    Clean,
    /// No text to follow: whatever is typed, until Enter.
    Zen,
    /// A text of the person's own, pasted in.
    Custom,
}

/// What the typing trainer was last set to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DrillSet {
    pub mode: DrillMode,
    pub seconds: u16,
    pub words: u16,
    pub level: u8,
    /// Punctuation in made-up word lists.
    pub signs: bool,
    pub digits: bool,
    /// Capital letters in made-up word lists.
    #[serde(default)]
    pub caps: bool,
    /// Texts from books and pasted texts keep their punctuation and their capitals.
    #[serde(default = "yes")]
    pub text_signs: bool,
    #[serde(default = "yes")]
    pub text_caps: bool,
    pub lang: UiLang,
    /// Corrections of the program work during the test.
    pub help: bool,
    pub shadow: bool,
    pub keys: bool,
    /// Texts: 0 a saying, 1 a passage, 2 a page.
    pub length: u8,
    /// Falling words: 0 slow, 1 usual, 2 fast, and how many may land.
    pub rain_speed: u8,
    pub rain_lives: u8,
    /// Words to choose from: 200, 1 000, 10 000, 25 000 or the whole dictionary.
    pub dict: u8,
    /// A slip: 0 goes on, 1 holds the letter back, 2 holds the space until the word is right.
    pub stop: u8,
    pub no_backspace: bool,
    /// `ё` has to be typed as such. Off: `е` counts for it.
    pub need_yo: bool,
    /// The caret: 0 a line, 1 a block, 2 underlined, 3 none.
    pub caret: u8,
    pub smooth: bool,
    /// Size of the text: 0 small, 1 usual, 2 large.
    pub font: u8,
    pub one_line: bool,
    /// The person's own text for the mode `Custom`.
    pub custom: String,
}
impl Default for DrillSet {
    fn default() -> Self {
        DrillSet {
            mode: DrillMode::Time,
            seconds: 30,
            words: 25,
            level: 0,
            signs: false,
            digits: false,
            caps: false,
            text_signs: true,
            text_caps: true,
            lang: UiLang::Auto,
            help: false,
            shadow: true,
            keys: false,
            length: 1,
            rain_speed: 1,
            rain_lives: 3,
            dict: 1,
            stop: 0,
            no_backspace: false,
            need_yo: false,
            caret: 0,
            smooth: true,
            font: 1,
            one_line: false,
            custom: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Run {
    pub day: u32,
    pub mode: DrillMode,
    pub amount: u16,
    pub level: u8,
    pub ru: bool,
    pub help: bool,
    pub wpm: f32,
    pub accuracy: f32,
    /// Words typed before the first slip, in the mode that counts them.
    #[serde(default)]
    pub words: u32,
    #[serde(default)]
    pub raw: f32,
    #[serde(default)]
    pub consistency: f32,
    #[serde(default)]
    pub seconds: f32,
    /// Which dictionary; 255 for results of versions before 1.6.0.
    #[serde(default = "old_dict")]
    pub dict: u8,
    #[serde(default)]
    pub signs: bool,
    #[serde(default)]
    pub digits: bool,
}
fn old_dict() -> u8 {
    255
}

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize)]
pub struct KeyStat {
    pub hits: u32,
    pub misses: u32,
    /// Time before the right presses altogether.
    pub ms: u64,
}

/// Results of the typing trainer: numbers and single letters, no text.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Drill {
    pub runs: Vec<Run>,
    pub keys: BTreeMap<char, KeyStat>,
    /// Seconds of practice by day.
    pub days: BTreeMap<u32, u32>,
    /// The best score of the game.
    pub rain: u32,
    /// From 1 to 10 000; 0 until there are three results. See `rating.rs`.
    pub rating: f32,
    pub top_rating: f32,
    pub rated: u32,
    pub wins: u32,
    pub losses: u32,
    /// 1: the rating is on the scale up to 10 000 of version 1.6.0.
    pub scale: u32,
}
impl Drill {
    pub fn key(&mut self, c: char, right: bool, ms: u32) {
        let k = self.keys.entry(c).or_default();
        if right {
            k.hits += 1;
            k.ms += ms as u64;
        } else {
            k.misses += 1;
        }
        // Old habits fade, so that a letter that was learned leaves the list.
        if k.hits + k.misses > 400 {
            *k = KeyStat { hits: k.hits / 2, misses: k.misses / 2, ms: k.ms / 2 };
        }
    }
    /// Days of practice in a row up to today; today itself may still be ahead.
    pub fn streak(&self, today: u32) -> u32 {
        let from = if self.days.contains_key(&today) { today } else { today - 1 };
        (0..).take_while(|i| self.days.contains_key(&from.saturating_sub(*i))).count() as u32
    }
}
const DRILL: &str = "drill.json";
pub fn load_drill() -> Drill {
    let file = dir().join(DRILL);
    let Some(b) = read_capped(&file, TEXT_MOST) else {
        // Far too large to be ours: kept aside like any unreadable file.
        if std::fs::metadata(&file).is_ok_and(|m| m.len() > TEXT_MOST) {
            let _ = std::fs::rename(&file, file.with_extension("bad"));
        }
        return Drill::default();
    };
    serde_json::from_slice(&b).unwrap_or_else(|_| {
        // Unreadable: the next save would write over it, so the file is kept aside first.
        let _ = std::fs::copy(&file, file.with_extension("bad"));
        Drill::default()
    })
}
pub fn save_drill(d: &Drill) {
    if let Ok(b) = serde_json::to_vec(d) {
        write(DRILL, &b);
    }
}

/// Phrases waiting for the next training session.
#[derive(Default, Serialize, Deserialize)]
pub struct Pending {
    pub phrases: Vec<String>,
}

pub fn dir() -> PathBuf {
    let base = std::env::var_os("AXELKEYS_DATA").map(PathBuf::from);
    base.unwrap_or_else(|| PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Axel Keys"))
}

/// Far above anything written here; the learned data is some megabytes at most.
const TEXT_MOST: u64 = 16 << 20;
const SECRET_MOST: u64 = 64 << 20;

/// A file of ours, unless it has grown past `most`: a damaged or foreign file must not take all
/// the memory.
pub(crate) fn read_capped(path: &Path, most: u64) -> Option<Vec<u8>> {
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > most {
        return None;
    }
    let mut v = vec![];
    std::io::Read::read_to_end(&mut std::io::Read::take(file, most), &mut v).ok()?;
    Some(v)
}

/// Windows reports a crash with a picture of the process memory: leave the heap, where the typed
/// text lives, out of it.
pub fn keep_heap_out_of_crash_reports() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn WerSetFlags(flags: u32) -> i32;
    }
    const NOHEAP: u32 = 1;
    unsafe { WerSetFlags(NOHEAP) };
}

pub(crate) fn write(name: &str, data: &[u8]) {
    let d = dir();
    let _ = std::fs::create_dir_all(&d);
    let tmp = d.join(format!("{name}.new"));
    // Never leave a half-written file behind.
    if std::fs::write(&tmp, data).and_then(|()| std::fs::rename(&tmp, d.join(name))).is_err() {
        // Nor a stray copy of what was to be written.
        let _ = std::fs::remove_file(&tmp);
    }
}

pub fn load_settings() -> Settings {
    read_capped(&dir().join("settings.json"), TEXT_MOST).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}
pub fn save_settings(s: &Settings) {
    if let Ok(b) = serde_json::to_vec_pretty(s) {
        write("settings.json", &b);
    }
}
pub fn load_stats() -> Stats {
    read_capped(&dir().join("stats.json"), TEXT_MOST).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}
pub fn save_stats(s: &Stats) {
    if let Ok(b) = serde_json::to_vec(s) {
        write("stats.json", &b);
    }
}

/// Programs seen in front, newest first, so that the list in the settings survives a restart: their
/// names, what kind they are and where the file is, for its icon.
const PROGRAMS: &str = "programs.json";
pub fn load_programs() -> Vec<(String, crate::apps::Class)> {
    let rows: Vec<Vec<serde_json::Value>> = read_capped(&dir().join(PROGRAMS), TEXT_MOST).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    rows.into_iter()
        .filter_map(|row| {
            let name = row.first()?.as_str()?.to_string();
            let class = serde_json::from_value(row.get(1)?.clone()).ok()?;
            if let Some(path) = row.get(2).and_then(|p| p.as_str()) {
                crate::icons::note(&name, path);
            }
            Some((name, class))
        })
        .collect()
}
pub fn save_programs(v: &[(String, crate::apps::Class)]) {
    let rows: Vec<serde_json::Value> = v
        .iter()
        .map(|(name, class)| match crate::icons::path(name) {
            Some(path) => serde_json::json!([name, class, path]),
            None => serde_json::json!([name, class]),
        })
        .collect();
    if let Ok(b) = serde_json::to_vec(&rows) {
        write(PROGRAMS, &b);
    }
}

// Keep the old application's stamp untouched: changing it can make a rollback wipe its layer.
const MODEL_STAMP: &str = "context-model-v2.txt";
const CONTEXT: &str = "context-v2.bin";
const PENDING: &str = "context-phrases-v2.bin";
/// Slips learned in the typing trainer. A file of its own: the layout of `ContextProfile` cannot
/// grow without losing the profile of 1.5.x.
const SLIPS: &str = "context-slips-v1.bin";
const LEGACY_PERSONAL_FILES: [&str; 3] = ["personal.bin", "habits.bin", "phrases.bin"];

/// Only suggestion tuning is saved. The old maps and training data are intentionally not migrated:
/// a user's old accidental corrections must not regain their former effect. Old files are left
/// untouched unless the user explicitly asks to forget everything.
#[derive(Default, Serialize, Deserialize)]
struct ContextProfile {
    tuned: Option<engine::personal::Tuned>,
    tuned_on: u32,
    sessions: Vec<(f32, f32, bool)>,
}

pub fn load_personal() -> Personal {
    let ContextProfile { tuned, tuned_on, sessions } = load_secret(CONTEXT).unwrap_or_default();
    let mut habits = engine::Habits { sessions, ..Default::default() };
    habits.slips = load_secret(SLIPS).unwrap_or_default();
    Personal { tuned, tuned_on, habits, ..Default::default() }
}
pub fn save_personal(p: &Personal) {
    save_secret(CONTEXT, &ContextProfile {
        tuned: p.tuned.clone(),
        tuned_on: p.tuned_on,
        sessions: p.habits.sessions.clone(),
    });
    if !p.habits.slips.is_empty() {
        save_secret(SLIPS, &p.habits.slips);
    }
}
/// A short fingerprint of the weights; reading all of them would pull the whole model into memory.
fn model_stamp(data: &'static [u8]) -> String {
    let part = engine::pack::Pack::open(data).map_or(&data[..0], |p| p.raw(engine::pack::Sec::Dense));
    let h = part.iter().take(4096).fold(0xcbf29ce484222325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    format!("{h:016x}")
}
/// Whether the personal data was last used with another network.
pub fn new_model(data: &'static [u8]) -> bool {
    std::fs::read_to_string(dir().join(MODEL_STAMP)).ok().as_deref() != Some(&model_stamp(data))
}
pub fn remember_model(data: &'static [u8]) {
    write(MODEL_STAMP, model_stamp(data).as_bytes());
}
pub fn load_pending() -> Pending {
    load_secret(PENDING).unwrap_or_default()
}
pub fn save_pending(p: &Pending) {
    if p.phrases.is_empty() {
        remove(PENDING);
    } else {
        save_secret(PENDING, p);
    }
}
pub fn forget_everything() {
    for f in [CONTEXT, PENDING, SLIPS].into_iter().chain(LEGACY_PERSONAL_FILES) {
        remove(f);
    }
}

/// A file and the copy a save that was cut short may have left beside it.
fn remove(name: &str) {
    let _ = std::fs::remove_file(dir().join(name));
    let _ = std::fs::remove_file(dir().join(format!("{name}.new")));
}

fn save_secret<T: Serialize>(name: &str, v: &T) {
    if let Some(b) = postcard::to_stdvec(v).ok().and_then(|b| seal(&b)) {
        write(name, &b);
    }
}
fn load_secret<T: DeserializeOwned>(name: &str) -> Option<T> {
    let b = read_capped(&dir().join(name), SECRET_MOST)?;
    postcard::from_bytes(&unseal(&b)?).ok()
}

fn blob(d: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB { cbData: d.len() as u32, pbData: d.as_ptr() as *mut u8 }
}
fn take(b: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    unsafe {
        let v = std::slice::from_raw_parts(b.pbData, b.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(b.pbData as _)));
        v
    }
}

/// Encrypt so that only this Windows account can read it.
fn seal(d: &[u8]) -> Option<Vec<u8>> {
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe { CryptProtectData(&blob(d), None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()? };
    Some(take(out))
}
fn unseal(d: &[u8]) -> Option<Vec<u8>> {
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe { CryptUnprotectData(&blob(d), None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()? };
    Some(take(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn effects_that_are_gone_become_aurora() {
        for old in ["Glint", "GlintOld", "Underline", "Drop", "Spirit", "Wave", "Sparks", "Aurora"] {
            let s: Settings = serde_json::from_str(&format!(r#"{{"effect":"{old}","effect_speed":2.0}}"#)).unwrap();
            assert_eq!((s.effect, s.effect_speed), (Effect::Aurora, 2.0), "{old}");
        }
    }

    #[test]
    fn sealed_text_is_unreadable() {
        let s = "секретная фраза";
        let b = seal(s.as_bytes()).unwrap();
        assert!(!b.windows(s.len()).any(|w| w == s.as_bytes()));
        assert_eq!(unseal(&b).unwrap(), s.as_bytes());
        assert!(unseal(b"broken").is_none());
    }
    #[test]
    fn an_oversized_file_is_not_read() {
        let file = std::env::temp_dir().join(format!("axelkeys-large-{}", std::process::id()));
        std::fs::write(&file, b"12345").unwrap();
        assert_eq!(read_capped(&file, 5).as_deref(), Some(&b"12345"[..]));
        assert_eq!(read_capped(&file, 4), None);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(read_capped(&file, 5), None);
    }

    #[test]
    fn crash_reports_get_no_heap() {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn WerGetFlags(process: isize, flags: *mut u32) -> i32;
        }
        keep_heap_out_of_crash_reports();
        let mut flags = 0;
        // -1: this process.
        assert_eq!(unsafe { WerGetFlags(-1, &mut flags) }, 0);
        assert_eq!(flags & 1, 1);
    }

    #[test]
    fn streak() {
        let mut d = Drill::default();
        assert_eq!(d.streak(100), 0);
        d.days.extend([(97, 5), (98, 5), (99, 5)]);
        assert_eq!((d.streak(100), d.streak(99), d.streak(101)), (3, 3, 0));
    }

    #[test]
    fn old_results_still_load() {
        // A drill.json of 1.5.2: no scale, no dictionary of the run.
        let d: Drill = serde_json::from_str(r#"{"runs":[{"day":1,"mode":"Words","amount":10,"level":0,"ru":true,"help":false,"wpm":65.8,"accuracy":86.2}],"rating":2815.0,"top_rating":2815.0,"rated":12}"#).unwrap();
        assert_eq!((d.scale, d.runs[0].dict, d.runs[0].raw), (0, 255, 0.0));
    }

    #[test]
    fn old_settings_still_load() {
        let s: Settings = serde_json::from_str(r#"{"sound":true,"options":{"boldness":0.5}}"#).unwrap();
        assert!(s.sound && s.suggest && s.options.typos && s.options.boldness == 0.5);
        assert!(!s.confirm_fixes && s.options.mixed_layout);
        // Someone who updates is asked the new questions once, and gets no abbreviations unasked.
        assert!(s.welcomed < WELCOME && s.lists == Lists::default() && !s.options.common_short);
    }

    #[test]
    fn either_old_training_opt_out_still_applies() {
        for json in [r#"{"learn":false,"tune":true}"#, r#"{"learn":true,"tune":false}"#] {
            let settings: Settings = serde_json::from_str(json).unwrap();
            assert!(!settings.local_tuning());
        }
    }

    #[test]
    fn training_revision_rejects_jobs_after_quick_opt_out_and_back_on() {
        let mut current = Settings::default();
        let started = current.training_revision().unwrap();
        let mut next = current.clone();
        next.eco = true;
        next.track_training_transition(&current);
        assert_eq!(next.training_revision(), None);
        current = next;
        let mut next = current.clone();
        next.eco = false;
        next.track_training_transition(&current);
        assert_ne!(next.training_revision(), Some(started));
        let fresh = next.training_revision();
        let mut unrelated = next.clone();
        unrelated.sound = !unrelated.sound;
        unrelated.track_training_transition(&next);
        assert_eq!(unrelated.training_revision(), fresh);
        assert!(!serde_json::to_string(&unrelated).unwrap().contains("training_revision"));
    }

    #[test]
    fn learned_slips_are_kept() {
        // The only test that sets the data folder, and no other one writes there.
        let folder = std::env::temp_dir().join(format!("axelkeys-slips-{}", std::process::id()));
        unsafe { std::env::set_var("AXELKEYS_DATA", &folder) };
        let mut p = Personal::default();
        p.habits.slipped("привет", "првиет");
        save_personal(&p);
        assert_eq!(load_personal().habits.slips, p.habits.slips);
        save_pending(&Pending { phrases: vec!["два слова".into()] });
        // Left by saves that were cut short.
        for f in [PENDING, CONTEXT] {
            std::fs::write(folder.join(format!("{f}.new")), "x").unwrap();
        }
        forget_everything();
        assert!(load_personal().habits.slips.is_empty() && load_pending().phrases.is_empty());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        // A save that cannot take its place leaves no copy behind.
        std::fs::create_dir(folder.join("taken")).unwrap();
        write("taken", b"x");
        assert!(!folder.join("taken.new").exists());
        unsafe { std::env::remove_var("AXELKEYS_DATA") };
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Synthetic profiles created by train/check_install.py only.
    #[test]
    #[ignore = "needs an isolated 1.5.x upgrade fixture"]
    fn upgraded_profile() {
        let version = std::env::var("AXELKEYS_FIXTURE").unwrap();
        assert!(matches!(version.as_str(), "1.5.0" | "1.5.1"));
        let root = dir();
        assert!(root.ends_with(PathBuf::from(&version).join("Roaming").join("Axel Keys")));
        let s = load_settings();
        assert_eq!((s.lang, s.theme, s.welcomed), (UiLang::En, Theme::Light, 1));
        assert!(s.keys_on && s.paused && s.eco && s.keys_set as usize == crate::keysound::SETS);
        assert_eq!(s.options.boldness, 0.6);
        assert_eq!(s.lists.own, ["Североград"]);
        assert_eq!(s.lists.banned, ["проба*"]);
        assert_eq!(s.lists.short, [("пт".into(), "пятница".into())]);
        let drill = load_drill();
        assert_eq!((drill.rating, drill.rain, drill.wins), (1220.0, 37, 2));
        assert_eq!((drill.runs[0].wpm, drill.runs[0].accuracy), (74.0, 0.99));
        assert_eq!(load_stats().total().words, 210);
        assert_eq!(s.keys_raw, version == "1.5.1");
        crate::ownsound::load(s.keys_raw);
        let sound = crate::ownsound::press(0).unwrap();
        assert_eq!(sound.len(), 400);
        if s.keys_raw {
            let (raw, rate) = crate::ownsound::whole().unwrap();
            assert_eq!(rate, 44100);
            assert_eq!(raw, sound);
        } else {
            assert!(crate::ownsound::whole().is_none());
        }
    }

    /// AXELKEYS_DATA=<scratch dir> STEP=make|load|look cargo test -- --ignored model_change
    #[test]
    #[ignore]
    fn model_change() {
        assert!(std::env::var_os("AXELKEYS_DATA").is_some());
        if std::env::var("STEP").unwrap() == "make" {
            let layer = (vec![0.1f32; 16 * 256], vec![0.1f32; 16 * 256], vec![(7u32, 1.0f32)]);
            let mut p = Personal {
                tuned: postcard::from_bytes(&postcard::to_stdvec(&layer).unwrap()).ok(),
                tuned_on: 99,
                ..Default::default()
            };
            p.keep.insert("превед".into(), ());
            p.words.insert("превед".into(), 3);
            p.habits.swaps.insert("туда".into(), ("сюда".into(), 2));
            save_secret(LEGACY_PERSONAL_FILES[0], &p);
            save_secret(LEGACY_PERSONAL_FILES[1], &p.habits);
            save_secret(LEGACY_PERSONAL_FILES[2], &Pending { phrases: vec!["старые данные".into()] });
            write("model.txt", b"legacy-model");

            assert!(load_personal().tuned.is_none());
            assert!(load_pending().phrases.is_empty());
            assert!(p.tuned.is_some());
            save_personal(&p);
            let profile = load_personal();
            assert!(profile.tuned.is_some() && profile.tuned_on == 99);
            assert!(profile.keep.is_empty() && profile.words.is_empty() && profile.habits.swaps.is_empty());
        } else if std::env::var("STEP").unwrap() == "load" {
            let data = crate::model::open().unwrap();
            let e = engine::Engine::open(data).unwrap();
            let p = crate::profile_for_model(data, e.lm.d);
            assert!(p.tuned.is_none() && p.tuned_on == 0);
        } else {
            let p = load_personal();
            assert!(p.tuned.is_none() && p.tuned_on == 0 && p.keep.is_empty());
            assert!(LEGACY_PERSONAL_FILES.iter().all(|f| dir().join(f).is_file()));
            assert_eq!(std::fs::read(dir().join("model.txt")).unwrap(), b"legacy-model");
            assert!(dir().join(MODEL_STAMP).is_file());
        }
    }
}

fn yes() -> bool {
    true
}
