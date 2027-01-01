//! "What's new?": every version of the program and what came with it, in a sheet over the whole
//! window. Each line is a pair: Russian and English. A release adds its version on top of `ALL`.
use super::*;

type Line = (&'static str, &'static str);

struct Version {
    number: &'static str,
    added: &'static [Line],
    fixed: &'static [Line],
}

/// The version a person has to have looked at for the dot on the button to go out.
pub fn latest() -> &'static str {
    ALL[0].number
}

/// The newest first.
const ALL: &[Version] = &[
    Version {
        number: "1.9.7",
        added: &[],
        fixed: &[
            ("Без видеокарты окно плавнее на компьютерах с 4–6 потоками", "Without a graphics card the window is smoother on computers with 4–6 threads"),
            ("Тренировка «Свой текст» не застревает на «•», эмодзи и других знаках, которых нет на клавиатуре", "Own-text practice no longer sticks on bullets, emoji and other signs no keyboard types"),
            ("Окно не зависает на пару секунд при первом открытии вкладки «Программы»", "The window no longer freezes for seconds when the Programs tab opens for the first time"),
            ("Не задваивает первую букву слова («пПривет»), если начало прошло мимо программы", "No doubled first letter («пПривет») when the start of a word went by unseen"),
            ("Реже пропускает первое слово, когда поле ввода меняется прямо во время набора", "Skips the first word less often when the field changes while you type"),
            ("Оторванная пробелом буква возвращается в слово: «п ривет» → «привет»", "A letter torn off by a space goes back to its word: «п ривет» → «привет»"),
            ("Зависшая чужая программа больше не мешает исправлять в остальных", "A hung program no longer stops corrections in the others"),
            ("Тренировка печати и фоновое обучение не могут намертво заблокировать друг друга", "Typing practice and background learning can no longer lock each other up"),
            ("После смены окна ничего не исправляется и не запоминается, пока новое поле не проверено", "After a window switch nothing is corrected or learned until the new field is checked"),
            ("Окно не ждёт записи настроек на диск; после проверки обновлений в фоне память возвращается Windows", "The window does not wait for settings to be written; memory goes back to Windows after a background update check"),
            ("Переключатель «Сама облегчать графику» назван понятнее: «Упрощать фон при тормозах»", "A clearer name for a switch: «Simplify the background when slow»"),
        ],
    },
    Version {
        number: "1.9.6",
        added: &[
            ("Красная точка на кнопке «Что нового?» после обновления: горит, пока вы не откроете список", "A red dot on the “What's new?” button after an update: it stays until you open the list"),
        ],
        fixed: &[
            ("Исправление больше не срывается из-за лишних пробелов между «все» и «равно»", "Correction no longer breaks on extra spaces between «все» and «равно»"),
        ],
    },
    Version {
        number: "1.9.5",
        added: &[
            ("Настройка «Английская грамматика» на вкладке «Исправление»: a apple → an apple, their is → there is. По умолчанию выключена", "An English grammar setting on the Correction tab: a apple → an apple, their is → there is. Off by default"),
        ],
        fixed: &[
            ("Английская опечатка перепроверяется по следующему слову: saing money → saving money", "An English slip is read again after the next word: saing money → saving money"),
            ("Реже зря меняет раскладку по трём буквам в начале строки", "Fewer needless layout switches on three letters at the start of a line"),
        ],
    },
    Version {
        number: "1.9.4",
        added: &[
            ("Работает с Atoll: островок вверху экрана показывает, что слово исправлено. Atoll ставится отдельно", "Works with Atoll: the island at the top of the screen shows that a word was corrected. Atoll is installed separately"),
            ("Сам текст в Atoll не передаётся, а выключить это можно на вкладке «Общие»", "The text itself is not passed to Atoll, and you can switch this off on the General tab"),
        ],
        fixed: &[],
    },
    Version {
        number: "1.9.3",
        added: &[
            ("На вкладке «Программы» рядом с названием виден значок программы", "The Programs tab shows each program's icon beside its name"),
            ("Новые значки у новых разделов", "New icons for the newer sections"),
            ("В Linux всё управление теперь внутри окна: включить ввод, свой звук, размер окна, выход", "On Linux every control is now inside the window: input on and off, own sound, window size, quit"),
        ],
        fixed: &[
            ("Linux: исправляет и в программах GTK4, например в Ubuntu 26.04 и Fedora", "Linux: GTK4 programs are corrected too, for example on Ubuntu 26.04 and Fedora"),
            ("Linux: не замолкает в Firefox и Qt после снятого выделения, восстанавливает ввод после перезапуска", "Linux: no longer goes quiet in Firefox and Qt after a selection, and reconnects input after a restart"),
            ("Linux: звуки и клавиши работают в Chrome и Discord, закрытое окно не выключает исправление", "Linux: sounds and keys work in Chrome and Discord, closing the window no longer stops corrections"),
            ("Linux: чёткое окно при масштабе 150 и 200 %", "Linux: a sharp window at 150 and 200 % scale"),
            ("Windows без видеокарты: окно больше не остаётся пустым", "Windows without a graphics card: the window no longer stays blank"),
            ("Окно Windows легче для компьютера: при неподвижном фоне кадр рисуется на 20–29 % быстрее, меньше подвисаний", "The Windows window is lighter: with a standing background a frame takes 20–29 % less time, fewer stutters"),
        ],
    },
    Version {
        number: "1.9.2",
        added: &[
            ("Новое жидкое стекло: кромка преломляет фон, как настоящая. Можно вернуть прежнее или выключить совсем", "New liquid glass: its edge bends the background like a real one. The old glass can be brought back, or all of it switched off"),
            ("Вкладка «Интерфейс»: стекло, подсветка у мыши, форма, цвета, фон, движение и свои виды, которыми можно поделиться", "The Interface tab: glass, light at the pointer, shape, colours, background, movement, and looks of your own to share"),
            ("Настройки разложены по вкладкам: исправление, клавиши, звуки, программы, интерфейс, общие", "Settings are sorted into tabs: correction, keys, sounds, programs, interface, general"),
            ("В Linux то же стекло и те же анимации", "Linux has the same glass and the same animations"),
        ],
        fixed: &[
            ("Без видеокарты окно рисуется в несколько раз быстрее", "Without a graphics card the window is drawn several times faster"),
            ("Неподвижное окно больше не нагружает компьютер", "A window that stands still no longer keeps the computer busy"),
        ],
    },
    Version {
        number: "1.9.1",
        added: &[],
        fixed: &[
            ("Реже портит верные слова: имена, названия и редкие формы", "Spoils fewer right words: names, titles and rare forms"),
            ("Исправление работает в большем числе систем Linux", "Corrections work on more Linux systems"),
        ],
    },
    Version {
        number: "1.9.0",
        added: &[("Axel Keys появилась и для Linux", "Axel Keys is now available for Linux too")],
        fixed: &[("Улучшено исправление сложных слов", "Better corrections of difficult words")],
    },
    Version {
        number: "1.8.0",
        added: &[
            ("Код и модели открыты: программу можно посмотреть, изменить и переобучить под себя", "The code and the models are open: read the program, change it and retrain it for yourself"),
        ],
        fixed: &[
            ("Модель и установщик больше не зашифрованы", "The model and the setup are no longer encrypted"),
            ("Обновления приходят с нового адреса", "Updates now come from a new address"),
        ],
    },
    Version {
        number: "1.7.4",
        added: &[],
        fixed: &[("Улучшена защита", "Better protection")],
    },
    Version {
        number: "1.7.3",
        added: &[
            ("Слово или выделенное в заглавные и обратно по своему сочетанию клавиш (включается в настройках)", "The last word or the selection into capitals and back, by a combination of your own (set it in the settings)"),
            ("Раскладка одной клавишей: короткое нажатие левого или правого Ctrl (по умолчанию выключено)", "Switch the layout with one key: a short press of the left or right Ctrl (off by default)"),
            ("Для каждой игры и для всех сразу: выключено, только звук клавиш или исправление в открытом чате. Игры в списке программ сверху", "For every game and for all at once: off, key sounds only, or corrections in the open chat. Games are on top of the list"),
            ("Карточка «сколько исправлено»: кнопка «Поделиться» на главной", "A card of what was corrected: the “Share” button on the home page"),
            ("Кнопка «Вернуть обычные цвета» в настройках цветов", "A button in the colour settings that brings the usual colours back"),
            ("На главной видно, почему программа молчит в программе перед вами", "The home page tells why the program is silent in the program in front"),
            ("Переключатели «Не трогать украинские слова», «Сама облегчать графику» (выключено), «Проверять часы», «Подсказки и эффекты поверх игр»", "New switches: leave Ukrainian words alone, lighten graphics (off), check the clock, suggestions and effects over games"),
        ],
        fixed: &[
            ("Игры: звук клавиш слышен, Minecraft узнаётся и в окне, в чате слова исправляются, а клавиши управления не читаются как текст", "Games: keys sound, Minecraft is known in a window too, the chat is corrected and movement keys are not taken for text"),
            ("Обычные программы на полном экране снова исправляются: закрыты только поля паролей", "Ordinary programs on the whole screen are corrected again: only password fields are closed"),
            ("Заглавная в начале сообщения в браузере не пропадает, когда поле отвечает с опозданием", "The capital at the start of a message in a browser is no longer lost when the field answers late"),
            ("Украинские слова не переделываются в русские, а выученные в тренировке опечатки не меняют верно набранные слова", "Ukrainian words are not turned into Russian ones, and slips learned in training leave correct words alone"),
            ("Программа сама восстанавливается, если Windows перестала передавать ей клавиши", "The program recovers by itself when Windows stops passing it the keys"),
            ("Звук клавиш возвращается сразу после сбоя звуковой карты, а на странице «Звуки» видно, почему звука нет", "Key sounds come back at once after a sound card failure, and the Sounds page tells why there is no sound"),
            ("Окно открывается сразу и меньше нагружает компьютер, анимации не замедляются, в эконом-режиме тренировка и игры идут до 60 кадров", "The window opens at once and loads the computer less, animations do not slow down, in economy mode the trainer and the games run at up to 60 frames"),
            ("Тренировка не замирает с большими словарями, а тесты с замедленными часами Windows не засчитываются", "The trainer no longer freezes with large dictionaries, and tests taken with a slowed clock do not count"),
            ("Анимация исправления ищет слово в самом поле, когда программа не говорит, где курсор", "When a program does not tell where the cursor is, the effect looks for the word in the field"),
            ("Боковые кнопки «Telegram-канал» и «Что нового?» читаются лучше", "The side buttons are easier to read"),
        ],
    },
    Version {
        number: "1.7.2",
        added: &[
            ("Поиск настроек слева вверху (Ctrl+F): напишите своими словами, и программа покажет нужную строку", "A search over the settings at the top left (Ctrl+F): say it in your own words and you are taken to the row"),
        ],
        fixed: &[
            ("Звук клавиш слышен и на наушниках, которые раньше молчали", "Key sounds are heard on headphones that stayed silent before"),
            ("Переключили наушники или колонки, и звук сразу идёт на них", "Switch headphones or speakers and the sound follows at once"),
        ],
    },
    Version {
        number: "1.7.1",
        added: &[],
        fixed: &[
            ("Первая буква больше не удваивается в начале сообщения («nNice»): поля, которые сами дописывают слово, не сбивают исправление", "The first letter is no longer doubled at the start of a message (“nNice”) in fields that finish words themselves"),
            ("Исправление, пришедшее с опозданием, и быстрый набор после смены окна не съедают и не оставляют лишних букв", "A late correction and fast typing right after switching windows no longer eat or leave letters"),
            ("Ctrl+Shift+A и AltGr+A не считаются «выделить всё», и заглавная не появляется посреди текста", "Ctrl+Shift+A and AltGr+A are not taken for Select All, so no capital appears mid-text"),
            ("«навряд ли» не превращается в «ли навряд ли», «если что то» не склеивается через дефис, «of Duty» не становится «ща Duty», в «если нет то ладно» ставится запятая", "Fixed several wrong Russian corrections"),
        ],
    },
    Version {
        number: "1.7.0",
        added: &[
            ("Автоисправление выключается сочетанием клавиш Ctrl+Alt+J, его можно поменять в настройках. Выключенное ничего не читает и не меняет; над панелью задач появляется подсказка", "Autocorrect is switched off and on with Ctrl+Alt+J, or your own combination from the settings. Off, it reads and changes nothing; a small bubble above the taskbar says so"),
            ("Свои цвета движущегося фона: шёлк и основа, есть готовые сочетания, например чёрный с розовым", "Your own colours of the moving background: the silk and the base, with ready pairs such as black and pink"),
            ("Кнопка «Что нового?»: все версии программы и что в них появилось", "A “What's new?” button: every version and what came with it"),
            ("В гонке «Против автора» теперь его новый рекорд: 77,8 слова в минуту, точность 93 %", "“Beat the author” now runs at his new best: 77.8 words a minute, 93 % accuracy"),
            ("Новый рейтинг: у каждого звания своя скорость. Быстрее неё рейтинг растёт, медленнее убывает, без ошибок растёт заметно быстрее. Бить свой рекорд не нужно", "A new rating: every rank expects a speed. Faster adds points, slower takes some, a clean test adds much more. No need to beat your record"),
            ("После теста видно, сколько очков рейтинга вы получили или потеряли и почему", "After a test you see how many points you gained or lost, and why"),
        ],
        fixed: &[
            ("Меньше ошибок после исправления: какое слово поставить, теперь решает маленькая нейросеть", "Fewer mistakes left after correction: a small neural network now decides which word to put"),
            ("Большая буква в начале сообщения больше не проскакивает: быстрое «я», Ctrl+A и новый текст, всё стёртое и набранное заново, смена языка через Win+Пробел", "The capital at the start of a message no longer slips through: a quick one-letter word, Ctrl+A and new text, everything erased and typed again, switching the language with Win+Space"),
            ("Ё набирать не обязательно: вместо неё засчитывается е, и программа не считает это опечаткой. Кому нужно строго, есть переключатель «Требовать ё»", "In Russian tests ё is optional: е counts for it and is not learned as a typo. A “Require ё” switch is there for the strict"),
            ("«Без ошибок» заканчивается на первой ошибке, даже если включён «стоп на букве» или «стоп на слове»", "“No slips” ends at the first slip even with “stop on letter” or “stop on word” on"),
            ("Первая буква, набранная раньше на другой странице, больше не запускает часы теста задним числом", "Letters typed earlier on another page no longer start the clock of a test in the past"),
            ("Набираемая строка не пропадает из вида после смены размера текста или окна и после долгого Backspace", "The line being typed stays in view after the text size or the window changes and after a long Backspace"),
            ("«Слабые буквы» учитывают переключатели цифр, знаков и заглавных", "“Weak letters” obeys the numbers, punctuation and capitals switches"),
            ("Пословицы набираются с запасом и засчитываются, а «ёлочки», тире и многоточие в своём тексте стали обычными знаками", "Sayings are long enough to count, and curly quotes, dashes and ellipses in your own text become plain signs"),
            ("«Отработать слова с ошибками» и «Слова этого теста» показывают все слова", "“Practice missed words” and “Words history” show all the words"),
            ("Очки игры «Дождь» сохраняются, даже если уйти со страницы, не нажав «Стоп»", "A Rain score is kept even if you leave the page without pressing Stop"),
            ("«Дождь» замирает, пока окно тренировки не впереди", "Rain stands still while the window of the trainer is not in front"),
            ("Спрятавшиеся во время набора кнопки не нажимаются случайно", "Controls faded out while you type no longer take clicks"),
            ("Очень длинное слово в своём тексте, например адрес сайта, делится на части и видно целиком", "A very long word in your own text, such as a web address, is split and seen whole"),
        ],
    },
    Version {
        number: "1.6.0",
        added: &[
            ("Тренировка как в monkeytype: режимы «Дзен» и «Свой текст», словари от 200 слов до всего словаря, график результата, рекорды", "Training as in monkeytype: Zen and Own text modes, dictionaries from 200 words to all of them, a chart of the result, records"),
            ("Больше настроек теста: цифры, знаки, заглавные, вид каретки, размер текста и другие", "More test settings: numbers, punctuation, capitals, the caret, the text size and others"),
            ("Рейтинг до 10 000 и 18 званий", "A rating up to 10,000 and 18 ranks"),
            ("Тренировка учит программу вашим опечаткам", "Training teaches the program your own typos"),
            ("Свой фон и цвета окна, своя картинка на фоне", "Your own background and colours of the window, your own picture behind it"),
            ("Средняя графика для слабых видеокарт", "Medium graphics for weak graphics cards"),
            ("Дефисы: «кто то» → «кто-то», «во первых» → «во-первых»", "Hyphens in Russian: «кто то» → «кто-то», «во первых» → «во-первых»"),
            ("Запятые после вводных слов и при обращении", "Commas after opening words and around the name of the person addressed"),
            ("Исправляя опечатку, программа учитывает, одна это вещь или несколько: «новые клюи» → «новые ключи»", "A mended Russian word agrees in number with the word before it"),
            ("Своё сокращение может ждать клавиши Tab", "A shortcut of your own can wait for the Tab key"),
            ("Новые анимации «Росчерк», «Акварель» и «Эхо», из прежних осталось «Сияние»; все успевают за быстрым набором", "New effects: Flourish, Watercolour and Echo; of the old ones Aurora stays. All keep up with fast typing"),
            ("Для каждой игры: выключено, только звук клавиш или всё", "For every game: off, key sounds only, or everything"),
            ("Свой установщик одним файлом, им же обновляется любая прошлая версия", "Our own installer in one file; it also updates any earlier version"),
        ],
        fixed: &[
            ("Забытая раскладка в начале сообщения распознаётся лучше", "A forgotten keyboard layout at the start of a message is noticed better"),
            ("Незнакомое имя с большой буквы не превращается в грубое слово", "An unfamiliar capitalised name is not turned into a rude word"),
            ("Тренировка, оставленная открытой позади другой программы, не меняет исправления в ней", "A test left open behind another program no longer changes corrections there"),
            ("Двойной Shift после щелчка мышью не меняет текст не в том месте", "Double Shift after a mouse click no longer changes text in the wrong place"),
            ("Если Windows не приняла клавиши, программа не считает слово исправленным", "When Windows refuses the keys, the word no longer counts as corrected"),
            ("Внутренняя ошибка больше не отключает слежение за клавиатурой", "An internal error no longer switches the keyboard watching off"),
        ],
    },
    Version {
        number: "1.5.2",
        added: &[
            ("Кнопка «Проверить обновления» в настройках и в меню значка возле часов", "A “Check for updates” button in the settings and in the tray menu"),
            ("Уведомления Windows: программа обновилась или не может обновиться", "Windows notifications: the program has updated, or cannot"),
            ("Строже с приватностью: в полях паролей клавиши не звучат и не читаются", "Stricter privacy: in password fields keys are neither sounded nor read"),
            ("Обычный установщик Windows, на 9 МБ меньше прежнего", "A usual Windows installer, 9 MB smaller than before"),
        ],
        fixed: &[("«ии» больше не превращается в «или»", "The Russian «ии» is no longer turned into «или»")],
    },
    Version {
        number: "1.5.1",
        added: &[
            ("Тренировку и игру «Дождь» можно остановить кнопкой «Стоп» или Esc", "A test or the Rain game can be stopped with the Stop button or Esc"),
            ("Окно на весь экран", "The window can fill the screen"),
            ("Переключатель «Мой звук без изменений» для своего звука клавиш", "A “My sound unchanged” switch for your own key sound"),
        ],
        fixed: &[
            ("Звук исправления больше не заглушается звуком клавиш и слушается общей громкости", "The sound of a fix is no longer drowned by the keys and follows the volume"),
            ("Кнопка «Заменить» у своего звука не сливается с фоном", "The Replace button of your own sound no longer blends into the background"),
            ("Esc в тренировке не закрывает окно", "Esc in training no longer closes the window"),
        ],
    },
    Version {
        number: "1.5.0",
        added: &[
            ("Тренировка печати: время, слова, тексты из книг, «Без ошибок», слабые буквы и игра «Дождь»", "A typing trainer: time, words, book texts, no slips, weak letters and the Rain game"),
            ("Рейтинг, звания, карточка с результатом и забег против автора", "A rating, ranks, a card with your result and a race against the author"),
            ("Звуки клавиш: десять наборов и свой звук из файла", "Key sounds: ten sets and your own sound from a file"),
            ("Имена с большой буквы: «саша» → «Саша»", "Names get a capital: «саша» → «Саша»"),
            ("Стёртый пробел не отменяет исправление, двойной Shift меняет слово туда и обратно", "Erasing the space keeps the fix; double Shift swaps the word there and back"),
            ("Программа обновляется сама, в сеть выходит только за этим", "The program updates itself and goes online for nothing else"),
            ("Настройки проще, установщик и исправление легче на треть", "Simpler settings; the installer and each correction are a third lighter"),
        ],
        fixed: &[
            ("Лишняя буква в браузере («пПривет»)", "An extra letter in the browser"),
            ("Подсказка поверх текста", "The suggestion covering the text"),
            ("Рассыпающаяся анимация", "An animation falling apart"),
            ("Линии и рывки на фоне окна", "Lines and jerks in the background of the window"),
        ],
    },
    Version {
        number: "1.4.0",
        added: &[
            ("Второй взгляд: слово перечитывается, когда известно следующее. Ошибок после исправления на треть меньше", "A second look: a word is read again once the next is known. A third fewer mistakes remain"),
            ("Запятые, окончания, повторы: «он приехала» → «он приехал», двойные слова и пробелы убираются", "Commas, endings and repeats in Russian; double words and spaces are removed"),
            ("Свои слова, чёрный список и сокращения", "Your own words, a blacklist and shortcuts"),
            ("Вопросы при первом запуске, чтобы настроить под себя", "A few questions at the first start to set it up for you"),
            ("Работа в браузере и редакторе на весь экран, в играх программа молчит", "Works in a full-screen browser or editor, keeps silent in games"),
            ("Вдвое меньше памяти и нагрузки на процессор, установщик 94 МБ вместо 149", "Half the memory and processor load, a 94 MB installer instead of 149"),
        ],
        fixed: &[("Программа могла перестать работать со временем", "The program could stop working after a while")],
    },
    Version {
        number: "1.3.0",
        added: &[
            ("Сленг вроде «щас» и «кек» не трогается", "Russian slang is left as typed"),
            ("Опечатки в мате исправляются, но сам мат не предлагается, пока вы его не начали писать. Отдельный тролль-режим больше не нужен", "Typos in rude words are fixed, but they are suggested only once you start one. No separate troll mode any more"),
            ("Эконом-режим без размытия, анимаций и фонового обучения", "Economy mode: no blur, animations or background training"),
            ("Новая обычная анимация «Сияние» в серебряном цвете", "A new usual effect: Aurora in silver"),
            ("Ручные правки не меняют автозамену, дообучаются только подсказки", "Your manual edits no longer change autocorrect; only suggestions can be trained"),
        ],
        fixed: &[
            ("Пробел внутри слова или не на месте: «пр ивет» → «привет», «прост она улице» → «просто на улице»", "A space inside a word or in the wrong place: «пр ивет» → «привет»"),
            ("Кусок слова, напечатанный дважды: «ответветственность»", "A piece of a word typed twice"),
        ],
    },
    Version {
        number: "1.2.0",
        added: &[
            ("Учится на каждой вашей правке с первого раза: переписанное слово, правки стрелками, мышкой или выделением", "Learns from every fix of yours at once: retyped words, edits with arrows, mouse or selection"),
            ("Запоминает, какие буквы вы путаете, и лучше угадывает слова", "Remembers which letters you mix up and guesses words better"),
            ("Дообучение идёт тихо в фоне и ждёт в играх, от батареи и при занятом процессоре", "Training runs quietly and waits in games, on battery and while the processor is busy"),
        ],
        fixed: &[("Щелчки мыши замечаются, даже когда их читает другая программа", "Mouse clicks are noticed even when another program reads them")],
    },
    Version {
        number: "1.1.0",
        added: &[
            ("Исправления в адресной строке браузера, адреса сайтов не трогаются", "Corrections in the browser's address bar; web addresses are left alone"),
            ("Новые анимации: «Дух», «Волна», «Сияние», «Искры», с настройкой цвета, скорости, размера и яркости", "New effects: Spirit, Wave, Aurora, Sparks, with colour, speed, size and brightness"),
            ("Учится на словах, которые вы исправили вручную", "Learns from the words you fix by hand"),
            ("Личное дообучение остаётся, только если подсказки стали лучше", "Personal training is kept only when suggestions get better"),
        ],
        fixed: &[
            ("Первые слова после смены окна могли пропускаться", "The first words after switching windows could be missed"),
            ("Одна отмена исправления больше не добавляет слово в ваши", "A single undo no longer adds the word to your own"),
        ],
    },
    Version {
        number: "1.0.0",
        added: &[
            ("Исправление опечаток в любых программах, русский и английский", "Typos are corrected in any program, Russian and English"),
            ("Забытая раскладка: «ghbdtn» → «привет», раскладка переключается сама", "A forgotten layout: «ghbdtn» → «привет», and the layout switches"),
            ("Слипшиеся слова, две заглавные, заглавная в начале фразы, буква ё", "Glued words, two capitals, a capital at the start of a sentence, the Russian letter ё"),
            ("Подсказки у курсора, принимаются клавишей Tab", "Suggestions at the cursor, taken with Tab"),
            ("Отмена: Backspace сразу после исправления или двойной Shift", "Undo: Backspace right after a fix, or double Shift"),
            ("Дообучение на вашем тексте прямо на компьютере", "Training on your own text, on your computer"),
            ("Обычный режим и режим для грубой речи", "A normal mode and a mode for rude talk"),
            ("Настройки правил, программ, темы и языка, пауза, запуск вместе с Windows", "Settings for rules, programs, theme and language; pause; start with Windows"),
            ("Анимация исправления", "An animation of the correction"),
            ("Без интернета, молчит в играх и в полях паролей", "No internet; silent in games and password fields"),
        ],
        fixed: &[],
    },
];

const TEXT: f32 = 13.5;
const STEP: f32 = 19.0;
/// Room inside a version's block, left and right.
const PAD: f32 = 20.0;

/// One drawn line: how far below the top of its version, and what it is.
enum Row {
    Part(&'static str),
    Text { bullet: bool, text: String },
}

struct Block {
    height: f32,
    rows: Vec<(f32, Row)>,
}

/// The open sheet.
#[derive(Default)]
pub struct News {
    scroll: f32,
    /// Lines wrapped for a width, a language and a scale of the window.
    laid: Option<((u32, bool, u32), Vec<Block>)>,
}

fn lay(ui: &mut Ui, width: f32) -> Vec<Block> {
    let ru = crate::is_ru();
    ALL.iter()
        .map(|v| {
            let mut rows = vec![];
            let mut y = 50.0;
            let parts = [(tr("Добавлено", "Added"), v.added), (tr("Исправлено", "Fixed"), v.fixed)];
            for (name, lines) in parts.into_iter().filter(|p| !p.1.is_empty()) {
                rows.push((y + 8.0, Row::Part(name)));
                y += 30.0;
                for line in lines {
                    let text = if ru { line.0 } else { line.1 };
                    for (i, text) in ui.wrap(text, width - PAD * 2.0 - 16.0, TEXT, 450.0).into_iter().enumerate() {
                        rows.push((y, Row::Text { bullet: i == 0, text }));
                        y += STEP;
                    }
                    y += 5.0;
                }
                y += 4.0;
            }
            Block { height: y + 6.0, rows }
        })
        .collect()
}

impl News {
    /// Draws the sheet over the page. False when its button has closed it.
    pub(super) fn show(&mut self, ui: &mut Ui) -> bool {
        ui.lifted = true;
        ui.clip = rect(-50.0, -50.0, ui.w + 100.0, ui.h + 100.0);
        let k = ui.spring_from(id("news"), 1.0, 260.0, 0.0);
        ui.alpha = k.clamp(0.0, 1.0);
        // The page behind steps back.
        let shade = ui.paper(0.55);
        ui.fill(L::Pane, rect(0.0, 0.0, ui.w, ui.h), 0.0, shade);
        let (w, h) = (700.0f32.min(ui.w - 40.0), 760.0f32.min(ui.h - 60.0));
        // Below the title bar: a press up there would move the window.
        let r = rect((ui.w - w) / 2.0, ((ui.h - h) / 2.0).max(46.0) + (1.0 - k) * 30.0, w, h);
        let t = ui.paper(0.80);
        ui.glass(L::Pane, r, 30.0, 40.0, 0.97, t, 1.0, 40.0);
        ui.text(L::Ink, tr("Что нового?", "What's new?"), r.x + 34.0, r.y + 45.0, 25.0, 660.0, 1.0);
        let open = !ui.round(id("news close"), r.right() - 34.0, r.y + 36.0, '\u{E8BB}', 32.0);

        let view = rect(r.x + 14.0, r.y + 68.0, r.w - 28.0, r.h - 82.0);
        let key = (view.w.to_bits(), crate::is_ru(), ui.scale.to_bits());
        if self.laid.as_ref().is_none_or(|l| l.0 != key) {
            self.laid = Some((key, lay(ui, view.w)));
        }
        let Some((_, blocks)) = &self.laid else { return open };
        let tall: f32 = 12.0 + blocks.iter().map(|b| b.height + 6.0).sum::<f32>();
        let room = (tall - view.h).max(0.0);
        self.scroll = (self.scroll - ui.e.wheel * 90.0).clamp(0.0, room);
        let sc = ui.spring_from(id("news scroll"), self.scroll, 600.0, self.scroll);

        // The edges melt away: only above and below, not at the sides.
        ui.clip = rect(view.x - 16.0, view.y, view.w + 32.0, view.h);
        let mut top = view.y + 12.0 - sc;
        for (i, (v, b)) in ALL.iter().zip(blocks).enumerate() {
            let now = v.number == env!("CARGO_PKG_VERSION");
            if top + b.height >= view.y && top <= view.bottom() {
                if now {
                    let card = rect(view.x + 2.0, top + 2.0, view.w - 4.0, b.height - 4.0);
                    let c = ui.accent(0.08);
                    ui.fill(L::Ink, card, 20.0, c);
                    let c = ui.accent(0.85);
                    ui.line(L::Ink, card, 20.0, 1.5, c);
                } else if i > 0 {
                    let c = ui.ink(0.10);
                    ui.fill(L::Ink, rect(view.x + PAD, top - 3.5, view.w - PAD * 2.0, 1.0), 0.0, c);
                }
                let x = view.x + PAD;
                let wide = ui.text(L::Ink, v.number, x, top + 36.0, 22.0, 680.0, 1.0);
                if now {
                    let label = tr("у вас сейчас", "you have this one");
                    let badge = rect(x + wide + 12.0, top + 19.0, ui.width(label, 12.0, 600.0) + 22.0, 23.0);
                    let c = ui.accent(1.0);
                    ui.fill(L::Ink, badge, 11.5, c);
                    let c = ui.on_accent(1.0);
                    ui.text_c(L::Ink, label, badge.x + 11.0, badge.y + 15.8, 12.0, 600.0, c);
                }
                for (y, row) in &b.rows {
                    let y = top + y;
                    if y < view.y - STEP || y > view.bottom() + STEP {
                        continue;
                    }
                    match row {
                        Row::Part(name) => {
                            ui.text(L::Ink, name, x, y + 14.0, 13.0, 650.0, 0.62);
                        }
                        Row::Text { bullet, text } => {
                            if *bullet {
                                let c = ui.ink(0.55);
                                ui.fill(L::Ink, rect(x + 2.0, y + 8.0, 5.0, 5.0), 2.5, c);
                            }
                            ui.text(L::Ink, text, x + 16.0, y + 15.0, TEXT, 450.0, 0.90);
                        }
                    }
                }
            }
            top += b.height + 6.0;
        }
        ui.clip = rect(-50.0, -50.0, ui.w + 100.0, ui.h + 100.0);
        if room > 1.0 {
            let len = (view.h * view.h / tall).max(40.0);
            let c = ui.ink(0.22);
            let y = view.y + (view.h - len) * (sc / room).clamp(0.0, 1.0);
            ui.fill(L::Ink, rect(r.right() - 10.0, y, 4.0, len), 2.0, c);
        }
        open
    }
}

#[cfg(test)]
#[test]
fn this_version_is_listed_once_and_newest_first() {
    let number = |v: &Version| v.number.split('.').map(|n| n.parse::<u32>().unwrap()).collect::<Vec<_>>();
    assert!(ALL.windows(2).all(|w| number(&w[0]) > number(&w[1])));
    assert_eq!(ALL.iter().filter(|v| v.number == env!("CARGO_PKG_VERSION")).count(), 1);
    assert!(ALL.iter().flat_map(|v| v.added.iter().chain(v.fixed)).all(|l| !l.0.is_empty() && !l.1.is_empty()));
}
