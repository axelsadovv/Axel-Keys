//! What can be settled only between words: a word typed twice, a missing comma, `он приехала`,
//! `одеть куртку`. Everything here looks back from the word that was just finished.
use super::look::Before;
use super::*;

// Limit automatic edits to a small set of common, unambiguous contexts.
// Initial letters alone cannot predict pronunciation (hour, university, one).
fn english_pair(previous: &str, now: &str) -> Option<&'static str> {
    let (lead, word, _) = core(now);
    if !lead.is_empty() || !word.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    match (previous.to_ascii_lowercase().as_str(), word) {
        ("a", "apple" | "orange" | "example" | "idea" | "answer" | "interesting" | "important"
            | "excellent" | "easy" | "hour" | "honest" | "umbrella" | "email" | "error") => Some("an"),
        ("an", "good" | "great" | "new" | "small" | "big" | "different" | "useful" | "unique"
            | "university" | "user" | "book" | "car" | "problem" | "question") => Some("a"),
        ("their" | "they're" | "they’re", "is" | "are" | "was" | "were" | "exists") => Some("there"),
        _ => None,
    }
}

/// Nobody says these twice on purpose. `что что`, `очень очень`, `да да` may be meant.
const TWICE: &[&str] = &[
    "и", "в", "на", "с", "к", "по", "за", "от", "из", "у", "о", "для", "но", "или", "если", "при", "до", "без", "под",
    "над", "про", "через", "об", "со", "во", "он", "она", "они", "мы", "вы", "ты", "я", "его", "ее", "их", "это",
    "этот", "эта", "эти", "этого", "мне", "меня", "тебя", "тебе", "нас", "вас", "нам", "вам", "был", "была", "было",
    "были", "будет", "буду", "быть", "бы", "же", "ли", "чтобы", "потому", "который", "которая", "которые", "которое",
    "когда", "уже", "хочу", "может", "могу", "есть", "the", "a", "an", "to", "of", "in", "is", "and", "for", "with",
    "it", "this", "be", "are", "was", "at", "by", "from", "as", "or", "on", "you", "we", "they", "he", "she", "i",
    "my", "your", "will", "can", "if", "but",
];

/// Words that often follow a comma, and how sure the model must be of it. The numbers come from
/// `train/commas.py`: with them 98 or 99 of 100 commas stand where good writers put them.
const COMMA: &[(&str, f32)] = &[
    ("но", -1.0),
    ("а", -1.5),
    ("что", 1.6),
    ("чтобы", 0.0),
    ("чтоб", 0.0),
    ("если", 1.6),
    ("когда", 1.2),
    ("хотя", 2.9),
    ("поэтому", 1.0),
    ("зато", 1.0),
    ("где", 2.3),
    ("который", 1.6),
    ("которая", 1.6),
    ("которое", 1.6),
    ("которые", 1.6),
    ("которого", 1.6),
    ("которой", 1.6),
    ("которых", 1.6),
    ("которую", 1.6),
    ("которому", 1.6),
    ("которым", 1.6),
    ("потому что", 0.0),
    ("так как", 2.1),
];

/// `если хочешь то приходи`: `то` that answers one of these takes a comma, when the model agrees.
/// It is settled by the word after `то`, which tells it from `то время` and `то же самое`.
const IF: &[&str] = &["если", "раз", "когда"];
/// Before `то` these make it a part of its own words: `это то`, `не то`, `на то`, `за то`.
const BEFORE_TO: &[&str] = &[
    "это", "этом", "этого", "не", "а", "и", "что", "чем", "как", "кто", "где", "куда", "когда", "если", "раз", "какой",
    "такой", "то", "вот", "все", "на", "за", "для", "от", "при", "в", "с", "о", "об", "про", "к", "по", "у", "из", "до",
    "без", "под", "над", "через", "перед", "между", "именно", "только", "или",
];
/// After `то` these make it a word of their own: `то же`, `то самое`, `то ли`, `то есть`, and
/// `увидел то, что случилось`.
const AFTER_TO: &[&str] = &["же", "самое", "ли", "есть", "бы", "то", "что"];
/// How sure the model must be of a comma before such a `то`.
pub const THEN: f32 = 1.0;

/// The sentence so far holds a condition: `если …`.
pub(super) fn conditional(text: &str) -> bool {
    let sentence = text.rsplit(['.', '!', '?', '…', ';', '\n']).next().unwrap_or("");
    sentence.split_whitespace().any(|w| IF.contains(&fold(w.trim_matches(|c: char| !c.is_alphanumeric())).as_str()))
}

/// A condition is open in this sentence, and a word has been said after it.
fn answers(line: &str) -> bool {
    let sentence = line.rsplit(['.', '!', '?', '…', ';']).next().unwrap_or("");
    let words: Vec<String> =
        sentence.split_whitespace().map(|w| fold(w.trim_matches(|c: char| !c.is_alphanumeric()))).collect();
    let Some(last) = words.last() else { return false };
    if BEFORE_TO.contains(&last.as_str()) {
        return false;
    }
    // Not the first `то` of the condition, and something stands between `если` and this one.
    words[..words.len() - 1].iter().rposition(|w| IF.contains(&w.as_str())).is_some_and(|at| {
        !sentence.split_whitespace().skip(at).any(|w| fold(w) == "то" || fold(w) == "то,")
    })
}

/// Introductory words that open a sentence and take a comma after them, and how sure the model must
/// be. `Кстати я видел` -> `Кстати, я видел`; `Кажется странным` stays, the model knows it.
pub const INTRO: &[(&str, f32)] = &[
    ("кстати", 1.5),
    ("короче", 2.0),
    ("наверное", 2.0),
    ("наверно", 2.0),
    ("конечно", 2.5),
    ("кажется", 2.5),
    ("во-первых", 1.0),
    ("во-вторых", 1.0),
    ("в-третьих", 1.0),
    ("видимо", 2.0),
    ("пожалуй", 2.5),
    ("естественно", 2.5),
    ("безусловно", 2.5),
    ("по-моему", 1.5),
    ("по-видимому", 1.5),
];

/// Greetings and thanks before or after a name: `Привет Саша` -> `Привет, Саша`.
/// `извини`, `слушай` take a name as their object (`извини Ивана`), so they are not here.
const GREET: &[&str] = &["привет", "спасибо", "здравствуй", "здравствуйте"];
/// A name that is called, not talked about: `Саша`, `Иван`, `Андрей`, never `Саше` or `Ивану`.
fn called(name: &str) -> bool {
    !name.ends_with(['у', 'ю', 'е', 'и', 'ы']) && !name.ends_with("ом") && !name.ends_with("ой")
}
/// The model only has to not object: the rules have already made sure.
pub const SURE: f32 = -1.0;
/// After an introductory word these leave no doubt: `Кстати я`, `Конечно нет`.
const OPENED: &[&str] = &["я", "ты", "он", "она", "оно", "мы", "вы", "они", "это", "да", "нет"];

/// Words that may stand between the pronoun and its verb.
const BETWEEN: &[&str] = &[
    "не", "уже", "еще", "тоже", "бы", "так", "просто", "сегодня", "вчера", "потом", "сразу", "всегда", "никогда",
    "опять", "снова", "вообще", "даже", "только", "тогда", "там", "тут", "мне", "тебе", "ему", "ей", "нам", "вам", "им",
    "меня", "тебя", "нас", "вас", "очень", "долго", "давно", "недавно", "наконец", "реально", "походу", "кажется",
    "точно", "сильно", "быстро", "поздно", "рано", "случайно", "сам", "сама", "сами", "ничего", "все", "это",
];

/// The wrong forms of a verb and the right ones. The accent and the ending stay.
const WORDS: &[(&str, &str)] = &[
    ("хочем", "хотим"),
    ("хочете", "хотите"),
    ("хочут", "хотят"),
    ("ложить", "класть"),
    ("ложу", "кладу"),
    ("ложит", "кладет"),
    ("ложим", "кладем"),
    ("ложите", "кладите"),
    ("ложат", "кладут"),
    ("ложил", "клал"),
    ("ложила", "клала"),
    ("ложили", "клали"),
    ("поклал", "положил"),
    ("поклала", "положила"),
    ("покласть", "положить"),
    ("ездиют", "ездят"),
    ("бегит", "бежит"),
    ("текет", "течет"),
    ("пекет", "печет"),
    ("жгет", "жжет"),
    ("ехай", "езжай"),
    ("ехайте", "езжайте"),
    ("ихний", "их"),
    ("ихняя", "их"),
    ("ихнее", "их"),
    ("ихние", "их"),
    ("ихнего", "их"),
    ("ихней", "их"),
    ("ихних", "их"),
    ("ихнему", "их"),
    ("евоный", "его"),
    ("евонный", "его"),
    ("ейный", "ее"),
    ("ложь-ка", "положи-ка"),
];

const DRESS: &[(&str, &str)] = &[
    ("одеть", "надеть"),
    ("одел", "надел"),
    ("одела", "надела"),
    ("одели", "надели"),
    ("одень", "надень"),
    ("оденьте", "наденьте"),
    ("одену", "надену"),
    ("оденешь", "наденешь"),
    ("оденет", "наденет"),
    ("оденем", "наденем"),
    ("оденете", "наденете"),
    ("оденут", "наденут"),
    ("одев", "надев"),
    ("одевать", "надевать"),
    ("одеваю", "надеваю"),
    ("одеваешь", "надеваешь"),
    ("одевает", "надевает"),
    ("одеваем", "надеваем"),
    ("одевают", "надевают"),
    ("одевал", "надевал"),
    ("одевала", "надевала"),
    ("одевали", "надевали"),
    ("одевай", "надевай"),
    ("одевайте", "надевайте"),
];

/// Things that are put on. A person is dressed (`одеть ребенка`), clothes are put on.
const CLOTHES: &[&str] = &[
    "куртку", "шапку", "пальто", "штаны", "джинсы", "платье", "носки", "футболку", "перчатки", "шарф", "кофту", "свитер",
    "рубашку", "ботинки", "кроссовки", "туфли", "сапоги", "очки", "маску", "костюм", "кольцо", "брюки", "юбку",
    "колготки", "тапки", "тапочки", "шубу", "трусы", "шорты", "пиджак", "галстук", "кепку", "варежки", "шлем",
    "наушники", "часы", "форму", "плащ", "худи", "толстовку", "пижаму", "халат", "пуховик", "майку", "ремень", "браслет",
    "сережки", "серьги", "жилет", "жилетку", "бронежилет", "рюкзак", "капюшон", "каблуки", "линзы", "корону", "презерватив",
    "лифчик", "купальник", "чулки", "рукавицы", "фартук", "лыжи", "коньки", "ошейник", "намордник", "поводок", "одежду",
    "обувь", "кеды", "водолазку", "блузку", "бусы", "цепочку", "шляпу", "панамку", "респиратор",
];

/// Pairs that are two words long.
const PAIRS: &[(&str, &str, &str)] = &[
    ("более", "лучше", "лучше"),
    ("более", "хуже", "хуже"),
    ("не", "разу", "ни разу"),
    ("иметь", "ввиду", "иметь в виду"),
    ("имею", "ввиду", "имею в виду"),
    ("имеешь", "ввиду", "имеешь в виду"),
    ("имеет", "ввиду", "имеет в виду"),
    ("имеете", "ввиду", "имеете в виду"),
    ("имел", "ввиду", "имел в виду"),
    ("имела", "ввиду", "имела в виду"),
    ("имели", "ввиду", "имели в виду"),
    ("имей", "ввиду", "имей в виду"),
    ("имейте", "ввиду", "имейте в виду"),
    ("имеется", "ввиду", "имеется в виду"),
    ("имелось", "ввиду", "имелось в виду"),
];

const SPANS: &[&str] = &[
    "дня", "недели", "месяца", "года", "часа", "суток", "минуты", "минут", "часов", "дней", "лет", "недель", "месяцев",
    "двух", "трех", "нескольких", "всего", "многих", "этого", "получаса", "секунды", "секунд", "жизни", "ночи",
];

/// The last plain words of a line, nearest first, with where each begins. A sign ends the walk.
fn tail(line: &str) -> Vec<(usize, &str)> {
    let mut v = vec![];
    let mut end = line.len();
    while v.len() < 5 {
        let Some(rest) = line[..end].strip_suffix(' ') else { break };
        let at = rest.rfind(char::is_whitespace).map_or(0, |i| i + rest[i..].chars().next().map_or(1, char::len_utf8));
        let w = &rest[at..];
        if word_lang(w).is_none() {
            break;
        }
        v.push((at, w));
        end = at;
    }
    v
}

fn find<'a>(table: &'a [(&str, &'a str)], w: &str) -> Option<&'a str> {
    table.iter().find(|x| x.0 == w).map(|x| x.1)
}

/// `петровна`, `сергеевичем`, but not `королевич`.
fn fathers(w: &str) -> bool {
    const ENDS: &[&str] = &[
        "ович", "овича", "овичу", "овичем", "овиче", "евич", "евича", "евичу", "евичем", "евиче", "овна", "овны", "овне",
        "овну", "овной", "евна", "евны", "евне", "евну", "евной", "инична", "иничны", "иничне", "иничну", "иничной",
        "ильич", "ильича", "ильичу", "ильичом", "кузьмич", "кузьмича",
    ];
    w.chars().count() >= 5
        && ENDS.iter().any(|e| w.ends_with(e))
        && !["корол", "цар", "княж", "попов", "ровн", "верховн"].iter().any(|b| w.starts_with(b))
}

fn wear(shape: Case, w: String) -> String {
    match shape {
        Case::Title => title(&w),
        Case::Upper if w.chars().count() > 1 => w.to_uppercase(),
        _ => w,
    }
}

/// Words of saying, thinking and feeling: a `что` after them always begins a new clause.
const SAYS: &str = "\
    боюсь верю видев видел видела видели видеть видим видит видите видишь видно видя видят вижу \
    впечатление вспомнил вспомнила вспомнили вспомнит вспомните вспомнишь вспомню выяснил выяснили \
    выяснилось выясняется говорил говорила говорили говорим говорит говорите говорить говоришь говорю \
    говоря говорят докажет докажи докажите докажу докажут доказав доказал доказала доказали доказано \
    доказать дошло думаем думает думаете думаешь думал думала думали думать думаю думают думая жалею \
    жаль заметил заметила заметили заметить заявил заявила заявили заявляет заявляют знаем знает знаете \
    знаешь знал знала знали знать значит знаю знают зная известно кажется казалось клянусь надеемся \
    надеется надеюсь надеются надеялась надеялся написал написала написали написано обещает обещал \
    обещала обещали обещаю означает оказалось оказывается очевидно ощущение писал писала писали писано \
    пишет пишу пишут поговорил поговорила поговорили поговорим поговорит поговорите поговорить \
    поговоришь поговорю поговорят подозреваю подумай подумайте подумал подумала подумали подумать \
    подумаю покажется показалось получается получалось получилось помнил помнила помнили помнит помните \
    помнишь помню понимаем понимает понимаете понимаешь понимал понимала понимали понимать понимаю \
    понимают понимая поняв понял поняла поняли понятно понять рад рада рады рассказывает рассказывал \
    рассказывала рассказывали рассказывают решил решила решили скажет скажи скажите скажу скажут сказав \
    сказал сказала сказали сказано сказать слышал слышала слышали сообщает сообщают сообщил сообщила \
    сообщили считаем считает считаете считается считаешь считал считала считали считать считаю считают \
    считая тем том тому уверен уверена уверено уверены увидев увидел увидела увидели увидеть увидим \
    увидит увидите увидишь увидя увидят увижу узнав узнаем узнает узнаете узнаешь узнал узнала узнали \
    узнать узнаю узнают чувство ясно";
/// How sure the model must be of a comma after one of them.
const SAID: f32 = -1.0;

/// `приехала` -> masculine, feminine, neuter and plural, and which of them it is.
fn past(w: &str) -> Option<([String; 4], usize)> {
    let (body, reflexive) = match w.strip_suffix("ся").or(w.strip_suffix("сь")) {
        Some(b) => (b, true),
        None => (w, false),
    };
    let (stem, which) = if let Some(s) = body.strip_suffix("ла") {
        (s, 1)
    } else if let Some(s) = body.strip_suffix("ло") {
        (s, 2)
    } else if let Some(s) = body.strip_suffix("ли") {
        (s, 3)
    } else {
        (body.strip_suffix('л')?, 0)
    };
    // `пришел` and `пришла`.
    let stem = if which == 0 && stem.ends_with("ше") { &stem[..stem.len() - 'е'.len_utf8()] } else { stem };
    let last = stem.chars().next_back()?;
    if stem.chars().count() < 2 {
        return None;
    }
    let masculine = match last {
        'ш' => format!("{stem}ел"),
        'а' | 'е' | 'и' | 'о' | 'у' | 'ы' | 'я' => format!("{stem}л"),
        _ => stem.to_string(),
    };
    let end = |s: String, vowel: bool| if !reflexive { s } else { s + if vowel { "сь" } else { "ся" } };
    Some((
        [
            end(masculine, false),
            end(format!("{stem}ла"), true),
            end(format!("{stem}ло"), true),
            end(format!("{stem}ли"), true),
        ],
        which,
    ))
}

/// A rule put this form in place of the typed one, and the next word is no reason to take it back.
fn settled(typed: &str, shown: &str) -> bool {
    typed != shown
        && (find(WORDS, typed) == Some(shown)
            || find(DRESS, typed) == Some(shown)
            || past(typed).is_some_and(|(forms, _)| forms.iter().any(|f| f == shown)))
}

/// `надо учится` -> `учиться`, `мне нравиться` -> `нравится`: only where the word right before
/// leaves no choice. `может`, `стоит`, `надеюсь` and `начало` do leave one: `может получится`.
fn reflexive(before: &str, w: &str) -> Option<String> {
    let clause = before.trim_end_matches([' ', '\t']).rsplit(['.', ',', '!', '?', ':', ';', '\n', '—']).next()?;
    let mut head = clause.split_whitespace().rev().map(fold).filter(|x| x != "не").take(5).collect::<Vec<_>>();
    if head.is_empty() {
        return None;
    }
    let open = |x: &String| {
        matches!(
            x.as_str(),
            "что" | "кто" | "где" | "как" | "когда" | "куда" | "кому" | "чего" | "сколько" | "какой" | "какая" | "какие" | "если" | "все" | "всё"
        )
    };
    let governs = |x: &String| {
        matches!(
            x.as_str(),
            "хочу" | "хочет" | "хотим" | "хочешь" | "хотят" | "хотите" | "хотел" | "хотела" | "хотели" | "хотелось" | "хочется"
                | "надо" | "нужно" | "нельзя" | "можно" | "должен" | "должна" | "должны" | "должно" | "решил" | "решила" | "решили"
                | "буду" | "будем" | "будут" | "будет" | "будешь" | "будете" | "могу" | "можем" | "могут" | "мог" | "могла" | "могли"
                | "стал" | "стала" | "стали" | "начал" | "начала" | "начали" | "перестал" | "перестала" | "перестали"
                | "пытался" | "пыталась" | "пытались" | "собираюсь" | "собирается" | "придется" | "придётся" | "пришлось"
        )
    };
    if governs(&head[0]) {
        // `все что нужно находится там`: a clause of its own that ends here.
        if head[1..].iter().any(open) {
            return None;
        }
        if let Some(stem) = w.strip_suffix("тся") {
            return Some(format!("{stem}ться"));
        }
        let stem = w.strip_suffix("цца").or_else(|| w.strip_suffix("ца"))?;
        return stem.ends_with(['и', 'а', 'я', 'е', 'у']).then(|| format!("{stem}ться"));
    }
    let modal = |x: &String| governs(x) || matches!(x.as_str(), "может" | "можешь" | "можете" | "стало" | "начало" | "должно" | "чтобы" | "чтоб");
    if head.iter().any(modal) {
        return None;
    }
    // Things do not want anything: `оно становиться` is no infinitive.
    if matches!(head[0].as_str(), "оно" | "который" | "которая" | "которое") {
        return w.strip_suffix("ться").filter(|s| s.ends_with(['и', 'е'])).map(|s| format!("{s}тся"));
    }
    while head.len() > 1 && matches!(head[0].as_str(), "так" | "очень" | "тоже" | "уже" | "больше" | "это" | "всегда") {
        head.remove(0);
    }
    if matches!(head[0].as_str(), "мне" | "ему" | "ей" | "нам" | "тебе" | "им" | "вам") {
        return match w {
            "нравиться" | "нравица" | "нравицца" => Some("нравится".into()),
            "сница" => Some("снится".into()),
            _ => None,
        };
    }
    None
}

/// A real word that cannot stand in its phrase, where the word meant is beyond doubt. Anything that
/// could also be right is left alone: `the from field`, `if it is higher then we wait`,
/// `строительная кампания`.
fn phrase(before: &str, w: &str) -> Option<&'static str> {
    if !matches!(w, "компания" | "кампания" | "affect" | "advise" | "from" | "loose" | "their" | "then") {
        return None;
    }
    let clause = before.rsplit(['.', '!', '?', '\n']).next().unwrap_or(before);
    let mut words = clause.split_whitespace().rev().map(fold);
    let prev = words.next()?;
    let prior = words.next().unwrap_or_default();
    let prior = prior.as_str();
    Some(match (prev.as_str(), w) {
        ("предвыборная" | "избирательная" | "посевная" | "призывная" | "агитационная", "компания") => "кампания",
        ("управляющая", "кампания") => "компания",
        ("took" | "taken", "affect") => "effect",
        ("some" | "any", "advise") if matches!(prior, "need" | "needs" | "needed" | "want" | "give" | "gave" | "get") => "advice",
        ("the", "from") if matches!(prior, "sign" | "signed") => "form",
        ("to", "loose") if matches!(prior, "afford" | "want" | "wants" | "wanted" | "going" | "hate" | "expect" | "about") => "lose",
        ("right", "their") if matches!(prior, "stay" | "stand" | "stood" | "standing" | "sit" | "sitting" | "wait" | "waiting") => {
            "there"
        }
        // `if it is higher then stop`, `it was better then`: a real `then`.
        ("better" | "worse" | "higher" | "lower" | "faster" | "slower" | "cheaper" | "safer" | "bigger" | "smaller", "then")
            if matches!(prior, "is" | "are" | "looks" | "seems")
                && !words.any(|x| matches!(x.as_str(), "if" | "when" | "whenever" | "once" | "unless" | "until" | "while" | "as")) =>
        {
            "than"
        }
        _ => return None,
    })
}

impl Engine {
    /// Everything that should change now that `chunk` is finished: the word itself and, if the
    /// new word settles something, what stands before it. `last` is the word before this one.
    pub fn finish_word(
        &mut self,
        f: &Field,
        last: Option<Before>,
        chunk: &str,
        me: &Personal,
        o: &Options,
    ) -> Option<Fix> {
        let (lead, word, end) = core(chunk);
        // `getName()` is code, `O'Neil` and `d'Artagnan` are names: nothing to put right there.
        if chunk.ends_with("()")
            || word.contains(['\'', '’'])
                && case_of(word) != Case::Upper
                && word.chars().skip(1).any(char::is_uppercase)
        {
            return None;
        }
        // A sign key inside a Russian word typed with a slip of the layout: `gри;ок` is no word.
        if o.layout
            && o.mixed_layout
            && chunk.contains([',', ';'])
            && (5..=34).contains(&chunk.chars().count())
            && chunk.chars().any(is_ru)
            && chunk.chars().any(is_en)
            && chunk.chars().all(|c| is_ru(c) || is_en(c) || matches!(c, ',' | ';'))
            && matches!(case_of(chunk), Case::Lower | Case::Title)
            && self.lists.own(&fold(chunk)).is_none()
        {
            let mut t = keys::to_ru(chunk);
            let common = |id| self.vocab.log_count(id) >= 9.0 && self.vocab.flag(id) == 0;
            if self.vocab.is_valid(&fold(&t)) && self.vocab.id(&fold(&t)).is_some_and(common) && self.safe_automatic_text(&t) {
                if o.capitals && self.sentence_start(f) {
                    t = title(&t);
                }
                return Some(Fix { back: 0, text: t, kind: Kind::Layout, layout: None });
            }
        }
        let foreign = o.ukrainian && self.ukrainian(f.before, &fold(word));
        if o.grammar && !foreign && lead.is_empty() && !is_junk_chunk(chunk) && matches!(case_of(word), Case::Lower | Case::Title) {
            let w = fold(word);
            if (w.ends_with("ся") || w.ends_with("ца") && !self.vocab.is_valid(&w) || w == "нравица")
                && !self.settled_word(&w, me)
                && !self.lists.keeps(&w, o.common_short)
                && let Some(t) = reflexive(f.before, &w)
                && self.vocab.is_valid(&t)
                && !self.vocab.unfit(&t)
                && self.safe_automatic_text(&t)
            {
                return Some(Fix { back: 0, text: format!("{}{end}", wear(case_of(word), t)), kind: Kind::Grammar, layout: None });
            }
        }
        if o.grammar
            && !foreign
            && lead.is_empty()
            && case_of(word) == Case::Lower
            && !self.settled_word(&fold(word), me)
            && let Some(right) = phrase(f.before, &fold(word))
        {
            return Some(Fix { back: 0, text: format!("{right}{end}"), kind: Kind::Grammar, layout: None });
        }
        let spelling = || {
            let folded = fold(word);
            // `купил театральную ложу`: the balcony, not the wrong verb.
            let before = fold(f.before.split_whitespace().next_back().unwrap_or(""));
            let balcony = folded == "ложу"
                && (before.ends_with("ую")
                    || before.ends_with("юю")
                    || matches!(before.as_str(), "в" | "на" | "за" | "через" | "эту" | "ту" | "свою" | "мою" | "нашу" | "вашу"));
            find(WORDS, &folded).filter(|_| self.lists.own(&folded).is_none() && !balcony)
        };
        if o.grammar
            && !foreign
            && lead.is_empty()
            && case_of(word) != Case::Mixed
            && let Some(right) = spelling()
        {
            // Before the search for slips, which would find `лежит` in `ложит`.
            let right = if o.yo { self.vocab.yo(right).unwrap_or(right) } else { right };
            let mut text = wear(case_of(word), right.to_string());
            if o.capitals && self.sentence_start(f) && case_of(&text) == Case::Lower {
                text = title(&text);
            }
            return Some(Fix { back: 0, text: format!("{text}{end}"), kind: Kind::Grammar, layout: None });
        }
        let fix = self.correct(f, chunk, me, o);
        if fix.as_ref().is_some_and(|x| x.back > 0 || x.kind == Kind::Layout)
            || chunk.chars().count() > 34
            || looks_secret(chunk)
            || is_junk_chunk(chunk)
        {
            return fix;
        }
        let from = f.before.rfind('\n').map_or(0, |i| i + 1);
        let (above, mut line) = (&f.before[..from], f.before[from..].to_string());
        let mut kind = fix.as_ref().map(|x| x.kind);
        let mut now = fix.as_ref().map_or(chunk.to_string(), |x| x.text.clone());
        let field = |line: &str| format!("{above}{line}");
        // The rules below are Russian ones.
        // A rule changed the word before: the next word is no reason to take that back.
        let settled = last.is_some_and(|x| {
            let (typed, shown) = (fold(x.typed), fold(x.shown));
            let before = f.before.trim_end().strip_suffix(x.shown);
            typed != shown
                && (o.grammar && settled(&typed, &shown)
                    || o.grammar && before.and_then(|b| reflexive(b, &typed)).is_some_and(|w| w == shown)
                    || o.grammar && before.and_then(|b| phrase(b, &typed)).is_some_and(|w| w == shown)
                    || self.stem(&typed, Lang::Ru, me).is_some_and(|w| fold(&w) == shown))
        });

        if o.second_look
            && o.typos
            && !foreign
            && let Some(last) = last
            && !self.lists.keeps(&fold(last.typed), o.common_short)
            && !settled
            && let Some(at) = line.strip_suffix(' ').and_then(|l| l.strip_suffix(last.shown)).map(str::len)
            && !line[..at].ends_with(|c: char| c.is_alphanumeric() || c == '-')
            && let Some(next) = core(&now).1.split(' ').next()
            && let Some(better) =
                self.second_look(&Field { before: &field(&line[..at]), ..*f }, last, next, me, o)
            && better != last.shown
        {
            line.truncate(at);
            line.push_str(&better);
            line.push(' ');
            kind = kind.or(Some(Kind::Typo));
            // With the right word before it, this one may read differently too.
            let context = field(&line);
            let again = self.correct(&Field { before: &context, ..*f }, chunk, me, o);
            now = again.filter(|x| x.back == 0).map_or(chunk.to_string(), |x| x.text);
        }
        if o.layout
            && let Some(last) = last
            && self.of_again(f, above, &mut line, &now, last)
        {
            kind = kind.or(Some(Kind::Layout));
        }
        if o.typos && o.hyphens && !foreign && self.join_po(f, above, &mut line, &now, me) {
            kind = kind.or(Some(Kind::Typo));
        }
        if o.grammar && !foreign && self.grammar(f, above, &mut line, &mut now, me, o) {
            kind = kind.or(Some(Kind::Grammar));
        }
        if o.names && self.patronymic(&mut line, &mut now) {
            kind = kind.or(Some(Kind::Capital));
        }
        if o.doubles && doubled(&mut line, &mut now) {
            kind = kind.or(Some(Kind::Double));
        }
        if o.commas && self.comma(f, above, &mut line, &now, me) {
            kind = kind.or(Some(Kind::Comma));
        }
        // With everything else done, the word before is weighed once more.
        if o.second_look
            && o.typos
            && !foreign
            && self.rules.choose_later < 50.0
            && let Some(last) = last
            && !self.lists.keeps(&fold(last.typed), o.common_short)
            && !settled
            && let Some(rest) = line.strip_suffix(' ')
        {
            let at = rest.rfind(' ').map_or(0, |i| i + 1);
            let (lead, stands, end) = core(&rest[at..]);
            if lead.is_empty()
                && end.is_empty()
                && !stands.is_empty()
                && case_of(stands) != Case::Mixed
                && (stands == last.shown || fold(stands) == fold(last.typed))
            {
                let stands = stands.to_string();
                let context = field(&rest[..at]);
                let asked = Field { before: &context, ..*f };
                let now_stands = Before { typed: last.typed, shown: &stands };
                if let Some(word) = self.chosen_again(&asked, now_stands, core(&now).1, me, o) {
                    line.truncate(at);
                    line.push_str(&word);
                    line.push(' ');
                    kind = kind.or(Some(Kind::Typo));
                }
            }
        }
        // `все равно` is clear only now that the second word is here.
        if o.yo
            && !foreign
            && self.lists.own("все").is_none()
            && !me.habits.doubts("все")
            && core(&now).0.is_empty()
            && core(&now).1 == "равно"
            && let Some(rest) = line.strip_suffix(' ')
            && matches!(rest.rsplit(char::is_whitespace).next(), Some("все" | "Все"))
        {
            line.truncate(rest.len() - 'е'.len_utf8());
            line.push_str("ё ");
            kind = kind.or(Some(Kind::Yo));
        }
        if o.english_grammar
            && !foreign
            && line == &f.before[from..]
            && let Some(last) = last
            && last.typed.eq_ignore_ascii_case(last.shown)
            && matches!(case_of(last.shown), Case::Lower | Case::Title)
            && let Some(prefix) = line.strip_suffix(' ').and_then(|s| s.strip_suffix(last.shown))
            && (prefix.is_empty() || prefix.ends_with(' '))
            && !self.lists.keeps(&fold(last.typed), o.common_short)
            && !me.knows(&fold(last.typed))
            && let Some(replacement) = english_pair(last.shown, &now)
            && self.safe_automatic_text(replacement)
        {
            // Keep the entire article in the edit. For a -> an, trimming the
            // common prefix would make this look like a space-only edit to IBus.
            let previous = wear(case_of(last.shown), replacement.to_string());
            return Some(Fix {
                back: last.shown.chars().count() + 1,
                text: format!("{previous} {now}"),
                kind: Kind::Grammar,
                layout: None,
            });
        }
        let was = &f.before[from..];
        let same: usize = was.chars().zip(line.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum();
        let back = was[same..].chars().count();
        if back == 0 && line.len() == same && now == chunk {
            return None;
        }
        Some(Fix { back, text: format!("{}{now}", &line[same..]), kind: kind?, layout: None })
    }

    fn grammar(&mut self, f: &Field, above: &str, line: &mut String, now: &mut String, me: &Personal, o: &Options) -> bool {
        let (lead, word, end) = core(now);
        if !lead.is_empty() || word_lang(word) != Some(Lang::Ru) {
            return false;
        }
        let w = fold(word);
        let shape = case_of(word);
        if shape == Case::Mixed || self.lists.own(&w).is_some() {
            return false;
        }
        let yo = |e: &Engine, w: &str| if o.yo { e.vocab.yo(w).unwrap_or(w).to_string() } else { w.to_string() };
        let words: Vec<(usize, String, Case)> =
            tail(line).into_iter().map(|(i, x)| (i, fold(x), case_of(x))).collect();
        let Some((at, prev, prev_shape)) = words.first().cloned() else { return false };

        if let Some(p) = PAIRS.iter().find(|p| p.0 == prev && p.1 == w) {
            let first = if prev_shape == Case::Title { title(p.2) } else { p.2.to_string() };
            line.truncate(at);
            *now = format!("{first}{end}");
            return true;
        }
        // `в течении часа`: time flows on, a river has a `течение` to be in.
        if prev == "течении" && SPANS.contains(&w.as_str()) && words.get(1).is_some_and(|x| x.1 == "в") {
            line.truncate(at);
            line.push_str("течение ");
            return true;
        }
        if CLOTHES.contains(&w.as_str()) {
            let adjective = |x: &str| {
                ["ую", "юю", "ые", "ие", "ой", "ый", "ий", "ое", "ее", "вою", "вои", "вой", "эту", "эти", "этот", "мою", "мои", "ту"]
                    .iter()
                    .any(|e| x.ends_with(e))
            };
            let verb = [words.first(), words.get(1).filter(|_| adjective(&prev))];
            for (i, x, s) in verb.into_iter().flatten() {
                if let Some(right) = find(DRESS, x) {
                    line.replace_range(*i..*i + line[*i..].find(' ').unwrap_or(0), &wear(*s, right.to_string()));
                    return true;
                }
            }
        }
        if let Some((forms, which)) = past(&w) {
            let Some(k) = words.iter().take(3).position(|x| matches!(x.1.as_str(), "он" | "она" | "оно" | "они" | "мы" | "вы"))
            else {
                return false;
            };
            if !words[..k].iter().all(|x| BETWEEN.contains(&x.1.as_str())) {
                return false;
            }
            let want = match words[k].1.as_str() {
                "он" => 0,
                "она" => 1,
                "оно" => 2,
                _ => 3,
            };
            // `он и она пришли`, `мы с ним пришел`: more people than the nearest pronoun.
            let company = words.get(k + 1).is_some_and(|x| matches!(x.1.as_str(), "и" | "с" | "со" | "или" | "ни"));
            if want == which || company || !forms.iter().all(|x| self.vocab.is_valid(x)) {
                return false;
            }
            let context = format!("{above}{line}");
            let (tokens, before) = self.tokens(&Field { before: &context, ..*f });
            let p = self.place(&tokens, before, me);
            if self.lp(&p, me, &forms[want]) - self.lp(&p, me, &w) < self.rules.agree_margin {
                return false;
            }
            *now = format!("{}{end}", wear(shape, yo(self, &forms[want])));
            return true;
        }
        false
    }

    /// `вера петровна` -> `Вера Петровна`: after a father's name nobody doubts that this is a person.
    fn patronymic(&self, line: &mut String, now: &mut String) -> bool {
        let (lead, word, end) = core(now);
        let w = fold(word);
        if !lead.is_empty() || !fathers(&w) || !matches!(case_of(word), Case::Lower | Case::Title) {
            return false;
        }
        let Some((at, first)) = tail(line).first().map(|&(i, x)| (i, x.to_string())) else { return false };
        let known = self.vocab.id(&fold(&first)).is_some_and(|id| matches!(self.vocab.flag(id), CAPITALISED | PERHAPS_NAME));
        if !known {
            return false;
        }
        let text = format!("{}{end}", title(word));
        let changed = text != *now || case_of(&first) == Case::Lower;
        line.replace_range(at..at + first.len(), &title(&first));
        *now = text;
        changed
    }

    /// Put a comma before the word, when the text reads much better with one.
    fn comma(&mut self, f: &Field, above: &str, line: &mut String, now: &str, me: &Personal) -> bool {
        let Some((at, need, gain)) = self.comma_gain(f, above, line, now, me) else { return false };
        if gain < need + self.rules.comma_margin {
            return false;
        }
        line.insert(at, ',');
        true
    }

    /// Where the comma would go, how much is asked for and how much the model gives.
    pub fn comma_gain(&mut self, f: &Field, above: &str, line: &str, now: &str, me: &Personal) -> Option<(usize, f32, f32)> {
        let (lead, word, _) = core(now);
        if !lead.is_empty() {
            return None;
        }
        let w = fold(word);
        let prev = tail(line).first().map(|&(i, x)| (i, fold(x)));
        let pair = prev.as_ref().map(|p| format!("{} {w}", p.1));
        // `…если хочешь то приходи`
        let then = prev.as_ref().filter(|(i, p)| {
            p == "то" && !AFTER_TO.contains(&w.as_str()) && !COMMA.iter().any(|x| x.0 == w) && answers(&line[..*i])
        });
        let (from, group): (usize, Vec<&str>) = match (&pair, &prev) {
            (Some(p), Some((i, _))) if p == "потому что" || p == "так как" => (*i, p.split(' ').collect()),
            _ if then.is_some() => (then.map_or(0, |x| x.0), vec!["то", w.as_str()]),
            _ => (line.len(), vec![w.as_str()]),
        };
        let need = match COMMA.iter().find(|x| x.0 == group.join(" ")) {
            Some(x) => {
                let said = w == "что" && group.len() == 1 && prev.as_ref().is_some_and(|p| SAYS.split(' ').any(|x| x == p.1));
                if said { SAID } else { x.1 }
            }
            // `если нет то ладно`: these two short conditions always want the comma.
            None if then.is_some_and(|x| {
                let said = fold(line[..x.0].trim_end());
                said.ends_with("если нет") || said.ends_with("если да")
            }) => f32::MIN,
            None if then.is_some() => THEN,
            None => self.opening(line, prev.as_ref(), word, &w)?,
        };
        // Only right after a word: any sign already does the job.
        let before = line[..from].strip_suffix(' ')?;
        if !before.ends_with(|c: char| c.is_alphanumeric() || matches!(c, '»' | '"' | ')')) {
            return None;
        }
        let gain = self.comma_worth(f, &format!("{above}{}", &line[..from]), &group, me);
        Some((before.len(), need, gain))
    }
}

impl Engine {
    /// How much better `words` read after `context` with a comma before them.
    pub(super) fn comma_worth(&mut self, f: &Field, context: &str, words: &[&str], me: &Personal) -> f32 {
        let context = context.trim_end_matches([' ', ',']);
        let (plain, last) = self.tokens(&Field { before: context, ..*f });
        let mut score = |mut t: Vec<u32>, comma: bool, mut prev: Option<String>| {
            let mut sum = 0.0;
            if comma {
                let id = punct_id(',').unwrap();
                let p = self.place(&t, prev.take(), me);
                sum += self.score(&p, me, id);
                t.push(id);
            }
            for w in words {
                let p = self.place(&t, prev.take(), me);
                sum += self.lp(&p, me, w);
                t.push(self.vocab.id(w).unwrap_or(UNK));
                prev = Some(w.to_string());
            }
            sum
        };
        score(plain.clone(), true, last.clone()) - score(plain, false, last)
    }

    /// The next word shows what `of` before it was: Russian goes on after `of` at the start of a
    /// message, English goes on after an `of` that was taken for `ща`.
    fn of_again(&self, f: &Field, above: &str, line: &mut String, now: &str, last: Before) -> bool {
        if fold(last.typed) != "of" {
            return false;
        }
        let Some(at) = line.strip_suffix(' ').and_then(|l| l.strip_suffix(last.shown)).map(str::len) else {
            return false;
        };
        if at > 0 && !line[..at].ends_with(' ') {
            return false;
        }
        let word = core(now).1;
        let (folded, shown) = (fold(word), fold(last.shown));
        let new = match word_lang(word) {
            // `of пойду`
            Some(Lang::Ru)
                if shown == "of"
                    && at == 0
                    && (f.from_start || !above.is_empty())
                    && self.vocab.is_valid(&folded) =>
            {
                recase(if case_of(last.shown) == Case::Title { "Ща" } else { "ща" }, last.shown)
            }
            // `он сказал of course`
            Some(Lang::En) if shown == "ща" && case_of(word) != Case::Mixed && self.vocab.is_valid(&folded) => {
                last.typed.to_string()
            }
            _ => return false,
        };
        line.truncate(at);
        line.push_str(&new);
        line.push(' ');
        true
    }

    /// `по моему он прав` -> `по-моему он прав`; `по моему мнению` stays. The word after tells.
    fn join_po(&mut self, f: &Field, above: &str, line: &mut String, now: &str, me: &Personal) -> bool {
        let Some(rest) = line.strip_suffix(' ') else { return false };
        let Some((head, second)) = rest.rsplit_once(' ') else { return false };
        let start = head.rfind(' ').map_or(0, |i| i + 1);
        let po = &head[start..];
        let adverb = second.trim_end_matches([',', '.', '!', '?', '…', ')']);
        let folded = fold(adverb);
        if fold(po) != "по" || case_of(adverb) != Case::Lower || !PO_AGREEING.contains(&folded.as_str()) {
            return false;
        }
        let joined = format!("по-{folded}");
        // A sign after it: nothing that follows can agree with it.
        if adverb.len() == second.len() {
            let (lead, word, _) = core(now);
            let next = fold(word);
            if !lead.is_empty() || word_lang(word) != Some(Lang::Ru) || self.agrees(&next) {
                return false;
            }
            if self.vocab.id(&joined).is_none() {
                return false;
            }
            let context = format!("{above}{}", &head[..start]);
            let mut reads = |before: String| {
                let (tokens, prev) = self.tokens(&Field { before: &before, ..*f });
                let p = self.place(&tokens, prev, me);
                self.lp(&p, me, &next)
            };
            let gain = reads(format!("{context}{po}-{adverb} ")) - reads(format!("{context}{po} {adverb} "));
            // `папе`, `дяде` are datives too: a word like that needs more trust.
            let man = next.strip_suffix('е').is_some_and(|s| {
                !["не", "все", "уже", "еще", "тоже", "даже", "вообще"].contains(&next.as_str())
                    && ["а", "я"].iter().any(|e| self.vocab.is_valid(&format!("{s}{e}")))
            });
            if gain < if man { -1.0 } else { -3.5 } {
                return false;
            }
        }
        line.replace_range(head.len()..head.len() + 1, "-");
        true
    }

    /// May go on as `по моему …`: a dative, or a word that only leads up to one.
    fn agrees(&self, next: &str) -> bool {
        const LEADS: &[&str] = &[
            "же", "и", "ли", "или", "бы", "б", "очень", "крайне", "весьма", "сугубо", "глубоко", "совершенно", "чисто",
            "лично", "абсолютно", "вполне", "пути",
        ];
        const NOT: &[&str] = &["у", "ему", "нему", "почему", "потому", "кому"];
        LEADS.contains(&next)
            || !NOT.contains(&next) && (next.ends_with(['у', 'ю']) || next.ends_with("ени"))
    }

    /// A comma after the first word of a sentence: an introductory word, or a greeting and a name.
    fn opening(&self, line: &str, prev: Option<&(usize, String)>, word: &str, w: &str) -> Option<f32> {
        let (i, p) = prev?;
        let start = line[..*i].trim_end();
        if !(start.is_empty() || start.ends_with(['.', '!', '?', '…'])) || !word.chars().all(char::is_alphabetic) {
            return None;
        }
        if let Some(x) = INTRO.iter().find(|x| x.0 == p) {
            // `Конечно же`, `Кажется бы`: the particle belongs to the word before it.
            if matches!(w, "же" | "ж" | "ли" | "бы" | "б" | "то" | "говоря") {
                return None;
            }
            return Some(if OPENED.contains(&w) { SURE } else { x.1 });
        }
        let name = |x: &str| self.vocab.id(x).is_some_and(|id| self.vocab.flag(id) == CAPITALISED);
        let hailed = case_of(word) == Case::Title && name(w) && called(w);
        let typed = line[*i..].trim_end();
        let named = case_of(typed) == Case::Title && name(p) && called(p);
        ((GREET.contains(&p.as_str()) && hailed) || (named && GREET.contains(&w))).then_some(SURE)
    }
}

/// `он он` -> `он`. Said three times it is meant.
fn doubled(line: &mut String, now: &mut String) -> bool {
    let (lead, word, tail_signs) = core(now);
    let w = fold(word);
    let words = tail(line);
    let same = |i: usize| words.get(i).is_some_and(|x| fold(x.1) == w);
    if !lead.is_empty() || !TWICE.contains(&w.as_str()) || !same(0) || same(1) {
        return false;
    }
    let (at, first) = words[0];
    // `Он он`: the one left keeps the capital of the first. Other mixes of capitals are meant.
    let kept = if first == word {
        word.to_string()
    } else if case_of(word) == Case::Lower && first == title(word) {
        first.to_string()
    } else {
        return false;
    };
    let rest = tail_signs.to_string();
    line.truncate(at);
    *now = format!("{kept}{rest}");
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditions() {
        for line in ["если хочешь ", "Если он придет ", "ну раз пришел ", "когда приедешь ", "если что, напиши "] {
            assert!(answers(line), "{line}");
        }
        for line in ["", "если ", "хочешь ", "если это ", "если не ", "если ты про ", "если придешь то позвони а ", "если да. потом "] {
            assert!(!answers(line), "{line}");
        }
    }

    #[test]
    fn past_forms() {
        let f = |w: &str| past(w).map(|(f, i)| (f.join(" "), i));
        assert_eq!(f("приехала"), Some(("приехал приехала приехало приехали".into(), 1)));
        assert_eq!(f("пришел"), Some(("пришел пришла пришло пришли".into(), 0)));
        assert_eq!(f("могла"), Some(("мог могла могло могли".into(), 1)));
        assert_eq!(f("смеялись"), Some(("смеялся смеялась смеялось смеялись".into(), 3)));
        assert_eq!(f("дом"), None);
    }

    #[test]
    fn rules_have_the_last_word() {
        assert!(settled("приехала", "приехал") && settled("одеть", "надеть"));
        assert!(!settled("приехала", "приехала") && !settled("ехла", "ехала"));
    }

    #[test]
    fn names_of_fathers() {
        assert!(fathers("петровна") && fathers("сергеевичем") && fathers("ильич"));
        assert!(!fathers("королевич") && !fathers("верховна") && !fathers("основа"));
    }

    #[test]
    fn words_typed_twice() {
        let d = |line: &str, now: &str| {
            let (mut l, mut n) = (line.to_string(), now.to_string());
            doubled(&mut l, &mut n).then(|| format!("{l}{n}"))
        };
        assert_eq!(d("вот он ", "он"), Some("вот он".into()));
        assert_eq!(d("пришел в ", "в,"), Some("пришел в,".into()));
        assert_eq!(d("Он ", "он"), Some("Он".into()));
        for (line, now) in [("он, ", "он"), ("он он ", "он"), ("да ", "да"), ("он ", "Он"), ("тон ", "он"), ("", "он")] {
            assert_eq!(d(line, now), None, "{line}{now}");
        }
    }

    #[test]
    fn walks_back_over_plain_words() {
        let w = |s| tail(s).into_iter().map(|x| x.1).collect::<Vec<_>>();
        assert_eq!(w("а потом, он не "), ["не", "он"]);
        assert_eq!(w("он  "), Vec::<&str>::new());
        assert_eq!(w("раз два три четыре пять шесть "), ["шесть", "пять", "четыре", "три", "два"]);
    }
}
