//! The page where the whole look of the window is set up. Everything shows at once on this window.
use super::*;
use crate::skin::{Quality, Skin};
use crate::viewfile;
use crate::views::{self, View};

/// Which reset was pressed once and waits for the second press.
pub type Sure = Option<Instant>;

/// A row with a slider: what it does in plain words, the value beside it, and a mark at the usual
/// place, where the knob holds on a little.
#[allow(clippy::too_many_arguments)]
pub fn line(ui: &mut Ui, k: &mut Card, name: &str, about: &str, v: &mut f32, lo: f32, hi: f32, usual: f32, shown: impl Fn(f32) -> String) -> Rect {
    let r = k.row(ui, name, about, 300.0);
    let at = rect(r.right() - 220.0, r.y, 205.0, r.h);
    let x = at.x + (usual - lo) / (hi - lo) * at.w;
    let c = ui.ink(0.30);
    ui.fill(L::Ink, rect(x - 1.0, r.y + r.h / 2.0 + 6.0, 2.0, 5.0), 1.0, c);
    if ui.slider(id(("design", name)), at, v, lo, hi) && (*v - usual).abs() < (hi - lo) * 0.018 {
        *v = usual;
    }
    let text = shown(*v);
    let w = ui.width(&text, 13.0, 550.0);
    ui.text(L::Ink, &text, at.x - 22.0 - w, r.y + r.h / 2.0 + 4.6, 13.0, 550.0, 0.72);
    r
}
pub fn percent(v: f32) -> String {
    format!("{:.0} %", v * 100.0)
}

/// The row that puts one group back. Always the last of its group.
pub fn back(ui: &mut Ui, k: &mut Card, key: &str, changed: bool) -> bool {
    let label = tr("Сбросить", "Reset");
    let w = ui.button_width(label);
    // Always one line: a row that changes its height would push the page from under the pointer.
    let about = if changed { tr("Только эту группу", "This group only") } else { tr("Здесь всё как было", "Nothing is changed here") };
    let r = k.row(ui, tr("Вернуть как было", "Back to the usual"), about, w);
    ui.button(id(("design back", key)), r.right() - w, r.y + r.h / 2.0, label, false) && changed
}

/// The switch, the ready looks and the way back, above all the groups.
pub fn head(ui: &mut Ui, k: &mut Card, set: &mut Settings, sure: &mut Sure) {
    k.choice(
        ui,
        tr("Тема", "Theme"),
        "",
        &[tr("Тёмная", "Dark"), tr("Светлая", "Light"), tr("Как в Windows", "As Windows")],
        &[Theme::Dark, Theme::Light, Theme::System],
        &mut set.theme,
    );
    let about = if set.eco {
        tr("В эконом-режиме стекла нет", "There is no glass in Economy mode")
    } else {
        tr("Выключенное: ровные панели, окно рисуется легче", "Off: plain panes, and the window is lighter to draw")
    };
    if set.eco {
        k.row(ui, tr("Стекло", "Glass"), about, 0.0);
    } else {
        k.toggle(ui, tr("Стекло", "Glass"), about, &mut set.skin.glass);
    }
    if set.skin.glass && !set.eco {
        let names = [tr("Как раньше", "As before"), tr("Мягкое", "Soft"), tr("Жидкое", "Liquid")];
        let ready = [Skin::old(), Skin::soft(), Skin::liquid()];
        let mut now = ready.iter().position(|r| set.skin.same_glass(r)).unwrap_or(usize::MAX);
        let w = ui.choice_width(&names);
        let about = if now == usize::MAX { tr("Сейчас настроено по-своему", "Set up your own way now") } else { tr("Можно донастроить ниже", "Can be adjusted below") };
        let r = k.row(ui, tr("Готовый вид стекла", "Ready glass"), about, w);
        if ui.choice(id("ready glass"), r.right() - w, r.y + r.h / 2.0, &names, &mut now) {
            set.skin.take_glass(&ready[now]);
        }
    }
    // The whole page: the first press only arms the button.
    let armed = sure.is_some_and(|t| t.elapsed() < Duration::from_secs(4));
    let label = if armed { tr("Точно сбросить?", "Really reset?") } else { tr("Сбросить всё", "Reset all") };
    let w = ui.button_width(label);
    let about = tr("Стекло, подсветка, форма, цвета, фон и движение. Свои виды останутся", "Glass, light, shape, colours, background and movement. Your own looks stay");
    let r = k.row(ui, tr("Вернуть весь интерфейс", "The whole interface as it was"), about, w);
    if ui.button(id("design all"), r.right() - w, r.y + r.h / 2.0, label, armed) {
        if armed {
            set.skin = Skin::default();
            set.usual_colours();
            *sure = None;
        } else {
            *sure = Some(Instant::now());
        }
    }
}

pub fn glass(ui: &mut Ui, k: &mut Card, set: &mut Settings) {
    let (s, u) = (&mut set.skin, Skin::default());
    if set.eco {
        k.row(ui, tr("Сейчас стекла нет", "There is no glass now"), tr("Эконом-режим рисует ровные панели. Он выключается на вкладке «Общие»", "Economy mode draws plain panes. It is switched off on the General tab"), 0.0);
        return;
    }
    if !s.glass {
        let r = k.row(ui, tr("Стекло выключено", "The glass is off"), tr("Включите его, чтобы настроить", "Switch it on to set it up"), 60.0);
        ui.toggle(id("glass again"), r.right() - 46.0, r.y + r.h / 2.0, &mut s.glass);
        return;
    }
    line(ui, k, tr("Преломление", "Bending"), tr("Как сильно край изгибает фон", "How much the edge bends the background"), &mut s.bend, 0.0, 2.0, u.bend, percent);
    line(ui, k, tr("Ширина кромки", "Width of the edge"), "", &mut s.edge, 8.0, 60.0, u.edge, |v| format!("{v:.0}"));
    line(ui, k, tr("Форма кромки", "Shape of the edge"), tr("Левее круглая, правее плоская с крутым краем", "Rounder to the left, flatter with a steep rim to the right"), &mut s.curve, 2.0, 7.0, u.curve, |v| format!("{v:.1}"));
    line(ui, k, tr("Матовость", "Frost"), tr("На нуле стекло прозрачное", "At zero the glass is clear"), &mut s.frost, 0.0, 1.0, u.frost, percent);
    line(ui, k, tr("Плотность", "Density"), tr("Сколько фона видно сквозь панели", "How much of the background shows through"), &mut s.density, 0.0, 1.0, u.density, percent);
    swatches(ui, k, "glass", tr("Цвет стекла", "Colour of the glass"), (tr("По теме", "By the theme"), [ui.light; 3]), &backdrop::ACCENTS, &mut s.colour);
    line(ui, k, tr("Яркость бликов", "Highlights"), "", &mut s.shine, 0.0, 2.0, u.shine, percent);
    line(ui, k, tr("Откуда свет", "Where the light is"), "", &mut s.sun, 0.0, 360.0, u.sun, side);
    line(ui, k, tr("Радуга на краю", "Rainbow at the rim"), tr("На нуле цвета нет. Видна на полном качестве", "No colour at zero. Shown at full quality"), &mut s.rainbow, 0.0, 2.0, u.rainbow, percent);
    line(ui, k, tr("Тень", "Shadow"), "", &mut s.shadow, 0.0, 2.0, u.shadow, percent);
    line(ui, k, tr("Обводка", "Outline"), tr("Тонкая светлая линия по краю", "A thin light line along the rim"), &mut s.outline, 0.0, 1.0, u.outline, percent);
    if back(ui, k, "glass", !s.same_glass(&u)) {
        s.take_glass(&u);
    }
}

/// The light on the rims that follows the pointer.
pub fn near(ui: &mut Ui, k: &mut Card, set: &mut Settings) {
    let (s, u) = (&mut set.skin, Skin::default());
    let mut on = s.near > 0.0;
    let about = if s.glass {
        tr("Кромки рядом с курсором светятся", "The rims near the pointer light up")
    } else {
        tr("Видна только на стекле, а оно сейчас выключено", "Shown on glass only, and that is off now")
    };
    if k.toggle(ui, tr("Подсвечивать кромки", "Light up the rims"), about, &mut on) {
        s.near = if on { u.near } else { 0.0 };
    }
    if on {
        swatches(ui, k, "near", tr("Цвет подсветки", "Colour of the light"), (tr("Белый", "White"), [1.0; 3]), &backdrop::ACCENTS, &mut s.near_colour);
        line(ui, k, tr("Яркость подсветки", "Brightness of the light"), "", &mut s.near, 0.05, 3.0, u.near, percent);
        line(ui, k, tr("Размер подсветки", "Reach of the light"), tr("Как далеко от курсора она видна", "How far from the pointer it is seen"), &mut s.near_far, 0.3, 2.5, u.near_far, percent);
    }
    let mut same = *s;
    same.take_near(&u);
    if back(ui, k, "near", same != *s) {
        s.take_near(&u);
    }
}

/// Highlights and letters.
pub fn colours(ui: &mut Ui, k: &mut Card, set: &mut Settings) {
    let usual = 1.0 - ui.light;
    let text = ui.ink(1.0);
    swatches(ui, k, "accent", tr("Цвет выделения", "Highlight colour"), (tr("Как текст", "Same as text"), [text[0], text[1], text[2]]), &backdrop::ACCENTS, &mut set.accent);
    swatches(ui, k, "tint", tr("Цвет текста", "Text colour"), (tr("Обычный", "Usual"), [usual; 3]), &backdrop::TINTS, &mut set.tint);
    if back(ui, k, "colours", set.accent.is_some() || set.tint.is_some()) {
        (set.accent, set.tint) = (None, None);
    }
}

/// How much work the window may be for the computer.
pub fn power(ui: &mut Ui, k: &mut Card, set: &mut Settings) {
    if set.skin.glass {
        let s = &mut set.skin;
        k.choice(
            ui,
            tr("Качество стекла", "Quality of the glass"),
            match (s.quality, ui.g.level()) {
                (Quality::Auto, 2) => tr("Сейчас полное", "Full now"),
                (Quality::Auto, 1) => tr("Сейчас среднее: так задано в графике", "Medium now, as the graphics are set"),
                (Quality::Auto, _) => tr("Сейчас простое: компьютеру так легче", "Simple now: easier for this computer"),
                (Quality::Full, _) => tr("Радуга и самый гладкий край", "The rainbow and the smoothest rim"),
                (Quality::Medium, _) => tr("Без радуги, легче", "No rainbow, lighter"),
                (Quality::Simple, _) => tr("Без преломления, самое лёгкое", "Nothing bends, the lightest"),
            },
            &[tr("Само", "Auto"), tr("Полное", "Full"), tr("Среднее", "Medium"), tr("Простое", "Simple")],
            &[Quality::Auto, Quality::Full, Quality::Medium, Quality::Simple],
            &mut s.quality,
        );
    }
    k.choice(
        ui,
        tr("Графика", "Graphics"),
        tr("Средняя: для слабых видеокарт, фон не движется", "Medium: for weak graphics cards, the background stands still"),
        &[tr("Полная", "Full"), tr("Средняя", "Medium")],
        &[false, true],
        &mut set.graphics_mid,
    );
    let about = if crate::window::lightened() {
        tr("Сейчас фон рисуется проще: компьютер не успевает", "The background is drawn simpler now: this computer cannot keep up")
    } else {
        tr("Если компьютер не успевает, фон рисуется проще, но не пропадает", "If the computer cannot keep up, the background is drawn simpler but stays")
    };
    k.toggle(ui, tr("Упрощать фон при тормозах", "Simplify the background when slow"), about, &mut set.auto_light);
}

/// Degrees clockwise from above, in words.
fn side(v: f32) -> String {
    let names = [
        tr("сверху", "above"),
        tr("сверху справа", "above right"),
        tr("справа", "right"),
        tr("снизу справа", "below right"),
        tr("снизу", "below"),
        tr("снизу слева", "below left"),
        tr("слева", "left"),
        tr("сверху слева", "above left"),
    ];
    names[((v / 45.0).round() as usize) % 8].to_string()
}

pub fn shape(ui: &mut Ui, k: &mut Card, set: &mut Settings) {
    let (s, u) = (&mut set.skin, Skin::default());
    line(ui, k, tr("Скругление углов", "Rounding of the corners"), "", &mut s.round, 0.0, 2.0, u.round, percent);
    line(ui, k, tr("Отступы между карточками", "Space between the cards"), "", &mut s.gap, 6.0, 24.0, u.gap, |v| format!("{v:.0}"));
    line(ui, k, tr("Высота строк", "Height of the rows"), tr("Меньше: на экране помещается больше", "Less fits more on the screen"), &mut s.rows, 0.85, 1.4, u.rows, percent);
    line(ui, k, tr("Размер текста", "Size of the text"), "", &mut s.text, 0.9, 1.2, u.text, percent);
    // In steps: a slider would run away from under the pointer as the window grows.
    k.choice(
        ui,
        tr("Размер интерфейса", "Size of the interface"),
        tr("Всё вместе с окном. Больше экрана не станет", "Everything, the window too. Never larger than the screen"),
        &["80 %", "90 %", "100 %", "110 %", "125 %", "150 %"],
        &[0.8, 0.9, 1.0, 1.1, 1.25, 1.5],
        &mut s.size,
    );
    let mut same = *s;
    same.take_shape(&u);
    if back(ui, k, "shape", same != *s) {
        s.take_shape(&u);
    }
}

pub fn motion(ui: &mut Ui, k: &mut Card, set: &mut Settings) {
    let (s, u) = (&mut set.skin, Skin::default());
    let about = if set.eco {
        tr("В эконом-режиме окно не движется", "In Economy mode the window does not move")
    } else {
        tr("Выключенные: всё меняется сразу", "Off: everything changes at once")
    };
    k.toggle(ui, tr("Анимации окна", "Animations of the window"), about, &mut s.motion);
    if s.motion {
        line(ui, k, tr("Скорость анимаций", "Speed of the animations"), "", &mut s.speed, 0.4, 3.0, u.speed, percent);
        line(ui, k, tr("Упругость", "Springiness"), tr("Как сильно всё пружинит после нажатия", "How much things swing after a press"), &mut s.bounce, 0.0, 1.0, u.bounce, percent);
    }
    let mut same = *s;
    same.take_motion(&u);
    if back(ui, k, "motion", same != *s) {
        s.take_motion(&u);
    }
}

/// Brightness, softness and speed of the background.
pub fn background(ui: &mut Ui, k: &mut Card, set: &mut Settings) {
    let (s, u) = (&mut set.skin, Skin::default());
    line(ui, k, tr("Яркость фона", "Brightness of the background"), "", &mut s.back_bright, 0.3, 1.7, u.back_bright, percent);
    if set.background.is_empty() {
        line(ui, k, tr("Мягкость шёлка", "Softness of the silk"), tr("Размывает складки", "Blurs its folds"), &mut s.back_blur, 0.0, 1.0, u.back_blur, percent);
        line(ui, k, tr("Скорость фона", "Speed of the background"), tr("На нуле фон стоит", "At zero it stands still"), &mut s.back_speed, 0.0, 3.0, u.back_speed, percent);
    }
    let mut now = set.clone();
    let colours = (set.accent, set.tint);
    now.usual_colours();
    (now.accent, now.tint) = colours;
    if back(ui, k, "background", now != *set) {
        *set = now;
    }
}

/// The person's own looks: keep, put on, share, bring in.
pub fn own(ui: &mut Ui, k: &mut Card, set: &mut Settings, name: &mut String, at: &mut bool, full: &mut bool) {
    let about = match (viewfile::state(), *full) {
        (_, true) => tr("Больше двадцати четырёх не поместится. Удалите лишний", "No more than twenty-four fit. Remove one"),
        (3, _) => tr("Этот файл не похож на вид Axel Keys, ничего не изменилось", "This file is not an Axel Keys look, nothing has changed"),
        (4, _) => tr("Не получилось записать файл", "The file could not be written"),
        (2, _) => tr("Файл сохранён", "The file is saved"),
        _ => tr("Запомнит всё, что настроено здесь. Своя картинка в файл не входит", "Keeps all that is set up here. Your own picture is not part of the file"),
    };
    let load = tr("Загрузить файл", "Load a file");
    let w = ui.button_width(load);
    let r = k.row(ui, tr("Сохранить нынешний вид", "Keep the present look"), about, w);
    if ui.button(id("look load"), r.right() - w, r.y + r.h / 2.0, load, false) {
        *full = false;
        viewfile::load_from_file();
    }
    let add = tr("Сохранить", "Save");
    let bw = ui.button_width(add);
    let f = rect(k.x + 18.0, k.y + 2.0, k.w - 36.0 - bw - 10.0, 38.0);
    let enter = ui.field(id("look name"), f, name, tr("Название, например «Ночь»", "A name, for example Night"), at);
    let ready = !views::tidy_name(name).is_empty();
    let click = ui.button(id("look keep"), f.right() + 10.0, f.y + 19.0, add, ready);
    if (enter || click) && ready {
        let now = View::of(set, name);
        *full = !views::keep(&mut set.views, now);
        if !*full {
            name.clear();
            *at = false;
        }
    }
    k.y += 52.0;
    let (share, on) = (tr("В файл", "To a file"), tr("Включить", "Put on"));
    let (sw, ow) = (ui.button_width(share), ui.button_width(on));
    let mut gone = None;
    for (i, v) in set.views.clone().iter().enumerate() {
        let worn = v.is_on(set);
        let r = k.row(ui, &v.name, if worn { tr("Включён сейчас", "On now") } else { "" }, sw + ow + 52.0);
        let cy = r.y + r.h / 2.0;
        if ui.round(id(("look drop", &v.name)), r.right() - 16.0, cy, '\u{E74D}', 32.0) {
            gone = Some(i);
        }
        if ui.button(id(("look share", &v.name)), r.right() - 42.0 - sw, cy, share, false) {
            viewfile::save_to_file(v.clone());
        }
        if !worn && ui.button(id(("look on", &v.name)), r.right() - 50.0 - sw - ow, cy, on, false) {
            v.put_on(set, backdrop::exists());
        }
    }
    if let Some(i) = gone {
        set.views.remove(i);
        *full = false;
    }
}
