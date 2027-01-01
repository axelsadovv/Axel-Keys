//! The typing trainer, laid out and counted like monkeytype: tests on time, on words, on texts, in
//! zen, on the person's own text, against the author, without slips, on weak letters, and a game of
//! falling words. Only numbers are saved.
use super::*;
use crate::rain::{Gift, Rain};
use crate::rating::{self, Note, RANKS, STEP, Why, strength};
use crate::store::{Drill, DrillMode, DrillSet, KeyStat, Run};
use crate::typing::{Dice, Invalid, Pool, Rules, Score, StopOn, Test};
use crate::window::TRAINING;
use engine::Engine;
use engine::token::is_ru;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

const RED: [f32; 4] = [0.93, 0.36, 0.36, 1.0];
/// Sizes of the text of a test.
const SIZES: [f32; 3] = [21.0, 26.0, 32.0];
/// Extra letters shown after a word at most.
const EXTRA: usize = 8;
/// Words to choose from, by the setting `dict`.
const DICTS: [usize; 5] = [200, 1_000, 10_000, 25_000, usize::MAX];

fn dict_names() -> [&'static str; 5] {
    ["200", "1k", "10k", "25k", tr("все", "all")]
}

// ----- words -----

/// `count` words like monkeytype picks them: never one of the two before, numbers and signs if asked.
fn pick(pool: &Pool, count: usize, set: &DrillSet, dice: &mut Dice) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for i in 0..count {
        let mut w = pool.get(dice.below(pool.len())).to_string();
        for _ in 0..100 {
            if pool.len() <= 2 || !out.iter().rev().take(2).any(|l| bare(l) == bare(&w)) {
                break;
            }
            w = pool.get(dice.below(pool.len())).to_string();
        }
        w = dress(w, &out, i + 1 == count, i + 2 == count, set, dice);
        out.push(w);
    }
    out
}

/// Numbers, capitals and signs on the next word of a made-up text.
fn dress(mut w: String, out: &[String], last_one: bool, before_last: bool, set: &DrillSet, dice: &mut Dice) -> String {
    if set.digits && dice.chance(10) {
        let digits = 1 + dice.below(4);
        w = (0..digits).map(|k| char::from(b'0' + if k == 0 { 1 + dice.below(9) } else { dice.below(10) } as u8)).collect();
    }
    if set.caps && !set.signs && (out.is_empty() || dice.chance(8)) {
        w = super::pretty(&w);
    }
    if set.signs {
        let last = out.last().and_then(|l| l.chars().last());
        if set.caps && (out.is_empty() || matches!(last, Some('.' | '?' | '!'))) {
            w = super::pretty(&w);
        }
        let calm = !matches!(last, Some('.' | ','));
        if (dice.chance(10) && calm && !before_last) || last_one {
            w.push(match dice.below(10) {
                0 => '?',
                1 => '!',
                _ => '.',
            });
        } else if dice.below(1000) < 12 && calm {
            w = format!("({w})");
        } else if dice.below(1000) < 13 && calm {
            w.push(':');
        } else if dice.below(1000) < 14 && calm && !out.is_empty() {
            w = "-".into();
        } else if dice.below(1000) < 15 && calm {
            w.push(';');
        } else if dice.chance(20) && last != Some(',') {
            w.push(',');
        }
    }
    w
}

/// A word wider than the narrowest line, such as a web address, in pieces that fit.
fn pieces(word: &str) -> Vec<String> {
    const MOST: usize = 28;
    let letters: Vec<char> = word.chars().collect();
    letters.chunks(MOST).map(|c| c.iter().collect()).collect()
}

/// Whether the person is at the window. Tests have no focus to speak of.
fn watched() -> bool {
    cfg!(test) || crate::window::FOCUSED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Signs no key of a usual keyboard types, as their plain kin: a pasted text can be typed whole.
fn typable(text: &str) -> String {
    // Bullets, arrows, emoji and unseen marks are on no key and would hold the test forever.
    let typed = |c: &char| {
        c.is_ascii() || c.is_alphanumeric() || c.is_whitespace() || "«»“”„‘’‚—–−‑…№₽€£§°".contains(*c)
    };
    text.chars()
        .filter(typed)
        .map(|c| match c {
            '«' | '»' | '“' | '”' | '„' => "\"".to_string(),
            '‘' | '’' | '‚' => "'".to_string(),
            '—' | '–' | '−' | '‑' => "-".to_string(),
            '…' => "...".to_string(),
            c if c.is_whitespace() => " ".to_string(),
            c => c.to_string(),
        })
        .collect()
}
fn bare(w: &str) -> String {
    w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()
}

/// The letters that go worst: by slips first, by slowness second.
fn weak(d: &Drill, ru: bool) -> Vec<char> {
    let mine: Vec<(char, &KeyStat)> = d.keys.iter().filter(|(c, k)| is_ru(**c) == ru && k.hits + k.misses >= 12).map(|(c, k)| (*c, k)).collect();
    if mine.len() < 6 {
        return vec![];
    }
    let slow = |k: &KeyStat| k.ms as f32 / k.hits.max(1) as f32;
    let usual = mine.iter().map(|x| slow(x.1)).sum::<f32>() / mine.len() as f32;
    let bad = |k: &KeyStat| k.misses as f32 / (k.hits + k.misses) as f32 * 8.0 + slow(k) / usual.max(1.0);
    let mut v: Vec<(char, f32)> = mine.iter().map(|x| (x.0, bad(x.1))).collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v.into_iter().take(5).map(|x| x.0).collect()
}

/// Words with weak letters, each as often as it has them: a word with two comes twice as often.
fn weighted(pool: &Pool, bad: &[char], count: usize, dice: &mut Dice) -> Vec<String> {
    let weight = |w: &str| w.chars().filter(|c| bad.contains(c)).count();
    let ready: Vec<(&str, usize)> = pool.iter().map(|w| (w, weight(w))).filter(|x| x.1 > 0).collect();
    let total: usize = ready.iter().map(|x| x.1).sum();
    if total == 0 {
        return vec![];
    }
    let mut out: Vec<String> = vec![];
    while out.len() < count {
        let mut k = dice.below(total);
        let w = ready.iter().find(|x| {
            if k < x.1 {
                return true;
            }
            k -= x.1;
            false
        });
        if let Some(&(w, _)) = w
            && out.last().map(String::as_str) != Some(w)
        {
            out.push(w.to_string());
        } else if ready.len() == 1 {
            out.push(ready[0].0.to_string());
        }
    }
    out
}

// ----- dictionaries -----

/// Dictionaries up to this size are read at once; larger ones are gathered beside the window.
const AT_ONCE: usize = 1_000;
/// Places of the vocabulary looked at while the engine is held: about a millisecond or two.
const PIECE: u32 = 1_000;

type Dictionary = ((bool, u8), Option<Arc<Pool>>);

/// Gathered once for as long as the window is open; None while one is on its way.
static POOLS: Mutex<Vec<Dictionary>> = Mutex::new(Vec::new());

/// The window is closed: the background keeps no word lists.
pub(super) fn forget() {
    *lock(&POOLS) = Vec::new();
}

/// The words of a language and a size of dictionary, if they are here already.
fn dictionary(engine: &'static Mutex<Engine>, ru: bool, dict: u8) -> Option<Arc<Pool>> {
    let key = (ru, dict.min(4));
    let count = DICTS[key.1 as usize];
    let mut pools = lock(&POOLS);
    if let Some((_, p)) = pools.iter().find(|p| p.0 == key) {
        return p.clone();
    }
    if count <= AT_ONCE {
        let p: Arc<Pool> = Arc::new(lock(engine).frequent(ru, count).iter().collect());
        pools.push((key, Some(p.clone())));
        return Some(p);
    }
    pools.push((key, None));
    drop(pools);
    std::thread::spawn(move || {
        let p = Arc::new(gather(engine, ru, count, || std::thread::sleep(Duration::from_micros(300))));
        if let Some(slot) = lock(&POOLS).iter_mut().find(|p| p.0 == key) {
            slot.1 = Some(p);
        }
    });
    None
}

/// The engine is held for a piece at a time and let go in between, so that typing in other
/// programs never waits for the whole list.
fn gather(engine: &Mutex<Engine>, ru: bool, count: usize, mut between: impl FnMut()) -> Pool {
    let (mut pool, mut part, mut from) = (Pool::default(), vec![], 0);
    loop {
        let next = lock(engine).frequent_part(ru, count - pool.len(), from, PIECE, &mut part);
        part.drain(..).for_each(|w| pool.push(&w));
        let Some(next) = next else { break };
        from = next;
        between();
    }
    pool.shrink();
    pool
}

// ----- what the page shows of the past -----

/// Everything counted from the saved results: it changes only when a test ends.
struct Sums {
    /// Language, dictionary, signs, numbers and the day it was counted for.
    of: (bool, u8, bool, bool, u32),
    tests: usize,
    total: u32,
    top: f32,
    days: BTreeMap<u32, u32>,
    /// Speed, accuracy and day of the last tests, for the chart.
    runs: Vec<(f32, f32, u32)>,
    bests: Vec<(Kind, Option<(f32, f32)>)>,
    /// The person's record, and the speeds of the last tests that count for one.
    mine: Option<(f32, f32, Kind)>,
    history: Vec<f32>,
    streak: u32,
    rating: f32,
}

impl Sums {
    fn count(d: &Drill, of: (bool, u8, bool, bool, u32)) -> Sums {
        let (ru, dict, signs, digits, today) = of;
        let all: Vec<(f32, f32, u32)> = d.runs.iter().filter(|r| r.mode != DrillMode::Clean).map(|r| (r.wpm, r.accuracy, r.day)).collect();
        let bests = [(DrillMode::Time, 15u16), (DrillMode::Time, 30), (DrillMode::Time, 60), (DrillMode::Time, 120), (DrillMode::Words, 10), (DrillMode::Words, 25), (DrillMode::Words, 50), (DrillMode::Words, 100)]
            .map(|(mode, amount)| {
                let k = Kind { mode, amount, ru, help: false, dict, signs, digits };
                let best = d.runs.iter().filter(|r| Kind::of_run(r) == k).max_by(|a, b| a.wpm.total_cmp(&b.wpm)).map(|r| (r.wpm, r.accuracy));
                (k, best)
            });
        let mine = d.runs.iter().filter(|r| honest(r)).max_by(|a, b| a.wpm.total_cmp(&b.wpm)).map(|r| (r.wpm, r.accuracy, Kind::of_run(r)));
        let history: Vec<f32> = d.runs.iter().filter(|r| honest(r)).map(|r| r.wpm).collect();
        Sums {
            of,
            tests: d.runs.len(),
            total: d.days.values().sum(),
            top: d.top_rating,
            days: d.days.clone(),
            runs: all[all.len().saturating_sub(120)..].to_vec(),
            bests: bests.to_vec(),
            mine,
            history: history[history.len().saturating_sub(40)..].to_vec(),
            streak: d.streak(today),
            rating: d.rating,
        }
    }
}

/// Whether a band of the page is on screen, with room for shadows; what is not is not drawn.
fn seen(ui: &Ui, y: f32, h: f32) -> bool {
    y - 40.0 < ui.clip.bottom() && y + h + 40.0 > ui.clip.y
}

/// A keyboard that is off screen takes its place and nothing more.
fn skip_keys(ui: &mut Ui, c: &mut Col) -> bool {
    // It is 252 tall and may come in from a little below.
    if seen(ui, c.y, 252.0 + 40.0) {
        return false;
    }
    c.arrive();
    c.y += 252.0 + space();
    true
}

// ----- rating -----

/// The name of a rating and where the next one begins.
fn rank(rating: f32) -> (&'static str, Option<f32>) {
    let i = rating::index(rating);
    (tr(RANKS[i].0, RANKS[i].1), (i + 1 < RANKS.len()).then(|| (i + 1) as f32 * STEP))
}

/// A person alone on common words or real texts, with a valid result: what records are made of.
fn honest(r: &Run) -> bool {
    !r.help && matches!(r.mode, DrillMode::Time | DrillMode::Words | DrillMode::Sayings | DrillMode::Duel) && r.accuracy >= 75.0
}

/// What happened to the rating, in words.
fn rating_line(note: Note, wpm: f32, accuracy: f32) -> String {
    let plain = |why: &str| format!("{}: {why}", tr("Рейтинг не меняется", "The rating stays"));
    match note {
        Note::Off(Why::Help) => plain(tr("тест с автозаменой", "a test with corrections")),
        Note::Off(Why::Mode) => plain(tr("этот режим для тренировки", "this mode is for practice")),
        Note::Off(Why::Short) => plain(tr("мало текста, нужно от 25 слов", "too little text, 25 words or more are needed")),
        Note::Off(Why::Accuracy) => plain(tr("точность ниже 75%", "accuracy under 75%")),
        Note::Wait(left) => format!(
            "{} {left} {}",
            tr("Рейтинг появится через", "Your rating appears in"),
            plural(left as u32, ["тест", "теста", "тестов"], ["test", "tests"])
        ),
        Note::First(now) => format!("{} {now:.0} · {}", tr("Ваш первый рейтинг:", "Your first rating:"), rank(now).0),
        Note::Moved { was, now, bar } => {
            let change = now.round() - was.round();
            let title = rank(now).0;
            let head = if rating::index(now) > rating::index(was) {
                format!("{} {title}!", tr("Новое звание:", "A new rank:"))
            } else if rating::index(now) < rating::index(was) {
                format!("{} {title}", tr("Звание ниже:", "A rank down:"))
            } else {
                title.to_string()
            };
            let why = if wpm < bar {
                tr(": медленнее нужного", ": slower than needed")
            } else if accuracy < 98.0 {
                tr(": без ошибок было бы больше", ": more without slips")
            } else {
                ""
            };
            format!(
                "{} {now:.0} ({change:+.0}) · {head} · {} {bar:.0}, {} {wpm:.0}{why}",
                tr("Рейтинг", "Rating"),
                tr("нужно", "needed"),
                tr("у вас", "yours"),
            )
        }
    }
}

/// How the author of the program types: speed and accuracy, his best in this trainer (words, 10).
const OWNER: Option<(f32, f32)> = Some((77.8, 93.1));

/// Somebody to run against, letter by letter.
#[derive(Clone)]
struct Rival {
    name: &'static str,
    wpm: f32,
    accuracy: f32,
}
impl Rival {
    fn owner() -> Option<Rival> {
        OWNER.map(|(wpm, accuracy)| Rival { name: "Axel", wpm, accuracy })
    }
    /// Letters typed after so many seconds.
    fn letters(&self, seconds: f32) -> f32 {
        self.wpm * 5.0 / 60.0 * seconds
    }
}

// ----- results by mode -----

/// What makes two results comparable.
#[derive(Clone, Copy, PartialEq)]
struct Kind {
    mode: DrillMode,
    amount: u16,
    ru: bool,
    help: bool,
    dict: u8,
    signs: bool,
    digits: bool,
}
impl Kind {
    fn of(set: &DrillSet, ru: bool) -> Kind {
        let words = matches!(set.mode, DrillMode::Time | DrillMode::Words | DrillMode::Duel | DrillMode::Clean);
        Kind {
            mode: set.mode,
            amount: amount(set),
            ru,
            help: set.help && helps(set.mode),
            dict: if words { set.dict } else { 0 },
            signs: set.signs && words,
            digits: set.digits && words,
        }
    }
    fn of_run(r: &Run) -> Kind {
        // Results of older versions: three sizes of words, signs and digits in one number.
        let (dict, signs, digits) =
            if r.dict == 255 { ([1, 2, 3][(r.level & 3).min(2) as usize], r.level & 4 != 0, r.level & 8 != 0) } else { (r.dict, r.signs, r.digits) };
        let words = matches!(r.mode, DrillMode::Time | DrillMode::Words | DrillMode::Duel | DrillMode::Clean);
        Kind { mode: r.mode, amount: r.amount, ru: r.ru, help: r.help, dict: if words { dict } else { 0 }, signs: signs && words, digits: digits && words }
    }
    fn name(&self, ru_lang: bool) -> (String, String) {
        let mode = match self.mode {
            DrillMode::Time => format!("{} {}", tr("время", "time"), self.amount),
            DrillMode::Words => format!("{} {}", tr("слова", "words"), self.amount),
            DrillMode::Sayings => tr("тексты", "texts").into(),
            DrillMode::Duel => tr("против автора", "against the author").into(),
            DrillMode::Clean => tr("без ошибок", "no slips").into(),
            DrillMode::Weak => format!("{} {}", tr("слабые буквы", "weak letters"), self.amount),
            DrillMode::Zen => tr("дзен", "zen").into(),
            DrillMode::Custom => tr("свой текст", "own text").into(),
            DrillMode::Rain => tr("дождь", "rain").into(),
        };
        let mut more = vec![if self.ru { tr("русский", "russian") } else { tr("английский", "english") }.to_string()];
        if matches!(self.mode, DrillMode::Time | DrillMode::Words | DrillMode::Duel | DrillMode::Clean) {
            more[0] = format!("{} {}", more[0], dict_names()[self.dict.min(4) as usize]);
        }
        if self.signs {
            more.push(tr("знаки", "punctuation").into());
        }
        if self.digits {
            more.push(tr("цифры", "numbers").into());
        }
        if self.help {
            more.push(tr("с автозаменой", "with corrections").into());
        }
        let _ = ru_lang;
        (mode, more.join(", "))
    }
}

fn helps(mode: DrillMode) -> bool {
    !matches!(mode, DrillMode::Rain | DrillMode::Clean | DrillMode::Duel | DrillMode::Zen)
}

const SAYINGS_RU: &[&str] = &[
    "Тише едешь, дальше будешь.",
    "Семь раз отмерь, один раз отрежь.",
    "Без труда не вытащишь и рыбку из пруда.",
    "Под лежачий камень вода не течёт.",
    "Глаза боятся, а руки делают.",
    "Утро вечера мудренее.",
    "За двумя зайцами погонишься, ни одного не поймаешь.",
    "Не всё то золото, что блестит.",
    "Старый друг лучше новых двух.",
    "Век живи, век учись.",
    "Повторение мать учения.",
    "Терпение и труд всё перетрут.",
    "Не имей сто рублей, а имей сто друзей.",
    "Кто рано встаёт, тому Бог подаёт.",
    "Что посеешь, то и пожнёшь.",
    "Лучше синица в руках, чем журавль в небе.",
    "Первый блин комом.",
    "Волков бояться, в лес не ходить.",
    "Дарёному коню в зубы не смотрят.",
    "Всё хорошо, что хорошо кончается.",
    "Делу время, потехе час.",
    "Язык до Киева доведёт.",
    "Поспешишь, людей насмешишь.",
    "Слово не воробей, вылетит, не поймаешь.",
    "Не откладывай на завтра то, что можно сделать сегодня.",
    "Аппетит приходит во время еды.",
    "В гостях хорошо, а дома лучше.",
    "На ошибках учатся.",
    "Мал золотник, да дорог.",
    "Куй железо, пока горячо.",
    "Нет дыма без огня.",
    "Рыба ищет, где глубже, а человек, где лучше.",
    "Тяжело в учении, легко в бою.",
    "Цыплят по осени считают.",
    "Не зная броду, не суйся в воду.",
    "Лучше один раз увидеть, чем сто раз услышать.",
    "Дорогу осилит идущий.",
    "Москва не сразу строилась.",
    "С кем поведёшься, от того и наберёшься.",
    "Готовь сани летом, а телегу зимой.",
];
const SAYINGS_EN: &[&str] = &[
    "Practice makes perfect.",
    "Actions speak louder than words.",
    "Better late than never.",
    "Don't count your chickens before they hatch.",
    "Every cloud has a silver lining.",
    "The early bird catches the worm.",
    "Rome was not built in a day.",
    "Where there is a will, there is a way.",
    "Slow and steady wins the race.",
    "Two heads are better than one.",
    "A journey of a thousand miles begins with a single step.",
    "When in Rome, do as the Romans do.",
    "Don't put all your eggs in one basket.",
    "You can't judge a book by its cover.",
    "The grass is always greener on the other side.",
    "If it ain't broke, don't fix it.",
    "Look before you leap.",
    "All that glitters is not gold.",
    "A picture is worth a thousand words.",
    "Fortune favors the bold.",
    "Make hay while the sun shines.",
    "Still waters run deep.",
    "Birds of a feather flock together.",
    "Honesty is the best policy.",
    "Strike while the iron is hot.",
];

/// Passages from old books: `train/texts.py`. Language, source, text; those of one book in a row.
fn books(ru: bool) -> Vec<(String, String)> {
    let file = crate::assets::bytes("texts.bin").unwrap_or_default();
    let Some((size, packed)) = file.split_at_checked(4) else { return vec![] };
    let size = u32::from_le_bytes(size.try_into().unwrap_or_default()) as usize;
    let data = crate::model::inflate(packed, size).unwrap_or_default();
    let mine = |l: &str| {
        let (lang, rest) = l.split_once('\t')?;
        let (from, text) = rest.split_once('\t')?;
        ((lang == "ru") == ru).then(|| (from.to_string(), text.to_string()))
    };
    String::from_utf8_lossy(&data).lines().filter_map(mine).collect()
}

// ----- the page -----

/// A finished test: everything the screen of results shows.
struct Done {
    score: Score,
    kind: Kind,
    /// The best result of this kind before, and whether this one beat it.
    best: f32,
    record: bool,
    /// What happened to the rating; none for a test that is not counted at all.
    rating: Option<Note>,
    won: Option<bool>,
    /// When it ended: the Enter that was meant to end it must not skip the result.
    when: Instant,
    /// Words without a slip, in the mode that counts them.
    clean: Option<usize>,
}

#[derive(Default)]
pub struct Trainer {
    test: Option<Test>,
    rain: Option<Rain>,
    drill: Option<Drill>,
    pool: Arc<Pool>,
    /// A large dictionary is still being gathered.
    waiting: bool,
    /// Counted from the saved results, until they change.
    sums: Option<Sums>,
    best_of: Option<(Kind, f32)>,
    /// When the last frame of the game was drawn.
    frame: Option<Instant>,
    /// Passages of books in one language, and where the text on screen comes from.
    books: Option<(bool, Vec<(String, String)>)>,
    source: String,
    /// What the pool was made for.
    made: Option<(bool, u8, Vec<char>)>,
    dice: Option<Dice>,
    /// The first word of the first line in view, and how many lines went by.
    first: usize,
    lines: u32,
    result: Option<Done>,
    asked: Option<String>,
    rival: Option<Rival>,
    copied: Option<Instant>,
    /// The settings of the test are open.
    gear: bool,
    /// The words of the last test are shown.
    words_open: bool,
    /// Where the card of the result ends on screen, while there is one.
    bottom: Option<f32>,
    /// The test on screen practises missed words: it is not saved.
    practice: bool,
    /// The same text once more: known by heart, so it is not saved either.
    repeated: bool,
    /// The small switches did not fit beside the choices the last time.
    chips_below: bool,
    /// Where the mouse was and when it last moved: typing hides everything else until it moves.
    mouse: [f32; 2],
    moved: Option<Instant>,
}

#[cfg(test)]
impl Trainer {
    /// The words of the test on screen, for the page captures.
    pub fn upcoming(&self) -> Vec<String> {
        self.test.as_ref().map(|t| t.words.clone()).unwrap_or_default()
    }
}

/// Words of the test and how the person typed them, where they differ. With corrections on, a
/// word the program changed is taken as it was typed: a right fix and a wrong one both show the
/// slip, and so does a word left as it was.
fn slips_of(t: &Test, help: bool, fixed: &[(String, String)]) -> Vec<(String, String)> {
    let typed = |got: &str| -> String {
        if !help {
            return got.to_string();
        }
        let low = engine::token::fold(got.trim_matches(|c: char| !c.is_alphanumeric()));
        fixed.iter().rev().find(|(_, now)| *now == low).map_or(got.to_string(), |(was, _)| was.clone())
    };
    let letters = |w: &str| w.chars().all(char::is_alphabetic);
    (0..t.finished())
        .filter_map(|i| {
            let want = t.words.get(i)?;
            let got = typed(t.input.get(i)?.trim_end());
            // «е» for «ё» is how people write, not a slip to learn.
            (engine::token::fold(want) != engine::token::fold(&got) && letters(want) && letters(&got) && want.chars().count() >= 3).then(|| (want.clone(), got))
        })
        .collect()
}

/// A text without signs and capitals, when the person asks for that. Hyphens and apostrophes inside
/// a word stay; words of signs alone go.
fn plain(words: Vec<String>, set: &DrillSet) -> Vec<String> {
    words
        .into_iter()
        .map(|w| {
            let w = if set.text_signs {
                w
            } else {
                let inner = |c: char| c.is_alphanumeric() || matches!(c, '-' | '\'' | '’');
                w.trim_matches(|c: char| !c.is_alphanumeric()).chars().filter(|&c| inner(c)).collect()
            };
            if set.text_caps { w } else { w.to_lowercase() }
        })
        .filter(|w| !w.is_empty())
        .collect()
}

/// Everything that changes the text itself; other settings leave the test as it is.
fn text_key(d: &DrillSet, ru: bool) -> String {
    format!(
        "{:?} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {}",
        d.mode, d.seconds, d.words, d.dict, d.signs, d.digits, d.length, d.help, d.stop, d.no_backspace, d.need_yo, d.custom, ru, d.caps, d.text_signs, d.text_caps
    )
}

fn rules(set: &DrillSet) -> Rules {
    let endless = matches!(set.mode, DrillMode::Time | DrillMode::Weak | DrillMode::Clean);
    // With the T9 helping, the program erases and retypes words itself: its Backspaces must count
    // and no letter may be held back, or the corrected word would come out twice.
    let helped = set.help && helps(set.mode);
    // Without slips the first one ends the test: holding it back would make that never happen.
    let strict = set.mode == DrillMode::Clean;
    Rules {
        limit: matches!(set.mode, DrillMode::Time | DrillMode::Weak).then_some(set.seconds as f32),
        endless,
        zen: set.mode == DrillMode::Zen,
        strict,
        helped,
        stop: match set.stop {
            _ if helped || strict => StopOn::Off,
            1 => StopOn::Letter,
            2 => StopOn::Word,
            _ => StopOn::Off,
        },
        no_backspace: set.no_backspace && !helped,
        yo: !set.need_yo,
    }
}

impl Trainer {
    /// The search leads to a setting of the test.
    pub fn open_gear(&mut self) {
        self.gear = true;
    }

    /// Says again whether corrections help in the test on the page; its result stays.
    pub fn help_again(&self, set: &DrillSet) {
        if self.asked.is_some() && set.help && helps(set.mode) {
            TRAINING.store(true, SeqCst);
            PRACTICE.store(true, SeqCst);
            crate::input::post(crate::input::MSG_LOSE);
        }
    }

    /// A test or a game is going on.
    fn running(&self) -> bool {
        self.test.as_ref().is_some_and(Test::running) || self.rain.as_ref().is_some_and(|r| !r.over())
    }

    /// Something runs against the clock: frames must come even in economy mode. Also while the
    /// last marks of a game fade and while a dictionary is on its way.
    pub fn busy(&self) -> bool {
        // A test in a window behind other work only counts its seconds.
        self.running() && watched() || self.waiting || self.rain.as_ref().is_some_and(|r| r.hurt > 0.0 || !r.gone.is_empty())
    }

    /// Escape and the button: a game ends with its points, a test makes room for a new text.
    pub fn stop(&mut self) {
        if let Some(r) = self.rain.as_mut().filter(|r| !r.over()) {
            r.stopped = true;
        } else if self.running() || self.result.is_some() || self.rain.is_some() {
            self.leave();
        }
    }

    /// A game given up by leaving it keeps its points.
    fn bank(&mut self) {
        let Some(rain) = self.rain.take() else { return };
        // A game that ended by itself is saved already.
        if !rain.over() && rain.seconds >= 1.0 {
            let d = self.drill();
            if !rain.clock.slowed() {
                d.rain = d.rain.max(rain.score);
            }
            *d.days.entry(store::today()).or_default() += rain.seconds as u32;
            store::save_drill(d);
            self.changed();
        }
    }

    /// The saved results are different now.
    fn changed(&mut self) {
        (self.sums, self.best_of) = (None, None);
    }

    fn sums(&mut self, set: &DrillSet, ru: bool) -> &Sums {
        let of = (ru, set.dict.min(4), set.signs, set.digits, store::today());
        if self.sums.as_ref().is_none_or(|s| s.of != of) {
            let s = Sums::count(self.drill(), of);
            self.sums = Some(s);
        }
        self.sums.as_ref().expect("counted above")
    }

    pub fn leave(&mut self) {
        self.bank();
        (self.test, self.rain, self.result) = (None, None, None);
        self.waiting = false;
        // The page starts a new text by itself.
        self.asked = None;
        TRAINING.store(false, SeqCst);
    }

    fn drill(&mut self) -> &mut Drill {
        self.drill.get_or_insert_with(|| {
            let mut d = store::load_drill();
            let scale = d.scale;
            rating::settle(&mut d);
            if scale == 0 {
                store::save_drill(&d);
            }
            d
        })
    }

    /// The words to choose from. The engine is asked once for each kind; a large dictionary comes
    /// some frames later, and until then there are no words.
    fn fill(&mut self, set: &DrillSet, ru: bool) {
        let bad = if set.mode == DrillMode::Weak { weak(self.drill(), ru) } else { vec![] };
        let dict = if bad.is_empty() { set.dict.min(4) } else { 2 };
        let made = Some((ru, dict, bad.clone()));
        if self.made == made && !self.pool.is_empty() {
            return;
        }
        let pool = dictionary(&shared().engine, ru, dict);
        self.waiting = pool.is_none();
        (self.pool, self.made) = (pool.unwrap_or_default(), made);
    }

    fn weak_letters(&self) -> &[char] {
        self.made.as_ref().map_or(&[][..], |m| &m.2[..])
    }

    fn words(&mut self, set: &DrillSet, count: usize) -> Vec<String> {
        let bad = self.weak_letters().to_vec();
        let dice = self.dice.get_or_insert_with(Dice::new);
        if self.pool.is_empty() {
            return vec![];
        }
        if !bad.is_empty() {
            let mut out: Vec<String> = vec![];
            for (i, w) in weighted(&self.pool, &bad, count, dice).into_iter().enumerate() {
                let w = dress(w, &out, i + 1 == count, i + 2 == count, set, dice);
                out.push(w);
            }
            return out;
        }
        pick(&self.pool, count, set, dice)
    }

    fn start(&mut self, set: &DrillSet, ru: bool) {
        crate::window::FIXED.lock().map(|mut f| f.clear()).ok();
        self.bank();
        self.waiting = false;
        self.fill(set, ru);
        (self.first, self.lines, self.result, self.practice, self.words_open) = (0, 0, None, false, false);
        self.repeated = false;
        self.rival = None;
        self.source.clear();
        if set.mode == DrillMode::Rain {
            self.test = None;
            return;
        }
        // The words of the dictionary are not here yet: the page asks again every frame.
        if self.waiting && matches!(set.mode, DrillMode::Time | DrillMode::Words | DrillMode::Weak | DrillMode::Clean | DrillMode::Duel) {
            self.test = None;
            return;
        }
        // Other modes have their own texts.
        self.waiting = false;
        let words = match set.mode {
            DrillMode::Time | DrillMode::Weak | DrillMode::Clean => self.words(set, 100),
            DrillMode::Words => self.words(set, set.words as usize),
            DrillMode::Duel => {
                self.rival = Rival::owner();
                self.words(set, 25)
            }
            DrillMode::Zen => vec![],
            DrillMode::Custom => typable(&set.custom).split_whitespace().flat_map(pieces).collect(),
            DrillMode::Sayings if set.length > 0 => {
                if self.books.as_ref().is_none_or(|b| b.0 != ru) {
                    self.books = Some((ru, books(ru)));
                }
                let dice = self.dice.get_or_insert_with(Dice::new);
                let all = self.books.as_ref().map_or(&[][..], |b| &b.1);
                let Some(at) = (!all.is_empty()).then(|| dice.below(all.len())) else {
                    self.test = None;
                    return;
                };
                self.source = all[at].0.clone();
                let count = if set.length > 1 { 3 } else { 1 };
                let part = all[at..].iter().take(count).take_while(|p| p.0 == self.source);
                part.flat_map(|p| p.1.split(' ')).map(str::to_string).collect()
            }
            _ => {
                let dice = self.dice.get_or_insert_with(Dice::new);
                let all = if ru { SAYINGS_RU } else { SAYINGS_EN };
                // Sayings until there is enough to count: ten words and a hundred letters.
                let mut taken: Vec<usize> = vec![];
                let mut text: Vec<String> = vec![];
                while text.len() < 10 || text.iter().map(|w| w.chars().count() + 1).sum::<usize>() < 110 {
                    let next = dice.below(all.len());
                    if !taken.contains(&next) {
                        taken.push(next);
                        text.extend(all[next].split(' ').map(str::to_string));
                    }
                }
                text
            }
        };
        // A text may be typed without its signs or its capitals.
        let words = if matches!(set.mode, DrillMode::Sayings | DrillMode::Custom) { plain(words, set) } else { words };
        if words.is_empty() && set.mode != DrillMode::Zen {
            self.test = None;
            return;
        }
        self.test = Some(Test::new(words, rules(set)));
    }

    /// The best earlier result of the same kind: speed, or words for the mode without slips.
    fn best(&mut self, kind: Kind) -> f32 {
        if let Some((k, best)) = self.best_of
            && k == kind
        {
            return best;
        }
        let worth = |r: &Run| if kind.mode == DrillMode::Clean { r.words as f32 } else { r.wpm };
        let best = self.drill().runs.iter().filter(|r| Kind::of_run(r) == kind).map(worth).fold(0.0, f32::max);
        self.best_of = Some((kind, best));
        best
    }

    fn save(&mut self, set: &DrillSet, ru: bool) {
        if self.result.is_some() {
            return;
        }
        let Some(t) = &self.test else { return };
        let Some(seconds) = t.done else { return };
        let s = t.score(Instant::now());
        let kind = Kind::of(set, ru);
        // Typed by hand, a known text shows how this person slips: the program learns from it.
        // With corrections on, a word the program changed is looked up as it was typed: a right
        // fix and a wrong one both show the slip, and so does a word left as it was.
        let fixed = std::mem::take(&mut *crate::lock(&crate::window::FIXED));
        let taught = (s.invalid.is_none() && !self.practice && !matches!(set.mode, DrillMode::Zen | DrillMode::Rain)).then(|| {
            let pairs = slips_of(t, kind.help, &fixed);
            let text = (set.mode == DrillMode::Sayings).then(|| t.words[..t.finished().min(t.words.len())].join(" "));
            (pairs, text)
        });
        let clean = t.rules.strict.then(|| (0..t.at()).take_while(|&i| t.good(i)).count());
        // Keys mashed at random, faster than a person can type or timed by a slowed clock tell
        // nothing about single letters.
        let keys = if matches!(s.invalid, Some(Invalid::Accuracy | Invalid::Speed | Invalid::Clock)) { vec![] } else { t.keys.clone() };
        let valid = if let Some(n) = clean { n > 0 && s.invalid != Some(Invalid::Clock) } else { s.invalid.is_none() };
        let counted = valid && !self.practice && !self.repeated;
        let best = self.best(kind);
        let worth = clean.map_or(s.wpm, |n| n as f32);
        let record = counted && worth > best && best > 0.0;
        let rival = self.rival.clone();
        let prose_signs = set.text_signs;
        let d = self.drill();
        let won = rival.as_ref().filter(|_| counted).map(|r| strength(s.wpm, s.accuracy) >= strength(r.wpm, r.accuracy));
        if let Some(w) = won {
            if w { d.wins += 1 } else { d.losses += 1 }
        }
        let mut note = None;
        if counted {
            d.runs.push(Run {
                day: store::today(),
                mode: set.mode,
                amount: kind.amount,
                level: 0,
                ru,
                help: kind.help,
                wpm: s.wpm,
                accuracy: s.accuracy,
                words: clean.unwrap_or(0) as u32,
                raw: s.raw,
                consistency: s.consistency,
                seconds: s.seconds,
                dict: kind.dict,
                signs: kind.signs,
                digits: kind.digits,
            });
            let extra = d.runs.len().saturating_sub(2000);
            d.runs.drain(..extra);
            note = Some(rating::rate(d, prose_signs));
        }
        *d.days.entry(store::today()).or_default() += seconds as u32;
        if let Some((pairs, text)) = taught {
            if !pairs.is_empty() {
                let _ = crate::shared().worker.send(crate::Job::Slips(pairs));
            }
            if let Some(text) = text {
                let _ = crate::shared().worker.send(crate::Job::Learn(text));
            }
        }
        // With corrections on, the keys are partly pressed by the program.
        if !kind.help {
            for (c, right, ms) in keys {
                d.key(c, right, ms);
            }
        }
        store::save_drill(d);
        self.changed();
        self.result = Some(Done { score: s, kind, best, record, rating: note, won, clean, when: Instant::now() });
    }

    /// The lower edge of the card of a finished test, in the window.
    pub(super) fn result_bottom(&self) -> Option<f32> {
        self.bottom.filter(|_| self.result.is_some())
    }

    pub(super) fn page(&mut self, ui: &mut Ui, c: &mut Col, set: &mut Settings) {
        self.bottom = None;
        let ru = match set.drill.lang {
            UiLang::Auto => crate::is_ru(),
            l => l == UiLang::Ru,
        };
        let now = Instant::now();
        let key = text_key(&set.drill, ru);
        if self.asked.as_ref() != Some(&key) {
            // Another kind of test: begin anew. The person's own program must know whether to help.
            let help = set.drill.help && helps(set.drill.mode);
            TRAINING.store(help, SeqCst);
            if PRACTICE.swap(help, SeqCst) != help || help {
                crate::input::post(crate::input::MSG_LOSE);
            }
            self.asked = Some(key);
            self.start(&set.drill, ru);
        }
        if self.waiting {
            self.fill(&set.drill, ru);
            // A game in progress goes on; a test is made now.
            if !self.waiting && set.drill.mode != DrillMode::Rain {
                self.start(&set.drill, ru);
            }
        }
        if self.waiting {
            super::WAKE.set(Some(now + Duration::from_millis(15)));
        }
        self.input(ui, &set.drill, ru, now);
        let busy = self.running();
        ui.moving |= busy && watched();
        // While typing, everything but the text fades away; moving the mouse brings it back.
        if ui.e.mouse != self.mouse {
            (self.mouse, self.moved) = (ui.e.mouse, Some(now));
        }
        let focus = busy && self.moved.is_none_or(|m| now - m > Duration::from_millis(700));
        let calm = ui.spring(id("train calm"), if focus { 0.0 } else { 1.0 }, SOFT).clamp(0.0, 1.0);

        let (a, _) = c.arrive();
        ui.alpha = a * calm;
        ui.text(L::Ink, tr("Тренировка", "Training"), c.x + 4.0, c.y + 24.0, 30.0, 660.0, 1.0);
        c.y += 52.0;
        self.head(ui, c, &set.drill, ru, calm);
        self.choices(ui, c, set, ru, calm);
        if set.drill.mode == DrillMode::Rain {
            self.falling(ui, c, &set.drill);
        } else if self.result.is_some() {
            self.results(ui, c, &set.drill, ru);
        } else {
            self.text(ui, c, &set.drill, now);
        }
        ui.alpha = calm;
        let hint = match (set.drill.mode, self.result.is_some()) {
            (DrillMode::Rain, _) => tr("Enter: играть  ·  Esc: стоп", "Enter: play  ·  Esc: stop"),
            (_, true) => tr("Tab или Enter: дальше  ·  Esc: к выбору", "Tab or Enter: next  ·  Esc: back"),
            (DrillMode::Zen, _) => tr("Печатайте что угодно  ·  Enter: закончить  ·  Tab: заново", "Type anything  ·  Enter: finish  ·  Tab: restart"),
            _ => tr("Tab: новый текст  ·  Esc: стоп  ·  Enter на последнем слове: закончить", "Tab: new text  ·  Esc: stop  ·  Enter on the last word: finish"),
        };
        let col = ui.ink(0.5);
        ui.center(L::Ink, hint, c.x + c.w / 2.0, c.y + 4.0, 12.5, 450.0, col);
        c.y += 22.0;
        ui.alpha = 1.0;
        if set.drill.keys && self.result.is_none() && set.drill.mode != DrillMode::Rain {
            self.board(ui, c, ru);
        } else if self.result.is_some() {
            self.heat(ui, c, ru);
        }
        if self.result.is_none() && set.drill.mode != DrillMode::Rain {
            self.records(ui, c, &set.drill, ru, calm);
            self.history(ui, c, &set.drill, ru, calm);
        }
    }

    fn input(&mut self, ui: &mut Ui, set: &DrillSet, ru: bool, now: Instant) {
        for ch in std::mem::take(&mut ui.e.chars) {
            let at = crate::typing::when(ch, now).unwrap_or(now).min(now);
            if ch == '\t' || self.result.is_some() && matches!(ch, '\r' | '\n') {
                // A test that ended a moment ago in this very frame is saved before the next one.
                self.save(set, ru);
                // An Enter right after the last letter was meant to finish, not to leave the result.
                if ch != '\t' && self.result.as_ref().is_some_and(|r| r.when.elapsed() < Duration::from_millis(600)) {
                    continue;
                }
                self.start(set, ru);
                if set.help {
                    crate::input::post(crate::input::MSG_LOSE);
                }
                continue;
            }
            if set.mode == DrillMode::Rain {
                match &mut self.rain {
                    Some(rain) if !rain.over() => {
                        rain.key(ch);
                    }
                    // Letters that were still on their way when the game stopped must not start another.
                    _ if matches!(ch, '\r' | '\n') => self.rain = Some(Rain::new(set.rain_speed, set.rain_lives)),
                    _ => {}
                }
            } else if self.result.is_none()
                && let Some(t) = &mut self.test
            {
                t.key(ch, at);
                if t.rules.endless && t.words.len() - t.at() < 40 {
                    let more = self.words(set, 60);
                    if let Some(t) = &mut self.test {
                        t.words.extend(more);
                    }
                }
            }
        }
        if let Some(t) = &mut self.test {
            t.tick(now);
        }
        self.save(set, ru);
    }

    /// Days in a row, minutes today, the rating and the best result of this kind.
    fn head(&mut self, ui: &mut Ui, c: &mut Col, set: &DrillSet, ru: bool, calm: f32) {
        let kind = Kind::of(set, ru);
        let best = if set.mode == DrillMode::Rain { self.drill().rain as f32 } else { self.best(kind) };
        let d = self.drill();
        let today = store::today();
        let streak = d.streak(today);
        let secs = d.days.get(&today).copied().unwrap_or(0);
        let (rating, wins, losses) = (d.rating, d.wins, d.losses);
        // The speed this rating expects on a test set up as now; faster adds points.
        let needed = rating::expected(rating) * rating::ease(set.mode, kind.dict, kind.signs, kind.digits, set.text_signs);
        let counts = match set.mode {
            DrillMode::Time | DrillMode::Sayings | DrillMode::Duel => !kind.help,
            DrillMode::Words => !kind.help && set.words >= 25,
            _ => false,
        };
        let rating_name = if rating > 0.0 && counts {
            format!("{} · {} {needed:.0}", rank(rating).0, tr("нужно", "needs"))
        } else if rating > 0.0 {
            rank(rating).0.to_string()
        } else {
            tr("Рейтинг: после трёх тестов", "Rating: after three tests").to_string()
        };
        let best_name = match set.mode {
            DrillMode::Rain => tr("Рекорд в игре", "Best game"),
            DrillMode::Clean => tr("Рекорд, слов без ошибок", "Best, words without a slip"),
            _ => tr("Рекорд здесь, слов/мин", "Best here, wpm"),
        };
        let tiles = [
            (tr("Дней подряд", "Days in a row"), streak.to_string()),
            (tr("Сегодня, минут", "Minutes today"), format!("{}:{:02}", secs / 60, secs % 60)),
            (rating_name.as_str(), if rating > 0.0 { format!("{rating:.0}") } else { "–".into() }),
            (best_name, if best > 0.0 { format!("{best:.0}") } else { "–".into() }),
        ];
        let w = (c.w - space() * 3.0) / 4.0;
        for (i, (name, v)) in tiles.into_iter().enumerate() {
            let (a, shift) = c.arrive();
            ui.alpha = a * calm;
            let r = rect(c.x + i as f32 * (w + space()), c.y + shift, w, 72.0);
            ui.pane(r, 20.0);
            ui.text(L::Ink, &v, r.x + 16.0, r.y + 36.0, 23.0, 640.0, 1.0);
            let size = fit(ui, name, w - 28.0, 12.0);
            ui.text(L::Ink, name, r.x + 16.0, r.y + 57.0, size, 480.0, 0.7);
            if i == 2 && rating > 0.0 {
                // How far to the next rank.
                let (_, next) = rank(rating);
                let from = (rating / STEP).floor() * STEP;
                let part = next.map_or(1.0, |n| (rating - from) / (n - from));
                let bar = rect(r.x + 16.0, r.bottom() - 9.0, r.w - 32.0, 3.0);
                let col = ui.ink(0.12);
                ui.fill(L::Ink, bar, 1.5, col);
                let col = ui.accent(0.9);
                ui.fill(L::Ink, rect(bar.x, bar.y, bar.w * part.clamp(0.02, 1.0), 3.0), 1.5, col);
            }
            if i == 2 && ui.hover(r) && calm > 0.5 {
                let next = match rank(rating) {
                    (_, Some(n)) if rating > 0.0 => format!("{} {}{}{}: {:.0}", tr("До звания", "To the rank"), tr("«", "“"), rank(n).0, tr("»", "”"), n - rating),
                    _ if rating > 0.0 => tr("Выше званий нет", "There is no higher rank").into(),
                    _ => tr("Пройдите три теста", "Take three tests").into(),
                };
                let how = tr(
                    "Быстрее нужной скорости: плюс, медленнее: минус.\nБез ошибок плюс заметно больше. Рекорд бить не надо.\nСчитаются: время (15 с наполовину), слова от 25, тексты, «Против автора».\n18 званий, новое через каждые 550, всего до 10 000",
                    "Faster than the needed speed adds points, slower takes some.\nWithout slips you gain much more. No record is needed.\nCounted: time (15 s by half), words from 25, texts, Beat the author.\n18 ranks, one every 550, up to 10,000",
                );
                let duels = format!("{} {wins} : {losses}", tr("Против автора:", "Against the author:"));
                ui.tip(format!("{next}\n{how}\n{duels}"), r.x + r.w / 2.0, r.y);
            }
        }
        c.y += 72.0 + space();
    }

    /// The best result of the author of the program, for everybody to beat, and the person's own.
    fn records(&mut self, ui: &mut Ui, c: &mut Col, set: &DrillSet, ru: bool, calm: f32) {
        let author = OWNER.map(|(wpm, accuracy)| (wpm, accuracy, rating::at(wpm)));
        let (a, shift) = c.arrive();
        if !seen(ui, c.y + shift, 132.0) {
            ui.alpha = 1.0;
            c.y += 132.0 + space();
            return;
        }
        let sums = self.sums(set, ru);
        let (mine, rating, streak) = (sums.mine, sums.rating, sums.streak);
        let w = (c.w - space()) / 2.0;
        let cards = [
            ("Axel", tr("автор Axel Keys, слова 10", "the author of Axel Keys, words 10"), author.map(|x| (x.0, x.1, x.2))),
            (tr("Вы", "You"), tr("ваш рекорд", "your best"), mine.map(|m| (m.0, m.1, rating))),
        ];
        for (i, (name, about, best)) in cards.into_iter().enumerate() {
            ui.alpha = a * calm;
            let r = rect(c.x + i as f32 * (w + space()), c.y + shift, w, 132.0);
            ui.pane(r, 24.0);
            let col = ui.accent(1.0);
            ui.fill(L::Ink, rect(r.x + 20.0, r.y + 18.0, 38.0, 38.0), 19.0, col);
            let col = ui.on_accent(1.0);
            let first = name.chars().take(1).collect::<String>();
            ui.center(L::Ink, &first, r.x + 39.0, r.y + 43.0, 17.0, 700.0, col);
            ui.text(L::Ink, name, r.x + 70.0, r.y + 34.0, 15.0, 640.0, 1.0);
            ui.text(L::Ink, about, r.x + 70.0, r.y + 52.0, 12.5, 450.0, 0.7);
            let Some((wpm, accuracy, rating)) = best else {
                ui.text(L::Ink, tr("Пройдите первый тест", "Take your first test"), r.x + 20.0, r.y + 98.0, 14.0, 500.0, 0.75);
                continue;
            };
            let facts = [
                (format!("{wpm:.0}"), tr("слов/мин", "wpm")),
                (format!("{accuracy:.0}%"), tr("точность", "accuracy")),
                (if rating > 0.0 { format!("{rating:.0}") } else { "–".into() }, if rating > 0.0 { rank(rating).0 } else { tr("рейтинг", "rating") }),
            ];
            let mut x = r.x + 20.0;
            for (v, unit) in facts {
                let col = ui.accent_text(1.0);
                ui.text_c(L::Ink, &v, x, r.y + 92.0, 22.0, 660.0, col);
                ui.text(L::Ink, unit, x, r.y + 112.0, 12.0, 450.0, 0.7);
                x += 92.0;
            }
            let done = self.copied.is_some_and(|t| t.elapsed() < Duration::from_secs(3));
            if i == 1 && calm > 0.5 {
                let label = if done { tr("Скопировано", "Copied") } else { tr("Поделиться", "Share") };
                let bw = ui.button_width(label);
                if ui.button(id("record share"), r.right() - 18.0 - bw, r.y + 37.0, label, false) && !done {
                    let (mode, more) = mine.map_or((String::new(), String::new()), |m| m.2.name(true));
                    let last = self.sums.as_ref().map_or(vec![], |s| s.history.clone());
                    let card = crate::card::Card {
                        wpm,
                        accuracy,
                        raw: None,
                        consistency: None,
                        chars: None,
                        seconds: None,
                        mode: &mode,
                        more: &more,
                        rating,
                        rank: if rating > 0.0 { rank(rating).0 } else { "" },
                        streak,
                        record: false,
                        title: tr("Мой рекорд", "My best"),
                        lines: None,
                        history: Some(&last),
                    };
                    let picture = crate::card::draw(&mut ui.t, &card);
                    if crate::card::copy(&picture) {
                        self.copied = Some(Instant::now());
                    }
                }
            }
        }
        ui.alpha = 1.0;
        c.y += 132.0 + space();
    }

    fn choices(&mut self, ui: &mut Ui, c: &mut Col, set: &mut Settings, ru: bool, calm: f32) {
        let (a, shift) = c.arrive();
        ui.alpha = a * calm;
        // On a narrow window the small switches get a row of their own.
        let r = rect(c.x, c.y + shift, c.w, if self.chips_below { 148.0 } else { 104.0 });
        ui.pane(r, 24.0);
        let d = &mut set.drill;
        let modes = [
            DrillMode::Time,
            DrillMode::Words,
            DrillMode::Sayings,
            DrillMode::Zen,
            DrillMode::Custom,
            DrillMode::Duel,
            DrillMode::Clean,
            DrillMode::Weak,
            DrillMode::Rain,
        ];
        let long = [
            tr("Время", "Time"),
            tr("Слова", "Words"),
            tr("Тексты", "Texts"),
            tr("Дзен", "Zen"),
            tr("Свой текст", "Own text"),
            tr("Против автора", "Beat the author"),
            tr("Без ошибок", "No slips"),
            tr("Слабые буквы", "Weak letters"),
            tr("Дождь", "Rain"),
        ];
        let short = [tr("Время", "Time"), tr("Слова", "Words"), tr("Тексты", "Texts"), tr("Дзен", "Zen"), tr("Свой", "Own"), tr("Автор", "Author"), tr("Без ошибок", "Clean"), tr("Слабые", "Weak"), tr("Дождь", "Rain")];
        let langs = ["RU", "EN"];
        let lw = ui.choice_width(&langs);
        let names: &[&str] = if ui.choice_width(&long) + lw + 40.0 <= r.w { &long } else { &short };
        let mut i = modes.iter().position(|m| *m == d.mode).unwrap_or(0);
        if ui.choice_within(id("drill mode"), r.x + 14.0, r.y + 30.0, names, &mut i, r.w - lw - 40.0) {
            d.mode = modes[i];
        }
        let y = r.y + 74.0;
        let mut x = r.x + 14.0;
        let row = |y: f32| rect(r.x + 10.0, y - 19.0, r.w - 20.0, 38.0);
        find::mark(tr("Режим теста", "Test mode"), row(r.y + 30.0));
        if matches!(d.mode, DrillMode::Time | DrillMode::Weak | DrillMode::Words | DrillMode::Sayings) {
            find::mark(tr("Длина теста", "Test length"), row(y));
        }
        match d.mode {
            DrillMode::Time | DrillMode::Weak => {
                let v = [15u16, 30, 60, 120];
                let mut i = v.iter().position(|s| *s == d.seconds).unwrap_or(1);
                let names = ["15", "30", "60", "120"];
                if ui.choice(id("drill time"), x, y, &names, &mut i) {
                    d.seconds = v[i];
                }
                x += ui.choice_width(&names) + 10.0;
            }
            DrillMode::Words => {
                let v = [10u16, 25, 50, 100];
                let names = ["10", "25", "50", "100"];
                let mut i = v.iter().position(|s| *s == d.words).unwrap_or(1);
                if ui.choice(id("drill words"), x, y, &names, &mut i) {
                    d.words = v[i];
                }
                x += ui.choice_width(&names) + 10.0;
            }
            DrillMode::Sayings => {
                let names = [tr("Пословицы", "Sayings"), tr("Абзац", "Passage"), tr("Страница", "Page")];
                let mut i = d.length.min(2) as usize;
                if ui.choice(id("drill length"), x, y, &names, &mut i) {
                    d.length = i as u8;
                }
                x += ui.choice_width(&names) + 10.0;
            }
            DrillMode::Custom => {
                let label = tr("Вставить текст из буфера", "Paste a text");
                if ui.button(id("drill paste"), x, y, label, true) {
                    let text: String = typable(&crate::window::pasted()).split_whitespace().collect::<Vec<_>>().join(" ");
                    // No text on the clipboard: the one there was stays.
                    if !text.is_empty() {
                        d.custom = text.chars().take(5000).collect();
                    }
                }
                x += ui.button_width(label) + 12.0;
                let n = d.custom.split_whitespace().count();
                let note = if n == 0 { tr("Скопируйте любой текст и нажмите кнопку", "Copy any text and press the button").to_string() } else { format!("{n} {}", plural(n as u32, ["слово", "слова", "слов"], ["word", "words"])) };
                ui.text(L::Ink, &note, x, y + 5.0, 13.0, 450.0, 0.7);
                x += ui.width(&note, 13.0, 450.0).min(450.0) + 10.0;
            }
            _ => {}
        }
        if matches!(d.mode, DrillMode::Time | DrillMode::Words | DrillMode::Duel | DrillMode::Clean | DrillMode::Rain) {
            let names = dict_names();
            let mut i = d.dict.min(4) as usize;
            if ui.choice(id("drill dict"), x, y, &names, &mut i) {
                d.dict = i as u8;
            }
            let dw = ui.choice_width(&names);
            find::mark(tr("Словарь теста", "Test dictionary"), rect(x, y - 17.0, dw, 34.0));
            if ui.hover(rect(x, y - 17.0, dw, 34.0)) {
                ui.tip(tr("Сколько самых частых слов в тесте: 200, 1 000, 10 000, 25 000 или весь словарь", "How many of the most frequent words: 200, 1 000, 10 000, 25 000 or the whole dictionary").into(), x + 60.0, y - 17.0);
            }
            x += ui.choice_width(&names) + 10.0;
        }
        if d.mode == DrillMode::Rain {
            let names = [tr("Медленно", "Slow"), tr("Обычно", "Usual"), tr("Быстро", "Fast")];
            let mut i = d.rain_speed.min(2) as usize;
            if ui.choice(id("rain speed"), x, y, &names, &mut i) {
                d.rain_speed = i as u8;
            }
            x += ui.choice_width(&names) + 10.0;
            let v = [1u8, 3, 5];
            let names = ["♥ 1", "♥ 3", "♥ 5"];
            let mut i = v.iter().position(|n| *n == d.rain_lives).unwrap_or(1);
            if ui.choice(id("rain lives"), x, y, &names, &mut i) {
                d.rain_lives = v[i];
            }
            x += ui.choice_width(&names) + 10.0;
        }
        let taken = x;
        let mut l = !ru as usize;
        // Even the short names may not leave room for the language: it moves a row down, and one
        // more when the choices of that row reach its place.
        let lang_low = ui.choice_width(&short) + lw + 40.0 > r.w;
        let lang_third = lang_low && taken + lw > r.right() - 14.0;
        let ly = r.y + if lang_third { 118.0 } else if lang_low { 74.0 } else { 30.0 };
        find::mark(tr("Язык теста", "Test language"), rect(r.right() - 14.0 - lw, ly - 17.0, lw, 34.0));
        if ui.choice(id("drill lang"), r.right() - 14.0 - lw, ly, &langs, &mut l) {
            d.lang = [UiLang::Ru, UiLang::En][l];
        }
        let mut chips: Vec<(&str, &str, &mut bool)> = vec![];
        if d.mode != DrillMode::Rain {
            chips.push(("\u{E713}", tr("Настройки теста", "Test settings"), &mut self.gear));
            chips.push(("\u{E765}", tr("Клавиатура на экране", "Keyboard on screen"), &mut d.keys));
            chips.push(("\u{E916}", tr("Тень: бежит со скоростью вашего рекорда", "A shadow runs at your best speed"), &mut d.shadow));
        }
        if helps(d.mode) {
            chips.push(("T9", tr("С автозаменой Axel Keys: насколько с ней быстрее", "With Axel Keys corrections: how much faster is it"), &mut d.help));
        }
        if matches!(d.mode, DrillMode::Time | DrillMode::Words | DrillMode::Duel | DrillMode::Clean | DrillMode::Weak) {
            chips.push(("123", tr("Цифры", "Numbers"), &mut d.digits));
            chips.push((".,?", tr("Знаки препинания", "Punctuation"), &mut d.signs));
            chips.push(("Aa", tr("Заглавные буквы", "Capital letters"), &mut d.caps));
        }
        if matches!(d.mode, DrillMode::Sayings | DrillMode::Custom) {
            chips.push((".,?", tr("Знаки препинания в тексте", "Punctuation in the text"), &mut d.text_signs));
            chips.push(("Aa", tr("Заглавные буквы в тексте", "Capital letters in the text"), &mut d.text_caps));
        }
        // Small switches from the right edge, or on their own row when they would cover the choices.
        let wide = chips.len() as f32 * 40.0;
        let below = lang_third || !chips.is_empty() && (lang_low || taken + wide > r.right() - 8.0);
        let (mut x, y) = (r.right() - 14.0, if below { y + 44.0 } else { y });
        if lang_third {
            x -= lw + 10.0;
        }
        for (icon, tip, on) in chips {
            x -= 34.0;
            find::mark(tip, rect(x + 10.0, y - 17.0, 14.0, 34.0));
            chip(ui, rect(x, y - 17.0, 34.0, 34.0), icon, tip, on);
            x -= 6.0;
        }
        // The card was drawn with the height of the frame before: one more frame puts it right.
        ui.moving |= self.chips_below != below;
        self.chips_below = below;
        c.y += r.h + space();
        if self.gear && d.mode != DrillMode::Rain {
            self.gear_sheet(ui, c, d, a * calm);
        }
        ui.alpha = 1.0;
    }

    /// Settings of the test: slips, Backspace, ё, and how the text looks.
    fn gear_sheet(&mut self, ui: &mut Ui, c: &mut Col, d: &mut DrillSet, a: f32) {
        ui.alpha = a;
        let r = rect(c.x, c.y, c.w, 200.0);
        ui.pane(r, 22.0);
        let rows: [(&str, &[&str], u8); 3] = [
            (tr("Ошибка", "A slip"), &[tr("идти дальше", "go on"), tr("стоп на букве", "stop on letter"), tr("стоп на слове", "stop on word")], d.stop),
            (tr("Размер текста", "Text size"), &["S", "M", "L"], d.font),
            (tr("Каретка", "Caret"), &[tr("линия", "line"), tr("блок", "block"), tr("черта", "underline"), tr("нет", "off")], d.caret),
        ];
        for (k, (name, names, now)) in rows.iter().enumerate() {
            // The first and the third on the left, the second on the right of the first row.
            let y = r.y + 30.0 + if k == 2 { 52.0 } else { 0.0 };
            let x = if k == 1 {
                r.right() - 14.0 - ui.choice_width(names) - 12.0 - ui.width(name, 13.0, 500.0)
            } else {
                r.x + 14.0
            };
            let w = ui.text(L::Ink, name, x, y + 5.0, 13.0, 500.0, 0.8);
            find::mark(name, rect(x, y - 19.0, w + 12.0 + ui.choice_width(names), 38.0));
            let mut i = *now as usize;
            if ui.choice(id(("gear", k)), x + w + 12.0, y, names, &mut i) {
                match k {
                    0 => d.stop = i as u8,
                    1 => d.font = i as u8,
                    _ => d.caret = i as u8,
                }
            }
        }
        let flags: [(&str, &str, &mut bool); 4] = [
            (tr("Без Backspace", "No Backspace"), tr("Исправлять нельзя: только вперёд", "No going back: forward only"), &mut d.no_backspace),
            (tr("Требовать ё", "Require ё"), tr("Выключено: вместо ё можно печатать е", "Off: е counts for ё"), &mut d.need_yo),
            (tr("Плавная каретка", "Smooth caret"), tr("Каретка скользит, а не прыгает", "The caret glides instead of jumping"), &mut d.smooth),
            (tr("Одна строка", "One line"), tr("Текст бежит в одну строку", "The text runs in one line"), &mut d.one_line),
        ];
        let mut x = r.x + 14.0;
        let y = r.y + 134.0;
        for (name, tip, on) in flags {
            let w = ui.text(L::Ink, name, x, y + 5.0, 13.0, 500.0, 0.8);
            if ui.hover(rect(x, y - 12.0, w, 24.0)) {
                ui.tip(tip.into(), x + w / 2.0, y - 12.0);
            }
            find::mark(name, rect(x, y - 16.0, w + 56.0, 32.0));
            ui.toggle(id(("gear flag", name)), x + w + 10.0, y, on);
            x += w + 76.0;
            if x > r.right() - 60.0 {
                break;
            }
        }
        // A setting of the program, not of one test: it guards records and the rating.
        let name = tr("Проверять часы", "Check the clock");
        let (x, y) = (r.x + 14.0, r.y + 170.0);
        let w = ui.text(L::Ink, name, x, y + 5.0, 13.0, 500.0, 0.8);
        if ui.hover(rect(x, y - 12.0, w, 24.0)) {
            let tip = tr("Тест с замедленными часами Windows не засчитывается", "A test taken with a slowed clock does not count");
            ui.tip(tip.into(), x + w / 2.0, y - 12.0);
        }
        find::mark(name, rect(x, y - 16.0, w + 56.0, 32.0));
        let mut on = read(&shared().settings).clock_check;
        let was = on;
        ui.toggle(id("clock check"), x + w + 10.0, y, &mut on);
        if on != was {
            write(&shared().settings).clock_check = on;
            let _ = shared().worker.send(Job::Save);
        }
        c.y += r.h + space();
    }

    fn text(&mut self, ui: &mut Ui, c: &mut Col, set: &DrillSet, now: Instant) {
        let size = SIZES[set.font.min(2) as usize];
        let cw = ui.mono_width("ш", size, 450.0);
        let lh = size * 1.8;
        let rows = if set.one_line { 1 } else { 3 };
        let shadow = if set.shadow && set.mode != DrillMode::Clean && !self.practice {
            let kind = Kind::of(set, matches!(self.made, Some((true, ..))));
            self.best(kind)
        } else {
            0.0
        };
        let (a, shift) = c.arrive();
        ui.alpha = a;
        let lane = if self.rival.is_some() { 58.0 } else { 0.0 };
        let r = rect(c.x, c.y + shift, c.w, 62.0 + lh * rows as f32 + 18.0 + lane);
        ui.pane(r, 26.0);
        let weak = self.weak_letters().to_vec();
        let Some(t) = &self.test else {
            // The dictionary comes in a moment: an empty card meanwhile.
            if self.waiting {
                c.y += r.h + space();
                return;
            }
            let note = match set.mode {
                DrillMode::Custom => tr("Скопируйте текст и нажмите «Вставить текст из буфера»", "Copy a text and press “Paste a text”"),
                DrillMode::Weak => tr("Сначала пройдите пару обычных тестов: программа узнает ваши слабые буквы", "Take a few usual tests first, so that your weak letters are known"),
                _ => tr("Слов не нашлось", "No words found"),
            };
            let col = ui.ink(0.75);
            ui.center(L::Ink, note, r.x + r.w / 2.0, r.y + r.h / 2.0, 15.0, 500.0, col);
            c.y += r.h + space();
            return;
        };
        // Above the words: time left or words done, in the colour of highlights.
        let counter = match (t.rules.limit, set.mode) {
            (Some(l), _) => format!("{:.0}", if t.begun() { (l - t.seconds(now)).max(0.0).ceil() } else { l }),
            (None, DrillMode::Clean | DrillMode::Zen) => t.finished().to_string(),
            _ => format!("{}/{}", t.finished(), t.words.len()),
        };
        let col = ui.accent_text(1.0);
        ui.mono(L::Ink, &counter, r.x + 24.0, r.y + 38.0, 21.0, 600.0, col);
        // What is typed: language and words, or where the text comes from.
        let about = if !self.source.is_empty() {
            self.source.clone()
        } else if set.mode == DrillMode::Weak && !weak.is_empty() {
            let list = weak.iter().map(|c| c.to_uppercase().to_string()).collect::<Vec<_>>().join(" ");
            format!("{} {list} · {}", tr("слабые буквы", "weak letters"), tr("чем их больше в слове, тем чаще оно", "more of them, more often"))
        } else if set.mode == DrillMode::Weak {
            tr("слабые буквы ещё не известны, пока обычные слова", "weak letters are not known yet, usual words for now").to_string()
        } else {
            Kind::of(set, matches!(self.made, Some((true, ..)))).name(true).1
        };
        if t.alien >= 3 {
            let hint = tr("Похоже, включена другая раскладка", "The keyboard layout seems to be another one");
            ui.center(L::Ink, hint, r.x + r.w / 2.0, r.y + 36.0, 13.5, 600.0, RED);
        } else {
            let col = ui.ink(0.55);
            let shown = fit_text(ui, &about, r.w - 200.0, 13.0);
            ui.center(L::Ink, &shown, r.x + r.w / 2.0, r.y + 36.0, 13.0, 500.0, col);
        }
        let mut stop = false;
        if t.running() && ui.alpha > 0.0 {
            let label = tr("Стоп", "Stop");
            let bx = r.right() - 16.0 - ui.button_width(label);
            stop = ui.button(id("train stop"), bx, r.y + 30.0, label, false);
        }
        if let Some(rival) = &self.rival {
            let all = t.words.iter().map(|w| w.chars().count() as f32 + 1.0).sum::<f32>() - 1.0;
            let mine = t.words[..t.at()].iter().map(|w| w.chars().count() as f32 + 1.0).sum::<f32>() + t.input[t.at()].chars().count().min(t.words.get(t.at()).map_or(0, |w| w.chars().count())) as f32;
            let his = if t.running() { rival.letters(t.seconds(now)) } else { 0.0 };
            let me = tr("Вы", "You").to_string();
            let other = format!("{} · {:.0} {} · {:.0}%", rival.name, rival.wpm, tr("сл/мин", "wpm"), rival.accuracy);
            for (i, (name, part, k)) in [(me, mine / all, 1.0), (other, his / all, 0.5)].into_iter().enumerate() {
                let y = r.y + 58.0 + i as f32 * 24.0;
                ui.text(L::Ink, &name, r.x + 24.0, y + 9.0, 13.0, 560.0, 0.6 + 0.4 * k);
                let bar = rect(r.x + 190.0, y, r.w - 214.0, 8.0);
                let col = ui.ink(0.12);
                ui.fill(L::Ink, bar, 4.0, col);
                let p = ui.spring(id(("lane", i)), part.clamp(0.0, 1.0), 200.0).clamp(0.0, 1.0);
                let col = if i == 0 { ui.accent(1.0) } else { ui.ink(0.5) };
                ui.fill(L::Ink, rect(bar.x, bar.y, (bar.w * p).max(8.0), 8.0), 4.0, col);
            }
        }
        let (x0, y0, width) = (r.x + 24.0, r.y + 62.0 + lane, r.w - 48.0);
        let per_line = ((width / cw).floor() as usize).max(10);
        // Where every word stands, in letters: line and column.
        let length = |i: usize| -> usize {
            let n = t.words.get(i).map_or(0, |w| w.chars().count());
            let typed = t.input.get(i).map_or(0, |w| w.trim_end_matches(' ').chars().count());
            n.max(typed.min(n + EXTRA))
        };
        let count = t.words.len().max(t.at() + 1);
        // The words from `first` on, and the word the second line begins with.
        let lay = |first: usize| {
            let mut places: Vec<(usize, usize, usize)> = vec![];
            let (mut col, mut line, mut second) = (0usize, 0usize, None);
            for i in first..count {
                let n = length(i);
                if !set.one_line && col > 0 && col + n > per_line {
                    (col, line) = (0, line + 1);
                    if line == 1 {
                        second = Some(i);
                    }
                }
                if line >= rows && !set.one_line {
                    break;
                }
                places.push((i, line, col));
                col += n + 1;
                if set.one_line && col > per_line * 3 && i > t.at() + 30 {
                    break;
                }
            }
            (places, second)
        };
        // Backspace went further back than the first word in view: count the lines anew.
        if t.at() < self.first {
            (self.first, self.lines) = (0, 0);
        }
        // The line being typed is the first or the second one, also after the window or the size of
        // the letters has changed.
        let places = loop {
            let (places, second) = lay(self.first);
            let in_view = set.one_line || places.iter().any(|p| p.0 == t.at() && p.1 < 2);
            match second {
                Some(i) if !in_view => (self.first, self.lines) = (i, self.lines + 1),
                _ => break places,
            }
        };
        let gone = ui.spring(id("train lines"), self.lines as f32, 260.0);
        let slide = (self.lines as f32 - gone).clamp(0.0, 1.0) * lh;
        // One line: the text moves so that the caret stays at a third of the width.
        let caret_col = places.iter().find(|p| p.0 == t.at()).map_or(0, |p| p.2 + t.input[t.at()].trim_end_matches(' ').chars().count());
        let scroll_to = if set.one_line { (caret_col as f32 * cw - width * 0.33).max(0.0) } else { 0.0 };
        let scroll = if set.smooth { ui.spring(id("train scroll"), scroll_to, 900.0) } else { scroll_to };
        let clip = std::mem::replace(&mut ui.clip, rect(r.x + 10.0, y0 - 6.0, r.w - 20.0, lh * rows as f32 + 10.0));
        let mut caret = (x0, y0);
        let mut ghost = None;
        let run_before = t.words[..self.first.min(t.words.len())].iter().map(|w| w.chars().count() as f32 + 1.0).sum::<f32>();
        let pace = shadow * 5.0 / 60.0 * t.seconds(now);
        let mut run = run_before;
        let (good_col, todo_col, extra_col) = (ui.ink(1.0), ui.ink(0.36), [RED[0] * 0.75, RED[1] * 0.75, RED[2] * 0.75, 0.85]);
        let mark = ui.accent(0.8);
        for (i, line, col) in places {
            let (mut x, y) = (x0 + col as f32 * cw - scroll, y0 + line as f32 * lh + slide);
            let typed: Vec<char> = t.input.get(i).map(|w| w.trim_end_matches(' ').chars().collect()).unwrap_or_default();
            let wanted: Vec<char> = t.words.get(i).map(|w| w.chars().collect()).unwrap_or_default();
            let passed = i < t.at();
            let from = x;
            // With help on, a finished word is right or wrong as a whole.
            let fine = t.rules.helped && passed && t.good(i);
            let shown = wanted.len().max(typed.len().min(wanted.len() + EXTRA));
            for k in 0..shown {
                if i == t.at() && k == typed.len() {
                    caret = (x, y);
                }
                // No shadow while it is still on a line that has gone by.
                if shadow > 0.0 && ghost.is_none() && pace >= run_before && run + k as f32 >= pace {
                    ghost = Some((x, y));
                }
                let (ch, color) = match (typed.get(k), wanted.get(k)) {
                    (Some(a), Some(b)) if fine || t.rules.zen || *a == *b || t.rules.yo && matches!((*a, *b), ('е', 'ё') | ('Е', 'Ё')) => (*b, good_col),
                    (Some(_), Some(b)) => (*b, RED),
                    (Some(a), None) => (*a, extra_col),
                    (None, Some(b)) => (*b, todo_col),
                    _ => break,
                };
                if x > r.x - cw && x < r.right() {
                    ui.mono(L::Ink, ch.encode_utf8(&mut [0; 4]), x, y + size * 1.15, size, 450.0, color);
                    // Weak letters still to type are marked with a dot under them.
                    if typed.get(k).is_none() && weak.contains(&ch.to_lowercase().next().unwrap_or(ch)) {
                        ui.fill(L::Ink, rect(x + cw / 2.0 - 2.0, y + size * 1.32, 4.0, 4.0), 2.0, mark);
                    }
                }
                x += cw;
            }
            if i == t.at() && typed.len() >= shown {
                caret = (x, y);
            }
            run += wanted.len() as f32 + 1.0;
            if passed && !t.good(i) && !t.rules.zen {
                ui.fill(L::Ink, rect(from, y + size * 1.36, x - from, 2.0), 1.0, [RED[0], RED[1], RED[2], 0.8]);
            }
        }
        let (cx, cy) = if set.smooth {
            (ui.spring(id("train caret x"), caret.0, 1700.0), ui.spring(id("train caret y"), caret.1, 1000.0))
        } else {
            caret
        };
        if t.running()
            && let Some(g) = ghost
        {
            let gx = ui.spring(id("train ghost x"), g.0, 400.0);
            let gy = ui.spring(id("train ghost y"), g.1, 900.0);
            let col = ui.ink(0.28);
            ui.fill(L::Ink, rect(gx - 1.0, gy + size * 0.2, 2.0, size * 1.2), 1.0, col);
        }
        let col = ui.accent_text(1.0);
        match set.caret {
            1 => ui.fill(L::Ink, rect(cx, cy + size * 0.15, cw, size * 1.3), 3.0, ui.accent(0.3)),
            2 => ui.fill(L::Ink, rect(cx, cy + size * 1.4, cw, 2.5), 1.2, col),
            3 => {}
            _ => ui.fill(L::Ink, rect(cx - 1.25, cy + size * 0.18, 2.5, size * 1.25), 1.2, col),
        }
        ui.clip = clip;
        if stop {
            self.stop();
        }
        c.y += r.h + space();
    }

    fn results(&mut self, ui: &mut Ui, c: &mut Col, set: &DrillSet, ru: bool) {
        let Some(done) = &self.result else { return };
        let s = done.score.clone();
        let (mode, more) = done.kind.name(ru);
        let (a, shift) = c.arrive();
        ui.alpha = a;
        let r = rect(c.x, c.y + shift, c.w, 412.0);
        self.bottom = Some(r.bottom());
        ui.pane(r, 26.0);
        let accent = ui.accent_text(1.0);
        // Left: speed and accuracy, large.
        let big = |ui: &mut Ui, label: &str, en: &str, v: String, y: f32, tip: String| {
            let col = ui.ink(0.5);
            let w = ui.text_c(L::Ink, label, r.x + 28.0, y, 15.0, 500.0, col);
            if ui.hover(rect(r.x + 28.0, y - 14.0, w, 18.0)) {
                ui.tip(en.into(), r.x + 28.0 + w / 2.0, y - 14.0);
            }
            let w = ui.text_c(L::Ink, &v, r.x + 26.0, y + 56.0, 60.0, 600.0, accent);
            if ui.hover(rect(r.x + 26.0, y + 8.0, w, 52.0)) {
                ui.tip(tip, r.x + 26.0 + w / 2.0, y + 8.0);
            }
        };
        if let Some(n) = done.clean {
            big(ui, tr("слов без ошибок", "words clean"), "words", n.to_string(), r.y + 40.0, format!("{n}"));
        } else {
            big(ui, tr("слов/мин", "wpm"), "wpm", format!("{:.0}", s.wpm), r.y + 40.0, format!("{:.2} {}", s.wpm, tr("слов/мин", "wpm")).replace('.', ","));
        }
        let acc_tip = format!("{:.2}%\n{} {}\n{} {}", s.accuracy, s.hits, tr("верно", "correct"), s.misses, tr("мимо", "incorrect")).replace('.', ",");
        big(ui, tr("точность", "acc"), "acc", format!("{:.0}%", s.accuracy.floor()), r.y + 140.0, acc_tip);
        // Right: the chart.
        let area = rect(r.x + 210.0, r.y + 26.0, r.w - 240.0, 196.0);
        chart(ui, area, &s, (done.best > 0.0 && done.clean.is_none()).then_some(done.best));
        // Below: the other numbers.
        let ch = s.chars;
        let today = self.drill.as_ref().map_or(0, |d| d.days.get(&store::today()).copied().unwrap_or(0));
        // Why the test is not counted at all: a whole line for it, where the rating would be.
        let other = if self.practice {
            Some(tr("отработка, не засчитан", "practice, not counted"))
        } else if self.repeated {
            Some(tr("повтор текста, не засчитан", "a repeated text, not counted"))
        } else if s.invalid == Some(Invalid::Clock) {
            Some(tr("не засчитан: часы программы отстают от часов Windows", "invalid: the program's clock lags behind Windows'"))
        } else if done.clean == Some(0) {
            Some(tr("не засчитан: ни одного слова", "invalid: not a single word"))
        } else {
            s.invalid.filter(|_| done.clean.is_none()).map(|i| match i {
                Invalid::TooShort => tr("не засчитан: слишком короткий", "invalid: too short"),
                Invalid::Idle => tr("не засчитан: долго без дела", "invalid: afk"),
                Invalid::Speed => tr("не засчитан: слишком быстро", "invalid: too fast"),
                Invalid::Accuracy => tr("не засчитан: точность ниже 75%", "invalid: accuracy under 75%"),
                // Said above, in every mode.
                Invalid::Clock => "",
            })
        };
        let mut stats: Vec<(&str, &str, String, String, String)> = vec![
            (tr("тест", "test type"), "test type", mode.clone(), more.clone(), String::new()),
        ];
        stats.extend([
            (tr("сырая", "raw"), "raw", format!("{:.0}", s.raw), String::new(), format!("{:.2} {}", s.raw, tr("слов/мин: все набранные символы", "wpm: every typed character")).replace('.', ",")),
            (
                tr("символы", "characters"),
                "characters",
                format!("{}/{}/{}/{}", ch.word, ch.wrong, ch.extra, ch.missed),
                String::new(),
                tr("верно / ошибки / лишние / пропущены", "correct / incorrect / extra / missed").into(),
            ),
            (tr("ровность", "consistency"), "consistency", format!("{:.0}%", s.consistency), String::new(), format!("{:.2}% {}", s.consistency, tr("насколько ровно по секундам", "how even second by second")).replace('.', ",")),
            (
                tr("время", "time"),
                "time",
                format!("{:.0} {}", s.seconds.round(), tr("с", "s")),
                format!("{} {}:{:02}", tr("сегодня", "today"), today / 60, today % 60),
                format!("{:.2} {}", s.seconds, tr("с", "s")).replace('.', ","),
            ),
        ]);
        let mut x = r.x + 28.0;
        let y = r.y + 252.0;
        let gap = (r.w - 56.0) / stats.len() as f32;
        for (label, en, v, under, tip) in stats {
            let col = ui.ink(0.5);
            let lw = ui.text_c(L::Ink, label, x, y, 13.0, 500.0, col);
            if ui.hover(rect(x, y - 12.0, lw, 16.0)) {
                ui.tip(en.into(), x + lw / 2.0, y - 12.0);
            }
            let size = if v.chars().count() > 12 { 14.0 } else { 22.0 };
            let shown = fit_text(ui, &v, gap - 10.0, size);
            let w = ui.text_c(L::Ink, &shown, x, y + 28.0, size, 620.0, accent);
            if !tip.is_empty() && ui.hover(rect(x, y + 8.0, w, 24.0)) {
                ui.tip(tip, x + w / 2.0, y + 8.0);
            }
            if !under.is_empty() {
                let shown = fit_text(ui, &under, gap - 10.0, 11.5);
                ui.text(L::Ink, &shown, x, y + 46.0, 11.5, 450.0, 0.55);
            }
            x += gap;
        }
        // A record and a duel, then the rating on a line of its own.
        let mut line = vec![];
        if done.record {
            line.push(format!("{} {:.0}", tr("Новый рекорд! Было", "A new record! It was"), done.best));
        }
        match done.won {
            Some(true) => line.push(tr("Вы обогнали автора!", "You beat the author!").into()),
            Some(false) => line.push(tr("Axel впереди: считаются скорость и точность вместе", "Axel is ahead: speed and accuracy count together").into()),
            None => {}
        }
        if !line.is_empty() {
            let text = fit_text(ui, &line.join("   ·   "), r.w - 56.0, 14.0);
            ui.text(L::Ink, &text, r.x + 28.0, r.y + 320.0, 14.0, if done.record { 650.0 } else { 500.0 }, 0.9);
        }
        let unchanged = || tr("рейтинг не меняется", "the rating stays");
        let note = done.rating.map(|n| (rating_line(n, s.wpm, s.accuracy), matches!(n, Note::Off(_) | Note::Wait(_))));
        let note = note.or_else(|| other.map(|o| (format!("{} · {}", super::pretty(o), unchanged()), true)));
        if let Some((text, quiet)) = note {
            // The whole line, smaller on a narrow window.
            let width = ui.width(&text, 14.0, 560.0);
            let size = (14.0 * (r.w - 56.0) / width.max(1.0)).min(14.0);
            let y = if line.is_empty() { r.y + 328.0 } else { r.y + 342.0 };
            ui.text(L::Ink, &text, r.x + 28.0, y, size, 560.0, if quiet { 0.6 } else { 0.95 });
        }
        // Icon buttons, as on monkeytype.
        let buttons = [
            ('\u{E72A}', tr("Дальше (Tab)", "Next test (Tab)")),
            ('\u{E72C}', tr("Этот же текст ещё раз", "Repeat test")),
            ('\u{E7BA}', tr("Отработать слова с ошибками", "Practice missed words")),
            ('\u{E81C}', tr("Слова этого теста", "Words history")),
            ('\u{E722}', tr("Картинка с результатом в буфер", "Copy a picture to the clipboard")),
        ];
        let mut cx = r.x + r.w / 2.0 - (buttons.len() as f32 - 1.0) * 30.0;
        let mut pressed = None;
        for (k, (icon, tip)) in buttons.iter().enumerate() {
            let cy = r.bottom() - 34.0;
            if ui.round(id(("result button", k)), cx, cy, *icon, 40.0) {
                pressed = Some(k);
            }
            if ui.hover(rect(cx - 20.0, cy - 20.0, 40.0, 40.0)) {
                let tip = if k == 4 && self.copied.is_some_and(|t| t.elapsed() < Duration::from_secs(3)) { tr("Скопировано, вставьте в чат", "Copied, paste it in a chat") } else { tip };
                let none = k == 2 && self.test.as_ref().is_some_and(|t| t.missed.is_empty());
                let tip = if none { tr("Слов с ошибками нет", "No missed words") } else { tip };
                ui.tip(tip.into(), cx, cy - 20.0);
            }
            cx += 60.0;
        }
        c.y += r.h + space();
        if self.words_open {
            self.history_of_words(ui, c);
        }
        match pressed {
            Some(0) => self.start(set, ru),
            Some(1) => self.again(None),
            Some(2) => {
                let missed: Vec<String> = self.test.as_ref().map_or(vec![], |t| t.missed.clone());
                if !missed.is_empty() {
                    let dice = self.dice.get_or_insert_with(Dice::new);
                    let mut words: Vec<String> = missed.iter().cycle().take((missed.len().max(5) * 3).min(60)).cloned().collect();
                    for i in (1..words.len()).rev() {
                        words.swap(i, dice.below(i + 1));
                    }
                    self.again(Some(words));
                }
            }
            Some(3) => self.words_open = !self.words_open,
            Some(4) => {
                let Some(done) = &self.result else { return };
                let d = self.drill.as_ref();
                // Without slips the words are the result, and the record.
                let mode = done.clean.map_or(mode.clone(), |n| format!("{mode}: {n} {}", plural(n as u32, ["слово", "слова", "слов"], ["word", "words"])));
                let rating = d.map_or(0.0, |d| d.rating);
                let card = crate::card::Card {
                    wpm: done.score.wpm,
                    accuracy: done.score.accuracy,
                    raw: Some(done.score.raw),
                    consistency: Some(done.score.consistency),
                    chars: Some([ch.word, ch.wrong, ch.extra, ch.missed]),
                    seconds: Some(done.score.seconds),
                    mode: &mode,
                    more: &more,
                    rating,
                    rank: if rating > 0.0 { rank(rating).0 } else { "" },
                    streak: d.map_or(0, |d| d.streak(store::today())),
                    record: done.record,
                    title: tr("Тренировка печати", "Typing test"),
                    lines: Some((&done.score.wpm_line, &done.score.raw_line, &done.score.burst, &done.score.errors)),
                    history: None,
                };
                let picture = crate::card::draw(&mut ui.t, &card);
                if crate::card::copy(&picture) {
                    self.copied = Some(Instant::now());
                }
            }
            _ => {}
        }
    }

    /// The same test again, or a practice of the given words.
    fn again(&mut self, words: Option<Vec<String>>) {
        let Some(t) = &self.test else { return };
        let practice = words.is_some() || self.practice;
        let mut rules = t.rules;
        // Zen has no text of its own: the words are made by typing.
        let words = words.unwrap_or_else(|| if rules.zen { vec![] } else { t.words.clone() });
        if practice {
            // Practice of missed words: all of them, to the end, alone.
            (rules.limit, rules.endless, rules.strict) = (None, false, false);
            self.rival = None;
            self.source.clear();
        }
        self.test = Some(Test::new(words, rules));
        crate::window::FIXED.lock().map(|mut f| f.clear()).ok();
        if rules.helped {
            crate::input::post(crate::input::MSG_LOSE);
        }
        (self.first, self.lines, self.result, self.practice, self.words_open) = (0, 0, None, practice, false);
        self.repeated = !practice;
    }

    /// The words of the test as typed: wrong ones underlined, the typed text on hover.
    fn history_of_words(&mut self, ui: &mut Ui, c: &mut Col) {
        let Some(t) = &self.test else { return };
        // First where each word goes, so that the sheet is as tall as they need.
        let mut places = vec![];
        let (mut x, mut y) = (c.x + 20.0, c.y + 30.0);
        for (i, word) in t.words.iter().enumerate().take(t.at() + 1) {
            if t.input[i].trim_end().is_empty() {
                continue;
            }
            let w = ui.width(word, 15.0, 480.0);
            if x + w > c.x + c.w - 20.0 && x > c.x + 20.0 {
                (x, y) = (c.x + 20.0, y + 26.0);
            }
            places.push((i, x, y, w));
            x += w + 10.0;
        }
        let r = rect(c.x, c.y, c.w, y - c.y + 22.0);
        ui.pane(r, 22.0);
        for (i, x, y, w) in places {
            let word = &t.words[i];
            let typed = t.input[i].trim_end();
            let good = t.good(i);
            let col = if good { ui.ink(0.85) } else { RED };
            ui.text_c(L::Ink, word, x, y, 15.0, 480.0, col);
            if !good {
                ui.fill(L::Ink, rect(x, y + 4.0, w, 1.5), 0.7, [RED[0], RED[1], RED[2], 0.7]);
            }
            if ui.hover(rect(x, y - 15.0, w, 20.0)) {
                ui.tip(typed.to_string(), x + w / 2.0, y - 15.0);
            }
        }
        c.y += r.h + space();
    }

    /// All tests: speed over time, the best of each kind, the days of practice.
    fn history(&mut self, ui: &mut Ui, c: &mut Col, set: &DrillSet, ru: bool, calm: f32) {
        if self.sums(set, ru).runs.is_empty() {
            return;
        }
        let (a, shift) = c.arrive();
        ui.alpha = a * calm;
        let r = rect(c.x, c.y + shift, c.w, 484.0);
        if !seen(ui, r.y, r.h) {
            ui.alpha = 1.0;
            c.y += r.h + space();
            return;
        }
        let Some(sums) = &self.sums else { return };
        let (total, tests, top) = (sums.total, sums.tests, sums.top);
        ui.pane(r, 24.0);
        ui.text(L::Ink, tr("История", "History"), r.x + 22.0, r.y + 36.0, 18.0, 640.0, 1.0);
        let spent = if total >= 3600 {
            format!("{} {} {:02} {}", total / 3600, tr("ч", "h"), total / 60 % 60, tr("мин", "min"))
        } else {
            format!("{}:{:02}", total / 60, total % 60)
        };
        let mut summary = format!("{} {tests}  ·  {} {spent}", tr("тестов:", "tests:"), tr("всего", "in all"));
        if top > 0.0 {
            summary += &format!("  ·  {} {top:.0}", tr("лучший рейтинг", "best rating"));
        }
        ui.text(L::Ink, &summary, r.x + 22.0, r.y + 58.0, 13.0, 450.0, 0.7);
        // Speed of every test.
        let area = rect(r.x + 56.0, r.y + 76.0, r.w - 80.0, 120.0);
        let last = &sums.runs;
        let most = last.iter().map(|x| x.0).fold(10.0, f32::max);
        let most = (most / 10.0).ceil() * 10.0;
        for k in 0..=2 {
            let v = most * k as f32 / 2.0;
            let y = area.bottom() - area.h * k as f32 / 2.0;
            let col = ui.ink(if k == 0 { 0.22 } else { 0.08 });
            ui.fill(L::Ink, rect(area.x, y - 0.5, area.w, 1.0), 0.0, col);
            let n = format!("{v:.0}");
            let w = ui.width(&n, 11.0, 450.0);
            ui.text(L::Ink, &n, area.x - 8.0 - w, y + 4.0, 11.0, 450.0, 0.55);
        }
        let step = area.w / (last.len().max(2) - 1) as f32;
        let pts: Vec<(f32, f32)> = last.iter().enumerate().map(|(i, x)| (area.x + i as f32 * step, area.bottom() - x.0 / most * area.h)).collect();
        let col = ui.accent_text(0.95);
        path(ui, &pts, 2.0, col, false, area);
        for (i, p) in pts.iter().enumerate() {
            let dot = rect(p.0 - 2.5, p.1 - 2.5, 5.0, 5.0);
            ui.fill(L::Ink, dot, 2.5, col);
            if ui.hover(rect(p.0 - step / 2.0, area.y, step, area.h)) {
                let (wpm, acc, day) = last[i];
                ui.tip(format!("{}\n{wpm:.0} {}  ·  {acc:.0}%", date(day), tr("слов/мин", "wpm")), p.0, p.1);
            }
        }
        // Personal bests.
        let y = r.y + 232.0;
        ui.text(L::Ink, tr("Рекорды", "Personal bests"), r.x + 22.0, y, 15.0, 620.0, 1.0);
        let w = (r.w - 44.0) / 4.0;
        let shown = if seen(ui, y, 110.0) { &sums.bests[..] } else { &[] };
        for (i, (k, best)) in shown.iter().enumerate() {
            let (x, yy) = (r.x + 22.0 + (i % 4) as f32 * w, y + 30.0 + (i / 4) as f32 * 50.0);
            let name = k.name(ru).0;
            ui.text(L::Ink, &name, x, yy, 12.0, 450.0, 0.6);
            let (v, acc) = best.map_or(("–".to_string(), String::new()), |b| (format!("{:.0}", b.0), format!("{:.0}%", b.1)));
            let col = ui.accent_text(1.0);
            let vw = ui.text_c(L::Ink, &v, x, yy + 24.0, 20.0, 640.0, col);
            ui.text(L::Ink, &acc, x + vw + 8.0, yy + 24.0, 12.0, 450.0, 0.6);
        }
        // Days of practice: the last 26 weeks, darker for more minutes.
        let y = r.y + 374.0;
        ui.text(L::Ink, tr("Дни тренировок", "Days of practice"), r.x + 22.0, y, 15.0, 620.0, 1.0);
        let today = store::today();
        let weeks = 26usize;
        let cell = ((r.w - 44.0) / weeks as f32).min(14.0);
        // Monday of this week: day 0 of 1970 was a Thursday.
        let monday = today - (today + 3) % 7;
        let weeks_seen = if seen(ui, y, cell * 0.72 * 7.0 + 14.0) { weeks } else { 0 };
        for wk in 0..weeks_seen {
            for wd in 0..7u32 {
                let day = monday + wd;
                let Some(day) = day.checked_sub(((weeks - 1 - wk) * 7) as u32) else { continue };
                if day > today {
                    continue;
                }
                let secs = sums.days.get(&day).copied().unwrap_or(0);
                let k = (secs as f32 / 900.0).min(1.0);
                let cr = rect(r.x + 22.0 + wk as f32 * cell, y + 14.0 + wd as f32 * (cell * 0.72), cell - 3.0, cell * 0.72 - 3.0);
                let col = if secs > 0 { ui.accent(0.25 + 0.75 * k) } else { ui.ink(0.07) };
                ui.fill(L::Ink, cr, 2.5, col);
                if ui.hover(cr) {
                    ui.tip(format!("{}\n{} {}", date(day), secs / 60, tr("мин", "min")), cr.x + cr.w / 2.0, cr.y);
                }
            }
        }
        ui.alpha = 1.0;
        c.y += r.h + space();
    }

    /// The letters of the keyboard: the darker the red, the more slips.
    fn heat(&mut self, ui: &mut Ui, c: &mut Col, ru: bool) {
        let Some(d) = &self.drill else { return };
        if skip_keys(ui, c) {
            return;
        }
        let tone = |ch: char| {
            let k = d.keys.get(&ch)?;
            let all = k.hits + k.misses;
            (all >= 5).then(|| (k.misses as f32 / all as f32 * 5.0).min(1.0))
        };
        let name = tr("Где вы ошибаетесь", "Where your slips are");
        let note = tr("чем краснее клавиша, тем чаще мимо", "the redder a key, the more often it is missed");
        keys(ui, c, name, note, ru, |ui, ch| match tone(ch) {
            Some(v) => (0.10 + 0.6 * v, [RED[0], RED[1], RED[2], 1.0]),
            None => (0.05, ui.ink(1.0)),
        });
    }

    /// The keyboard with the next key lit, for those who learn not to look down.
    fn board(&mut self, ui: &mut Ui, c: &mut Col, ru: bool) {
        if skip_keys(ui, c) {
            return;
        }
        let next = self.test.as_ref().map(Test::next_letter);
        let name = tr("Клавиатура", "Keyboard");
        let note = tr("горит следующая клавиша", "the next key is lit");
        keys(ui, c, name, note, ru, |ui, ch| {
            let on = next == Some(ch) || ch == 'е' && next == Some('ё');
            let v = ui.spring(id(("train key", ch)), if on { 1.0 } else { 0.0 }, 900.0).clamp(0.0, 1.0);
            (0.07 + 0.88 * v, ui.ink(1.0))
        });
    }

    fn falling(&mut self, ui: &mut Ui, c: &mut Col, set: &DrillSet) {
        // Behind other work the words hang where they are. The page captures have no focus.
        let away = !cfg!(test) && !crate::window::FOCUSED.load(std::sync::atomic::Ordering::Relaxed);
        // A frame that comes late still moves the words by the time gone: the rain falls at one
        // speed on any computer. A stall of half a second is a pause.
        let now = Instant::now();
        let before = self.rain.as_ref().is_some_and(|r| !r.over()).then_some(now);
        let gone = std::mem::replace(&mut self.frame, before).map_or(0.0, |t| (now - t).as_secs_f32());
        let late = if ui.dt >= 0.05 { gone.clamp(ui.dt, 0.5) } else { ui.dt };
        let dt = if away { 0.0 } else { late };
        let best = self.drill().rain;
        let mut ended = None;
        if let Some(rain) = &mut self.rain {
            let was = rain.over();
            if !was {
                rain.clock.look();
            }
            rain.step(dt, &self.pool, self.dice.get_or_insert_with(Dice::new));
            if rain.over() && !was {
                ended = Some((if rain.clock.slowed() { 0 } else { rain.score }, rain.seconds as u32));
            }
        }
        if let Some((score, seconds)) = ended {
            let d = self.drill();
            d.rain = d.rain.max(score);
            *d.days.entry(store::today()).or_default() += seconds;
            store::save_drill(d);
            self.changed();
        }
        let (a, shift) = c.arrive();
        ui.alpha = a;
        let h = (ui.h - 40.0 - 330.0).clamp(270.0, 760.0);
        let r = rect(c.x, c.y + shift, c.w, h);
        ui.pane(r, 26.0);
        let ground = r.bottom() - 62.0;
        let col = ui.ink(0.2);
        ui.fill(L::Ink, rect(r.x + 24.0, ground, r.w - 48.0, 1.5), 0.7, col);
        let Some(rain) = &self.rain else {
            // The middle of what is above the ground: a short window keeps the gifts over it.
            let mid = r.y + (ground - r.y) / 2.0 - 20.0;
            let col = ui.ink(1.0);
            ui.center(L::Ink, tr("Слова падают. Наберите их, пока не упали", "Words fall. Type them before they land"), r.x + r.w / 2.0, mid - 22.0, 21.0, 640.0, col);
            let col = ui.ink(0.72);
            let line = format!("{} {best}", tr("Серии умножают очки, промах стоит 3 очка. Рекорд:", "Rows multiply points, a miss costs 3. Best:"));
            ui.center(L::Ink, &line, r.x + r.w / 2.0, mid + 8.0, 14.0, 450.0, col);
            let label = tr("Играть (Enter)", "Play (Enter)");
            let w = ui.button_width(label);
            if ui.button(id("rain go"), r.x + (r.w - w) / 2.0, mid + 46.0, label, true) {
                self.rain = Some(Rain::new(set.rain_speed, set.rain_lives));
            }
            let gifts = [(Gift::Freeze, tr("заморозка", "freeze")), (Gift::Blast, tr("взрыв", "blast")), (Gift::Life, tr("жизнь", "life"))];
            let all: f32 = gifts.iter().map(|g| ui.width(g.1, 13.0, 500.0) + 46.0).sum();
            let mut x = r.x + (r.w - all) / 2.0 + 10.0;
            for (gift, name) in gifts {
                let col = ui.ink(0.8);
                ui.icon(L::Ink, gift.icon(), x, mid + 98.0, 14.0, col);
                x += ui.text(L::Ink, name, x + 13.0, mid + 102.0, 13.0, 500.0, 0.72) + 46.0;
            }
            c.y += h + space();
            return;
        };
        let col = ui.accent_text(1.0);
        ui.text_c(L::Ink, &number(rain.score), r.x + 24.0, r.y + 38.0, 24.0, 660.0, col);
        let state = if rain.frozen > 0.0 {
            format!("{} {:.0}", tr("Заморозка", "Frozen"), rain.frozen.ceil())
        } else {
            format!("{} {}   ×{}", tr("Уровень", "Level"), rain.level(), rain.times())
        };
        let col = ui.ink(0.8);
        ui.center(L::Ink, &state, r.x + r.w / 2.0, r.y + 35.0, 14.0, 560.0, col);
        let mut edge = r.right() - 34.0;
        let mut stop = false;
        if !rain.over() {
            let label = tr("Стоп (Esc)", "Stop (Esc)");
            let x = r.right() - 16.0 - ui.button_width(label);
            stop = ui.button(id("rain stop"), x, r.y + 30.0, label, false);
            edge = x - 24.0;
        }
        for i in 0..rain.most {
            let col = ui.ink(if i < rain.lives { 1.0 } else { 0.18 });
            ui.icon(L::Ink, '\u{EB52}', edge - i as f32 * 26.0, r.y + 30.0, 17.0, col);
        }
        let place = |ui: &mut Ui, word: &str, x: f32, y: f32| {
            let w = ui.width(word, 20.0, 540.0);
            (r.x + 28.0 + x * (r.w - 56.0 - w), r.y + 62.0 + y * (ground - r.y - 70.0), w)
        };
        // When the game is over the words are gone: nothing lies across the score.
        for (i, d) in rain.drops.iter().enumerate().filter(|_| !rain.over()) {
            let (x, y, w) = place(ui, &d.word, d.x, d.y);
            let aimed = (rain.aim == Some(i)).then(|| rain.typed.chars().count());
            if aimed.is_some() {
                ui.drop(L::Pane, rect(x - 12.0, y - 22.0, w + 24.0, 32.0), 1.0);
            }
            if d.gift != Gift::Nothing {
                let col = ui.ink(0.13);
                ui.fill(L::Ink, rect(x - 32.0, y - 22.0, w + 44.0, 32.0), 16.0, col);
                let col = ui.ink(1.0);
                ui.icon(L::Ink, d.gift.icon(), x - 16.0, y - 6.0, 14.0, col);
            }
            let fear = ((d.y - 0.6) / 0.4).clamp(0.0, 1.0);
            let mut at = x;
            for (k, ch) in d.word.chars().enumerate() {
                let col = match aimed {
                    Some(n) if k < n => ui.accent_text(1.0),
                    _ => {
                        let i = ui.ink(if aimed.is_some() { 1.0 } else { 0.85 });
                        std::array::from_fn(|q| i[q] * (1.0 - fear) + RED[q] * fear)
                    }
                };
                let s = ch.to_string();
                ui.text_c(L::Ink, &s, at, y, 20.0, if aimed.is_some_and(|n| k < n) { 700.0 } else { 540.0 }, col);
                at += ui.width(&s, 20.0, 540.0);
            }
        }
        for (word, x, y, k) in &rain.gone {
            let (x, y, w) = place(ui, word, *x, *y);
            let col = ui.accent(0.5 * k);
            ui.glow(L::Ink, rect(x, y - 16.0, w, 20.0), 10.0, 18.0, col);
            let col = ui.ink(*k);
            ui.text_c(L::Ink, word, x, y - (1.0 - k) * 24.0, 20.0, 600.0, col);
        }
        // What is typed, under the ground, so that a slip is seen at once.
        if !rain.over() {
            let shake = (rain.slip * 40.0).sin() * 6.0 * rain.slip;
            let wrong = rain.wrong.filter(|_| rain.slip > 0.0).map(String::from).unwrap_or_default();
            let shown = if rain.typed.is_empty() && wrong.is_empty() { "…".to_string() } else { rain.typed.clone() };
            let w = ui.mono_width(&format!("{shown}{wrong}"), 22.0, 500.0);
            let x = r.x + (r.w - w) / 2.0 + shake;
            let col = if rain.slip > 0.0 && wrong.is_empty() { RED } else { ui.accent_text(1.0) };
            ui.mono(L::Ink, &shown, x, ground + 38.0, 22.0, 500.0, col);
            if !wrong.is_empty() {
                let at = x + ui.mono_width(&shown, 22.0, 500.0);
                ui.mono(L::Ink, &wrong, at, ground + 38.0, 22.0, 500.0, RED);
            }
        }
        if rain.hurt > 0.0 {
            ui.line(L::Ink, r.grow(-1.5), 25.0, 2.0, [RED[0], RED[1], RED[2], rain.hurt]);
        }
        if rain.over() {
            let col = ui.ink(1.0);
            let line = if rain.clock.slowed() {
                tr("Не засчитано: часы программы отстают от часов Windows", "Not counted: the program's clock lags behind Windows'").to_string()
            } else if rain.score > 0 && best == rain.score {
                format!("{} {}", tr("Рекорд:", "A record:"), number(rain.score))
            } else {
                format!("{} {}", tr("Счёт:", "Score:"), number(rain.score))
            };
            let size = if rain.clock.slowed() { 18.0 } else { 28.0 };
            ui.center(L::Ink, &line, r.x + r.w / 2.0, r.y + h / 2.0 - 14.0, size, 680.0, col);
            let sub = format!("{} {}  ·  {} {}", tr("слов:", "words:"), rain.caught, tr("промахов:", "misses:"), rain.misses);
            let col = ui.ink(0.7);
            ui.center(L::Ink, &sub, r.x + r.w / 2.0, r.y + h / 2.0 + 12.0, 14.0, 450.0, col);
            let label = tr("Ещё раз (Enter)", "Again (Enter)");
            let w = ui.button_width(label);
            if ui.button(id("rain again"), r.x + (r.w - w) / 2.0, r.y + h / 2.0 + 48.0, label, true) {
                self.rain = Some(Rain::new(set.rain_speed, set.rain_lives));
            }
        }
        if stop {
            self.stop();
        }
        c.y += h + space();
    }
}

impl Drop for Trainer {
    /// Another page or a closed window: a game in progress keeps its points.
    fn drop(&mut self) {
        self.bank();
    }
}

fn amount(set: &DrillSet) -> u16 {
    match set.mode {
        DrillMode::Time | DrillMode::Weak => set.seconds,
        DrillMode::Words => set.words,
        DrillMode::Sayings => set.length as u16,
        _ => 0,
    }
}

/// Text cut to fit, with an ellipsis.
fn fit_text(ui: &mut Ui, s: &str, width: f32, size: f32) -> String {
    if ui.width(s, size, 500.0) <= width {
        return s.to_string();
    }
    let mut out: String = s.to_string();
    while !out.is_empty() && ui.width(&format!("{out}…"), size, 500.0) > width {
        out.pop();
    }
    format!("{}…", out.trim_end())
}

/// A smooth line through the points, solid or dashed; kept inside `area`.
fn path(ui: &mut Ui, pts: &[(f32, f32)], width: f32, c: [f32; 4], dashed: bool, area: Rect) {
    if pts.len() == 1 {
        ui.fill(L::Ink, rect(pts[0].0 - width, pts[0].1 - width, width * 2.0, width * 2.0), width, c);
        return;
    }
    // Catmull-Rom through the points, a few pieces between each two.
    let mut dense = vec![];
    for i in 0..pts.len().saturating_sub(1) {
        let p0 = pts[i.saturating_sub(1)];
        let (p1, p2) = (pts[i], pts[i + 1]);
        let p3 = pts[(i + 2).min(pts.len() - 1)];
        let n = (((p2.0 - p1.0).abs() / 4.0) as usize).clamp(2, 16);
        for k in 0..n {
            let t = k as f32 / n as f32;
            let (t2, t3) = (t * t, t * t * t);
            let f = |a: f32, b: f32, c: f32, d: f32| 0.5 * (2.0 * b + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (-a + 3.0 * b - 3.0 * c + d) * t3);
            dense.push((f(p0.0, p1.0, p2.0, p3.0), f(p0.1, p1.1, p2.1, p3.1).clamp(area.y, area.bottom())));
        }
    }
    dense.push(*pts.last().expect("two or more"));
    let mut run = 0.0;
    for w in dense.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        if !dashed || (run % 14.0) < 8.0 {
            ui.segment(L::Ink, a.0, a.1, b.0, b.1, width, c);
        }
        run += len;
    }
}

/// monkeytype smooths the line of single seconds for the eye only: each point with the neighbours
/// that are close to it.
fn smooth(v: &[f32]) -> Vec<f32> {
    let most = v.iter().copied().fold(0.0, f32::max);
    let window = most * 0.25;
    (0..v.len())
        .map(|i| {
            let near: Vec<f32> = v[i.saturating_sub(1)..(i + 2).min(v.len())].iter().copied().filter(|x| (x - v[i]).abs() <= window).collect();
            near.iter().sum::<f32>() / near.len().max(1) as f32
        })
        .collect()
}

/// Speed second by second: speed so far, raw speed so far (dashed), the speed of each second (grey)
/// and slips (red crosses on the right scale).
fn chart(ui: &mut Ui, area: Rect, s: &Score, best: Option<f32>) {
    let n = s.at.len();
    let most = s.wpm_line.iter().chain(&s.raw_line).chain(&s.burst).copied().fold(10.0, f32::max);
    let mut top = (most / 10.0).ceil() * 10.0;
    if let Some(b) = best
        && b <= top + 20.0
        && b >= top - 20.0
    {
        top = top.max((b / 10.0).ceil() * 10.0 + 10.0);
    }
    let slips = s.errors.iter().copied().max().unwrap_or(0).max(1);
    let (x0, x1, y0, y1) = (area.x + 30.0, area.right() - 24.0, area.y + 6.0, area.bottom() - 22.0);
    for k in 0..=4 {
        let v = top * k as f32 / 4.0;
        let y = y1 - (y1 - y0) * k as f32 / 4.0;
        let col = ui.ink(if k == 0 { 0.22 } else { 0.07 });
        ui.fill(L::Ink, rect(x0, y - 0.5, x1 - x0, 1.0), 0.0, col);
        let t = format!("{v:.0}");
        let w = ui.width(&t, 10.5, 450.0);
        ui.text(L::Ink, &t, x0 - 7.0 - w, y + 3.5, 10.5, 450.0, 0.5);
    }
    for k in [0, slips] {
        let y = y1 - (y1 - y0) * k as f32 / slips as f32;
        ui.text_c(L::Ink, &k.to_string(), x1 + 7.0, y + 3.5, 10.5, 450.0, [RED[0], RED[1], RED[2], 0.7]);
    }
    let col = ui.ink(0.45);
    ui.text_c(L::Ink, tr("слов/мин", "wpm"), x0 - 26.0, area.y - 6.0, 10.5, 500.0, col);
    let w = ui.width(tr("ошибки", "errors"), 10.5, 500.0);
    ui.text_c(L::Ink, tr("ошибки", "errors"), x1 + 22.0 - w, area.y - 6.0, 10.5, 500.0, [RED[0], RED[1], RED[2], 0.6]);
    if n == 0 {
        return;
    }
    let end = s.at.last().copied().unwrap_or(1.0).max(1.0);
    let x = |t: f32| if n == 1 { (x0 + x1) / 2.0 } else { x0 + (x1 - x0) * (t - s.at[0]) / (end - s.at[0]).max(0.001) };
    let y = |v: f32| y1 - (y1 - y0) * (v / top).clamp(0.0, 1.0);
    let field = rect(x0, y0 - 2.0, x1 - x0, y1 - y0 + 4.0);
    // Seconds along the bottom.
    let every = (n / 10).max(1);
    let mut free = f32::MIN;
    for i in (0..n).step_by(every) {
        let t = if s.at[i].fract() == 0.0 { format!("{:.0}", s.at[i]) } else { format!("{:.1}", s.at[i]) };
        let w = ui.width(&t, 10.5, 450.0);
        // The last half second stands close to the whole one before: one number is enough.
        if x(s.at[i]) - w / 2.0 > free + 3.0 {
            ui.text(L::Ink, &t, x(s.at[i]) - w / 2.0, y1 + 16.0, 10.5, 450.0, 0.5);
            free = x(s.at[i]) + w / 2.0;
        }
    }
    if let Some(b) = best
        && b <= top
    {
        let yb = y(b);
        let col = ui.ink(0.25);
        let mut xx = x0;
        while xx < x1 {
            ui.fill(L::Ink, rect(xx, yb - 0.5, 4.0, 1.0), 0.0, col);
            xx += 8.0;
        }
    }
    let burst = smooth(&s.burst);
    let pts = |v: &[f32]| -> Vec<(f32, f32)> { v.iter().zip(&s.at).map(|(v, t)| (x(*t), y(*v))).collect() };
    let grey = ui.ink(0.3);
    path(ui, &pts(&burst), 3.0, grey, false, field);
    let accent = ui.accent_text(1.0);
    let raw = [accent[0], accent[1], accent[2], 0.6];
    path(ui, &pts(&s.raw_line), 2.0, raw, true, field);
    path(ui, &pts(&s.wpm_line), 3.0, accent, false, field);
    for (i, e) in s.errors.iter().enumerate() {
        if *e > 0 {
            let (px, py) = (x(s.at[i]), y1 - (y1 - y0) * *e as f32 / slips as f32);
            let w = ui.width("×", 15.0, 700.0);
            ui.text_c(L::Ink, "×", px - w / 2.0, py + 5.0, 15.0, 700.0, RED);
        }
    }
    // The second under the mouse.
    let mouse = ui.e.mouse;
    if field.grow(6.0).has(mouse) {
        let i = (0..n).min_by(|&a, &b| (x(s.at[a]) - mouse[0]).abs().total_cmp(&(x(s.at[b]) - mouse[0]).abs())).unwrap_or(0);
        let px = x(s.at[i]);
        let col = ui.ink(0.18);
        ui.fill(L::Ink, rect(px - 0.5, y0, 1.0, y1 - y0), 0.0, col);
        ui.fill(L::Ink, rect(px - 4.0, y(s.wpm_line[i]) - 4.0, 8.0, 8.0), 4.0, accent);
        let tip = format!(
            "{} {}\n{} {:.0}\n{} {:.0}\n{} {:.0}\n{} {}",
            s.at[i],
            tr("с", "s"),
            tr("слов/мин", "wpm"),
            s.wpm_line[i],
            tr("сырая", "raw"),
            s.raw_line[i],
            tr("в эту секунду", "burst"),
            s.burst[i],
            tr("ошибок", "errors"),
            s.errors[i]
        );
        ui.tip(tip, px, y(s.wpm_line[i]) - 6.0);
    }
}

/// A small round switch with an icon.
/// A small switch: an icon of the system font, or a few letters that say it plainly. When on, it
/// takes the highlight colour, with a mark dark or light enough to read on it.
fn chip(ui: &mut Ui, r: Rect, mark: &str, tip: &str, on: &mut bool) {
    let key = id(("chip", tip));
    let (held, click) = ui.press(key, r);
    if click {
        *on = !*on;
    }
    let k = ui.spring(key, if *on { 1.0 } else { 0.0 }, QUICK).clamp(0.0, 1.0);
    let o = ui.spring(key ^ 2, if ui.hover(r) { 1.0 } else { 0.0 }, QUICK).clamp(0.0, 1.0);
    let p = ui.spring(key ^ 4, if held { 1.0 } else { 0.0 }, QUICK);
    let (off, lit) = (ui.ink(0.09 + 0.08 * o), ui.accent(1.0));
    let fill: [f32; 4] = std::array::from_fn(|q| off[q] * (1.0 - k) + lit[q] * k);
    ui.fill(L::Ink, r.grow(o - 2.0 * p), 17.0, fill);
    let lum = 0.2126 * lit[0] + 0.7152 * lit[1] + 0.0722 * lit[2];
    let on_lit = if lum > 0.62 { [0.06, 0.06, 0.07, 1.0] } else { [1.0; 4] };
    let idle = ui.ink(0.85);
    let c: [f32; 4] = std::array::from_fn(|q| idle[q] * (1.0 - k) + on_lit[q] * k);
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let mut chars = mark.chars();
    match (chars.next(), chars.next()) {
        (Some(i), None) if ('\u{E000}'..='\u{F8FF}').contains(&i) => ui.icon(L::Ink, i, cx, cy, 15.0, c),
        _ => ui.center(L::Ink, mark, cx, cy + 5.0, 14.0, 650.0, c),
    }
    if ui.hover(r) {
        ui.tip(tip.to_string(), r.x + r.w / 2.0, r.y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<String> {
        s.split(' ').map(str::to_string).collect()
    }

    /// No letter ever comes out twice, whatever the settings: typed cleanly, mended by the person
    /// with Backspace, or erased and retyped by the program as its corrections do.
    #[test]
    fn a_pasted_list_can_be_typed() {
        assert_eq!(typable("• молоко ✔️ 🍞 №5 — «да»"), " молоко   №5 - \"да\"");
    }

    #[test]
    fn no_double_letters_in_any_settings() {
        let modes = [DrillMode::Time, DrillMode::Words, DrillMode::Duel, DrillMode::Clean, DrillMode::Weak, DrillMode::Custom, DrillMode::Sayings];
        let now = Instant::now();
        let feed = |t: &mut Test, s: &str| s.chars().for_each(|c| t.key(c, now));
        let mut checked = 0;
        for mode in modes {
            for help in [false, true] {
                for stop in 0..3u8 {
                    for no_backspace in [false, true] {
                        for need_yo in [false, true] {
                            let set = DrillSet { mode, help, stop, no_backspace, need_yo, ..Default::default() };
                            let r = rules(&set);
                            let words = words("привет как дела");
                            // Typed without a slip.
                            let mut t = Test::new(words.clone(), r);
                            feed(&mut t, "привет как дел");
                            assert_eq!(t.input[..2], ["привет ", "как "], "{mode:?} help={help} stop={stop} nb={no_backspace}");
                            assert_eq!(t.input[2], "дел");
                            // A slip mended by the person.
                            let mut t = Test::new(words.clone(), r);
                            feed(&mut t, "прк\u{8}ивет ");
                            if !r.no_backspace && r.stop != StopOn::Letter && !r.strict {
                                assert_eq!(t.input[0], "привет ", "{mode:?} help={help} stop={stop} nb={no_backspace}");
                            }
                            if r.stop == StopOn::Letter {
                                assert!(!t.input[0].contains("кк") && t.input[0].chars().count() <= 7, "{:?}", t.input);
                            }
                            // The program erases the word and types it anew before the space.
                            if help && helps(mode) {
                                let mut t = Test::new(words.clone(), r);
                                feed(&mut t, "првиет");
                                feed(&mut t, &"\u{8}".repeat(6));
                                feed(&mut t, "привет ");
                                assert_eq!(t.input[0], "привет ", "{mode:?} stop={stop} nb={no_backspace}");
                                assert!(t.good(0));
                            }
                            checked += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(checked, 7 * 2 * 3 * 2 * 2);
    }

    /// A whole test typed by synthetic keys: the slips reach the list sent to the profile, with
    /// corrections off and on.
    #[test]
    fn slips_of_a_whole_test() {
        let now = Instant::now();
        let feed = |t: &mut Test, s: &str| s.chars().for_each(|c| t.key(c, now));
        let set = DrillSet { mode: DrillMode::Words, words: 10, ..Default::default() };
        let mut t = Test::new(words("привет как дела у тебя сегодня"), rules(&set));
        feed(&mut t, "првиет как дила у тебя сегодня");
        assert!(t.done.is_some());
        assert_eq!(slips_of(&t, false, &[]), [("привет".to_string(), "првиет".to_string()), ("дела".into(), "дила".into())]);
        // With corrections: the program turned «првиет» into «привет» and «сеглдня» into «сегодня»,
        // and «дила» was left as it was.
        let help = DrillSet { help: true, ..set };
        let mut t = Test::new(words("привет как дела у тебя сегодня"), rules(&help));
        feed(&mut t, "првиет");
        feed(&mut t, &"\u{8}".repeat(6));
        feed(&mut t, "привет как дила у тебя сеглдня");
        feed(&mut t, &"\u{8}".repeat(7));
        feed(&mut t, "сегодня");
        assert!(t.done.is_some());
        let fixed = [("првиет".to_string(), "привет".to_string()), ("сеглдня".into(), "сегодня".into())];
        let got = slips_of(&t, true, &fixed);
        assert_eq!(got, [("привет".to_string(), "првиет".to_string()), ("дела".into(), "дила".into()), ("сегодня".into(), "сеглдня".into())]);
    }

    #[test]
    fn picked_words() {
        let pool: Pool = words("раз два три четыре пять").iter().collect();
        let mut dice = Dice(12345);
        let set = DrillSet { signs: true, digits: true, caps: true, ..Default::default() };
        let v = pick(&pool, 200, &set, &mut dice);
        assert_eq!(v.len(), 200);
        assert!(v[0].chars().next().unwrap().is_uppercase() || v[0].chars().next().unwrap().is_ascii_digit() || v[0].starts_with('('));
        assert!(v[199].ends_with(['.', '?', '!']));
        assert!(v.iter().any(|w| w.ends_with(',')) && v.iter().any(|w| w.starts_with(|c: char| c.is_ascii_digit())));
        // Punctuation without capitals stays in small letters.
        let small = pick(&pool, 100, &DrillSet { signs: true, ..Default::default() }, &mut dice);
        assert!(small.iter().all(|w| !w.chars().any(char::is_uppercase)));
        let mut text = DrillSet { text_signs: false, text_caps: false, ..Default::default() };
        assert_eq!(super::plain(words("Мир, труд — май! Кто-то"), &text), words("мир труд май кто-то"));
        text.text_caps = true;
        assert_eq!(super::plain(words("Мир, труд"), &text), words("Мир труд"));
        let plain = pick(&pool, 100, &Default::default(), &mut dice);
        assert!(plain.windows(3).all(|w| w[0] != w[1] && w[0] != w[2] && w[1] != w[2]));
    }

    #[test]
    fn weak_words_come_by_weight() {
        let pool: Pool = words("тот тут кот рот дом сом").iter().collect();
        let v = weighted(&pool, &['т'], 3000, &mut Dice(7));
        let tot = v.iter().filter(|w| *w == "тот").count();
        let kot = v.iter().filter(|w| *w == "кот").count();
        assert!(v.iter().all(|w| w.contains('т')));
        // «тот» has two of them, «кот» one.
        assert!(tot > kot, "{tot} {kot}");
    }

    #[test]
    fn books_can_be_typed() {
        for ru in [true, false] {
            let all = books(ru);
            assert!(all.len() > 500, "{}", all.len());
            for (from, text) in &all {
                assert!(!from.is_empty() && (100..500).contains(&text.chars().count()), "{text}");
                let plain = |c: char| c.is_ascii() && !c.is_ascii_digit() && !c.is_control() || is_ru(c) || matches!(c, 'ё' | 'Ё');
                assert!(text.chars().all(plain) && !text.contains("  "), "{text}");
            }
        }
    }

    #[test]
    fn the_first_slip_ends_a_run_without_slips_whatever_the_settings() {
        let now = Instant::now();
        for stop in 0..3u8 {
            let set = DrillSet { mode: DrillMode::Clean, stop, ..Default::default() };
            let mut t = Test::new(words("мама мыла раму"), rules(&set));
            "мамп".chars().for_each(|c| t.key(c, now));
            assert!(t.done.is_some(), "stop {stop}");
        }
    }

    /// Signs that no keyboard types become plain ones.
    #[test]
    fn a_pasted_text_can_be_typed() {
        assert_eq!(super::typable("«Ёж» — ну… и\u{a0}всё"), "\"Ёж\" - ну... и всё");
    }

    #[test]
    fn a_very_long_word_is_cut_into_pieces() {
        assert_eq!(super::pieces("кот"), ["кот"]);
        let long = "щ".repeat(60);
        let cut = super::pieces(&long);
        assert_eq!(cut.iter().map(|w| w.chars().count()).collect::<Vec<_>>(), [28, 28, 4]);
        assert_eq!(cut.concat(), long);
    }

    /// Unless asked for, «ё» never has to be typed: «е» is right in every mode, counts no slip and
    /// teaches the program nothing.
    #[test]
    fn e_is_enough_for_yo_everywhere() {
        let now = Instant::now();
        let modes = [DrillMode::Time, DrillMode::Words, DrillMode::Duel, DrillMode::Clean, DrillMode::Weak, DrillMode::Custom, DrillMode::Sayings];
        for mode in modes {
            for (help, stop) in [(false, 0), (false, 1), (false, 2), (true, 0)] {
                let set = DrillSet { mode, help, stop, ..Default::default() };
                let mut t = Test::new(words("ещё всё ёж Ёлка"), rules(&set));
                "еще все еж Елка".chars().for_each(|c| t.key(c, now));
                assert_eq!(t.finished() + (t.done.is_none() as usize), 4, "{mode:?} {help} {stop}");
                assert!((0..4).all(|i| t.good(i)) && t.missed.is_empty(), "{mode:?} {help} {stop}");
                assert_eq!(t.score(now + Duration::from_secs(5)).accuracy, 100.0, "{mode:?} {help} {stop}");
                assert!(slips_of(&t, help, &[]).is_empty());
                assert!(t.keys.iter().all(|k| k.0 != 'ё'));
            }
        }
    }

    #[test]
    fn the_rank_of_a_rating() {
        crate::set_lang(UiLang::Ru);
        assert_eq!(rank(0.0), ("Новичок", Some(550.0)));
        assert_eq!(rank(1700.0).0, "Знаток");
        assert_eq!(rank(10_000.0).1, None);
    }

    #[test]
    fn old_results_keep_their_kind() {
        let old = Run { day: 1, mode: DrillMode::Words, amount: 10, level: 4 + 1, ru: true, help: false, wpm: 60.0, accuracy: 90.0, words: 0, raw: 0.0, consistency: 0.0, seconds: 0.0, dict: 255, signs: false, digits: false };
        let k = Kind::of_run(&old);
        assert_eq!((k.dict, k.signs, k.digits), (2, true, false));
    }

    #[test]
    fn smoothing_keeps_spikes_apart() {
        assert_eq!(smooth(&[60.0, 60.0, 60.0]), [60.0, 60.0, 60.0]);
        let v = smooth(&[60.0, 0.0, 60.0]);
        assert_eq!(v[1], 0.0);
    }

    /// What a frame of the training page costs, drawn off screen. Nothing of the person is read:
    /// `AXELKEYS_DATA` must name a scratch folder.
    /// `cargo test -p axelkeys --profile tool -- --ignored page_costs --nocapture`
    #[test]
    #[ignore = "a measurement: requires DX12, AXELKEYS_MODEL and AXELKEYS_DATA"]
    fn page_costs() {
        use crate::gfx::Gfx;
        use crate::ui::Events;
        use std::sync::{Mutex, RwLock, mpsc::channel};
        use windows::Win32::UI::WindowsAndMessaging::*;
        assert!(std::env::var_os("AXELKEYS_DATA").is_some() && !store::dir().exists(), "an empty scratch folder");
        let data = crate::model::map(std::path::Path::new(&std::env::var("AXELKEYS_MODEL").unwrap())).unwrap();
        let engine = engine::Engine::open(data).unwrap();
        let mut settings = Settings::default();
        settings.welcomed = super::super::WELCOME;
        assert!(crate::SHARED
            .set(Shared {
                engine: Mutex::new(engine),
                me: Default::default(),
                settings: RwLock::new(settings),
                stats: Default::default(),
                gate: Default::default(),
                suggestion: Default::default(),
                requested: Default::default(),
                live: Default::default(),
                front: Default::default(),
                worker: channel().0,
                overlay: crate::shared::Overlay,
                probe: Mutex::new(channel().0),
                main_window: Default::default(),
                input_thread: Default::default(),
            })
            .is_ok());
        crate::set_lang(UiLang::Ru);
        let today = store::today();
        let mut drill = Drill { scale: 1, rating: 2000.0, ..Default::default() };
        for i in 0..400u32 {
            let (mode, amount) = [(DrillMode::Time, 30), (DrillMode::Words, 25)][i as usize % 2];
            let wpm = 40.0 + (i % 31) as f32;
            drill.runs.push(Run { day: today - i / 4, mode, amount, level: 0, ru: true, help: false, wpm, accuracy: 95.0, words: 0, raw: wpm, consistency: 70.0, seconds: 30.0, dict: 1, signs: false, digits: false });
            drill.days.insert(today - i / 4, 300);
        }
        store::save_drill(&drill);
        let inst = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap() };
        let name = windows::core::w!("STATIC");
        let hwnd = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), name, None, WS_POPUP, 0, 0, 1080, 740, None, None, Some(inst.into()), None).unwrap() };
        let gfx = Gfx::new(hwnd.0 as isize, inst.0 as isize, 1080, 740, false).unwrap();
        let mut ui = Ui::new(gfx, 1.0, 0.0, false);
        let step = |ui: &mut Ui, pages: &mut super::super::Pages, events: Events| {
            ui.begin(1080.0, 740.0, events, 1.0 / 60.0);
            pages.show(ui);
            ui.end();
        };
        use super::super::{Page, Pages};
        for (name, page, typing) in [("home", Page::Home, false), ("train", Page::Train, false), ("train typing", Page::Train, true), ("train scrolled", Page::Train, false), ("settings", Page::Settings, false)] {
            let mut pages = Pages::new(page);
            if name == "train scrolled" {
                step(&mut ui, &mut pages, Events::default());
                pages.scroll = 620.0;
            }
            for _ in 0..90 {
                step(&mut ui, &mut pages, Events::default());
            }
            if typing {
                let c = pages.trainer.upcoming()[0].chars().next().unwrap();
                step(&mut ui, &mut pages, Events { chars: vec![c], ..Default::default() });
                for _ in 0..90 {
                    step(&mut ui, &mut pages, Events::default());
                }
            }
            let mut best = [f64::MAX; 2];
            for _ in 0..5 {
                const N: u32 = 100;
                ui.g.wait();
                let (mut cpu, all) = (Duration::ZERO, Instant::now());
                for _ in 0..N {
                    let t = Instant::now();
                    step(&mut ui, &mut pages, Events::default());
                    cpu += t.elapsed();
                    ui.g.wait();
                }
                best[0] = best[0].min(all.elapsed().as_secs_f64() * 1000.0 / N as f64);
                best[1] = best[1].min(cpu.as_secs_f64() * 1000.0 / N as f64);
            }
            println!("{name}: {:.2} ms a frame, {:.2} ms of them before the card", best[0], best[1]);
        }
        // Pictures of the page at several places, for comparing two builds point by point.
        if let Ok(to) = std::env::var("AXELKEYS_SHOTS") {
            for keys in [false, true] {
                crate::write(&crate::shared().settings).drill.keys = keys;
                for scroll in [0.0f32, 150.0, 300.0, 450.0, 620.0, 800.0, 1000.0, 5000.0] {
                    let mut pages = Pages::new(Page::Train);
                    step(&mut ui, &mut pages, Events::default());
                    pages.scroll = scroll;
                    for _ in 0..150 {
                        step(&mut ui, &mut pages, Events::default());
                    }
                    std::fs::write(format!("{to}/t-{keys}-{scroll}.bgra"), ui.g.bgra()).unwrap();
                }
            }
        }
        // The whole dictionary: the page goes on drawing while it is gathered.
        {
            let mut s = crate::write(&crate::shared().settings);
            (s.drill.mode, s.drill.dict) = (DrillMode::Time, 4);
        }
        let start = Instant::now();
        let mut pages = Pages::new(Page::Train);
        let mut slowest = 0.0f64;
        let mut frames = 0;
        loop {
            let t = Instant::now();
            step(&mut ui, &mut pages, Events::default());
            slowest = slowest.max(t.elapsed().as_secs_f64() * 1000.0);
            frames += 1;
            if !pages.trainer.upcoming().is_empty() {
                break;
            }
            assert!(pages.trainer.busy(), "frames must keep coming");
            std::thread::sleep(Duration::from_millis(15));
            assert!(start.elapsed() < Duration::from_secs(60));
        }
        println!("whole dictionary: words after {} ms, {frames} frames, the slowest {slowest:.1} ms", start.elapsed().as_millis());
        assert_eq!(pages.trainer.upcoming().len(), 100);
        let t = Instant::now();
        pages = Pages::new(Page::Train);
        step(&mut ui, &mut pages, Events::default());
        println!("again: {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(pages.trainer.upcoming().len(), 100);
        unsafe { DestroyWindow(hwnd).unwrap() };
    }

    /// The same words in the same order as at once, and the engine is never held for long.
    #[test]
    #[ignore = "requires AXELKEYS_MODEL"]
    fn a_dictionary_gathered_in_pieces() {
        let data = crate::model::map(std::path::Path::new(&std::env::var("AXELKEYS_MODEL").unwrap())).unwrap();
        let engine = Mutex::new(Engine::open(data).unwrap());
        for ru in [true, false] {
            for count in DICTS {
                let t = Instant::now();
                let whole = lock(&engine).frequent(ru, count);
                let at_once = t.elapsed();
                let mut held = Duration::ZERO;
                let mut last = Instant::now();
                let t = Instant::now();
                let pool = gather(&engine, ru, count, || {
                    held = held.max(last.elapsed());
                    last = Instant::now();
                });
                println!(
                    "{} {count}: {} words, at once {:.1} ms, in pieces {:.1} ms, held at most {:.1} ms, {} KB",
                    if ru { "ru" } else { "en" },
                    pool.len(),
                    at_once.as_secs_f64() * 1000.0,
                    t.elapsed().as_secs_f64() * 1000.0,
                    held.as_secs_f64() * 1000.0,
                    pool.size() / 1024
                );
                assert!(pool.iter().eq(whole.iter().map(String::as_str)));
            }
        }
    }
}
