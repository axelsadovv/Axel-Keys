//! Search over the settings: the field in the side panel, the list under it, the table of what can
//! be found and the mark on the row it leads to. All of it works on this computer and only while
//! the field is open. A new setting gets its line in `ALL`.
use super::*;
use std::cell::RefCell;

type Pair = (&'static str, &'static str);

pub struct Entry {
    /// As the list of results calls it.
    name: Pair,
    /// The label of the row on its page, and the one to show when that row is hidden just now.
    row: Pair,
    or: Pair,
    pub(super) page: Page,
    /// The section to open, or empty.
    pub(super) fold: &'static str,
    /// The settings of a typing test must be open.
    pub(super) gear: bool,
    /// What people call it, in both languages: phrases with commas between them.
    words: &'static str,
}

const NONE: Pair = ("", "");

const fn entry(page: Page, fold: &'static str, name: Pair, row: Pair, or: Pair, words: &'static str) -> Entry {
    Entry { name, row, or, page, fold, gear: false, words }
}
/// A row whose name in the list is its label.
const fn row(page: Page, fold: &'static str, name: Pair, words: &'static str) -> Entry {
    entry(page, fold, name, name, NONE, words)
}

const MODE: Pair = ("Режим теста", "Test mode");
const EFFECT: Pair = ("Когда слово исправлено", "When a word is fixed");
const BACK: Pair = ("Фон", "Background");
const PICTURE: Pair = ("Картинка", "Picture");

const fn look(name: Pair, label: Pair, words: &'static str) -> Entry {
    entry(Page::Design, "look", name, label, EFFECT, words)
}
const fn pane(name: Pair, words: &'static str) -> Entry {
    entry(Page::Design, "glass", name, name, ("Настройка стекла", "Setting up the glass"), words)
}
const fn drill(name: Pair, label: Pair, words: &'static str) -> Entry {
    entry(Page::Train, "", name, label, MODE, words)
}
const fn gear(name: Pair, label: Pair, words: &'static str) -> Entry {
    let mut e = drill(name, label, words);
    e.gear = true;
    e
}

use Page::{Design as Dsn, Keys, Programs as Prg, Settings as Set, Sounds as Snd, Text as Txt};

pub const ALL: &[Entry] = &[
    // ----- settings -----
    row(Txt, "", ("Автоисправление", "Autocorrect"), "выключить программу, включить программу, отключить автозамену, не исправляй вообще, ничего не исправлять, пауза, мешает, не работает, не исправляет, т9, turn off, disable, pause, switch off, stop correcting, t9"),
    row(Keys, "", ("Сочетание клавиш", "Key combination"), "горячая клавиша, горячие клавиши, хоткей, быстро выключить кнопкой, ctrl alt j, hotkey, keyboard shortcut"),
    row(Dsn, "", ("Тема", "Theme"), "темная тема, светлая тема, ночной режим, черный фон, белый фон, черное окно, оформление, dark mode, light mode, black background, appearance"),
    row(Set, "", ("Язык", "Language"), "язык программы, язык интерфейса, русский, английский, перевод, language, russian, english, interface"),
    row(Set, "", ("Запускать вместе с Windows", "Start with Windows"), "автозапуск, автозагрузка, при включении компьютера, запускается сам, трей, autostart, startup, run at boot"),
    row(Set, "", ("Эконом-режим", "Economy mode"), "тормозит, лагает, медленно работает, много памяти, грузит процессор, садит батарею, глючит, зависает, слабый компьютер, ноутбук, убрать анимации, экономия, lag, slow, battery, performance, cpu"),
    // The look of the window.
    row(Dsn, "", ("Стекло", "Glass"), "выключить стекло, убрать стекло, отключить стекло, прозрачность, эффект стекла, liquid glass, ликвид гласс, жидкое стекло, turn off glass, transparency"),
    entry(Dsn, "", ("Готовый вид стекла", "Ready glass"), ("Готовый вид стекла", "Ready glass"), ("Стекло", "Glass"), "как раньше, старое стекло, мягкое, жидкое, пресет, готовые виды, стиль окна, old glass, preset, style"),
    row(Dsn, "", ("Вернуть весь интерфейс", "The whole interface as it was"), "сбросить интерфейс, сбросить оформление, вернуть вид, все испортил, стандартный вид, reset interface, default look"),
    entry(Dsn, "glass", ("Настройка стекла", "Setting up the glass"), ("Настройка стекла", "Setting up the glass"), NONE, "свойства стекла, параметры стекла, glass settings"),
    pane(("Преломление", "Bending"), "изгиб фона, искажение, линза, refraction, distortion"),
    pane(("Ширина кромки", "Width of the edge"), "толщина края, кромка стекла, edge width, bevel"),
    pane(("Форма кромки", "Shape of the edge"), "выпуклость, профиль края, edge shape, curve"),
    pane(("Матовость", "Frost"), "размытие стекла, матовое стекло, прозрачное стекло, frosted, blur of glass"),
    pane(("Плотность", "Density"), "прозрачность панелей, непрозрачнее, темнее панели, opacity, transparency of panes"),
    pane(("Цвет стекла", "Colour of the glass"), "цветное стекло, оттенок панелей, glass color, tint"),
    pane(("Яркость бликов", "Highlights"), "блики, блестит, отражение, shine, reflections"),
    pane(("Откуда свет", "Where the light is"), "направление света, источник света, light direction"),
    pane(("Радуга на краю", "Rainbow at the rim"), "цветная кромка, разноцветный край, радуга стекла, chromatic, rainbow edge"),
    pane(("Тень", "Shadow"), "тени под панелями, shadows"),
    pane(("Обводка", "Outline"), "линия по краю, рамка, контур, border"),
    entry(Dsn, "power", ("Качество стекла", "Quality of the glass"), ("Качество стекла", "Quality of the glass"), ("Графика", "Graphics"), "лагает стекло, облегчить стекло, полное, простое, glass quality"),
    row(Dsn, "near", ("Подсвечивать кромки", "Light up the rims"), "подсветка мыши, свет за мышкой, подсветка курсора, выключить подсветку, убрать свет, mouse light, pointer glow"),
    entry(Dsn, "near", ("Цвет подсветки у мыши", "Colour of the pointer light"), ("Цвет подсветки", "Colour of the light"), ("Подсвечивать кромки", "Light up the rims"), "цвет за мышкой, цвет при наведении, цвет курсора, mouse colour, hover color"),
    entry(Dsn, "near", ("Яркость подсветки у мыши", "Brightness of the pointer light"), ("Яркость подсветки", "Brightness of the light"), ("Подсвечивать кромки", "Light up the rims"), "ярче свет за мышкой, mouse light brightness"),
    entry(Dsn, "near", ("Размер подсветки у мыши", "Reach of the pointer light"), ("Размер подсветки", "Reach of the light"), ("Подсвечивать кромки", "Light up the rims"), "дальше свет от мыши, light size, reach"),
    row(Dsn, "shape", ("Скругление углов", "Rounding of the corners"), "круглые углы, квадратные углы, острые углы, corner radius, rounded"),
    row(Dsn, "shape", ("Отступы между карточками", "Space between the cards"), "расстояние, плотнее, компактно, spacing, gaps, compact"),
    row(Dsn, "shape", ("Высота строк", "Height of the rows"), "плотность строк, компактный список, row height, density of rows"),
    row(Dsn, "shape", ("Размер текста", "Size of the text"), "мелкий шрифт, крупный шрифт, увеличить буквы, размер шрифта, font size, larger text"),
    row(Dsn, "shape", ("Размер интерфейса", "Size of the interface"), "масштаб, увеличить окно, все мелкое, крупнее, zoom, scale, interface size"),
    row(Dsn, "back", ("Яркость фона", "Brightness of the background"), "темнее фон, светлее фон, background brightness"),
    entry(Dsn, "back", ("Мягкость шёлка", "Softness of the silk"), ("Мягкость шёлка", "Softness of the silk"), BACK, "размыть шелк, размытие фона, blur background"),
    entry(Dsn, "back", ("Скорость фона", "Speed of the background"), ("Скорость фона", "Speed of the background"), BACK, "остановить фон, фон движется, медленнее фон, background speed, stop background"),
    row(Dsn, "motion", ("Анимации окна", "Animations of the window"), "выключить анимации, убрать движение, отключить анимацию интерфейса, reduce motion, animations off"),
    entry(Dsn, "motion", ("Скорость анимаций", "Speed of the animations"), ("Скорость анимаций", "Speed of the animations"), ("Анимации окна", "Animations of the window"), "быстрее окно, медленнее анимации, animation speed of the window"),
    entry(Dsn, "motion", ("Упругость", "Springiness"), ("Упругость", "Springiness"), ("Анимации окна", "Animations of the window"), "пружинит, отскок, желе, bounce, spring"),
    entry(Dsn, "views", ("Свои виды", "Your own looks"), ("Сохранить нынешний вид", "Keep the present look"), NONE, "сохранить оформление, своя тема, поделиться видом, загрузить вид, экспорт темы, импорт темы, own theme, save theme, export, import"),
    // Colours and background.
    entry(Dsn, "back", ("Вернуть обычные цвета", "Back to the usual colours"), ("Вернуть как было", "Back to the usual"), NONE, "сбросить цвета, сбросить фон, по умолчанию, стандартный фон, серый шелк, вернуть как было, reset colors, default background"),
    row(Dsn, "colors", ("Цвет выделения", "Highlight colour"), "акцент, цвет кнопок, цвет переключателей, accent color, highlight color"),
    row(Dsn, "colors", ("Цвет текста", "Text colour"), "цвет букв в окне, цвет шрифта, text color, font color"),
    row(Dsn, "back", BACK, "фон окна, черный фон, однотонный, градиент, шелк, движущийся фон, обои, background, wallpaper"),
    entry(Dsn, "back", ("Цвета фона", "Background colours"), ("Цвета фона", "Background colours"), BACK, "черный фон, черный и белый, розовый фон, цвет фона, готовые сочетания, background color"),
    entry(Dsn, "back", ("Цвет шёлка", "Silk colour"), ("Цвет шёлка", "Silk colour"), BACK, "цвет волн, цвет движущегося фона, оттенок, silk color"),
    entry(Dsn, "back", ("Основной цвет фона", "Base colour of the background"), ("Основной цвет", "Base colour"), BACK, "основа, черный фон, цвет подложки, base color"),
    row(Dsn, "back", PICTURE, "своя картинка на фон, поставить фото, обои, picture, image, photo, wallpaper"),
    entry(Dsn, "back", ("Затемнение картинки", "Dimming of the picture"), ("Затемнение", "Dimming"), PICTURE, "темнее фон, картинка слишком яркая, dim, darken"),
    entry(Dsn, "back", ("Размытие картинки", "Blur of the picture"), ("Размытие", "Blur"), PICTURE, "размыть фон, blur"),
    row(Dsn, "power", ("Графика", "Graphics"), "стекло, liquid glass, тормозит окно, лагает, слабая видеокарта, качество графики, graphics, gpu, video card, lag"),
    entry(Dsn, "power", ("Упрощать фон, если тормозит", "Simplify the background when slow"), ("Упрощать фон при тормозах", "Simplify the background when slow"), ("Графика", "Graphics"), "слабый компьютер, тормозит окно, лагает, без видеокарты, стекло, liquid glass, weak computer, lag, light graphics"),
    // The correction effect.
    entry(Dsn, "look", ("Анимация исправления", "Correction effect"), EFFECT, NONE, "эффект, убрать анимацию, выключить анимацию, сияние, росчерк, акварель, эхо, мигает, мигание, отвлекает, animation, effect, flash, aurora"),
    look(("Цвет анимации", "Colour of the effect"), ("Цвет", "Colour"), "цвет эффекта, цвет сияния, цвет подсветки слова, effect color"),
    look(("Свой цвет анимации", "Own colour of the effect"), ("Свой цвет", "Own colour"), "любой цвет эффекта, custom effect color"),
    look(("Насыщенность анимации", "Saturation of the effect"), ("Насыщенность", "Saturation"), "бледный эффект, сочный, saturation"),
    look(("Перелив анимации", "Colour change of the effect"), ("Перелив", "Colour change"), "радуга, переход цветов, gradient of effect"),
    look(("Скорость анимации", "Speed of the effect"), ("Скорость", "Speed"), "быстрее анимация, медленнее эффект, animation speed"),
    look(("Размер анимации", "Size of the effect"), ("Размер", "Size"), "больше эффект, меньше эффект, effect size"),
    look(("Яркость анимации", "Brightness of the effect"), ("Яркость", "Brightness"), "слишком ярко, тусклее, effect brightness"),
    look(("Свечение букв", "Glow of the letters"), ("Свечение букв", "Glow of the letters"), "буквы светятся, glow"),
    look(("Длительность следа анимации", "How long the effect stays"), ("Длительность следа", "Trail"), "как долго горит, остается, сохнет, расходится, дольше эффект, duration"),
    look(("Густота анимации", "Density of the effect"), ("Густота следа", "Density"), "частота перелива, толщина пера, густота краски, сколько линий, thickness"),
    look(("Вернуть обычный вид анимации", "Usual look of the effect"), ("Вернуть как было", "Back to the usual"), "сбросить эффект, как было, по умолчанию, reset effect, default"),
    // Programs.
    entry(Prg, "", ("Игры", "Games"), ("Игры", "Games"), NONE, "в игре, чат игры, майнкрафт, minecraft, дота, кс, cs2, звук в игре, выключить в играх, не работает в игре, games, chat, sound in games"),
    entry(Prg, "", ("Подсказки и эффекты поверх игр", "Suggestions and effects over games"), ("Подсказки и эффекты поверх игр", "Suggestions and effects over games"), ("Программы", "Programs"), "анимация в игре, фпс, fps, просадка фпс, оверлей, поверх игры, overlay"),
    row(Keys, "", ("КАПС по сочетанию", "Capitals by combination"), "капс, капслок, заглавными, большими буквами, в верхний регистр, регистр, caps, capitals, uppercase"),
    row(Keys, "", ("Раскладка одной клавишей", "Layout by one key"), "переключать язык, сменить раскладку, ctrl, контрол, переключение клавишей, switch layout, language key"),
    row(Page::Home, "", ("Поделиться", "Share"), "карточка, сколько исправлено, статистика, картинка, share, stats, picture"),
    entry(Prg, "", ("Программы и игры", "Programs and games"), ("Игры", "Games"), NONE, "отключить в игре, выключить в играх, не работать в программе, исключения, список программ, только звук в игре, дота, кс, cs2, телеграм, telegram, редактор кода, терминал, приложения, apps, games, exclude, disable in game"),
    entry(Prg, "", ("Работать на полном экране", "Work in full screen"), ("Работать на полном экране", "Work in full screen"), ("Программы", "Programs"), "весь экран, фулскрин, не работает в полном экране, fullscreen"),
    // Atoll.
    entry(Set, "atoll", ("Работает с Atoll", "Works with Atoll"), ("Показывать исправления на островке", "Show corrections on the island"), ("Работает с Atoll", "Works with Atoll"), "атолл, островок, динамический остров, остров сверху, показывать исправления, atoll, dynamic island, island"),
    // About.
    entry(Set, "about", ("Проверить обновления", "Check for updates"), ("Проверить обновления", "Check for updates"), NONE, "обновить программу, новая версия, какая версия, update, upgrade, version"),
    row(Set, "about", ("Настроить под себя", "Set it up for me"), "первые вопросы, мастер настройки, настроить заново, пройти опрос, setup wizard, questions"),
    row(Set, "about", ("Память сейчас", "Memory in use"), "сколько занимает памяти, оперативка, озу, ram, memory"),
    row(Set, "about", ("Что программа не делает", "What the program does not do"), "приватность, следит, отправляет текст, интернет, пароли, безопасность, кейлоггер, privacy, security, keylogger, internet"),
    row(Set, "about", ("Где лежат данные", "Where the data is"), "папка с настройками, файлы программы, data folder, settings file"),
    row(Set, "about", ("Удаление", "Removal"), "удалить программу, снести, деинсталляция, delete program, uninstall, remove program"),
    // ----- text -----
    row(Txt, "", ("Как исправлять", "How to correct"), "бережно, баланс, смело, слишком часто исправляет, исправляет то что не надо, исправляет не то, stop changing my words, мало исправляет, портит слова, меняет правильные слова, агрессивнее, careful, balanced, bold, too many corrections"),
    row(Txt, "", ("Подсказки у курсора", "Suggestions at the cursor"), "выключить подсказки, убрать подсказки, мешают подсказки, дописывает слова, автодополнение, серый текст, suggestions, autocomplete, predictions"),
    row(Txt, "typos", ("Опечатки", "Typos"), "ошибки в словах, исправлять опечатки, превет, орфография, typos, spelling, misspelled"),
    row(Txt, "typos", ("Забытая раскладка", "Wrong layout"), "не та раскладка, переключать язык, ghbdtn, привет, латиница вместо русских, пунто свитчер, wrong keyboard layout, punto switcher"),
    row(Txt, "typos", ("Раскладка внутри слова", "Layout mid-word"), "смешанные буквы, полслова на другом языке, mixed layout"),
    row(Txt, "typos", ("Пробелы", "Spaces"), "слитно написал, раздельно, пропущенный пробел, лишний пробел, разрывает слова, склеивает, какдела, missing space, split words"),
    row(Txt, "typos", ("Второй взгляд", "Second look"), "перечитывает слово, исправляет предыдущее слово, меняет прошлое слово, second look, previous word"),
    row(Txt, "typos", ("Не трогать украинские слова", "Leave Ukrainian words alone"), "украинский, украинские, мова, українська, дякую, ukrainian"),
    row(Txt, "typos", ("Не трогать незнакомые имена", "Keep unfamiliar names"), "не исправлять имена, фамилии, никнеймы, названия, names, nicknames"),
    row(Txt, "signs", ("Имена и города", "Names and cities"), "имена с большой буквы, города, саша, москва, proper names, capitalize names"),
    row(Txt, "signs", ("Начало предложения", "Start of a sentence"), "большая буква, заглавная буква, с маленькой буквы, первая буква, после точки, capital letter, capitalization, uppercase, lowercase"),
    row(Txt, "signs", ("Две заглавные", "Two capitals"), "две большие буквы, заглавные подряд, капс, капслок, capslock, caps lock, shift залип, two capitals"),
    row(Txt, "signs", ("Запятые", "Commas"), "запятая, знаки препинания, пунктуация, ставит запятые сам, comma, punctuation"),
    row(Txt, "signs", ("Окончания", "Endings"), "грамматика, согласование, ихний, род, меняет окончания, grammar, endings"),
    row(Txt, "signs", ("Английская грамматика", "English grammar"), "артикли, английский, articles, a, an, their, there"),
    row(Txt, "signs", ("Буква ё", "The letter ё"), "ставить е с точками, еще ещё, ёфикатор, yo letter"),
    row(Txt, "signs", ("Слово дважды", "A word typed twice"), "повтор слова, удвоенные слова, два одинаковых слова, repeated word, duplicate"),
    row(Txt, "signs", ("Дефисы", "Hyphens"), "дефис, тире, кто то, во первых, черточка, hyphen, dash"),
    row(Txt, "signs", ("Два пробела подряд", "Two spaces in a row"), "двойной пробел, точка двойным пробелом, ставится точка, double space, full stop, period"),
    row(Txt, "words", ("Мои слова", "My words"), "свой словарь, добавить слово, не исправляй мат, не исправлять мат, ругательства, матерные, сленг, мое слово, не трогать слово, my dictionary, add word, slang, swear words"),
    row(Txt, "words", ("Сокращения", "Shortcuts"), "свои сокращения, автозамена фраз, автотекст, шаблоны, text expander, abbreviations"),
    row(Txt, "words", ("Готовые сокращения", "Common abbreviations"), "спс спасибо, пж пожалуйста, мб, разворачивает сокращения, thx, btw, idk"),
    row(Txt, "words", ("Чёрный список", "Blacklist"), "запретить слово, не предлагать слово, не подсказывать мат, заблокировать, banned words, block word, profanity"),
    row(Txt, "suggest", ("Несколько слов сразу", "Several words at once"), "подсказывать фразы, длинные подсказки, длина, phrases, multiple words"),
    row(Txt, "suggest", ("Задержка", "Delay"), "подсказка появляется слишком быстро, медленно появляется подсказка, delay, timeout"),
    row(Keys, "", ("Принять подсказку", "Take a suggestion"), "клавиша подсказки, tab, таб, стрелка вправо, правый alt, accept suggestion key"),
    row(Keys, "", ("Своё слово или исправленное", "Your word or the corrected one"), "отменить исправление, вернуть слово, вернуть как было, двойной shift, шифт, горячая клавиша отмены, ctrl z, undo, revert"),
    row(Txt, "undo", ("Backspace отменяет исправление", "Backspace undoes a fix"), "бэкспейс, стереть возвращает слово, отмена бекспейсом, backspace undo"),
    row(Txt, "undo", ("Проверять слово при Enter", "Check the word on Enter"), "энтер, отправка сообщения, последнее слово в сообщении, send message"),
    entry(Txt, "undo", ("Спрашивать перед заменой", "Ask before a change"), ("Спрашивать перед заменой", "Ask before a change"), NONE, "не менять само, подтверждать, только по клавише, без автозамены, confirm, ask first"),
    row(Txt, "undo", ("Чувствительность", "Sensitivity"), "сила исправления, смелость, порог, исправляет слишком часто, strength, aggressiveness"),
    // Learning: after the suggestions themselves, which share their name.
    row(Txt, "learn", ("Дообучать подсказки", "Train suggestions"), "обучение, учится на мне, подстраивается под меня, нейросеть, learning, training, adapt"),
    row(Txt, "learn", ("Забыть всё", "Forget everything"), "удалить мои данные, очистить фразы, сбросить обучение, приватность, forget, delete data, clear history, privacy"),
    // ----- sounds -----
    row(Snd, "", ("Звук клавиш", "Key sounds"), "выключить звук, включить звук, без звука, щелчки, клики, стук клавиатуры, шумит, mute, sound off, clicks"),
    row(Snd, "", ("Звук исправления", "Sound of a fix"), "выключить звук, звон, динь, пищит при исправлении, mute, chime, correction sound"),
    row(Snd, "", ("Громкость", "Volume"), "громкость звука, тише, громче, слишком громко, тихо, тихий звук, too loud, too quiet, volume, louder, quieter"),
    row(Snd, "", ("Высота звука", "Pitch"), "тон звука, выше, ниже, писклявый, pitch, tone"),
    row(Snd, "", ("Длина звука", "Length"), "короче звук, длиннее звук, length of sound"),
    entry(Snd, "", ("Живость звука", "Liveliness of the sound"), ("Живость", "Liveliness"), NONE, "нажатия звучат одинаково, разнообразие звука, variation"),
    row(Snd, "", ("Пробел и Enter звучат ниже", "Space and Enter sound lower"), "звук пробела, большие клавиши, space sound"),
    row(Snd, "", ("Набор звуков клавиш", "Key sound set"), "другой звук клавиш, выбрать звук, механическая клавиатура, свитчи, sound pack, mechanical"),
    row(Snd, "", ("Свой звук", "Your own sound"), "загрузить звук, свой файл, mp3, wav, custom sound"),
    entry(Snd, "", ("Мой звук без изменений", "My sound unchanged"), ("Мой звук без изменений", "My sound unchanged"), ("Свой звук", "Your own sound"), "не обрезать файл, как в файле, raw sound"),
    // ----- typing test -----
    drill(("Режим тренировки", "Training mode"), MODE, "скорость печати, проверить скорость, на время, на слова, тексты, пословицы, дзен, свой текст, против автора, без ошибок, слабые буквы, дождь игра, zen, rain game, mode"),
    drill(("Длина теста", "Test length"), ("Длина теста", "Test length"), "сколько секунд, сколько слов, время теста, 15 30 60 120, seconds, duration"),
    drill(("Словарь теста", "Test dictionary"), ("Словарь теста", "Test dictionary"), "сложные слова, простые слова, частые слова, 200 1000, difficulty, words list"),
    drill(("Язык тренировки", "Training language"), ("Язык теста", "Test language"), "печатать на английском, печатать на русском, typing language"),
    drill(("Настройки теста", "Test settings"), ("Настройки теста", "Test settings"), "шестеренка, настройки тренировки, gear, training options"),
    drill(("Клавиатура на экране", "Keyboard on screen"), ("Клавиатура на экране", "Keyboard on screen"), "показывать клавиши, виртуальная клавиатура, on screen keyboard"),
    drill(("Тень рекорда", "Shadow of your best"), ("Тень: бежит со скоростью вашего рекорда", "A shadow runs at your best speed"), "тень, призрак, вторая каретка, pace, ghost"),
    drill(("Т9 в тренировке", "T9 in training"), ("С автозаменой Axel Keys: насколько с ней быстрее", "With Axel Keys corrections: how much faster is it"), "тренировка с автозаменой, помощь в тесте, corrections during test"),
    drill(("Цифры в тренировке", "Numbers in training"), ("Цифры", "Numbers"), "числа в тесте, digits"),
    entry(Page::Train, "", ("Знаки препинания в тренировке", "Punctuation in training"), ("Знаки препинания", "Punctuation"), ("Знаки препинания в тексте", "Punctuation in the text"), "запятые и точки в тесте, пунктуация в тренировке, punctuation"),
    entry(Page::Train, "", ("Заглавные буквы в тренировке", "Capital letters in training"), ("Заглавные буквы", "Capital letters"), ("Заглавные буквы в тексте", "Capital letters in the text"), "большие буквы в тесте, capitals in test"),
    gear(("Ошибка в тренировке", "A slip in training"), ("Ошибка", "A slip"), "стоп на букве, стоп на слове, останавливаться при ошибке, stop on error"),
    gear(("Размер текста тренировки", "Text size in training"), ("Размер текста", "Text size"), "мелкий текст, крупнее буквы, шрифт, font size, bigger text"),
    gear(("Каретка", "Caret"), ("Каретка", "Caret"), "курсор в тренировке, вид курсора, линия блок черта, cursor"),
    gear(("Без Backspace", "No Backspace"), ("Без Backspace", "No Backspace"), "запретить стирать, нельзя исправлять в тесте, no backspace"),
    gear(("Требовать ё", "Require ё"), ("Требовать ё", "Require ё"), "буква ё в тренировке, е вместо ё, strict yo"),
    gear(("Плавная каретка", "Smooth caret"), ("Плавная каретка", "Smooth caret"), "курсор прыгает, smooth cursor"),
    gear(("Одна строка", "One line"), ("Одна строка", "One line"), "текст в одну строку, бегущая строка, single line"),
    gear(("Проверять часы", "Check the clock"), ("Проверять часы", "Check the clock"), "замедленное время, спидхак, рекорд не засчитан, часы windows, speedhack, slowed clock"),
];

impl Entry {
    /// Where it lives: the page, then the section.
    fn place(&self) -> String {
        let page = match self.page {
            Page::Home => tr("Главная", "Home"),
            Page::Train => tr("Тренировка", "Training"),
            Page::Text => tr("Исправление", "Correction"),
            Page::Keys => tr("Клавиши", "Keys"),
            Page::Programs => tr("Программы", "Programs"),
            Page::Sounds => tr("Звуки", "Sounds"),
            Page::Design => tr("Интерфейс", "Interface"),
            Page::Settings => tr("Общие", "General"),
        };
        let part = match self.fold {
            "glass" => tr("Настройка стекла", "Setting up the glass"),
            "near" => tr("Подсветка у мыши", "Light at the pointer"),
            "shape" => tr("Форма и размер", "Shape and size"),
            "colors" => tr("Цвета", "Colours"),
            "back" => tr("Фон", "Background"),
            "motion" => tr("Движение", "Movement"),
            "power" => tr("Качество и нагрузка", "Quality and load"),
            "views" => tr("Свои виды", "Your own looks"),
            "look" => tr("Анимация исправления", "Correction effect"),
            "learn" => tr("Дообучение подсказок", "Learning"),
            "about" => tr("О программе", "About"),
            "typos" => tr("Что исправлять", "What to correct"),
            "signs" => tr("Знаки и заглавные", "Signs and capitals"),
            "words" => tr("Мои слова", "My words"),
            "suggest" => tr("Подсказки", "Suggestions"),
            "undo" => tr("Отмена и подтверждение", "Undo and confirm"),
            _ if self.gear => tr("Настройки теста", "Test settings"),
            _ => "",
        };
        if part.is_empty() { page.to_string() } else { format!("{page} → {part}") }
    }
}

// ----- matching -----

fn words(s: &str) -> Vec<Vec<char>> {
    s.to_lowercase().replace('ё', "е").split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| w.chars().collect()).collect()
}

/// The same keys pressed with the other layout on: to Russian or to English.
fn other_layout(s: &str, to_ru: bool) -> String {
    const EN: &str = "`qwertyuiop[]asdfghjkl;'zxcvbnm,.";
    const RU: &str = "ёйцукенгшщзхъфывапролджэячсмитьбю";
    let (from, to) = if to_ru { (EN, RU) } else { (RU, EN) };
    s.to_lowercase().chars().map(|c| from.chars().position(|f| f == c).and_then(|i| to.chars().nth(i)).unwrap_or(c)).collect()
}

/// Letters put in, left out, changed or swapped with a neighbour.
fn distance(a: &[char], b: &[char]) -> usize {
    let mut rows = [vec![0; b.len() + 1], (0..=b.len()).collect::<Vec<usize>>(), vec![0; b.len() + 1]];
    for i in 1..=a.len() {
        rows[2][0] = i;
        for j in 1..=b.len() {
            let mut d = (rows[1][j] + 1).min(rows[2][j - 1] + 1).min(rows[1][j - 1] + (a[i - 1] != b[j - 1]) as usize);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(rows[0][j - 2] + 1);
            }
            rows[2][j] = d;
        }
        rows.rotate_left(1);
    }
    rows[1][b.len()]
}

/// How well a word of the question fits a word of the table, 0 to 1.
fn fit_word(q: &[char], k: &[char]) -> f32 {
    if q == k {
        return 1.0;
    }
    let (n, m) = (q.len(), k.len());
    if n >= 2 && k.starts_with(q) {
        return 0.7 + 0.2 * n as f32 / m as f32;
    }
    // Another form of the word: the same beginning, another ending.
    let same = q.iter().zip(k).take_while(|(a, b)| a == b).count();
    if same >= 3 && n - same <= 2 && m - same <= 3 {
        return 0.72;
    }
    // A typo, in the whole word or in a beginning of it.
    if n >= 4 && m >= 4 {
        let most = if n >= 8 { 2 } else { 1 };
        if n.abs_diff(m) <= most {
            let d = distance(q, k);
            if d <= most {
                return if d <= 1 { 0.6 } else { 0.45 };
            }
        }
        if n >= 5 && m > n && distance(q, &k[..n]) <= 1 {
            return 0.5;
        }
    }
    0.0
}

/// Words that say nothing about which setting is meant.
fn empty_word(w: &str) -> bool {
    "и в во на не а по за с со к у о об из для как что где чтобы чтоб мне я мой мое моя меня это или бы ли же так the a an to of in on is it i my me how do can where what when with for not don t dont please очень про то вообще все всю этой этом эту этот тут здесь пожалуйста подскажите can you"
        .split(' ')
        .any(|x| x == w)
}

/// Words that say what to do with it, and "in the program": they count, but little.
fn doing_word(w: &str) -> bool {
    ["программе", "выключ", "отключ", "включ", "убра", "убер", "сдела", "поменя", "измени", "настро", "выбра", "хочу", "нужно", "надо", "turn", "off", "disable", "enable", "change", "set", "remove", "stop", "make", "want"]
        .iter()
        .any(|x| w.starts_with(x))
}

/// Entries that fit one reading of the question, the best first, with their scores, and whether
/// every word of it is known. A reading in the other layout is taken only when it is.
fn rank(query: &str) -> (Vec<(f32, usize)>, bool) {
    let all = words(query);
    let mut asked: Vec<&Vec<char>> = all.iter().filter(|w| !empty_word(&w.iter().collect::<String>())).collect();
    if asked.is_empty() {
        asked = all.iter().collect();
    }
    // A long sentence: what is meant often stands at its end.
    asked.truncate(16);
    if asked.is_empty() {
        return (vec![], false);
    }
    // The phrases of every entry: its names first, they weigh more.
    let table: Vec<Vec<(f32, Vec<Vec<char>>)>> = ALL
        .iter()
        .map(|e| {
            let names = [e.name.0, e.name.1].map(|n| (1.15, words(n)));
            names.into_iter().chain(e.words.split(',').map(|p| (1.0, words(p)))).collect()
        })
        .collect();
    let best = |q: &[char], phrase: &[Vec<char>]| phrase.iter().map(|k| fit_word(q, k)).fold(0.0, f32::max);
    let fits: Vec<Vec<f32>> = asked
        .iter()
        .map(|q| table.iter().map(|p| p.iter().map(|(w, ws)| best(q, ws) * w).fold(0.0, f32::max)).collect())
        .collect();
    // A word found in few entries tells more; a word found nowhere is not counted at all.
    let weights: Vec<f32> = asked
        .iter()
        .zip(&fits)
        .map(|(q, f)| {
            let found = f.iter().filter(|x| **x > 0.0).count();
            if found == 0 {
                return 0.0;
            }
            let rare = (1.0 + ALL.len() as f32 / found as f32).ln();
            if doing_word(&q.iter().collect::<String>()) { rare * 0.25 } else { rare }
        })
        .collect();
    let total: f32 = weights.iter().sum();
    if total == 0.0 {
        return (vec![], false);
    }
    let known = weights.iter().all(|w| *w > 0.0) && asked.iter().all(|q| q.len() > 1);
    let mut out: Vec<(f32, usize)> = (0..ALL.len())
        .map(|i| {
            let mut score = weights.iter().zip(&fits).map(|(w, f)| w * f[i]).sum::<f32>() / total;
            // All of the question in one phrase: that is what was meant.
            let together = table[i]
                .iter()
                .map(|(_, ws)| {
                    let each: Vec<f32> = asked.iter().map(|q| best(q, ws)).collect();
                    if each.iter().all(|x| *x >= 0.45) { each.iter().sum::<f32>() / each.len() as f32 } else { 0.0 }
                })
                .fold(0.0, f32::max);
            if asked.len() > 1 {
                score += 0.6 * together;
            }
            (score, i)
        })
        .filter(|x| x.0 >= 0.4)
        .collect();
    out.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    (out, known)
}

const SHOWN: usize = 6;

/// What the list shows for what was typed, the other keyboard layout tried too.
pub fn search(query: &str) -> Vec<usize> {
    let mut found = rank(query).0;
    for to_ru in [true, false] {
        let turned = other_layout(query, to_ru);
        if turned != query.to_lowercase() {
            let (mut other, known) = rank(&turned);
            other.iter_mut().for_each(|x| x.0 *= 0.9);
            if known && other.first().map_or(0.0, |x| x.0) > found.first().map_or(0.0, |x| x.0) {
                found = other;
            }
        }
    }
    let least = found.first().map_or(0.0, |x| x.0 * 0.6);
    found.into_iter().take_while(|x| x.0 >= least).take(SHOWN).map(|x| x.1).collect()
}

// ----- the mark on the row -----

struct Seek {
    page: Page,
    row: &'static str,
    or: &'static str,
    at: Instant,
    frames: u32,
    /// The page still moves to the row: until the person scrolls.
    follow: bool,
    found: Option<Rect>,
    other: Option<Rect>,
    /// Both are not there in some kinds of typing test: then the choice of the kind.
    last: Option<Rect>,
}

thread_local! {
    static SEEK: RefCell<Option<Seek>> = const { RefCell::new(None) };
}

const LIT: f32 = 2.6;

/// `label` is `name` itself, or `name` with a value after it.
fn is(label: &str, name: &str) -> bool {
    !name.is_empty() && label.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with("  ") || rest.starts_with(':'))
}

/// The pages report where their rows are. Costs nothing while nothing is looked for.
pub(super) fn mark(label: &str, r: Rect) {
    SEEK.with_borrow_mut(|s| {
        let Some(s) = s else { return };
        // A section may be called as a row inside it: the row comes later and is the one meant.
        if is(label, s.row) {
            s.found = Some(r);
        } else if s.other.is_none() && is(label, s.or) {
            s.other = Some(r);
        } else if s.page == Page::Train && is(label, tr(MODE.0, MODE.1)) {
            s.last = Some(r);
        }
    });
}

pub(super) fn seek(e: &Entry) {
    let (row, or) = (tr(e.row.0, e.row.1), tr(e.or.0, e.or.1));
    SEEK.set(Some(Seek { page: e.page, row, or, at: Instant::now(), frames: 0, follow: true, found: None, other: None, last: None }));
}

pub(super) fn forget() {
    SEEK.set(None);
}

/// The page is still on its way to the row: frames must come even in economy mode.
pub(super) fn moving() -> bool {
    SEEK.with_borrow(|s| s.as_ref().is_some_and(|s| s.frames < 24 && s.follow))
}

/// Before the page is drawn.
pub(super) fn begin() {
    SEEK.with_borrow_mut(|s| {
        if let Some(s) = s {
            (s.found, s.other, s.last) = (None, None, None);
        }
    });
}

/// After the page is drawn: light the row and tell where the page has to scroll to.
pub(super) fn light(ui: &mut Ui, scroll: f32, room: f32) -> Option<f32> {
    SEEK.with_borrow_mut(|cell| {
        let s = cell.as_mut()?;
        let age = s.at.elapsed().as_secs_f32();
        if age > LIT && s.frames >= 24 {
            *cell = None;
            return None;
        }
        s.frames += 1;
        s.follow &= ui.e.wheel == 0.0 && !ui.e.pressed;
        let r = s.found.or(s.other).or(s.last)?;
        let strong = ((LIT - age) / 0.6).clamp(0.0, 1.0);
        let wave = if ui.eco { 1.0 } else { 0.75 + 0.25 * (age * 7.0).cos() };
        let b = r.grow(3.0);
        let b = rect(r.x - 10.0, b.y, r.w + 20.0, b.h);
        let c = ui.accent(0.09 * strong * wave);
        ui.fill(L::Ink, b, 16.0, c);
        let c = ui.accent(0.9 * strong * wave);
        ui.line(L::Top, b, 16.0, 2.0, c);
        ui.moving = true;
        (s.follow && s.frames < 60).then(|| (scroll + r.y + r.h / 2.0 - ui.h * 0.45).clamp(0.0, room))
    })
}

#[cfg(test)]
pub(super) fn lit() -> (bool, bool) {
    SEEK.with_borrow(|s| s.as_ref().map_or((false, false), |s| (s.found.is_some(), s.other.or(s.last).is_some())))
}

// ----- the field and the list -----

#[derive(Default)]
pub struct Search {
    pub open: bool,
    query: String,
    /// The query the results are for.
    made: Option<String>,
    results: Vec<usize>,
    chosen: usize,
    mouse: [f32; 2],
}

impl Search {
    pub fn start(&mut self, ui: &mut Ui) {
        *self = Search { open: true, ..Default::default() };
        ui.set_spring(id("find"), 0.0);
    }

    /// The list is not yet the one for the text in the field: one more frame at once.
    pub fn stale(&self) -> bool {
        self.open && self.made.as_ref() != Some(&self.query)
    }

    /// Escape first empties the field, then closes it. False when it was closed.
    pub fn escape(&mut self) -> bool {
        if !self.open {
            return false;
        }
        if self.query.is_empty() {
            self.open = false;
        } else {
            self.query.clear();
        }
        true
    }

    /// The field, and the list under it while it is open. `at` is the field in the side panel.
    /// Gives the entry that was picked and whether a click or Ctrl+F has just opened the search.
    pub(super) fn show(&mut self, ui: &mut Ui, at: Rect) -> (Option<&'static Entry>, bool) {
        let was = self.open;
        if ui.e.find && !self.open {
            self.start(ui);
        }
        ui.lifted = self.open;
        ui.alpha = 1.0;
        ui.clip = rect(-50.0, -50.0, ui.w + 100.0, ui.h + 100.0);
        let mut k = 0.0;
        if self.open {
            k = ui.spring_from(id("find"), 1.0, 420.0, 0.0).clamp(0.0, 1.0);
            let shade = ui.paper(0.45 * k);
            ui.fill(L::Pane, rect(0.0, 0.0, ui.w, ui.h), 0.0, shade);
            // Keys that move in the list and Enter are not text.
            let n = self.results.len().max(1) as i32;
            self.chosen = (self.chosen as i32 + ui.e.arrows).rem_euclid(n) as usize;
        }
        let mut on = self.open;
        let pressed_in_field = ui.e.pressed && ui.hover(at);
        let enter = ui.field(id("find field"), at, &mut self.query, tr("Поиск настроек", "Search settings"), &mut on);
        if self.query.is_empty() {
            let c = ui.ink(0.7);
            ui.icon(L::Ink, '\u{E721}', at.right() - 20.0, at.y + at.h / 2.0, 14.0, c);
        }
        if pressed_in_field && !self.open {
            self.start(ui);
        }
        if !self.open {
            if ui.hover(at) {
                ui.tip("Ctrl+F".into(), at.x + at.w / 2.0, at.y);
            }
            ui.lifted = false;
            return (None, false);
        }
        if self.made.as_ref() != Some(&self.query) {
            self.results = search(&self.query);
            self.made = Some(self.query.clone());
            self.chosen = 0;
        }
        let none = self.results.is_empty();
        let examples: [&str; 4] = [
            tr("выключить звук", "turn off sound"),
            tr("запятые", "commas"),
            tr("чёрный фон", "dark theme"),
            tr("отключить в игре", "disable in game"),
        ];
        const ROW: f32 = 50.0;
        let head = if none { 58.0 } else { 0.0 };
        let count = if none { examples.len() } else { self.results.len() };
        let w = 460.0f32.min(ui.w - at.x - 16.0);
        let r = rect(at.x, at.bottom() + 8.0 + (1.0 - k) * 14.0, w, head + count as f32 * ROW + 16.0);
        ui.alpha = k;
        let t = ui.paper(0.82);
        ui.glass(L::Pane, r, 24.0, 30.0, 0.97, t, 1.0, 34.0);
        if none {
            let title = if self.query.trim().is_empty() {
                tr("Напишите своими словами, что настроить", "Say in your own words what to set up")
            } else {
                tr("Ничего не нашлось. Напишите проще", "Nothing found. Try simpler words")
            };
            ui.text(L::Ink, title, r.x + 22.0, r.y + 30.0, 14.5, 600.0, 1.0);
            ui.text(L::Ink, tr("Например:", "For example:"), r.x + 22.0, r.y + 52.0, 12.5, 450.0, 0.68);
        }
        let moved = ui.e.mouse != self.mouse;
        self.mouse = ui.e.mouse;
        let mut picked = None;
        let mut typed = None;
        for i in 0..count {
            let line = rect(r.x + 8.0, r.y + 8.0 + head + i as f32 * ROW, r.w - 16.0, ROW - 2.0);
            let (_, click) = ui.press(id(("find row", i)), line);
            if moved && ui.hover(line) && !none {
                self.chosen = i;
            }
            let lit = if none { ui.hover(line) } else { i == self.chosen };
            if lit {
                let c = ui.accent(0.14);
                ui.fill(L::Ink, line, 16.0, c);
            }
            if none {
                ui.text(L::Ink, examples[i], line.x + 14.0, line.y + 29.0, 14.0, 520.0, 0.95);
                if click {
                    typed = Some(examples[i]);
                }
                continue;
            }
            let e = &ALL[self.results[i]];
            let size = fit(ui, tr(e.name.0, e.name.1), line.w - 48.0, 14.5);
            ui.text(L::Ink, tr(e.name.0, e.name.1), line.x + 14.0, line.y + 21.0, size, 580.0, 1.0);
            ui.text(L::Ink, &e.place(), line.x + 14.0, line.y + 38.0, 12.0, 450.0, 0.66);
            let c = ui.ink(if lit { 0.9 } else { 0.35 });
            ui.icon(L::Ink, '\u{E72A}', line.right() - 18.0, line.y + line.h / 2.0, 12.0, c);
            if click {
                picked = Some(e);
            }
        }
        if let Some(t) = typed {
            self.query = t.to_string();
            ui.moving = true;
        }
        if enter {
            picked = picked.or_else(|| self.results.get(self.chosen).map(|i| &ALL[*i]));
            // Enter with nothing to pick leaves the field as it is.
        }
        // A press beside the field and the list closes them.
        if picked.is_some() || ui.e.pressed && !ui.hover(at) && !ui.hover(r) {
            self.open = false;
            self.query.clear();
            ui.moving = true;
        }
        ui.alpha = 1.0;
        ui.lifted = false;
        (picked, !was)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(q: &str) -> Vec<&'static str> {
        search(q).into_iter().map(|i| ALL[i].name.0).collect()
    }
    fn top(q: &str, want: &[&str]) {
        let got = names(q);
        for w in want {
            assert!(got.iter().take(3).any(|n| n == w), "{q}: {w} is not among the first of {got:?}");
        }
    }

    #[test]
    fn everyday_words_and_complaints() {
        top("выключить звук", &["Звук клавиш", "Звук исправления"]);
        top("не исправляй мат", &["Мои слова"]);
        top("большая буква", &["Начало предложения"]);
        top("чёрный фон", &["Тема"]);
        top("запятые", &["Запятые"]);
        top("отключить в игре", &["Программы и игры"]);
        top("горячая клавиша", &["Сочетание клавиш"]);
        top("тормозит", &["Эконом-режим"]);
        top("автозагрузка", &["Запускать вместе с Windows"]);
        top("как удалить программу", &["Удаление"]);
    }

    #[test]
    fn both_languages_forms_typos_and_layout() {
        top("mute", &["Звук клавиш"]);
        top("dark theme", &["Тема"]);
        top("commas", &["Запятые"]);
        top("запят", &["Запятые"]);
        top("запятых", &["Запятые"]);
        top("громкасть", &["Громкость"]);
        top("обнвоить", &["Проверить обновления"]);
        // «запятые» and «звук» typed with the English layout, "theme" with the Russian one.
        top("pfgznst", &["Запятые"]);
        top("pder rkfdbi", &["Звук клавиш"]);
        top("еруьу", &["Тема"]);
        assert_eq!(other_layout("ghbdtn", true), "привет");
        top("ghbdtn", &["Забытая раскладка"]);
    }

    #[test]
    fn what_a_lost_person_asks() {
        top("тихо", &["Громкость"]);
        top("too loud", &["Громкость"]);
        top("подсказки", &["Подсказки у курсора"]);
        top("мешает подсказка", &["Подсказки у курсора"]);
        top("программа исправляет то что не надо", &["Как исправлять"]);
        top("скорость печати", &["Режим тренировки"]);
        top("capslock", &["Две заглавные"]);
        top("выключить звуки в программе", &["Звук клавиш"]);
        top("отключить в программе", &["Программы и игры"]);
        top("подскажите пожалуйста как мне выключить вообще все звуки в этой программе", &["Звук клавиш"]);
    }

    #[test]
    fn any_input_is_safe() {
        for q in ["a".repeat(200), "выключить звук ".repeat(14), "🙂".repeat(200), "İ".repeat(200), "[];',.`".repeat(20), "\u{301}\t\n-_".into()] {
            search(&q);
        }
    }

    #[test]
    fn every_name_finds_itself_and_nonsense_finds_nothing() {
        for e in ALL {
            for name in [e.name.0, e.name.1] {
                assert!(search(name).iter().any(|i| ALL[*i].name == e.name), "{name}: {:?}", names(name));
            }
        }
        for q in ["", "  ", "щщщщ", "qqqqqqq", "?!"] {
            assert!(search(q).is_empty(), "{q}: {:?}", names(q));
        }
    }

    /// The table cannot silently rot: every label it leads to is still written on a page, and every
    /// section is still there. `render_pages` with AXELKEYS_FIND walks to each of them.
    #[test]
    fn every_target_is_on_a_page() {
        let code = [include_str!("pages.rs"), include_str!("train.rs"), include_str!("words.rs"), include_str!("design.rs")].concat();
        for e in ALL {
            for label in [e.row.0, e.row.1, e.or.0, e.or.1].into_iter().filter(|l| !l.is_empty()) {
                assert!(code.contains(&format!("\"{label}")), "{}: no label {label}", e.name.0);
            }
            assert!(e.fold.is_empty() || code.contains(&format!("\"{}\", '", e.fold)), "{}: no section {}", e.name.0, e.fold);
        }
    }
}
