use engine::{Lists, Options};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Mutex;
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
fn yes() -> bool {
    true
}
pub fn today() -> u32 {
    (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()/86400) as u32
}
static DRILL: Mutex<Option<Drill>> = Mutex::new(None);
static CHANGES: Mutex<Vec<u8>> = Mutex::new(Vec::new());
pub fn init_drill(data:&[u8])->std::io::Result<()> {
    *crate::lock(&DRILL)=Some(serde_json::from_slice(data)?);
    Ok(())
}
pub fn load_drill()->Drill { crate::lock(&DRILL).clone().unwrap_or_default() }
pub fn save_drill(d:&Drill) {
    if let Ok(bytes)=serde_json::to_vec(d) && bytes.len()<=16<<20 {
        *crate::lock(&DRILL)=Some(d.clone());
        *crate::lock(&CHANGES)=bytes;
    }
}
pub fn take_drill()->Vec<u8> { std::mem::take(&mut *crate::lock(&CHANGES)) }
