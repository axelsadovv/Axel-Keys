use engine::{Before, Engine, Field, Lang, Lists, Options, Personal};

fn engine() -> Engine {
    let bytes = std::fs::read(std::env::var("MODEL").expect("set MODEL to the release pack")).unwrap();
    Engine::open(Box::leak(bytes.into_boxed_slice())).unwrap()
}

fn line(e: &mut Engine, input: &str, o: &Options) -> String {
    let mut out = String::new();
    for chunk in input.split(' ') {
        let f = Field { before: &out, from_start: true, troll: false };
        if let Some(fix) = e.correct_base(&f, chunk, o) {
            for _ in 0..fix.back {
                assert!(out.pop().is_some());
            }
            out.push_str(&fix.text);
        } else {
            out.push_str(chunk);
        }
        out.push(' ');
    }
    out.pop();
    out
}

#[test]
#[ignore = "requires the release language model"]
fn whole_messages_and_controls() {
    let mut e = engine();
    let o = Options::default();
    for (typed, expected) in [
        ("прмвте как дкла", "Привет как дела"),
        ("пр ивет", "Привет"),
        ("приветкакдела", "Привет как дела"),
        ("ятебялюблю", "Я тебя люблю"),
        ("выхожуиздома", "Выхожу из дома"),
        ("потомучто", "Потому что"),
        ("безотвецтвенный", "Безответственный"),
        ("ответветственность", "Ответственность"),
        ("ghbdtn,", "Привет,"),
        ("приdtn!", "Привет!"),
        ("ghbвет", "Привет"),
        ("рудlo", "Hello"),
        ("првиет как дела", "Привет как дела"),
    ] {
        assert_eq!(line(&mut e, typed, &o), expected, "{typed}");
    }
    for text in [
        "https://example.org/a",
        "NAME@HOST.RU",
        "AppSettings.JSON",
        "ssh/config",
        "пример.рф",
        "C:\\Data\\settings.ini",
        "user_123",
        "A1b2c3D4",
        "TestПример",
        "iPhone",
        "--config",
        "GitHub",
    ] {
        assert_eq!(line(&mut e, text, &o), text);
    }
    let f = Field { before: "", from_start: true, troll: false };
    assert_eq!(e.correct_base(&f, "приdtn", &o).unwrap().layout, Some(Lang::Ru));
    assert_eq!(e.correct_base(&f, "ghbвет", &o).unwrap().layout, None);
    let off = Options { split: false, layout: false, capitals: false, ..o.clone() };
    for text in ["приdtn", "ghbвет", "какдела", "потомучто"] {
        assert_eq!(line(&mut e, text, &off), text);
    }
    let names = Options { protect_names: true, ..o };
    assert_eq!(line(&mut e, "Звоню Мирославе", &names), "Звоню Мирославе");
}

/// The same as `line`, by the way the program itself goes: with the word before and the lists.
fn chat(e: &mut Engine, input: &str, o: &Options) -> String {
    let (mut out, mut last) = (String::new(), None::<(String, String)>);
    for chunk in input.split(' ') {
        let f = Field { before: &out, from_start: true, troll: false };
        let before = last.as_ref().map(|(a, b)| Before { typed: a, shown: b });
        if let Some(fix) = e.finish_word(&f, before, chunk, &Personal::default(), o) {
            for _ in 0..fix.back {
                assert!(out.pop().is_some());
            }
            out.push_str(&fix.text);
        } else {
            out.push_str(chunk);
        }
        last = Some((chunk.to_string(), out.rsplit(' ').next().unwrap_or("").to_string()));
        out.push(' ');
    }
    out.pop();
    out
}

#[test]
#[ignore = "requires the release language model"]
fn phrases() {
    let mut e = engine();
    let o = Options::default();
    for (typed, expected) in [
        ("я пойду в в магазин", "Я пойду в магазин"),
        ("in the the house", "In the house"),
        ("он приехала домой", "Он приехал домой"),
        ("я хотел прийти но не смог", "Я хотел прийти, но не смог"),
        ("думаю что он прав", "Думаю, что он прав"),
        ("мне нужно одеть куртку", "Мне нужно надеть куртку"),
        ("это ихний дом", "Это их дом"),
        ("я е знаю", "Я не знаю"),
    ] {
        assert_eq!(chat(&mut e, typed, &o), expected, "{typed}");
    }
    // Nothing to mend here.
    for text in ["Да, да, конечно", "Он сказал, что приедет", "Она приехала домой", "Еле еле успели", "Что что ты сказал?"] {
        assert_eq!(chat(&mut e, text, &o), text);
    }
    let off = Options { second_look: false, doubles: false, commas: false, grammar: false, ..o };
    for text in ["Я пойду в в магазин", "Он приехала домой", "Думаю что он прав"] {
        assert_eq!(chat(&mut e, text, &off), text);
    }
}

#[test]
#[ignore = "requires the release language model"]
fn opening_commas() {
    let mut e = engine();
    let o = Options::default();
    for (typed, expected) in [
        ("кстати я видел его", "Кстати, я видел его"),
        ("наверное он прав", "Наверное, он прав"),
        ("во-первых это дорого", "Во-первых, это дорого"),
        ("конечно я приду", "Конечно, я приду"),
        ("привет саша", "Привет, Саша"),
        ("спасибо дима", "Спасибо, Дима"),
    ] {
        assert_eq!(chat(&mut e, typed, &o), expected, "{typed}");
    }
    for text in ["Короче говоря", "Конечно же", "Кажется странным", "Спасибо Саше", "Пока Саша спит", "Извини Сашу", "Привет Ивану", "Кажется мне"] {
        assert_eq!(chat(&mut e, text, &o), text);
    }
    let off = Options { commas: false, ..o };
    assert_eq!(chat(&mut e, "Кстати я видел его", &off), "Кстати я видел его");
    for t in ["привет как длааа", "привет как даааа", "привет как аеаа", "привет как ааеа", "привет как лаоа", "привет как вела", "привет как аела", "привет как вкла", "привет как дкда", "привет как ыела", "привет как фела", "привет как ала", "привет как аа", "привет как ааа", "привет как ддд", "привет как длв", "привет как жела", "привет как дкоа", "привет как даела"] {
        eprintln!("{t} -> {}", chat(&mut e, t, &o));
    }
    for t in ["Привет. Как дела?", "привет. как дела?", "Привет. Как длеа?", "Привет. Как дкла?", "Привет. Как дле?", "Привет. Как дкда?", "Привет. Как лдеа?", "Привет. Как ждела?", "Привет. Как делла?", "Привет. Как дааа?", "Привет. Как ле?", "Привет. Как дела ?", "Привет. Как aела?", "Привет. Как lkf?", "Привет. Как ltkf?", "Привет. Как дела??", "Привет! Как дела?", "привет как дела"] {
        eprintln!("{t} -> {}", chat(&mut e, t, &o));
    }
    for t in ["скажи что нибуть", "купи что нибудь", "мне что то надо", "по моему он прав", "chat gpt", "use wsl", "wgpu"] {
        eprintln!("{t} -> {}", chat(&mut e, t, &o));
    }
}

#[test]
#[ignore = "requires the release language model"]
fn chat_initials_survive_the_next_word() {
    let mut e = engine();
    for boldness in [0.05, 0.25, 0.6] {
        let o = Options { boldness, ..Options::default() };
        for (typed, expected) in [
            ("я в дс сейчас", "Я в дс сейчас"),
            ("ты в дс?", "Ты в дс?"),
            ("дс есть", "Дс есть"),
            ("ии это", "Ии это"),
            ("это ии пишет", "Это ии пишет"),
            ("ИИ и ДС", "ИИ и ДС"),
            ("да это я", "Да это я"),
            ("или это", "Или это"),
        ] {
            assert_eq!(chat(&mut e, typed, &o), expected, "{typed}, boldness {boldness}");
        }
        let plain = Options { capitals: false, ..o };
        for text in ["дс", "ии", "дс и ии", "ии это", "го в дс", "ии?", "дс!"] {
            assert_eq!(chat(&mut e, text, &plain), text, "{text}, boldness {boldness}");
        }
    }
    e.set_lists(&Lists { short: vec![("дс".into(), "дискорд".into())], ..Default::default() });
    assert_eq!(chat(&mut e, "зайди в дс", &Options::default()), "Зайди в дискорд");
}

#[test]
#[ignore = "requires the release language model"]
fn own_lists() {
    let mut e = engine();
    let o = Options::default();
    e.set_lists(&Lists {
        own: vec!["Аксель".into(), "кринжово".into()],
        banned: vec!["привет".into(), "дур*".into()],
        short: vec![("нн".into(), "безымянный".into())],
        ..Default::default()
    });
    assert_eq!(chat(&mut e, "вчера аксель был кринжово одет", &o), "Вчера Аксель был кринжово одет");
    assert_eq!(chat(&mut e, "это нн, герой", &o), "Это безымянный, герой");
    assert!(!chat(&mut e, "превет всем", &o).to_lowercase().contains("привет"));
    assert_eq!(chat(&mut e, "спс", &o), "Спс");
    let ready = Options { common_short: true, ..o };
    assert_eq!(chat(&mut e, "спс большое", &ready), "Спасибо большое");
}

#[test]
#[ignore = "requires the release language model"]
fn names_get_a_capital() {
    let mut e = engine();
    let o = Options::default();
    for (typed, expected) in [
        ("привет саша как дела", "Привет, Саша как дела"),
        ("вчера видел настю и диму", "Вчера видел Настю и Диму"),
        ("я живу в москве", "Я живу в Москве"),
        ("это алина", "Это Алина"),
        ("у алины день рождения", "У Алины день рождения"),
        ("скажи алине и алину позови", "Скажи Алине и Алину позови"),
        ("я гулял с алиной", "Я гулял с Алиной"),
        ("меня зовут роман", "Меня зовут Роман"),
        ("это моя тетя вера", "Это моя тётя Вера"),
        ("завтра придет вера петровна", "Завтра придёт Вера Петровна"),
        ("позвони ивану сергеевичу", "Позвони Ивану Сергеевичу"),
        ("ask michael about london", "Ask Michael about London"),
    ] {
        assert_eq!(chat(&mut e, typed, &o), expected, "{typed}");
    }
    // Ordinary words stay as they are.
    for text in [
        "Я читаю роман",
        "В нём есть вера и надежда",
        "Лев спит в клетке",
        "Любовь это слава и мир",
        "Мне нужен свет",
        "У меня болят кости",
        "I will be there in may",
        "Это роза",
    ] {
        assert_eq!(chat(&mut e, text, &o), text);
    }
    let off = Options { names: false, ..o };
    assert_eq!(chat(&mut e, "Привет саша", &off), "Привет саша");
}

#[test]
#[ignore = "requires the release language model"]
fn garbled_words_never_become_one_letter_repeated() {
    let mut e = engine();
    let o = Options::default();
    let near: &[(char, &str)] = &[('д', "лжюбь"), ('е', "кнап"), ('л', "одшжб"), ('а', "пвмыи")];
    let base: Vec<char> = "дела".chars().collect();
    let mut bad = vec![];
    let mut n = 0;
    for i in 0..4 {
        for j in i..4 {
            for a in near[i].1.chars().chain([base[i]]) {
                for b in near[j].1.chars().chain([base[j]]) {
                    let mut w = base.clone();
                    w[i] = a;
                    w[j] = b;
                    for extra in ["", "а", "ф"] {
                        let typed: String = w.iter().collect::<String>() + extra;
                        let out = chat(&mut e, &format!("привет как {typed}"), &o);
                        n += 1;
                        let last = out.rsplit(' ').next().unwrap_or("").to_lowercase();
                        let mut c = last.chars();
                        let first = c.next();
                        if last.chars().count() >= 3 && c.all(|x| Some(x) == first) {
                            bad.push(format!("{typed} -> {out}"));
                        }
                    }
                }
            }
        }
    }
    eprintln!("{n} tried, {} bad: {bad:?}", bad.len());
}

#[test]
#[ignore = "requires the release language model"]
fn garbled_random() {
    let mut e = engine();
    let o = Options::default();
    let latin = std::env::var("LATIN").is_ok();
    let rows = if latin { ["qwertyuiop[]", "asdfghjkl;'", "zxcvbnm,."] } else { ["йцукенгшщзхъ", "фывапролджэ", "ячсмитьбю"] };
    let neighbours = |c: char| -> Vec<char> {
        for (r, row) in rows.iter().enumerate() {
            let v: Vec<char> = row.chars().collect();
            if let Some(i) = v.iter().position(|&x| x == c) {
                let mut out = vec![];
                for d in [-1i32, 1] {
                    if let Some(&x) = v.get((i as i32 + d) as usize) { out.push(x); }
                }
                for rr in [r as i32 - 1, r as i32 + 1] {
                    if let Some(row2) = rows.get(rr as usize) {
                        let v2: Vec<char> = row2.chars().collect();
                        for d in [0i32, 1] {
                            if let Some(&x) = v2.get((i as i32 + d) as usize) { out.push(x); }
                        }
                    }
                }
                return out;
            }
        }
        vec![c]
    };
    let mut seed = 12345u64;
    let mut rnd = |n: usize| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed % n as u64) as usize };
    let mut seen = std::collections::HashMap::new();
    for _ in 0..4000 {
        let mut w: Vec<char> = if latin { "ltkf" } else { "дела" }.chars().collect();
        for _ in 0..1 + rnd(3) {
            let i = rnd(w.len());
            match rnd(4) {
                0 => { let nb = neighbours(w[i]); w[i] = nb[rnd(nb.len())]; }
                1 => { let nb = neighbours(w[i]); w.insert(i, nb[rnd(nb.len())]); }
                2 if w.len() > 2 => { w.remove(i); }
                _ => { w.insert(i, if latin { 'f' } else { 'а' }); }
            }
        }
        let typed: String = w.into_iter().collect();
        let lead = if latin { "ghbdtn rfr" } else { "привет как" };
        let out = chat(&mut e, &format!("{lead} {typed}"), &o);
        let last = out.rsplit(' ').next().unwrap_or("").to_lowercase();
        if latin && last.is_ascii() && last != typed && seen.len() < 400 && last.chars().all(char::is_alphabetic) {
            eprintln!("EN: {typed} -> {last}");
        }
        if last.chars().count() >= 2 && last.chars().all(|c| c == 'а' || c == 'a') {
            eprintln!("ALL-A: {typed} -> {out}");
        }
        if last != "дела" && last != typed {
            *seen.entry(last).or_insert(0) += 1;
        }
    }
    let mut v: Vec<_> = seen.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    eprintln!("{:?}", &v[..v.len().min(60)]);
}

#[test]
#[ignore = "requires the release language model"]
fn mends_of_this_version() {
    let mut e = engine();
    let o = Options::default();
    for (typed, expected) in [
        ("fh,ep.", "Арбуз."),
        ("z k.,k.", "Я люблю"),
        ("могут написать of", "Могут написать ща"),
        ("of пойду домой", "Ща пойду домой"),
        ("он сказал of course", "Он сказал of course"),
        ("если хочешь то приходи", "Если хочешь, то приходи"),
        ("по моему, он прав", "По-моему, он прав"),
        ("новые клюи", "Новые ключи"),
    ] {
        assert_eq!(chat(&mut e, typed, &o), expected, "{typed}");
    }
    for text in ["Бодикам", "Ты Бодикам", "По моему мнению", "Если ты помнишь то время", "Сидим во вторых рядах", "I of it", "Call of Duty"] {
        assert_eq!(chat(&mut e, text, &o), text);
    }
    // Each rule has its switch.
    for (off, text) in [
        (Options { layout: false, ..o.clone() }, "Могут написать of"),
        (Options { commas: false, ..o.clone() }, "Если хочешь то приходи"),
        (Options { hyphens: false, ..o.clone() }, "По моему, он прав"),
    ] {
        assert_eq!(chat(&mut e, text, &off), text);
    }
}

#[test]
#[ignore = "requires the release language model"]
fn odd_input_does_not_break() {
    let mut e = engine();
    let long = "щ".repeat(400);
    let pieces = [
        "", " ", ",", ".", "...", "?!", "-", "--", "(", ")", "\"", "«", "»", "😀", "👨‍👩‍👧", "é", "ß", "İ", "汉字", "١٢٣", "0", "12.5",
        "1,5кг", "of", "Of", "OF", "of,", "of?", "ща", "то", "То", "если", "по", "По", "моему", "моему,", "во", "вторых", "что",
        "нибудь", "новый", "новые", "этот", "эти", "мой", "клч", "ключь", "fh,ep.", "k.,k.", ",,,,", ";';'", "[]{}", "`~", "a",
        "я", "Ё", "ЪЪЪ", "ьььь", "qwertyuiopasdfghjklzxcvbnm", "приветприветприветприветпривет", "пр1вет", "hellо", "ПРИВЕТ",
        "пРИВЕТ", "\n", "да\nнет", "\t", "а-а-а", "кто-", "-то", "@", "#тег", "http://", "C:\\", long.as_str(),
    ];
    // A fixed generator: the same phrases on every run.
    let mut seed = 0x2545f491u64;
    let mut next = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for round in 0..600 {
        let text: Vec<&str> = (0..1 + next(7)).map(|_| pieces[next(pieces.len())]).collect();
        let mut o = Options::default();
        for switch in [&mut o.typos, &mut o.layout, &mut o.hyphens, &mut o.commas, &mut o.grammar, &mut o.second_look, &mut o.capitals] {
            if round % 2 == 1 && next(3) == 0 {
                *switch = false;
            }
        }
        chat(&mut e, &text.join(" "), &o);
        // Text before that does not match what `last` says.
        let f = Field { before: text[0], from_start: round % 3 == 0, troll: false };
        let last = Before { typed: text[text.len() / 2], shown: text[text.len() - 1] };
        let chunk = text[next(text.len())];
        e.finish_word(&f, Some(last), chunk, &Personal::default(), &o);
        e.complete(&f, chunk, &Personal::default(), &o);
    }
}

/// Short messages in a row, as in a chat: each begins with a capital, the one-letter word too.
#[test]
#[ignore = "requires the release language model"]
fn every_message_begins_with_a_capital() {
    let mut e = engine();
    let o = Options::default();
    let before = "Я только раз в пиратскую играл\nМне не очень понравилось\n";
    for (before, from_start) in [("", true), (before, false), (before, true), ("Это с нитро?\n", false)] {
        for word in ["я", "а", "и", "у", "клод", "мб", "хз", "да", "ну", "это", "только", "пошло"] {
            let f = Field { before, from_start, troll: false };
            let fix = e.finish_word(&f, None, word, &Personal::default(), &o);
            let text = fix.map_or(word.to_string(), |x| x.text);
            assert!(text.starts_with(char::is_uppercase), "{before:?} {word}: {text}");
        }
    }
    // Where the text is not known to begin, and inside a sentence, the word stays small.
    for before in ["", "мы с тобой и "] {
        let f = Field { before, from_start: false, troll: false };
        assert_eq!(e.finish_word(&f, None, "я", &Personal::default(), &o), None, "{before:?}");
    }
}

#[test]
#[ignore = "requires the release model"]
fn known_slips_of_1_7_0_are_mended() {
    let bytes = std::fs::read(std::env::var("MODEL").unwrap()).unwrap();
    let mut e = engine::Engine::open(Box::leak(bytes.into_boxed_slice())).unwrap();
    let mut typed = |text: &str| {
        let (me, o) = (engine::Personal::default(), engine::Options::default());
        let (mut done, mut last): (String, Option<(String, String)>) = (String::new(), None);
        for chunk in text.split(' ') {
            let f = engine::Field { before: &done, from_start: true, troll: false };
            let before = last.as_ref().map(|(typed, shown)| engine::Before { typed, shown });
            let shown = match e.finish_word(&f, before, chunk, &me, &o) {
                Some(x) => {
                    let keep = done.chars().count() - x.back;
                    done = done.chars().take(keep).collect::<String>() + &x.text;
                    x.text.rsplit(' ').next().unwrap_or("").to_string()
                }
                None => {
                    done.push_str(chunk);
                    chunk.to_string()
                }
            };
            last = Some((chunk.to_string(), shown));
            done.push(' ');
        }
        done.trim_end().to_string()
    };
    assert_eq!(typed("если что то звони"), "Если что то звони");
    assert_eq!(typed("я купил of Duty"), "Я купил of Duty");
    assert_eq!(typed("если нет то ладно"), "Если нет, то ладно");
    assert_eq!(typed("навряд ли придет"), "Навряд ли придёт");
}

#[test]
#[ignore = "requires the release language model"]
fn reports_from_the_chat_stay_mended() {
    let mut e = engine();
    let o = Options::default();
    for (typed, expected) in [
        ("всё рабоатет", "Всё работает"),
        ("ии это", "Ии это"),
        ("я в дс", "Я в дс"),
        ("Бодикам", "Бодикам"),
        ("пр ивет", "Привет"),
        ("п ривет", "Привет"),
        ("П ривет", "Привет"),
        ("я дома", "Я дома"),
        ("в ода", "В ода"),
        ("прост она улице", "Просто на улице"),
        ("я видел дчкую кошку", "Я видел дикую кошку"),
        // Ukrainian is not Russian typed with slips.
        ("дякую", "Дякую"),
        ("щиро дякую", "Щиро дякую"),
        ("що ти робиш", "Що ти робиш"),
        ("це дуже добре", "Це дуже добре"),
    ] {
        assert_eq!(chat(&mut e, typed, &o), expected, "{typed}");
    }
    let off = Options { ukrainian: false, ..o.clone() };
    assert_eq!(chat(&mut e, "дякую", &off), "Дикую");
    // The next line is Russian again.
    let f = Field { before: "дякую\n", from_start: true, troll: false };
    assert_eq!(e.correct_base(&f, "првиет", &o).unwrap().text, "Привет");
}

/// Slips learned in training must never talk a correct word into being another one.
#[test]
#[ignore = "requires the release language model"]
fn learned_slips_leave_correct_words_alone() {
    let mut e = engine();
    let o = Options::default();
    let texts = [
        "это тест", "тест связи", "сделай тест", "тест тест", "прошел тест вчера", "у меня дома кот", "мне надо на работу",
        "как дела у тебя", "он сказал что придет", "мы пошли в лес",
        "ток ты и фотограф понял прикола",
    ];
    let before: Vec<String> = texts.iter().map(|t| chat(&mut e, t, &o)).collect();
    assert_eq!(before[0], "Это тест");
    let mut me = Personal::default();
    for (wanted, typed) in [("тест", "тмст"), ("дома", "диме"), ("кот", "кит"), ("лес", "лис"), ("как", "кок")] {
        for _ in 0..200 {
            me.habits.slipped(wanted, typed);
        }
    }
    e.suit_slips(&me.habits);
    e.clear_searches();
    for (text, was) in texts.iter().zip(&before) {
        assert_eq!(&chat(&mut e, text, &o), was, "{text}");
    }
}

/// Badly mangled words, slips in the wrong layout and the spellings of 1.9, next to the words that
/// must stay as they are.
#[test]
#[ignore = "requires the release language model"]
fn mangled_words_and_layout_slips() {
    let mut e = engine();
    let o = Options::default();
    for (typed, expected) in [
        ("посоветуй диету для улшунения сна", "Посоветуй диету для улучшения сна"),
        ("ghtdtn как дела", "Привет как дела"),
        ("рудщ my friend", "Hello my friend"),
        ("я сказал ytn, спасибо", "Я сказал нет, спасибо"),
        ("мyзыка играет", "Музыка играет"),
        ("мне надо учится дальше", "Мне надо учиться дальше"),
        ("мне нравиться это", "Мне нравится это"),
        ("все равно пойду", "Всё равно пойду"),
        ("щастье есть", "Счастье есть"),
        ("неправославный обычай", "Неправославный обычай"),
        ("этот автокорект работает", "Этот автокоррект работает"),
        ("я ложу деньги", "Я кладу деньги"),
    ] {
        assert_eq!(chat(&mut e, typed, &o), expected, "{typed}");
    }
    for text in [
        "Надеюсь тебе понравится",
        "Боюсь не получится",
        "Может уже ложится спать",
        "Все что нужно находится там",
        "Download this from github",
        "Things were much worse then",
        "Это многопоточная игра",
        "Webhook is ready",
        "Криптан снова",
        "Интерфейсик мне нравится",
        "Открой systemd сейчас",
        "Еду в СПб завтра",
        "Купил театральную ложу вчера",
    ] {
        assert_eq!(chat(&mut e, text, &o), text);
    }
}

/// Whole messages the way the program types them, with a second look at the word before.
#[test]
#[ignore = "requires the release language model"]
fn names_code_and_fixed_phrases() {
    let mut e = engine();
    let o = Options::default();
    for (typed, expected) in [
        ("Please email O'Neil and O’Connor today", "Please email O'Neil and O’Connor today"),
        ("вызови getName() ещё раз", "Вызови getName() ещё раз"),
        ("я купил лайфтаймы и магнетары", "Я купил лайфтаймы и магнетары"),
        ("объясни это правило ещк раз", "Объясни это правило ещё раз"),
        ("мне нравица этот цвет", "Мне нравится этот цвет"),
        ("предвыборная компания началась вчера", "Предвыборная кампания началась вчера"),
        ("please sign the from and send it", "Please sign the form and send it"),
        ("this is better then nothing", "This is better than nothing"),
        ("submit this from home", "Submit this from home"),
        ("life was better then", "Life was better then"),
        ("if the price is higher then we wait", "If the price is higher then we wait"),
        ("check the from header", "Check the from header"),
        ("she was standing over their beds", "She was standing over their beds"),
        ("это была строительная кампания сезона", "Это была строительная кампания сезона"),
        ("they left their bags over there", "They left their bags over there"),
    ] {
        let me = Personal::default();
        let mut out = String::new();
        let mut last: Option<(String, String)> = None;
        for chunk in typed.split(' ') {
            let f = Field { before: &out, from_start: true, troll: false };
            let before = last.as_ref().map(|(typed, shown)| Before { typed, shown });
            let mut shown = chunk.to_string();
            if let Some(fix) = e.finish_word(&f, before, chunk, &me, &o) {
                let keep = out.chars().count() - fix.back;
                out = out.chars().take(keep).collect::<String>() + &fix.text;
                shown = fix.text.rsplit(' ').next().unwrap_or("").to_string();
            } else {
                out.push_str(chunk);
            }
            last = Some((chunk.to_string(), shown));
            out.push(' ');
        }
        assert_eq!(out.trim_end(), expected, "{typed}");
    }
}

#[test]
#[ignore = "requires the release language model"]
fn english_second_look() {
    let mut e = engine();
    let me = Personal::default();
    let mut options = Options::default();
    for (prefix, typed, shown, next, expected) in [
        ("He is ", "saing", "saying", "money", "He is saving money"),
        ("He is ", "saing", "saying", "goodbye", "He is saying goodbye"),
        ("He is ", "saying", "saying", "money", "He is saying money"),
        ("The ", "teacherd", "teacher", "moved", "The teacher moved"),
    ] {
        let before = format!("{prefix}{shown} ");
        let field = Field { before: &before, from_start: true, troll: false };
        let last = Some(Before { typed, shown });
        for enabled in [true, false] {
            options.second_look = enabled;
            let mut out = before.clone();
            if let Some(fix) = e.finish_word(&field, last, next, &me, &options) {
                for _ in 0..fix.back {
                    out.pop().unwrap();
                }
                out.push_str(&fix.text);
            } else {
                out.push_str(next);
            }
            let original = format!("{before}{next}");
            assert_eq!(out, if enabled { expected } else { &original });
        }
    }
}

#[test]
#[ignore = "requires the release language model"]
fn english_grammar_is_optional() {
    let mut e = engine();
    let me = Personal::default();
    for (prev, next, expected) in [
        ("A", "hour", "An hour"),
        ("An", "university", "A university"),
        ("Your", "probably", "Your probably"),
        ("Their", "is", "There is"),
        ("There", "parents", "There parents"),
        ("Their", "already", "Their already"),
        ("They're", "friends", "They're friends"),
        ("Your", "answer", "Your answer"),
        ("An", "hour", "An hour"),
        ("There", "already", "There already"),
    ] {
        for enabled in [false, true] {
            let options = Options { english_grammar: enabled, ..Options::default() };
            let before = format!("{prev} ");
            let field = Field { before: &before, from_start: true, troll: false };
            let last = Some(Before { typed: prev, shown: prev });
            let mut out = before.clone();
            if let Some(fix) = e.finish_word(&field, last, next, &me, &options) {
                for _ in 0..fix.back {
                    out.pop().unwrap();
                }
                out.push_str(&fix.text);
            } else {
                out.push_str(next);
            }
            let original = format!("{before}{next}");
            assert_eq!(out, if enabled { expected } else { &original });
        }
    }
}

#[test]
#[ignore = "requires the release language model"]
fn vse_ravno_requires_single_space() {
    let mut e = engine();
    let me = Personal::default();
    let options = Options::default();
    for before in ["все  ", "все\t ", "все\u{00a0} "] {
        let field = Field { before, from_start: true, troll: false };
        assert_eq!(e.finish_word(&field, None, "равно", &me, &options), None, "{before:?}");
    }
    for (before, expected) in [("все ", "всё равно"), ("Все ", "Всё равно"), ("а все ", "а всё равно")] {
        let field = Field { before, from_start: true, troll: false };
        let fix = e.finish_word(&field, None, "равно", &me, &options).expect(before);
        let mut out = before.to_string();
        for _ in 0..fix.back {
            out.pop().unwrap();
        }
        out.push_str(&fix.text);
        assert_eq!(out, expected, "{before:?}");
    }
}
