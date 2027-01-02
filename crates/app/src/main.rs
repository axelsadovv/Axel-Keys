//! Axel Keys: fixes typos and finishes words in every program, entirely on this computer.
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod apps;
mod areas;
mod assets;
mod backdrop;
mod card;
mod fx;
mod gfx;
mod hotkey;
mod icons;
mod input;
mod keysound;
mod model;
mod notice;
mod overlay;
mod paint;
mod ownsound;
mod pages;
mod rain;
mod rating;
mod probe;
mod setup;
mod shared;
mod signal;
mod skin;
mod sound;
mod store;
mod text;
mod toast;
mod tracker;
mod typing;
mod ui;
mod update;
mod viewfile;
mod views;
mod window;
mod worker;

use pages::Page;
use shared::*;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::*};
use std::sync::mpsc::channel;
use std::sync::{Mutex, RwLock};
use std::time::Duration;
use store::UiLang;
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

/// A trained layer for everybody, see `train/bake.py`. Empty when there is none.
static LAYER: &[u8] = include_bytes!("../assets/layer.bin");

const MSG_TRAY: u32 = WM_APP + 10;
const MSG_OPEN: u32 = WM_APP + 11;
pub const MSG_QUIT: u32 = WM_APP + 12;
const MSG_UPDATE: u32 = WM_APP + 13;
/// A correction to tell the island of Atoll about, see `signal.rs`.
const MSG_SIGNAL: u32 = WM_APP + 14;

static RU: AtomicBool = AtomicBool::new(true);
pub fn is_ru() -> bool {
    RU.load(Relaxed)
}
pub fn tr(ru: &'static str, en: &'static str) -> &'static str {
    if is_ru() { ru } else { en }
}
pub fn set_lang(l: UiLang) {
    // Russian, Ukrainian, Belarusian and Kazakh systems start in Russian.
    let system = || matches!(unsafe { GetUserDefaultUILanguage() } & 0x3ff, 0x19 | 0x22 | 0x23 | 0x3f);
    RU.store(
        match l {
            UiLang::Auto => system(),
            UiLang::Ru => true,
            UiLang::En => false,
        },
        Relaxed,
    );
}

pub fn system_is_light() -> bool {
    let mut v = 0u32;
    let mut n = 4u32;
    unsafe {
        let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut _ as _),
            Some(&mut n),
        );
        r.is_ok() && v == 1
    }
}

fn main() {
    // Before anything else: a library asked for by name comes from System32 and nowhere else.
    unsafe {
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let settings = store::load_settings();
    set_lang(settings.lang);
    if let Some(i) = args.iter().position(|a| a == "--export-layer") {
        // Only the numbers of the layer: no words, no phrases.
        let layer = store::load_personal().tuned.map(|t| t.to_bytes());
        let done = match (layer, args.get(i + 1)) {
            (Some(b), Some(to)) => std::fs::write(to, b).is_ok(),
            _ => false,
        };
        std::process::exit(!done as i32);
    }
    // First of all, so that it happens even if this copy goes no further.
    setup::apply_autostart();
    unsafe {
        // One copy at a time; a second start only opens the window of the first.
        // While developing, a test copy may run next to the installed one.
        let test = std::env::var("AXELKEYS_TEST").ok().filter(|_| cfg!(debug_assertions));
        let name = HSTRING::from(test.map_or("Local\\AxelKeysRunning".into(), |t| format!("Local\\AxelKeysTest{t}")));
        let _m = CreateMutexW(None, true, &name);
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(w) = FindWindowW(w!("AxelKeysMain"), None) {
                let mut pid = 0;
                GetWindowThreadProcessId(w, Some(&mut pid));
                if pid != 0 {
                    let _ = AllowSetForegroundWindow(pid);
                }
                let _ = PostMessageW(Some(w), MSG_OPEN, WPARAM(has("--updates") as usize), LPARAM(0));
            }
            return;
        }
        run(settings, has("--open"), has("--updates"));
    }
}

/// Handle waiting messages and draw if the window is open. Sleeps when there is nothing to do.
fn pump() -> bool {
    unsafe {
        let mut m = MSG::default();
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            if m.message == WM_QUIT {
                return false;
            }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        let wait = match window::frame() {
            Some(Duration::ZERO) => return true,
            // Short enough to notice a change of window while ours is open, see below.
            Some(d) => (d.as_millis() as u32).min(200),
            None => {
                // `GetMessage` also wakes for news about other windows. `MsgWait...` does not always:
                // the keyboard was then switched on seconds late and the first words were missed.
                if !GetMessageW(&mut m, None, 0, 0).as_bool() {
                    return false;
                }
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
                return true;
            }
        };
        MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
    }
    true
}

fn profile_for_model(data: &'static [u8], dimension: usize) -> engine::Personal {
    let mut me = store::load_personal();
    // The optional suggestion layer only makes sense on top of the model it was trained with.
    if store::new_model(data) || me.tuned.as_ref().is_some_and(|t| !t.fits(dimension)) {
        if me.tuned.take().is_some() {
            me.tuned_on = 0;
            store::save_personal(&me);
        }
        store::remember_model(data);
    }
    me
}

unsafe fn run(settings: store::Settings, open: bool, updates: bool) {
    unsafe {
        let Some((data, mut engine)) = model::open().and_then(|d| Some((d, engine::Engine::open(d)?))) else {
            MessageBoxW(
                None,
                &HSTRING::from(tr(
                    "Файл программы повреждён. Скачайте его заново.",
                    "The program file is damaged. Download it again.",
                )),
                w!("Axel Keys"),
                MB_ICONERROR,
            );
            return;
        };
        let me = profile_for_model(data, engine.lm.d);
        if settings.local_tuning() {
            // Slips learned in training, from earlier days.
            engine.suit_slips(&me.habits);
        }
        model::hot(data);
        engine.set_lists(&settings.lists);
        if ownsound::needed(settings.keys_on, settings.paused, settings.keys_set) {
            ownsound::load(settings.keys_raw);
        }
        engine.base = engine::personal::Tuned::from_bytes(LAYER, engine.lm.d);
        let (worker_tx, worker_rx) = channel();
        let _ = SHARED.set(Shared {
            engine: Mutex::new(engine),
            me: RwLock::new(me),
            settings: RwLock::new(settings),
            stats: Mutex::new(store::load_stats()),
            gate: Gate::default(),
            suggestion: Mutex::new(None),
            requested: std::sync::atomic::AtomicU64::new(0),
            live: Mutex::new(Live::default()),
            front: Mutex::default(),
            worker: worker_tx,
            overlay: Overlay,
            probe: Mutex::new(probe::start()),
            main_window: AtomicIsize::new(0),
            input_thread: AtomicU32::new(0),
        });
        *lock(&probe::SEEN) = store::load_programs();
        let spawn = |name: &str, f: Box<dyn FnOnce() + Send>| {
            let _ = std::thread::Builder::new().name(name.into()).spawn(f);
        };
        spawn("overlay", Box::new(overlay::run));
        spawn("worker", Box::new(move || while std::panic::catch_unwind(|| worker::run(&worker_rx)).is_err() {}));
        spawn("input", Box::new(input::run));

        let h = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW {
            lpfnWndProc: Some(main_proc),
            hInstance: h.into(),
            lpszClassName: w!("AxelKeysMain"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let Ok(w) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("AxelKeysMain"),
            w!("Axel Keys"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(h.into()),
            None,
        ) else {
            return;
        };
        shared().main_window.store(w.0 as isize, SeqCst);
        tray(w, NIM_ADD);
        hotkey::apply();
        if read(&shared().settings).paused {
            SetTimer(Some(w), RELEASE, 3000, None);
        }
        signal::state();
        notice::start();
        spawn("update", Box::new(update::run));
        // Windows tells us when another window or field comes to the front; no polling needed.
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(on_event),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        SetWinEventHook(EVENT_OBJECT_FOCUS, EVENT_OBJECT_FOCUS, None, Some(on_event), 0, 0, flags);
        // A game may switch to full screen without a new window.
        SetCoalescableTimer(Some(w), 1, 4000, None, 1500);
        probe::refresh(true);
        if updates {
            window::open_updates();
        } else if open {
            window::open(Page::Home);
        }
        while pump() {}
        if let Some(t) = Some(shared().input_thread.load(SeqCst)).filter(|t| *t != 0) {
            let _ = PostThreadMessageW(t, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        let (tx, rx) = channel();
        let _ = shared().worker.send(Job::Quit(tx));
        let _ = rx.recv_timeout(Duration::from_secs(5));
    }
}

/// Timer that looks at the window in front once more after a change.
const SETTLED: usize = 2;
/// Timer that gives the memory back shortly after the help was switched off.
const RELEASE: usize = 3;

/// The help was switched off or on: by the key combination, the menu of the tray icon or the
/// window. Off, nothing is read, corrected, suggested or trained, and the keyboard is not watched.
pub fn switched() {
    let s = shared();
    let main = s.main_window.load(SeqCst);
    if main == 0 {
        return;
    }
    let main = HWND(main as *mut _);
    let paused = read(&s.settings).paused;
    if paused {
        ownsound::clear();
        // At once, whatever window is in front.
        s.gate.app.store(false, SeqCst);
        if s.gate.hook.swap(false, SeqCst) {
            input::post(input::MSG_UNHOOK);
        }
        s.requested.store(0, SeqCst);
        *lock(&s.suggestion) = None;
        s.overlay.send(Show::Gone);
        s.overlay.send(Show::Hide);
    }
    probe::refresh(false);
    hotkey::apply();
    if !paused {
        let load_raw = {
            let set = read(&s.settings);
            ownsound::needed(set.keys_on, false, set.keys_set).then_some(set.keys_raw)
        };
        if let Some(raw) = load_raw {
            ownsound::load(raw);
        }
        model::warm_again();
    }
    s.overlay.send(Show::Switched(!paused));
    signal::state();
    tray(main, NIM_MODIFY);
    unsafe {
        if paused {
            // After the bubble, so that its pages go too.
            SetTimer(Some(main), RELEASE, 2500, None);
        } else {
            let _ = KillTimer(Some(main), RELEASE);
        }
    }
    window::redraw();
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, w: HWND, object: i32, child: i32, _: u32, _: u32) {
    if event == EVENT_SYSTEM_FOREGROUND {
        probe::refresh(true);
        // In the middle of the change Windows may still name the old window or none at all.
        let main = HWND(shared().main_window.load(SeqCst) as *mut _);
        unsafe { SetTimer(Some(main), SETTLED, 120, None) };
        return;
    }
    if !shared().gate.app.load(SeqCst) {
        probe::refresh(false);
    }
    // Some programs repeat the event for the same field; only a real change matters.
    thread_local!(static LAST: std::cell::Cell<(isize, i32, i32)> = const { std::cell::Cell::new((0, 0, 0)) });
    let now = (w.0 as isize, object, child);
    if LAST.replace(now) != now {
        input::post(input::MSG_LOSE);
    }
}

/// After two minutes without a key, and when the window closes, the memory goes back to Windows. The model stays in its cache,
/// so the first word after a break gets it back without reading the disk.
fn rest() {
    static RESTED: AtomicBool = AtomicBool::new(false);
    let idle = worker::idle_ms() > 120_000 && !window::is_open() && !worker::TUNING.load(Relaxed);
    // The graphics driver leaves a lot behind when the window closes.
    let closed = !window::is_open() && window::CLOSED.swap(false, Relaxed);
    if closed || idle && !RESTED.swap(true, Relaxed) {
        release_memory();
    } else if !idle {
        RESTED.store(false, Relaxed);
    }
}

fn release_memory() {
    use windows::Win32::System::Memory::{HeapOptimizeResources, HeapSetInformation};
    use windows::Win32::System::SystemServices::HEAP_OPTIMIZE_RESOURCES_INFORMATION;
    use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
    unsafe {
        let how = HEAP_OPTIMIZE_RESOURCES_INFORMATION { Version: 1, Flags: 0 };
        let _ = HeapSetInformation(None, HeapOptimizeResources, Some(&how as *const _ as _), size_of_val(&how));
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

// ----- tray -----

fn tray(w: HWND, what: NOTIFY_ICON_MESSAGE) {
    unsafe {
        let paused = read(&shared().settings).paused;
        let h = GetModuleHandleW(None).unwrap_or_default();
        let id = if paused { 2 } else { 1 };
        let size = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem());
        let icon = LoadImageW(Some(h.into()), PCWSTR(id as _), IMAGE_ICON, size, size, LR_SHARED)
            .map(|i| HICON(i.0))
            .unwrap_or_default();
        let mut d = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: w,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: MSG_TRAY,
            hIcon: icon,
            ..Default::default()
        };
        let tip = if paused { tr("Axel Keys: автоисправление выключено", "Axel Keys: autocorrect off") } else { "Axel Keys" };
        for (a, b) in d.szTip.iter_mut().zip(tip.encode_utf16()) {
            *a = b;
        }
        let _ = Shell_NotifyIconW(what, &d);
    }
}

fn menu(w: HWND) {
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let (paused, chord) = {
            let s = read(&shared().settings);
            (s.paused, s.hotkey)
        };
        let add = |id: usize, text: &str, on: bool| {
            let _ = AppendMenuW(m, MF_STRING | if on { MF_CHECKED } else { MF_UNCHECKED }, id, &HSTRING::from(text));
        };
        add(1, tr("Открыть", "Open"), false);
        // Windows shows what follows a tab as the shortcut of the item.
        let keys = chord.filter(|_| !hotkey::TAKEN.load(Relaxed)).map(|c| format!("\t{}", c.name()));
        let off = tr("Выключить автоисправление", "Turn autocorrect off");
        add(2, &format!("{off}{}", keys.unwrap_or_default()), paused);
        add(3, update::label(), false);
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        add(4, tr("Выйти", "Quit"), false);
        let _ = SetMenuDefaultItem(m, 1, 0);
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        // Without this the menu would stay open after a click elsewhere.
        let _ = SetForegroundWindow(w);
        let pick = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, None, w, None);
        let _ = DestroyMenu(m);
        match pick.0 {
            1 => {
                window::open(Page::Home);
            }
            2 => toggle(),
            3 => {
                update::request();
                window::open_updates();
            }
            4 => {
                let _ = PostMessageW(Some(w), MSG_QUIT, WPARAM(0), LPARAM(0));
            }
            _ => {}
        }
    }
}

fn toggle() {
    {
        let mut s = write(&shared().settings);
        s.paused = !s.paused;
    }
    let _ = shared().worker.send(Job::Save);
    switched();
}

unsafe extern "system" fn main_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    static TASKBAR: AtomicU32 = AtomicU32::new(0);
    unsafe {
        match m {
            WM_CREATE => TASKBAR.store(RegisterWindowMessageW(w!("TaskbarCreated")), Relaxed),
            MSG_TRAY => match l.0 as u32 {
                WM_LBUTTONUP => {
                    window::open(Page::Home);
                }
                WM_RBUTTONUP => menu(h),
                NIN_BALLOONUSERCLICK => match notice::clicked() {
                    Some(notice::Notice::Stuck) => setup::open_url("https://axelsadovv.github.io/axelkeys/"),
                    Some(notice::Notice::Installed) => {
                        window::open(Page::Home);
                    }
                    None => {}
                },
                _ => {}
            },
            MSG_UPDATE => window::redraw(),
            MSG_SIGNAL => signal::corrected(w.0),
            MSG_OPEN if w.0 != 0 => window::open_updates(),
            MSG_OPEN => {
                window::open(Page::Home);
            }
            WM_HOTKEY if w.0 == hotkey::CAPS_ID as usize => input::post(input::MSG_CAPS),
            WM_HOTKEY => toggle(),
            WM_TIMER if w.0 == RELEASE => {
                let _ = KillTimer(Some(h), RELEASE);
                // Not under an open window: its next frames would read everything back from disk.
                if read(&shared().settings).paused && !window::is_open() {
                    release_memory();
                }
            }
            WM_TIMER => {
                if w.0 == SETTLED {
                    let _ = KillTimer(Some(h), SETTLED);
                }
                probe::refresh(false);
                if w.0 != SETTLED {
                    rest();
                    probe::revive();
                    notice::tick(h);
                    // Windows drops a hook without a word; see `MSG_RENEW`.
                    static TICKS: AtomicU32 = AtomicU32::new(0);
                    let tick = TICKS.fetch_add(1, Relaxed);
                    if tick % 5 == 4 {
                        input::post(input::MSG_RENEW);
                    }
                    // A power cut must not cost more than a few minutes of the counters.
                    if tick % 75 == 74 {
                        let _ = shared().worker.send(Job::Count);
                    }
                }
            }
            // The computer woke up.
            WM_POWERBROADCAST if matches!(w.0 as u32, PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND) => {
                input::post(input::MSG_RENEW);
                probe::refresh(true);
                return LRESULT(1);
            }
            MSG_QUIT | WM_ENDSESSION if m == MSG_QUIT || w.0 != 0 => {
                window::close();
                signal::closing();
                tray(h, NIM_DELETE);
                if m == WM_ENDSESSION {
                    // Windows is shutting down and will not wait for the normal exit.
                    let (tx, rx) = channel();
                    let _ = shared().worker.send(Job::Quit(tx));
                    let _ = rx.recv_timeout(Duration::from_secs(3));
                }
                PostQuitMessage(0);
            }
            // The taskbar was restarted: put the icon back.
            x if x == TASKBAR.load(Relaxed) && x != 0 => tray(h, NIM_ADD),
            x if signal::asked(x) => signal::state(),
            _ => return DefWindowProcW(h, m, w, l),
        }
    }
    LRESULT(0)
}
