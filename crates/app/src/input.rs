//! Reads the keyboard and edits text in other programs.
//!
//! Corrections are made inside the hook: while we decide, Windows holds later key presses back,
//! so fast typing can never mix with our own.
use crate::shared::*;
use crate::store::{AcceptKey, LayoutKey, Spaces, UndoKey};
use crate::tracker::{Tracker, only_capitals};
use crate::window::TRAINING;
use engine::{Field, Lang, keys};
use std::cell::RefCell;
use std::sync::atomic::Ordering::*;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Marks key presses made by us.
const OURS: usize = 0x4158_454C;
/// Marks the key we send to ourselves to see that the hook is still there.
const PING: usize = 0x4158_454D;

pub const MSG_HOOK: u32 = WM_APP + 1;
pub const MSG_UNHOOK: u32 = WM_APP + 2;
pub const MSG_LOSE: u32 = WM_APP + 3;
/// Question number and whether the field turned out to be an address bar.
pub const MSG_KIND: u32 = WM_APP + 5;
/// Put the keyboard hook in anew, if it is in use.
pub const MSG_RENEW: u32 = WM_APP + 6;
/// The capitals combination was pressed.
pub const MSG_CAPS: u32 = WM_APP + 8;
/// The answer to question number `wparam` about the marked text lies in `SELECTION`.
pub const MSG_SELECTION: u32 = WM_APP + 9;
pub static SELECTION: std::sync::Mutex<Option<(u32, Option<String>)>> = std::sync::Mutex::new(None);
/// The longest marked text that is turned into capitals: more is not typed key by key.
pub const CAPS_MOST: usize = 500;
/// The answer to question number `wparam` about the text before the cursor lies in `BEFORE`.
pub const MSG_BEFORE: u32 = WM_APP + 4;
/// Counts the keys, so that an effect knows when the text may have moved.
pub static KEYS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// The last characters before the cursor, and whether that is all there is.
type ContextReply = (u32, Option<(String, bool)>);
pub static BEFORE: std::sync::Mutex<Option<ContextReply>> = std::sync::Mutex::new(None);

/// "Forget everything": what is held in memory of the typed text goes too.
pub const MSG_FORGET: u32 = WM_APP + 10;

/// A correction that came too late for its key; `wparam` is the version of the text it belongs to.
const MSG_LATE: u32 = WM_APP + 7;

/// How long a key may wait for us, in milliseconds. Windows waits only so long for a hook and then
/// hands the key to the program itself. Whoever still believes to have kept it deletes one letter too
/// few: `пПривет`. So we give up well before that.
fn patience() -> u32 {
    static MS: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MS.get_or_init(|| {
        // The value may be kept as a number or as text.
        let mut number = 0u32;
        let is_number = unsafe {
            use windows::Win32::System::Registry::*;
            use windows::core::w;
            let (key, name, mut n) = (w!(r"Control Panel\Desktop"), w!("LowLevelHooksTimeout"), 4u32);
            RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, Some(&mut number as *mut u32 as _), Some(&mut n)).is_ok()
        };
        if is_number {
            return number.clamp(100, 1000) / 2;
        }
        let (mut text, mut n) = ([0u16; 16], 32u32);
        let found = unsafe {
            use windows::Win32::System::Registry::*;
            use windows::core::w;
            let (key, name) = (w!(r"Control Panel\Desktop"), w!("LowLevelHooksTimeout"));
            RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_SZ, None, Some(text.as_mut_ptr() as _), Some(&mut n)).is_ok()
        };
        let text = String::from_utf16_lossy(&text);
        let whole = text.trim_matches('\0').trim().parse().ok().filter(|_| found).unwrap_or(300u32);
        whole.clamp(100, 1000) / 2
    })
}

/// For the sound mixer, track just which keys are physically down. No sequence of key codes.
#[derive(Default)]
struct Pressed([u64; 4]);

impl Pressed {
    fn press(&mut self, key: u32) -> bool {
        let Some(bits) = self.0.get_mut((key / 64) as usize) else { return false };
        let bit = 1 << (key % 64);
        let first = *bits & bit == 0;
        *bits |= bit;
        first
    }
    fn release(&mut self, key: u32) {
        if let Some(bits) = self.0.get_mut((key / 64) as usize) {
            *bits &= !(1 << (key % 64));
        }
    }
}

#[test]
fn key_sound_plays_once_until_the_key_comes_up() {
    let mut down = Pressed::default();
    for k in [0, 1, 63, 64, 128, 254, 255] {
        assert!(down.press(k));
        assert!(!down.press(k));
        down.release(k);
        assert!(down.press(k));
    }
    assert!(!down.press(256));
    assert!(!down.press(1));
}

struct Input {
    /// When the key in hand was pressed, by the clock of Windows.
    pressed: u32,
    /// The correction that came too late for the key in hand, or waits for its message.
    late: Option<(u64, engine::Fix)>,
    review: Option<engine::Fix>,
    t: Tracker,
    last_check: Option<Instant>,
    /// This field has been asked about.
    asked: bool,
    /// We added a space after a suggestion; punctuation typed next should swallow it.
    auto_space: bool,
    /// An extra space was just swallowed. One more press means it is wanted.
    swallowed: bool,
    shift_at: Option<Instant>,
    tap_at: Option<Instant>,
    /// Keys whose press we swallowed, so their release is swallowed too.
    held: Vec<u32>,
    /// Text typed since the last hand-over to learning was seen in a safe field.
    clean: bool,
    learned: usize,
    last_key: Option<Instant>,
    /// A mouse button was seen down since the last key, and where the pointer was then.
    click: bool,
    pointer: POINT,
    /// The timer that watches the mouse buttons.
    watch: usize,
    /// The whole text is selected, so Backspace leaves the field empty.
    all: bool,
    /// It was selected by Ctrl+A: what is typed or erased next begins the field.
    selected: bool,
    /// The focus moved in the middle of a word; the answer to this question tells whether it
    /// was only the list under an address bar.
    moved: Option<u32>,
    /// Answers about the text before the cursor count from this question on.
    since: u32,
    /// Words the person put back the way they had typed them: hands off until the program ends.
    kept: Vec<String>,
    /// Keys that are down now: holding one is a single press for the ear.
    down: Pressed,
    /// The same, whether they sound or not: tells a held key from a new press.
    physical: Pressed,
    /// The chat of the game in front is open.
    chat: bool,
    /// The last key was Tab: a focus change now has gone to another field.
    tabbed: Option<Instant>,
    /// The field has just told that the word gone by began it.
    catch_up: bool,
    /// A short press of one Ctrl, which may switch the layout.
    tap: Tap,
    /// The number of the question about the marked text, and the keys typed and the window in
    /// front when it was asked: an answer after either has changed is out of date.
    caps_asked: u32,
    caps_at: (u32, isize),
    /// What the combination has changed last: from what, into what. Pressed again, it goes back.
    caps_was: Option<(String, String)>,
    /// When a letter last went by unread, and in which window.
    passed: Option<(Instant, isize)>,
}

thread_local! {
    /// Development builds can be tested with simulated keys.
    static TEST: bool = std::env::var_os("AXELKEYS_TEST").is_some();
    /// A key went to the program while we were busy with another and was not noted down.
    static MISSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static INPUT: RefCell<Input> = RefCell::new(Input::new());
    /// Keys waiting to be sent to a game one by one.
    static PACE: RefCell<Pace> = RefCell::new(Pace::default());
    /// The key we sent to ourselves has come back.
    static PONG: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// When the hook was called last, by the clock of Windows.
    static HEARD: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The input thread: owns the hook and nothing else that could slow it down.
pub fn run() {
    unsafe {
        shared().input_thread.store(GetCurrentThreadId(), SeqCst);
        crate::store::keep_heap_out_of_crash_reports();
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        let mut hook: Option<HHOOK> = None;
        let mut renewed = Instant::now();
        let mut health = Health::default();
        // The timer that looks whether the hook is alive.
        let mut pulse = 0;
        let mut m = MSG::default();
        // Creates the message queue before anyone posts to it.
        let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
        if shared().gate.hook.load(SeqCst) {
            let _ = PostThreadMessageW(GetCurrentThreadId(), MSG_HOOK, WPARAM(0), LPARAM(0));
        }
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            // A mistake of ours costs one message, never the keyboard hook: the thread goes on.
            let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match m.message {
                MSG_HOOK if hook.is_none() => {
                    hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0).ok();
                    renewed = Instant::now();
                    health = Health::default();
                    HEARD.set(tick());
                    if pulse == 0 {
                        pulse = SetCoalescableTimer(None, 0, 1000, None, 500);
                    }
                    with(|i| {
                        // Nothing selected before the help was off is known to be selected still.
                        (i.all, i.selected) = (false, false);
                        // Releases went by unseen while there was no hook.
                        (i.chat, i.physical) = (false, Pressed::default());
                        i.lose(true);
                        i.ask();
                    });
                }
                MSG_UNHOOK => {
                    if let Some(h) = hook.take() {
                        let _ = UnhookWindowsHookEx(h);
                    }
                    if pulse != 0 {
                        let _ = KillTimer(None, pulse);
                        pulse = 0;
                    }
                    // What still waits for its turn goes at once.
                    stop_pace();
                    for k in PACE.with(|p| p.borrow_mut().finish()) {
                        put(&[replay(k)]);
                    }
                    with(|i| {
                        i.chat = false;
                        i.lose(true);
                        i.wipe();
                    });
                }
                // Windows silently drops a hook that was late a few times, for example while the
                // computer was very busy or asleep, and tells nobody. A fresh one costs nothing.
                MSG_RENEW if hook.is_some() && renewed.elapsed() > Duration::from_secs(10) => {
                    let quiet = INPUT.with(|i| {
                        i.try_borrow().is_ok_and(|i| i.last_key.is_none_or(|t| t.elapsed() > Duration::from_secs(2)))
                    });
                    if quiet && let Ok(new) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0) {
                        let alive = hook.replace(new).is_some_and(|old| UnhookWindowsHookEx(old).is_ok());
                        if !alive {
                            // Keys went by unseen, so the text we remember is not what is there.
                            with(|i| {
                                i.lose(false);
                                i.ask();
                            });
                        }
                        renewed = Instant::now();
                    }
                }
                // The first try failed.
                MSG_RENEW if hook.is_none() && shared().gate.hook.load(SeqCst) => post(MSG_HOOK),
                WM_TIMER if pulse != 0 && m.wParam.0 == pulse => {
                    let now = tick();
                    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
                    let gate = &shared().gate;
                    // Not in a game: anti-cheat programs dislike made-up keys.
                    let may = hook.is_some() && gate.app.load(SeqCst) && !gate.game.load(SeqCst) && GetLastInputInfo(&mut last).as_bool();
                    match health.check(now, last.dwTime, HEARD.get(), PONG.take(), may) {
                        Pulse::Quiet => {}
                        Pulse::Ping => {
                            let mut ping = raw(VIRTUAL_KEY(0xE8), 0, KEYEVENTF_KEYUP);
                            ping.Anonymous.ki.dwExtraInfo = PING;
                            if !put(&[ping]) {
                                health = Health::default();
                            }
                        }
                        Pulse::Dead => {
                            if let Ok(new) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0) {
                                if let Some(old) = hook.replace(new) {
                                    let _ = UnhookWindowsHookEx(old);
                                }
                                renewed = Instant::now();
                                with(|i| {
                                    i.physical = Pressed::default();
                                    // The word being typed went by unseen in part.
                                    i.lose(false);
                                    i.ask();
                                });
                            }
                        }
                    }
                }
                WM_TIMER if PACE.with(|p| p.borrow().timer == m.wParam.0) => step(),
                WM_TIMER if MOUSE.get().1 != 0 && MOUSE.get().1 == m.wParam.0 => watch_wheel(false),
                MSG_CAPS => with(|i| i.caps_start()),
                MSG_FORGET => with(|i| {
                    i.hide();
                    i.forget_text();
                    shared().overlay.send(Show::Gone);
                }),
                MSG_SELECTION => with(|i| i.recase(m.wParam.0 as u32)),
                MSG_LOSE => with(|i| {
                    // Not while switched off or in a closed program: the model may stay on disk.
                    if shared().gate.app.load(Relaxed) {
                        crate::model::warm();
                    }
                    if cfg!(debug_assertions) {
                        eprintln!("focus moved, address {}", i.address());
                    }
                    // Some programs report a focus change in the middle of typing: then the next
                    // letters are the rest of a word, not a new one.
                    let typing = i.last_key.is_some_and(|t| t.elapsed() < Duration::from_millis(700));
                    let inside = !i.t.split().1.is_empty();
                    // A game has no fields for the focus to move between.
                    if m.wParam.0 != NEW_WINDOW && shared().gate.game.load(SeqCst) {
                        return;
                    }
                    if typing && inside && m.wParam.0 != NEW_WINDOW {
                        i.asked = false;
                        // The new field is asked what it shows: see `hear`.
                        i.t.ask_again();
                        i.moved = i.ask();
                        // Tab must not write the ending offered for the other field.
                        i.hide();
                    } else {
                        if m.wParam.0 == NEW_WINDOW {
                            (i.all, i.selected) = (false, false);
                            i.chat = false;
                            i.caps_was = None;
                            // Keys of ours must not land in another window.
                            stop_pace();
                            shared().overlay.send(Show::Gone);
                        }
                        let tabbed = i.tabbed.is_some_and(|t| t.elapsed() < Duration::from_secs(1));
                        // Letters typed here before we began to read belong to the next word.
                        // News of the focus in that window may follow the news of the window itself.
                        let passed = i.passed.is_some_and(|(t, w)| t.elapsed() < Duration::from_secs(2) && w == focus().0.0 as isize);
                        i.lose(begins_word(inside, m.wParam.0 == NEW_WINDOW, typing) && !passed);
                        if tabbed && m.wParam.0 != NEW_WINDOW {
                            i.t.assume_start();
                        }
                        i.ask();
                    }
                }),
                MSG_KIND => with(|i| {
                    let n = m.wParam.0 as u32;
                    if !shared().gate.current(n) {
                        return;
                    }
                    if shared().gate.is_secret() {
                        i.discard_private();
                    } else if i.moved.is_some_and(|m| n >= m) && m.lParam.0 != 0 {
                        // The address bar finishing the word itself: the letters are still ours.
                        i.moved = None;
                    }
                }),
                // The key that was waited for is still on its way to the program: it goes first.
                MSG_LATE => {
                    std::thread::sleep(Duration::from_millis(10));
                    // Keys that wait for the hook are let in first, so that we know of them.
                    let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
                    let mut capital = None;
                    with(|i| {
                        if let Some((version, fix)) = i.late.take()
                            && version == i.t.version
                        {
                            i.change(&fix);
                        }
                        if std::mem::take(&mut i.catch_up) {
                            capital = i.late_capital();
                        }
                    });
                    if let Some((word, fix)) = capital {
                        // Thinking took a while: keys pressed during it are waiting for the hook,
                        // and must be noted before we delete anything.
                        let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
                        with(|i| i.type_capital(&word, fix));
                    }
                }
                WM_TIMER => with(|i| i.look_at_mouse()),
                MSG_BEFORE => with(|i| i.hear()),
                _ => {}
            }));
            if handled.is_err() {
                with(|i| i.lose(false));
            }
        }
        if let Some(h) = hook {
            let _ = UnhookWindowsHookEx(h);
        }
    }
}

/// A key that writes a character: a letter, a digit or a sign.
fn types(vk: u32) -> bool {
    matches!(vk, 0x30..=0x5A | 0xBA..=0xC0 | 0xDB..=0xDF | 0xE2)
}

/// `MSG_LOSE` with this: another window came to the front.
pub const NEW_WINDOW: usize = 1;

/// After the focus has moved: does the next letter begin a word? `inside` a word of the same window
/// the cursor may still stand in it. News of another window may come after its first letters (keys
/// pass posted messages by): forgetting `п` and taking `ривет` for a whole word gives `пПривет`.
fn begins_word(inside: bool, new_window: bool, typing: bool) -> bool {
    !inside || new_window && !typing
}

#[test]
fn late_news_of_a_window_does_not_cut_a_word_in_two() {
    assert!(!begins_word(true, true, true));
    assert!(begins_word(true, true, false) && begins_word(false, true, true));
    assert!(!begins_word(true, false, false) && begins_word(false, false, true));
    let mut t = Tracker::new();
    t.lose(begins_word(true, true, true));
    "ривет".chars().for_each(|c| t.push(c));
    assert!(!t.ready());
}

pub fn post(msg: u32) {
    post_with(msg, 0, 0);
}

pub fn post_with(msg: u32, n: usize, more: isize) {
    let t = shared().input_thread.load(SeqCst);
    if t != 0 {
        unsafe {
            let _ = PostThreadMessageW(t, msg, WPARAM(n), LPARAM(more));
        }
    }
}

fn with(f: impl FnOnce(&mut Input)) {
    INPUT.with(|i| {
        if let Ok(mut i) = i.try_borrow_mut() {
            f(&mut i)
        }
    });
}

/// One key event of the keyboard, or of another program.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Key {
    vk: u32,
    scan: u32,
    extended: bool,
    injected: bool,
    /// When it was pressed, by the clock of Windows.
    time: u32,
    down: bool,
}

unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) };
        HEARD.set(tick());
        if k.dwExtraInfo == PING {
            PONG.set(true);
            return LRESULT(1);
        }
        if k.dwExtraInfo != OURS {
            // Noted here and not in `handle`, which is skipped while we are sending.
            if let Some(i) = MODIFIERS.iter().position(|m| m.0 as u32 == k.vkCode) {
                if matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
                    PHYSICAL.fetch_or(1 << i, Relaxed);
                } else {
                    PHYSICAL.fetch_and(!(1 << i), Relaxed);
                }
            }
            let key = Key {
                vk: k.vkCode,
                scan: k.scanCode,
                extended: k.flags.contains(LLKHF_EXTENDED),
                injected: k.flags.contains(LLKHF_INJECTED),
                time: k.time,
                down: matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN),
            };
            // While our keys go to a game one by one, the person's own wait for their turn.
            if PACE.with(|p| p.try_borrow_mut().is_ok_and(|mut p| p.wait(key))) || handle(key) {
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, w, l) }
}

/// Read one key. True when it must not reach the program.
fn handle(k: Key) -> bool {
    let test = cfg!(debug_assertions) && TEST.with(|t| *t);
    let injected = k.injected && !test;
    let key = || {
        INPUT.with(|i| {
            // Windows may call us again while we are still sending our own keys.
            let Ok(mut i) = i.try_borrow_mut() else {
                if k.down {
                    MISSED.set(true);
                }
                return false;
            };
            let gate = &shared().gate;
            if !injected {
                i.layout_tap(k);
            }
            if !gate.watched() {
                // Sound only, or a protected field: never translate a key to a character,
                // update the preview or train. Look again in case the field has changed.
                if !k.down {
                    return i.release(k.vk);
                }
                if (crate::window::FOCUSED.load(Relaxed) || gate.checked()) && !injected {
                    i.sound(k.vk);
                }
                if !injected && !gate.app.load(SeqCst) && types(k.vk) && !is_down(VK_CONTROL) && !is_down(VK_MENU) && !is_down(VK_LWIN) {
                    // Only that a letter went by here and when: which one is not read.
                    i.passed = Some((Instant::now(), focus().0.0 as isize));
                }
                if gate.waiting().is_none() {
                    i.check_field();
                }
                false
            } else if injected {
                // Another program is typing, for example a password manager.
                if k.down {
                    i.lose(false);
                }
                false
            } else if k.down {
                // The text we remember lacks a letter: deleting by it would leave one behind.
                if MISSED.take() {
                    i.lose(false);
                    i.ask();
                }
                i.pressed = k.time;
                i.press(k.vk, k.scan)
            } else {
                i.release(k.vk)
            }
        })
    };
    // A mistake of ours costs one correction, never the whole program.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(key)).unwrap_or_else(|_| {
        with(|i| i.lose(false));
        false
    })
}

fn tick() -> u32 {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount() }
}

/// Windows drops a hook without a word. When the system had input that the hook did not hear of
/// (it may have been the mouse), we send ourselves a key; if that does not come back, the hook is gone.
#[derive(Default)]
struct Health {
    pinged: bool,
    /// When the last ping went out.
    at: Option<u32>,
}

#[derive(PartialEq, Debug)]
enum Pulse {
    Quiet,
    Ping,
    Dead,
}

impl Health {
    /// `input` and `heard`: the last input of the system and the last call of the hook. `may`: a
    /// ping is allowed here.
    fn check(&mut self, now: u32, input: u32, heard: u32, pong: bool, may: bool) -> Pulse {
        if std::mem::take(&mut self.pinged) && !pong {
            return if may { Pulse::Dead } else { Pulse::Quiet };
        }
        let unheard = (200..i32::MAX as u32).contains(&input.wrapping_sub(heard));
        // Only right after real input: a made-up key must not keep the screen awake.
        let fresh = now.wrapping_sub(input) < 1500;
        if may && unheard && fresh && self.at.is_none_or(|t| now.wrapping_sub(t) >= 3000) {
            (self.pinged, self.at) = (true, Some(now));
            return Pulse::Ping;
        }
        Pulse::Quiet
    }
}

/// What a key means in a game, where keys are text only while its chat is open.
#[derive(PartialEq, Debug)]
enum GameKey {
    /// Playing: nothing to read.
    Play,
    /// The chat opens; with `true` it opens for a command, with `/` in it already.
    Open(bool),
    /// Escape: the chat closes.
    Close,
    /// A held key of walking: the chat was closed without our knowing.
    Walk,
    /// Another held key: not text, and what it left in the chat is unknown.
    Held,
    Text,
}

fn game_key(chat: bool, vk: VIRTUAL_KEY, scan: u32, held: bool, alt_or_win: bool) -> GameKey {
    if !chat {
        return match vk {
            _ if held || alt_or_win => GameKey::Play,
            VK_RETURN | VK_T | VK_Y | VK_U => GameKey::Open(false),
            // The key of `/` by its place: games open commands with it in any layout.
            VK_DIVIDE => GameKey::Play,
            _ if scan == 0x35 => GameKey::Open(true),
            _ => GameKey::Play,
        };
    }
    match vk {
        VK_ESCAPE => GameKey::Close,
        // Held Backspace and arrows do in the chat what each of their repeats says.
        VK_BACK | VK_DELETE | VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN => GameKey::Text,
        VK_W | VK_A | VK_S | VK_D if held => GameKey::Walk,
        _ if held => GameKey::Held,
        _ => GameKey::Text,
    }
}

/// In games our keys go one by one with a short pause: some games lose keys that come all at once.
/// The person's own keys wait behind ours, so the two never mix. All of it happens on the input
/// thread by a timer, so the hook is never held.
#[derive(Default)]
struct Pace {
    steps: std::collections::VecDeque<Step>,
    /// Not zero while keys are going out.
    timer: usize,
}

enum Step {
    Ours(Vec<INPUT>),
    Theirs(Key),
}

impl Pace {
    /// The person's key joins the line, if there is one. True when it did.
    fn wait(&mut self, k: Key) -> bool {
        if self.timer != 0 {
            self.steps.push_back(Step::Theirs(k));
        }
        self.timer != 0
    }
    /// Our keys go after ours that wait already and before the person's.
    fn add(&mut self, steps: Vec<Vec<INPUT>>) {
        let at = self.steps.iter().position(|s| matches!(s, Step::Theirs(_))).unwrap_or(self.steps.len());
        for (n, s) in steps.into_iter().enumerate() {
            self.steps.insert(at + n, Step::Ours(s));
        }
    }
    /// Give up our keys. Returns the release of a key that went down already, to be sent.
    fn abort(&mut self) -> Option<Vec<INPUT>> {
        let stuck = match self.steps.front() {
            Some(Step::Ours(v)) => {
                let ki = unsafe { v[0].Anonymous.ki };
                let closing = matches!(ki.wVk, VK_BACK | VK_SPACE | VK_RETURN);
                (closing && ki.dwFlags.contains(KEYEVENTF_KEYUP)).then(|| v.clone())
            }
            _ => None,
        };
        self.steps.retain(|s| matches!(s, Step::Theirs(_)));
        stuck
    }
    /// The person's keys that still wait, in their order. The line is over.
    fn finish(&mut self) -> Vec<Key> {
        if self.timer != 0 {
            let _ = unsafe { KillTimer(None, self.timer) };
            self.timer = 0;
        }
        self.steps.drain(..).filter_map(|s| if let Step::Theirs(k) = s { Some(k) } else { None }).collect()
    }
}

/// Queue keys for a game. False when there is no timer to send them by.
fn pace(steps: Vec<Vec<INPUT>>) -> bool {
    PACE.with(|p| {
        let mut p = p.borrow_mut();
        if p.timer == 0 {
            // The shortest timer of Windows: a step every 10 to 16 ms.
            p.timer = unsafe { SetTimer(None, 0, 10, None) };
        }
        if p.timer != 0 {
            p.add(steps);
        }
        p.timer != 0
    })
}

fn stop_pace() {
    let stuck = PACE.with(|p| p.borrow_mut().abort());
    if let Some(v) = stuck {
        put(&v);
    }
}

/// Send the next key in line.
fn step() {
    // Nothing is borrowed while keys are sent: Windows may call the hook from inside.
    match PACE.with(|p| p.borrow_mut().steps.pop_front()) {
        None => {
            PACE.with(|p| p.borrow_mut().finish());
        }
        Some(Step::Ours(v)) => {
            if !put(&v) {
                stop_pace();
                with(|i| i.lose(true));
            }
        }
        Some(Step::Theirs(k)) => {
            // Its turn has come only now, so it is not late.
            if !handle(Key { time: tick(), ..k }) {
                put(&[replay(k)]);
            }
        }
    }
}

/// The person's key, sent on in their name.
fn replay(k: Key) -> INPUT {
    let mut flags = if k.down { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP };
    if k.vk == VK_PACKET.0 as u32 {
        return raw(VIRTUAL_KEY(0), k.scan as u16, flags | KEYEVENTF_UNICODE);
    }
    if k.extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    raw(VIRTUAL_KEY(k.vk as u16), k.scan as u16, flags)
}

fn is_down(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000 != 0 }
}

/// The window that receives the keys, and its thread.
fn focus() -> (HWND, u32) {
    unsafe {
        let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        let w = match GetGUIThreadInfo(0, &mut g) {
            Ok(()) if !g.hwndFocus.is_invalid() => g.hwndFocus,
            _ => GetForegroundWindow(),
        };
        (w, GetWindowThreadProcessId(w, None))
    }
}

fn primary(h: HKL) -> u16 {
    h.0 as usize as u16 & 0x3ff
}

impl Input {
    fn new() -> Input {
        Input {
            pressed: 0,
            late: None,
            review: None,
            t: Tracker::new(), last_check: None, asked: false, auto_space: false, swallowed: false, shift_at: None, tap_at: None,
            held: vec![], clean: true, learned: 0, last_key: None, click: false, pointer: POINT { x: 0, y: 0 }, watch: 0, all: false, selected: false, moved: None, since: u32::MAX, kept: vec![], down: Pressed::default(), physical: Pressed::default(), chat: false, tabbed: None, catch_up: false,
            tap: Tap { down: false, since: None }, caps_asked: 0, caps_at: (0, 0), caps_was: None, passed: None,
        }
    }

    /// Take the field's answer about the text before the cursor, if it has come.
    fn hear(&mut self) {
        let reply = lock(&BEFORE).take_if(|(n, _)| *n >= self.since);
        let gate = &shared().gate;
        if let Some((n, before)) = reply
            && gate.current(n) && gate.open()
        {
            // The focus jumped in the middle of a word. It stays only if the new field shows it,
            // as a cell of a table does when its editing begins.
            if self.moved.is_some_and(|m| n >= m) {
                self.moved = None;
                let end = self.t.end();
                if !before.as_ref().is_some_and(|b| self.t.shown_in(&b.0)) {
                    self.lose(false);
                    self.ask();
                    return;
                }
                // The text before the word stayed in the other field: learning starts anew.
                if self.t.end() < end {
                    self.learned = 0;
                }
            }
            let (text, whole) = before.map_or((None, false), |b| (Some(b.0), b.1));
            let knew = self.t.from_start();
            self.t.stands_before(text.as_deref(), whole);
            // The first word went by before a slow program said that it began the field.
            if !knew && self.t.late_first().is_some() {
                self.catch_up = true;
                post(MSG_LATE);
            }
        }
    }

    /// The capital for the first word, when the field has answered after the word was finished:
    /// what that word should become. Nothing is typed yet.
    fn late_capital(&mut self) -> Option<(String, engine::Fix)> {
        let s = shared();
        if !s.gate.open() || self.address() || training() {
            return None;
        }
        let (word, judged) = self.t.late_first().map(|(w, judged)| (w.to_string(), judged))?;
        let (options, confirm) = {
            let set = read(&s.settings);
            (set.options.clone(), set.confirm_fixes)
        };
        if confirm || !options.capitals || self.kept.contains(&bare(&word)) || self.command() {
            return None;
        }
        // A busy model is not waited for: keys would queue up behind us.
        let start = Instant::now();
        let fix = loop {
            match s.engine.try_lock() {
                Ok(mut e) => {
                    let f = Field { before: "", from_start: true, troll: false };
                    break e.finish_word(&f, None, &word, &engine::Personal::default(), &options);
                }
                Err(_) if start.elapsed() > Duration::from_millis(50) => break None,
                Err(_) => std::thread::sleep(Duration::from_millis(1)),
            }
        };
        // A judged word gets no more than the capital; one that was skipped gets what it missed.
        let fix = fix.filter(|f| f.back == 0 && f.layout.is_none() && (!judged || only_capitals(&word, &f.text)))?;
        Some((word, fix))
    }

    /// Put the capital in, unless something has happened to the text meanwhile.
    fn type_capital(&mut self, word: &str, fix: engine::Fix) {
        let s = shared();
        if !s.gate.open() || self.address() || self.t.late_first().is_none_or(|w| w.0 != word) {
            return;
        }
        // The cursor may stand elsewhere by now.
        if self.clicked(self.last_key) {
            self.lose(true);
            return;
        }
        let Some(edit) = self.t.rewrite_first(&fix.text) else { return };
        if !self.send(edit.delete, &edit.insert, None) {
            self.lose(true);
            return;
        }
        {
            let mut st = lock(&s.stats);
            let d = st.today();
            d.fixed += 1;
            d.saved += (edit.delete + edit.insert.chars().count()) as u32;
        }
        let after = self.t.text().chars().count() - fix.text.chars().count();
        crate::signal::fixed(fix.kind);
        s.overlay.send(Show::Fixed { now: fix.text, after });
        self.typed();
    }

    /// A command in the chat of a game, `/home` for one: hands off.
    fn command(&self) -> bool {
        shared().gate.game.load(SeqCst) && self.t.text().starts_with('/')
    }

    /// The chat of the game opens with an empty line.
    fn open_chat(&mut self, command: bool) {
        self.lose(true);
        self.t.emptied();
        if command {
            self.t.push('/');
        }
        self.chat = true;
        (self.all, self.selected) = (false, false);
        // Whatever the mouse did while playing is no click in this line.
        self.clicked(None);
    }

    /// A short first word, `я` above all, may be finished before the field has answered. The key
    /// waits for the answer a moment, but never so long that Windows stops waiting for us.
    fn hear_in_time(&mut self) {
        let gate = &shared().gate;
        // A focus that jumped in mid-word is for `MSG_KIND` to judge.
        if self.moved.is_some() || !gate.app.load(SeqCst) {
            return;
        }
        loop {
            let first = self.t.split().0.is_empty() && self.t.awaiting();
            if first {
                self.hear();
            }
            let due = first && self.t.awaiting() || !gate.open() && gate.waiting().is_some();
            let waited = unsafe { windows::Win32::System::SystemInformation::GetTickCount() }.wrapping_sub(self.pressed);
            if !due || waited >= patience() / 3 {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Windows may have stopped waiting for us: the key counts as gone to the program.
    fn is_late(&self) -> bool {
        let waited = unsafe { windows::Win32::System::SystemInformation::GetTickCount() }.wrapping_sub(self.pressed);
        // A clock that runs backwards means a key made by a program with a time of its own.
        (patience()..60_000).contains(&waited)
    }

    /// Returns true when the key must not reach the program.
    fn press(&mut self, vk: u32, scan: u32) -> bool {
        // A character typed by another program as such, not a key: what it stands for is unknown here.
        if vk == VK_PACKET.0 as u32 {
            self.lose(false);
            return false;
        }
        self.sound(vk);
        self.passed = None;
        KEYS.fetch_add(1, Relaxed);
        let held = !self.physical.press(vk);
        self.tabbed = None;
        let vk = VIRTUAL_KEY(vk as u16);
        let before = self.last_key.replace(Instant::now());
        if before.is_none_or(|t| t.elapsed() > Duration::from_secs(20)) {
            crate::model::warm();
        }
        let undoable = std::mem::take(&mut self.auto_space);
        let swallowed = std::mem::take(&mut self.swallowed);
        match vk {
            VK_LSHIFT | VK_RSHIFT | VK_SHIFT => {
                self.auto_space = undoable;
                self.swallowed = swallowed;
                self.shift_at.get_or_insert_with(Instant::now);
                return false;
            }
            VK_LCONTROL | VK_RCONTROL | VK_CONTROL | VK_LMENU | VK_MENU | VK_CAPITAL | VK_LWIN | VK_RWIN => {
                self.shift_at = None;
                self.tap_at = None;
                return false;
            }
            _ => {}
        }
        // Any other key between two Shifts means it was not a double tap.
        self.shift_at = None;
        self.tap_at = None;

        if shared().gate.game.load(SeqCst) {
            let alt_or_win = is_down(VK_MENU) || is_down(VK_LWIN) || is_down(VK_RWIN);
            match game_key(self.chat, vk, scan, held, alt_or_win) {
                GameKey::Play => return false,
                GameKey::Open(command) => {
                    self.open_chat(command);
                    return false;
                }
                GameKey::Close | GameKey::Walk => {
                    self.chat = false;
                    self.lose(true);
                    return false;
                }
                GameKey::Held => {
                    // The key keeps its single sound.
                    let down = std::mem::take(&mut self.down);
                    self.lose(false);
                    self.down = down;
                    return false;
                }
                // With Ctrl held, as while running, Enter goes past the usual way but sends all the same.
                GameKey::Text => self.chat = !(vk == VK_RETURN && is_down(VK_CONTROL)),
            }
        } else {
            self.chat = false;
        }

        if self.clicked(before) {
            shared().overlay.send(Show::Gone);
            self.lose(true);
            // The click has taken the selection away: the next letter does not begin the field.
            (self.all, self.selected) = (false, false);
        }
        let s = shared();
        // The capitals combination must not cost the word it is about to work on.
        if !crate::hotkey::CAPS_TAKEN.load(Relaxed) && read(&s.settings).caps_hotkey.is_some_and(|c| c.key == vk.0 && c.mods == mods_down()) {
            return false;
        }
        let right_alt = vk == VK_RMENU;
        let chord = !right_alt && (is_down(VK_CONTROL) || is_down(VK_MENU) || is_down(VK_LWIN) || is_down(VK_RWIN));
        if chord {
            let undo = read(&s.settings).undo;
            let both = is_down(VK_CONTROL) && is_down(VK_MENU);
            if both && (undo == UndoKey::CtrlAltZ && vk == VK_Z || undo == UndoKey::CtrlAltBackspace && vk == VK_BACK) {
                return self.toggle() && self.hold(vk);
            }
            if is_down(VK_CONTROL) && vk == VK_BACK && !is_down(VK_MENU) && self.t.erase_word() {
                self.typed();
                return false;
            }
            // Switching the language leaves the text and the cursor where they were.
            if vk == VK_SPACE && (is_down(VK_LWIN) || is_down(VK_RWIN)) {
                return false;
            }
            // After "select all", a new tab or a jump to the address bar the next key starts the
            // text anew.
            // Ctrl+Shift+A and AltGr+A are not "select all".
            let plain = !is_down(VK_SHIFT) && !is_down(VK_MENU) && !is_down(VK_LWIN) && !is_down(VK_RWIN);
            self.selected = plain && is_down(VK_CONTROL) && vk == VK_A;
            self.all = is_down(VK_CONTROL) && matches!(vk, VK_A | VK_L | VK_T);
            if self.all {
                self.lose(true);
            } else if !matches!(vk, VK_C | VK_S | VK_F) {
                self.lose(false);
            }
            return false;
        }
        let all = std::mem::take(&mut self.all);
        let selected = std::mem::take(&mut self.selected);
        let accept = match read(&s.settings).accept {
            AcceptKey::Tab => VK_TAB,
            AcceptKey::Right => VK_RIGHT,
            AcceptKey::RightAlt => VK_RMENU,
        };
        if vk == accept && !is_down(VK_SHIFT) && self.accept() {
            return self.hold(vk);
        }
        if right_alt {
            return false;
        }
        match vk {
            VK_BACK => {
                let fresh = self.t.last.as_ref().is_some_and(|l| l.fresh);
                if fresh && !self.is_late() && read(&s.settings).undo_on_backspace && self.toggle() {
                    return self.hold(vk);
                }
                if all {
                    self.lose(true);
                    if selected {
                        self.t.emptied();
                    }
                } else {
                    // Backspace over an ending the browser added removes only that ending, not a letter.
                    if self.address() && shared().gate.bare.load(SeqCst) != self.t.version {
                        self.lose(false);
                    } else {
                        self.t.backspace();
                    }
                    self.typed();
                }
                false
            }
            VK_RETURN => {
                s.overlay.send(Show::Gone);
                // Enter in an address bar may take the ending the browser offers; leave that alone.
                let free = !self.address() || s.gate.bare.load(SeqCst) == self.t.version;
                let fixed = free && read(&s.settings).fix_on_enter && self.finish(Sep::Enter);
                self.learn();
                self.t.restart();
                self.learned = self.t.end();
                // Sent: in a game the chat is closed now.
                self.chat = false;
                self.hide();
                reset_after_return(&mut self.last_check, &mut self.asked);
                fixed && self.hold(vk)
            }
            VK_SPACE if self.extra_space(undoable, swallowed) => self.hold(vk),
            VK_SPACE => {
                // The field was checked when the word began; asking again here would close the gate
                // exactly when it is needed.
                let fixed = self.finish(Sep::Space);
                if !fixed {
                    self.t.push_separator(' ');
                    // The space is on its way to the program; the correction follows it.
                    if let Some(l) = &mut self.late {
                        l.0 = self.t.version;
                        post(MSG_LATE);
                    }
                }
                if self.t.end() > self.learned + 700 {
                    self.learn();
                }
                if let Some(fix) = self.review.take() {
                    self.hide();
                    let version = self.t.version;
                    let rest = format!("→ {}", fix.text);
                    *lock(&s.suggestion) = Some(Suggestion { rest: String::new(), correction: Some(fix), version, shown: false });
                    s.overlay.send(Show::Suggest { rest, version });
                } else {
                    self.typed();
                }
                fixed && self.hold(vk)
            }
            VK_DELETE if selected && !is_down(VK_SHIFT) => {
                self.lose(true);
                self.t.emptied();
                false
            }
            // Keys that change neither the text nor the place of the cursor.
            VK_ESCAPE | VK_SNAPSHOT | VK_VOLUME_UP | VK_VOLUME_DOWN | VK_VOLUME_MUTE | VK_NUMLOCK | VK_SCROLL
            | VK_MEDIA_NEXT_TRACK | VK_MEDIA_PREV_TRACK | VK_MEDIA_STOP | VK_MEDIA_PLAY_PAUSE => {
                self.hide();
                false
            }
            VK_LEFT | VK_RIGHT | VK_DELETE | VK_END if !is_down(VK_SHIFT) => {
                let known = match vk {
                    VK_LEFT => self.t.left(),
                    VK_RIGHT => self.t.right(),
                    VK_DELETE => self.t.delete(),
                    _ => self.t.settle(),
                };
                if known {
                    self.hide();
                    self.t.changes();
                } else {
                    self.lose(false);
                }
                false
            }
            VK_UP | VK_DOWN | VK_HOME | VK_PRIOR | VK_NEXT | VK_LEFT | VK_RIGHT | VK_DELETE | VK_END => {
                self.lose(false);
                false
            }
            _ => match self.letter(vk, scan) {
                Some(c) => {
                    // Typed over the whole selected text: this letter begins the field.
                    if selected {
                        self.t.emptied();
                    }
                    self.character(c, undoable) && self.hold(vk)
                }
                None => {
                    // Tab and the like: the cursor is somewhere else now. In the chat of a game Tab
                    // finishes a word or a name.
                    let tab = vk == VK_TAB && !shared().gate.game.load(SeqCst);
                    self.lose(tab);
                    self.tabbed = tab.then(Instant::now);
                    false
                }
            },
        }
    }

    fn release(&mut self, vk: u32) -> bool {
        self.down.release(vk);
        self.physical.release(vk);
        if matches!(VIRTUAL_KEY(vk as u16), VK_LSHIFT | VK_RSHIFT | VK_SHIFT) {
            let now = Instant::now();
            if self.shift_at.take().is_some_and(|t| now - t < Duration::from_millis(280)) {
                let double = self.tap_at.is_some_and(|t| now - t < Duration::from_millis(420));
                self.tap_at = Some(now);
                if double && read(&shared().settings).undo == UndoKey::DoubleShift {
                    self.tap_at = None;
                    if self.clicked(self.last_key) {
                        // The cursor may stand elsewhere now: the word is not where we left it.
                        self.lose(true);
                    } else {
                        // This Shift is on its way up: it must not be pressed again after our keys.
                        RELEASING.store(vk, Relaxed);
                        self.toggle();
                        RELEASING.store(0, Relaxed);
                    }
                }
            }
            return false;
        }
        match self.held.iter().position(|&h| h == vk) {
            Some(i) => {
                self.held.swap_remove(i);
                true
            }
            None => false,
        }
    }

    /// One Ctrl pressed and let go, with nothing else: the other layout.
    fn layout_tap(&mut self, k: Key) {
        let want = match shared().settings.try_read().map(|s| s.layout_key) {
            Ok(LayoutKey::LeftCtrl) => VK_LCONTROL,
            Ok(LayoutKey::RightCtrl) => VK_RCONTROL,
            _ => return,
        };
        // In a game Ctrl crouches.
        if crate::probe::in_game() || shared().gate.game.load(SeqCst) {
            self.tap = Tap::default();
            return;
        }
        // AltGr comes with a left Ctrl of its own, marked by this scan code.
        let ours = k.vk == want.0 as u32 && k.scan != 0x21D;
        let mut clicked = false;
        let waiting = self.tap.since.is_some();
        let tapped = self.tap.key(ours, k.down, k.time, || {
            let other = if want == VK_LCONTROL { VK_RCONTROL } else { VK_LCONTROL };
            // Reading a button forgets that it was pressed: keep that for `clicked`.
            clicked = buttons();
            !clicked && ![other, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(is_down)
        });
        // Ctrl with a click or a turn of the wheel is no tap.
        let after = ours && !k.down && buttons();
        self.click |= clicked || after;
        if self.tap.since.is_some() != waiting {
            watch_wheel(!waiting);
        }
        if tapped && !after && !WHEEL.take() {
            let now = primary(unsafe { GetKeyboardLayout(focus().1) });
            switch_layout(if now == 0x19 { Lang::En } else { Lang::Ru });
        }
    }

    /// The capitals combination was pressed. It works at once, with its keys still held: `send`
    /// lets the modifiers go for the moment of typing.
    fn caps_start(&mut self) {
        let s = shared();
        if !s.gate.open() || s.gate.game.load(SeqCst) || self.address() {
            return;
        }
        // A click before the combination has moved the cursor; one after it is seen on the answer.
        if self.clicked(self.last_key) {
            self.lose(true);
        }
        self.caps_at = (KEYS.load(Relaxed), unsafe { GetForegroundWindow() }.0 as isize);
        self.caps_asked = self.caps_asked.wrapping_add(1);
        s.ask(Ask::Selection(self.caps_asked));
    }

    /// The field has told what is marked: that, or else the last word, into capitals or back.
    fn recase(&mut self, n: u32) {
        let reply = lock(&SELECTION).take_if(|a| a.0 == n);
        let s = shared();
        let Some((_, marked)) = reply.filter(|_| n == self.caps_asked && s.gate.open()) else { return };
        let marked = marked.filter(|m| !m.is_empty());
        if self.caps_at != (KEYS.load(Relaxed), unsafe { GetForegroundWindow() }.0 as isize) {
            return;
        }
        if self.clicked(self.last_key) {
            self.lose(true);
            return;
        }
        let was = self.caps_was.take();
        match marked {
            Some(text) => {
                // A line break typed into a chat sends the message; a picture or a mention comes as
                // a placeholder sign and would be lost.
                if text.contains(['\n', '\r', '\u{2028}', '\u{2029}', '\u{fffc}', '\u{fffd}']) || text.chars().count() > CAPS_MOST {
                    return;
                }
                let new = recase(&text, was.as_ref());
                if new != text && send(0, &new, None) {
                    self.caps_was = Some((text, new));
                    // What was selected is typed over: nothing is selected any more.
                    (self.all, self.selected) = (false, false);
                    self.lose(false);
                }
            }
            None => {
                let mut changed = None;
                let Some(edit) = self.t.recase_last(|word| {
                    let new = recase(word, was.as_ref());
                    changed = Some((word.to_string(), new.clone()));
                    new
                }) else {
                    return;
                };
                if !self.send(edit.delete, &edit.insert, None) {
                    self.lose(true);
                    return;
                }
                self.caps_was = changed;
                self.typed();
            }
        }
    }

    fn sound(&mut self, vk: u32) {
        let Ok(set) = shared().settings.try_read() else { return };
        let mute = shared().gate.mute.load(Relaxed) && !crate::window::FOCUSED.load(Relaxed);
        if !set.keys_on || mute || !self.down.press(vk) {
            return;
        }
        drop(set);
        let large = [VK_SPACE, VK_RETURN, VK_BACK, VK_TAB, VK_LSHIFT, VK_RSHIFT, VK_CAPITAL];
        crate::keysound::play(large.contains(&VIRTUAL_KEY(vk as u16)));
    }

    fn hold(&mut self, vk: VIRTUAL_KEY) -> bool {
        if !self.held.contains(&(vk.0 as u32)) {
            self.held.push(vk.0 as u32);
        }
        true
    }

    /// A mouse button was pressed since the last key, so the cursor may have moved.
    fn clicked(&mut self, last_key: Option<Instant>) -> bool {
        let hit = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0 as i32) != 0 };
        // Not `||`: every call clears its own flag.
        let mut click = hit(VK_LBUTTON) | hit(VK_RBUTTON) | hit(VK_MBUTTON) | std::mem::take(&mut self.click);
        let mut p = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut p);
            if self.watch == 0 {
                self.watch = SetCoalescableTimer(None, 0, 100, None, 0);
                // Nobody watched the buttons for a while, but the mouse was used.
                click |= last_key.is_some() && p != self.pointer;
            }
        }
        self.pointer = p;
        click
    }

    /// Windows tells only the first program that asks about a short click, so while someone is
    /// typing the buttons are looked at a few times a second. Costs nothing once they stop.
    fn look_at_mouse(&mut self) {
        let down = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0 as i32) != 0 };
        self.click |= down(VK_LBUTTON) | down(VK_RBUTTON) | down(VK_MBUTTON);
        if self.click || self.last_key.is_none_or(|t| t.elapsed() > Duration::from_secs(20)) {
            unsafe {
                let _ = KillTimer(None, self.watch);
            }
            self.watch = 0;
        }
    }

    /// The character this key types in the program's own layout.
    fn letter(&self, vk: VIRTUAL_KEY, scan: u32) -> Option<char> {
        unsafe {
            let hkl = GetKeyboardLayout(focus().1);
            if !matches!(primary(hkl), 0x19 | 0x09) {
                return None;
            }
            let mut state = [0u8; 256];
            if is_down(VK_SHIFT) {
                state[VK_SHIFT.0 as usize] = 0x80;
            }
            state[VK_CAPITAL.0 as usize] = (GetKeyState(VK_CAPITAL.0 as i32) & 1) as u8;
            let mut buf = [0u16; 8];
            // Flag 4: do not disturb the keyboard state of the program.
            let n = ToUnicodeEx(vk.0 as u32, scan, &state, &mut buf, 4, Some(hkl));
            if n != 1 {
                return None;
            }
            char::from_u32(buf[0] as u32).filter(|c| !c.is_control())
        }
    }

    /// The second space in a row, or one after the space we put ourselves. True when it is dealt
    /// with and must not reach the program.
    fn extra_space(&mut self, ours: bool, swallowed: bool) -> bool {
        let s = shared();
        let spaces = read(&s.settings).spaces;
        if self.is_late() || !self.t.second_space() || swallowed || !s.gate.open() || self.address() || self.command() || !ours && spaces == Spaces::Keep {
            return false;
        }
        let word = self.t.text().trim_end().ends_with(|c: char| c.is_alphanumeric() || matches!(c, '»' | '"'));
        if spaces == Spaces::Stop && word && !ours {
            self.t.backspace();
            self.t.push('.');
            self.t.push(' ');
            self.t.mark_judged();
            if !send(1, ". ", None) {
                self.lose(false);
                return false;
            }
            self.typed();
        } else {
            self.swallowed = true;
        }
        true
    }

    fn character(&mut self, c: char, auto_space: bool) -> bool {
        let s = shared();
        if self.t.split().1.is_empty() {
            // Erased to the end and past it: in a chat the field is empty now, and only it can say
            // so. This is no time to save a question.
            if self.t.lost() {
                self.last_check = None;
            }
            self.check_field();
        }
        // `слово ,` -> `слово,`. Other signs may begin a smiley or a file name.
        let loose = matches!(c, ',' | '!' | '?')
            && self.t.second_space()
            && self.t.text().trim_end().ends_with(engine::token::is_ru)
            && read(&s.settings).spaces != Spaces::Keep
            && s.gate.open()
            && !self.address()
            && !self.command();
        if !self.is_late() && (loose || auto_space && matches!(c, '.' | ',' | '!' | '?' | ':' | ';' | ')')) && self.t.text().ends_with(' ') {
            self.t.backspace();
            self.t.push(c);
            self.t.mark_judged();
            if !send(1, &c.to_string(), None) {
                self.lose(false);
                return false;
            }
            self.typed();
            return true;
        }
        let mut fixed = false;
        // In the English layout `,` or `;` may be a Russian letter: wait for the space.
        let ends = matches!(c, '.' | ',' | '!' | '?' | ':' | ';' | ')' | '"' | '»' | '…');
        let ru = self.t.split().1.chars().any(engine::token::is_ru);
        // A dot in an address bar may belong to an address.
        if ends && !self.address() && (ru || !keys::letter_in_ru(c)) {
            fixed = self.finish(Sep::Sign(c));
        }
        if !fixed {
            self.t.push(c);
        }
        if lock(&s.live).watching {
            let mut l = lock(&s.live);
            l.ru = engine::token::is_ru(c);
            l.pressed = Some((c.to_lowercase().next().unwrap_or(c) as u32, Instant::now()));
        }
        self.typed();
        fixed
    }

    /// Judge the finished chunk. True when it was replaced, with the separator already typed.
    fn finish(&mut self, sep: Sep) -> bool {
        let s = shared();
        self.late = None;
        if s.gate.is_secret() {
            self.clean = false;
            return false;
        }
        self.hear_in_time();
        // A word whose field has just changed waits until the new one shows it.
        if !s.gate.open() || !self.t.ready() || self.moved.is_some() || self.command() {
            if cfg!(debug_assertions) {
                eprintln!("skipped: open {} ready {}", s.gate.open(), self.t.ready());
            }
            return false;
        }
        let (before, chunk) = self.t.split();
        let (mut options, eco, confirm) = {
            let settings = read(&s.settings);
            (settings.options.clone(), settings.eco, settings.confirm_fixes)
        };
        if confirm && (!matches!(sep, Sep::Space) || self.address()) {
            return false;
        }
        if self.address() {
            options.capitals = false;
        }
        let f = Field { before, from_start: self.t.from_start(), troll: false };
        let start = Instant::now();
        // Live edits use only the shipped model and the person's own lists. Old corrections or a
        // locally trained suggestion layer cannot force a replacement.
        let me = engine::Personal::default();
        let last = self.t.previous();
        if training() {
            // The exercise asks for plain words in no order.
            (options.capitals, options.commas, options.grammar, options.doubles) = (false, false, false, false);
            (options.names, options.second_look, options.english_grammar) = (false, false, false);
        }
        // A refused article is remembered as the pair it was: `a apple`.
        let own = self.kept.contains(&bare(chunk))
            || last.is_some_and(|l| self.kept.contains(&bare(&format!("{} {chunk}", l.shown))));
        let fix = if own {
            None
        } else if eco {
            // A background suggestion may be using the model: give it a moment, then leave this
            // word and separator alone.
            let free = loop {
                match s.engine.try_lock() {
                    Ok(e) => break Some(e),
                    Err(_) if start.elapsed() > Duration::from_millis(50) || self.is_late() || unsafe { windows::Win32::System::SystemInformation::GetTickCount() }.wrapping_sub(self.pressed) >= patience() / 2 => break None,
                    Err(_) => std::thread::sleep(Duration::from_millis(1)),
                }
            };
            free.and_then(|mut e| e.finish_word(&f, last, chunk, &me, &options))
        } else {
            lock(&s.engine).finish_word(&f, last, chunk, &me, &options)
        };
        // The person has just erased this very word of ours, or is writing their own one again.
        // A capital alone is no word to leave alone for good: `я` must get it next time too.
        if self.t.rewriting().is_some_and(|(typed, shown)| !only_capitals(typed, shown) && chunk == typed) {
            keep(&mut self.kept, bare(chunk));
        }
        let fix = fix.filter(|x| {
            x.layout.is_some() || self.t.rewriting().is_none_or(|(typed, shown)| x.text != shown && chunk != typed)
        });
        if cfg!(debug_assertions) {
            eprintln!("decided in {:.1} ms", start.elapsed().as_secs_f32() * 1000.0);
        }
        // A shortcut of the person's own that should wait for Tab.
        let tab = fix.as_ref().is_some_and(|x| {
            x.kind == engine::Kind::Short && {
                let typed = bare(chunk);
                read(&s.settings).lists.tab_only.iter().any(|w| bare(w) == typed)
            }
        });
        // In the typing test the word as typed is kept for learning; see `window::FIXED`.
        let was = training().then(|| bare(chunk));
        self.t.mark_judged();
        if !training() {
            lock(&s.stats).today().words += 1;
        }
        if cfg!(debug_assertions)
            && let Some(ms) = std::env::var("AXELKEYS_SLOW").ok().and_then(|v| v.parse().ok())
        {
            std::thread::sleep(Duration::from_millis(ms));
        }
        let fix = if confirm || tab {
            self.review = fix.filter(|_| matches!(sep, Sep::Space) && !self.address());
            None
        } else if self.is_late() {
            // A comma or Enter has done its work already; only a space can be stepped over.
            self.late = fix.filter(|_| matches!(sep, Sep::Space) && !self.address()).map(|f| (0, f));
            None
        } else {
            fix
        };
        let Some(fix) = fix else {
            self.t.finished(false);
            self.t.changes();
            return false;
        };
        let edit = self.t.replace(fix.back, &fix.text);
        if let Some(applied) = &mut self.t.last {
            applied.restore_layout = fix.layout.map(|l| if l == Lang::Ru { Lang::En } else { Lang::Ru });
        }
        self.t.finished(true);
        self.t.changes();
        let (tail, after) = match sep {
            Sep::Space => (Some(VK_SPACE), 1),
            Sep::Enter => (Some(VK_RETURN), 0),
            Sep::Sign(_) => (None, 1),
        };
        let mut insert = edit.insert.clone();
        if let Sep::Sign(c) = sep {
            insert.push(c);
        }
        if !self.send(edit.delete, &insert, tail) {
            // Nothing or only part of it arrived: no effect, and what we remember is not what is there.
            self.lose(true);
            return false;
        }
        match sep {
            Sep::Space => self.t.push_separator(' '),
            Sep::Sign(c) => self.t.push_separator(c),
            Sep::Enter => {}
        }
        if let Some(was) = was {
            let mut log = lock(&crate::window::FIXED);
            if log.len() < 500 {
                log.push((was, bare(&fix.text)));
            }
        }
        if let Some(l) = fix.layout {
            switch_layout(l);
        }
        if !training() {
            let mut st = lock(&s.stats);
            let d = st.today();
            d.fixed += 1;
            // Retyping by hand: delete back to the mistake and type the rest again.
            d.saved += (edit.delete + edit.insert.chars().count()) as u32;
            drop(st);
            crate::signal::fixed(fix.kind);
        }
        // A message that is sent takes its word away before anything could shine on it.
        if !matches!(sep, Sep::Enter) {
            s.overlay.send(Show::Fixed { now: fix.text, after });
        } else if read(&s.settings).sound {
            crate::sound::play();
        }
        if matches!(sep, Sep::Enter) {
            self.t.last = None;
        }
        true
    }

    /// The person's own word instead of the last correction, or our word again after that.
    fn toggle(&mut self) -> bool {
        let s = shared();
        // Not while a field the focus has jumped to has yet to show the word.
        if !s.gate.open() || self.moved.is_some() {
            return false;
        }
        let Some((a, edit)) = self.t.toggle() else { return false };
        if !self.send(edit.delete, &edit.insert, None) {
            self.lose(true);
            return false;
        }
        // A layout fix also switched the layout; go with it.
        if let Some(layout) = a.restore_layout {
            switch_layout(layout);
        }
        let back = !a.taken_back;
        if back {
            // A refused capital counts for this one place only.
            if !only_capitals(&a.was, &a.now) {
                keep(&mut self.kept, bare(&a.was));
            }
        } else {
            let own = bare(&a.now);
            self.kept.retain(|w| *w != own);
        }
        if !training() {
            let mut st = lock(&s.stats);
            let d = st.today();
            if back {
                d.undone += 1;
                d.fixed = d.fixed.saturating_sub(1);
                d.saved = d.saved.saturating_sub(a.saved);
            } else {
                d.undone = d.undone.saturating_sub(1);
                d.fixed += 1;
                d.saved += a.saved;
            }
        }
        self.hide();
        let after = self.t.since_last().chars().count();
        s.overlay.send(if back { Show::Undone } else { Show::Fixed { now: a.was, after } });
        true
    }

    /// Take the suggestion on screen, if it still belongs to this text.
    fn accept(&mut self) -> bool {
        let s = shared();
        let Some(g) = lock(&s.suggestion).take() else { return false };
        if self.is_late() || self.moved.is_some() || !g.shown || g.version != self.t.version || !s.gate.open() || self.address() {
            s.overlay.send(Show::Hide);
            return false;
        }
        if let Some(fix) = g.correction {
            s.overlay.send(Show::Hide);
            return (read(&s.settings).confirm_fixes || fix.kind == engine::Kind::Short) && self.change(&fix);
        }
        let text = format!("{} ", g.rest);
        if !send(0, &text, None) {
            s.overlay.send(Show::Hide);
            self.lose(false);
            return false;
        }
        self.t.insert(&text);
        self.auto_space = true;
        {
            let mut st = lock(&s.stats);
            let d = st.today();
            d.completed += 1;
            d.saved += text.chars().count() as u32 - 1;
        }
        s.overlay.send(Show::Hide);
        self.typed();
        true
    }

    /// Correct a word whose space is on the screen already.
    fn change(&mut self, fix: &engine::Fix) -> bool {
        let s = shared();
        if !s.gate.open() {
            return false;
        }
        let Some(edit) = self.t.confirm(fix) else { return false };
        if !self.send(edit.delete, &edit.insert, None) {
            self.lose(true);
            return false;
        }
        if let Some(layout) = fix.layout {
            switch_layout(layout);
        }
        if !training() {
            let mut stats = lock(&s.stats);
            let d = stats.today();
            d.fixed += 1;
            d.saved += self.t.last.as_ref().map_or(0, |a| a.saved);
            drop(stats);
            crate::signal::fixed(fix.kind);
        }
        s.overlay.send(Show::Fixed { now: fix.text.clone(), after: 1 });
        self.typed();
        true
    }

    /// The text changed: the old suggestion is stale, ask for a new one.
    fn typed(&mut self) {
        let s = shared();
        self.hide();
        if !s.gate.open() || self.t.inside() || self.command() {
            return;
        }
        let (before, chunk) = self.t.split();
        if before.is_empty() && chunk.is_empty() || !self.t.ready() && !chunk.is_empty() {
            return;
        }
        let address = self.address();
        if address {
            s.ask(Ask::Tail(self.t.version));
        }
        // The address bar has its own endings and its own use for Tab.
        let suggest = read(&s.settings).suggest && !address;
        if suggest || lock(&s.live).watching {
            s.requested.store(self.t.version, SeqCst);
            let _ = s.worker.send(Job::Typed {
                before: before.to_string(),
                chunk: chunk.to_string(),
                from_start: self.t.from_start(),
                version: self.t.version,
            });
        }
    }

    fn address(&self) -> bool {
        shared().gate.address.load(SeqCst)
    }

    fn send(&self, delete: usize, text: &str, last: Option<VIRTUAL_KEY>) -> bool {
        // An ending added by the browser is selected, and the first Backspace would only remove
        // that. Any character replaces it; then one more Backspace is needed in every case.
        // Other fields that finish the word themselves (a table cell, a search box) do the same to the
        // first word of a message, which is deleted whole: `nice` became `nNice` there.
        // A game finishes no words, and may not know the sign.
        let game = shared().gate.game.load(SeqCst);
        if own_ending(delete, self.address(), self.t.replaced_at_start(), game) {
            send(0, "¤", None) && send(delete + 1, text, last)
        } else {
            send(delete, text, last)
        }
    }

    fn hide(&self) {
        shared().requested.store(0, SeqCst);
        if lock(&shared().suggestion).take().is_some() {
            shared().overlay.send(Show::Hide);
        }
    }

    /// Ask whether this field is a password box. Until the answer comes the gate stays shut.
    fn check_field(&mut self) {
        let now = Instant::now();
        if self.last_check.is_some_and(|t| now - t < Duration::from_millis(700)) {
            return;
        }
        self.last_check = Some(now);
        self.ask();
    }

    /// The first question to a program may take it a while, so it is also asked when the field gets
    /// the focus, before anyone types.
    fn ask(&mut self) -> Option<u32> {
        let s = shared();
        // Nothing is asked of a program where the hook is only for the layout key.
        if !s.gate.hook.load(Relaxed) || !s.gate.app.load(Relaxed) && s.gate.mute.load(Relaxed) {
            return None;
        }
        let n = s.gate.ask(!self.asked);
        let before = s.gate.app.load(Relaxed) && self.t.await_field();
        // Once letters are in, an answer to an earlier question still counts: a slow program would
        // never get one through otherwise.
        if before && (self.since == u32::MAX || self.t.text().is_empty()) {
            self.since = n;
        }
        s.ask(Ask::Field(n, before));
        self.asked = true;
        Some(n)
    }

    /// Nothing here is secret, and the person allows learning. Addresses and searches are not
    /// their way of writing.
    fn may_learn(&self) -> bool {
        shared().gate.certain() && self.plain()
    }

    fn plain(&self) -> bool {
        let s = shared();
        self.clean
            && !s.gate.game.load(SeqCst)
            && !self.address()
            && s.gate.open()
            && !crate::window::FOCUSED.load(Relaxed)
            && read(&s.settings).training_allowed()
    }

    /// Hand finished text to learning, but only text from ordinary fields.
    fn learn(&mut self) {
        let s = shared();
        self.t.lessons(); // Settle the cursor; discard the old edit-history events.
        let new = self.t.since(self.learned).trim();
        if self.may_learn() && new.chars().filter(|c| c.is_alphabetic()).count() > 2 {
            let _ = s.worker.send(Job::Learn(new.to_string()));
        }
        self.learned = self.t.end();
        self.clean = true;
    }

    /// A password field, including a password revealed by its "eye" button. Discard the
    /// previous edit and any pending context without sending a learning job.
    fn discard_private(&mut self) {
        self.t.lose(false);
        self.learned = 0;
        self.since = u32::MAX;
        self.moved = None;
        self.wipe();
        self.held.clear();
        self.down = Pressed::default();
        self.auto_space = false;
        self.swallowed = false;
        self.tap_at = None;
        self.shift_at = None;
        let mut live = lock(&shared().live);
        live.pressed = None;
        live.next.clear();
        live.tick += 1;
        drop(live);
        self.hide();
        shared().overlay.send(Show::Gone);
    }

    /// Copies of the person's text held besides the tracker: dropped at a password field and when
    /// the keyboard is let go.
    fn wipe(&mut self) {
        self.late = None;
        self.review = None;
        self.caps_was = None;
        *lock(&BEFORE) = None;
        *lock(&SELECTION) = None;
    }

    /// Everything typed that is still remembered, the words put back included. Nothing is learned
    /// from it.
    fn forget_text(&mut self) {
        self.wipe();
        self.t.lose(false);
        self.kept.clear();
        self.learned = 0;
        self.since = u32::MAX;
        self.moved = None;
        self.asked = false;
        self.last_check = None;
        self.catch_up = false;
    }

    fn lose(&mut self, word_start: bool) {
        self.down = Pressed::default();
        self.late = None;
        self.review = None;
        self.catch_up = false;
        self.learn();
        self.t.lose(word_start);
        self.learned = 0;
        self.last_check = None;
        self.asked = false;
        self.moved = None;
        self.since = u32::MAX;
        // An answer about the field left behind is of no use any more.
        *lock(&BEFORE) = None;
        self.hide();
    }
}

thread_local! {
    /// The wheel was turned while the layout key was held; the hook that watches it, and the timer
    /// that takes the hook out again.
    static WHEEL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static MOUSE: std::cell::Cell<(isize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

unsafe extern "system" fn on_mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && matches!(w.0 as u32, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) {
        WHEEL.set(true);
    }
    unsafe { CallNextHookEx(None, code, w, l) }
}

/// Watch the wheel only while the layout key is held alone, and never longer than a tap lasts:
/// Ctrl with the wheel zooms.
fn watch_wheel(on: bool) {
    let (hook, timer) = MOUSE.take();
    unsafe {
        if timer != 0 {
            let _ = KillTimer(None, timer);
        }
        if hook != 0 {
            let _ = UnhookWindowsHookEx(HHOOK(hook as *mut _));
        }
        if on {
            WHEEL.set(false);
            let hook = SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), None, 0).map_or(0, |h| h.0 as isize);
            MOUSE.set((hook, SetTimer(None, 0, 400, None)));
        }
    }
}

/// The modifier keys that are down, in the numbers of `hotkey`.
fn mods_down() -> u8 {
    use crate::hotkey::{ALT, CTRL, SHIFT, WIN};
    let held = [(ALT, is_down(VK_MENU)), (CTRL, is_down(VK_CONTROL)), (SHIFT, is_down(VK_SHIFT)), (WIN, is_down(VK_LWIN) || is_down(VK_RWIN))];
    held.iter().filter(|h| h.1).map(|h| h.0).sum()
}

/// A mouse button is down, or was since it was last asked.
fn buttons() -> bool {
    let hit = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0 as i32) != 0 };
    // Not `||`: every call clears its own flag.
    hit(VK_LBUTTON) | hit(VK_RBUTTON) | hit(VK_MBUTTON)
}

/// A short press of one key alone.
#[derive(Default)]
struct Tap {
    down: bool,
    /// When it went down alone; forgotten at any other key.
    since: Option<u32>,
}

impl Tap {
    /// `ours`: this event is of the key that switches. `alone`: nothing else is held, asked when
    /// it goes down. True when the key has just come up after a short press alone.
    fn key(&mut self, ours: bool, down: bool, time: u32, alone: impl FnOnce() -> bool) -> bool {
        if !ours {
            if down {
                self.since = None;
            }
            false
        } else if down {
            // Held, it repeats: only the first press counts.
            if !std::mem::replace(&mut self.down, true) {
                self.since = alone().then_some(time);
            }
            false
        } else {
            self.down = false;
            self.since.take().is_some_and(|t| time.wrapping_sub(t) < 300)
        }
    }
}

/// All capitals, or back. A word written with Caps Lock on by mistake (`пРИВЕТ`) gets its own
/// shape back. `was`: what was changed last, so that pressing again restores it exactly.
fn recase(text: &str, was: Option<&(String, String)>) -> String {
    if let Some((from, into)) = was
        && into == text
    {
        return from.clone();
    }
    let mut letters = text.chars().filter(|c| c.is_alphabetic());
    let first = letters.next();
    let (mut more, mut upper) = (false, true);
    for c in letters {
        (more, upper) = (true, upper && c.is_uppercase());
    }
    match first {
        Some(f) if f.is_lowercase() && more && upper => {
            let flip = |c: char| {
                if c.is_lowercase() { c.to_uppercase().collect::<String>() } else { c.to_lowercase().collect() }
            };
            text.chars().map(flip).collect()
        }
        Some(f) if f.is_uppercase() && upper => text.to_lowercase(),
        _ => text.to_uppercase(),
    }
}

/// The typing test is on and its window is in front. A test left open behind another program must
/// not change how words are corrected there.
fn training() -> bool {
    TRAINING.load(Relaxed) && crate::window::FOCUSED.load(Relaxed)
}

/// A word without its signs and capitals.
fn bare(chunk: &str) -> String {
    engine::token::fold(chunk.trim_matches(|c: char| !c.is_alphanumeric()))
}

fn keep(kept: &mut Vec<String>, word: String) {
    if !word.is_empty() && !kept.contains(&word) {
        if kept.len() >= 200 {
            kept.remove(0);
        }
        kept.push(word);
    }
}

#[derive(Clone, Copy)]
enum Sep {
    Space,
    Enter,
    Sign(char),
}

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    let mut flags = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    if matches!(vk, VK_RSHIFT | VK_RCONTROL | VK_RMENU | VK_LWIN | VK_RWIN) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
    raw(vk, scan, flags)
}
fn raw(vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: OURS } },
    }
}

const MODIFIERS: [VIRTUAL_KEY; 8] =
    [VK_LSHIFT, VK_RSHIFT, VK_LCONTROL, VK_RCONTROL, VK_LMENU, VK_RMENU, VK_LWIN, VK_RWIN];

/// The modifiers the person holds, a bit for each of `MODIFIERS`, whatever our own keys do.
static PHYSICAL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// A key whose release is being handled right now; Windows still reports it as down.
static RELEASING: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Whether the field may have added an ending of its own that the first Backspace would take.
fn own_ending(delete: usize, address: bool, at_start: bool, game: bool) -> bool {
    delete > 0 && !game && (address || at_start)
}

/// The key events of one edit, in the groups a game gets them one by one: a press, a release, a
/// whole character.
fn steps(delete: usize, text: &str, last: Option<VIRTUAL_KEY>, shifts: &[VIRTUAL_KEY]) -> Vec<Vec<INPUT>> {
    let mut v: Vec<Vec<INPUT>> = shifts.iter().map(|&k| vec![key(k, true)]).collect();
    for _ in 0..delete {
        v.push(vec![key(VK_BACK, false)]);
        v.push(vec![key(VK_BACK, true)]);
    }
    for c in text.chars() {
        let unit = |&u: &u16| [raw(VIRTUAL_KEY(0), u, KEYEVENTF_UNICODE), raw(VIRTUAL_KEY(0), u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)];
        v.push(c.encode_utf16(&mut [0; 2]).iter().flat_map(unit).collect());
    }
    v.extend(shifts.iter().map(|&k| vec![key(k, false)]));
    if let Some(k) = last {
        v.push(vec![key(k, false)]);
        v.push(vec![key(k, true)]);
    }
    v
}

/// False when Windows took fewer keys than were sent.
fn put(v: &[INPUT]) -> bool {
    v.is_empty() || unsafe { SendInput(v, size_of::<INPUT>() as i32) as usize == v.len() }
}

/// Delete, type, then press a closing key: as one uninterrupted batch, or in a game one by one.
/// False when Windows took fewer keys than were sent: a window of an administrator, or input
/// blocked.
fn send(delete: usize, text: &str, last: Option<VIRTUAL_KEY>) -> bool {
    // Shift held for `!` or `?`, or the keys of a combination, would change what Backspace does.
    let going = RELEASING.load(Relaxed);
    let shifts: Vec<_> = MODIFIERS.into_iter().filter(|&k| is_down(k) && k.0 as u32 != going).collect();
    let mut v = steps(delete, text, last, &shifts);
    if shared().gate.game.load(SeqCst) {
        if pace(v.clone()) {
            return true;
        }
    } else {
        mask(&mut v, &shifts);
    }
    let before = PHYSICAL.load(Relaxed);
    let sent = put(&v.concat());
    // Let go while we were sending: we have just pressed it again, and nobody would release it.
    let gone = before & !PHYSICAL.load(Relaxed);
    for (i, &k) in MODIFIERS.iter().enumerate() {
        if gone & (1 << i) != 0 && shifts.contains(&k) {
            put(&[key(k, true)]);
        }
    }
    sent
}

/// Alt or Win going up with nothing in between opens a menu or Start, Ctrl with Shift changes the
/// language: a key that means nothing goes first, and again after they are pressed back.
fn mask(v: &mut Vec<Vec<INPUT>>, shifts: &[VIRTUAL_KEY]) {
    if shifts.iter().all(|&k| matches!(k, VK_LSHIFT | VK_RSHIFT)) {
        return;
    }
    let none = |up| raw(VIRTUAL_KEY(0xE8), 0, up);
    let tap = vec![none(KEYBD_EVENT_FLAGS(0)), none(KEYEVENTF_KEYUP)];
    v.insert(0, tap.clone());
    v.push(tap);
}

fn switch_layout(l: Lang) {
    unsafe {
        let mut list = [HKL::default(); 16];
        let n = GetKeyboardLayoutList(Some(&mut list)) as usize;
        let want = if l == Lang::Ru { 0x19 } else { 0x09 };
        if let Some(h) = list[..n.min(16)].iter().find(|h| primary(**h) == want) {
            let w = GetForegroundWindow();
            let _ = PostMessageW(Some(w), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(h.0 as isize));
        }
    }
}

/// Enter may advance a login form straight into a password or OTP field; clear both so the next
/// check closes the gate until the new field answers.
fn reset_after_return(last_check: &mut Option<Instant>, asked: &mut bool) {
    *last_check = None;
    *asked = false;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_combination_is_hidden_from_what_is_typed() {
        let mut v = steps(1, "а", None, &[VK_LSHIFT]);
        let plain = v.len();
        mask(&mut v, &[VK_LSHIFT]);
        assert_eq!(v.len(), plain, "Shift alone needs no cover");
        mask(&mut v, &[VK_LSHIFT, VK_LMENU]);
        assert_eq!(v.len(), plain + 2);
    }

    #[test]
    fn typed_text_does_not_linger() {
        let mut i = Input::new();
        let fill = |i: &mut Input| {
            "тайна ".chars().for_each(|c| i.t.push(c));
            keep(&mut i.kept, "слово".into());
            i.caps_was = Some(("тайна".into(), "ТАЙНА".into()));
            *lock(&BEFORE) = Some((1, Some(("текст".into(), true))));
            *lock(&SELECTION) = Some((1, Some("выделено".into())));
        };
        let gone = |i: &Input| i.caps_was.is_none() && lock(&BEFORE).is_none() && lock(&SELECTION).is_none();
        // A password field, or the help switched off: the words put back stay the person's choice.
        fill(&mut i);
        i.wipe();
        assert!(gone(&i) && i.kept.len() == 1);
        fill(&mut i);
        i.forget_text();
        assert!(gone(&i) && i.kept.is_empty() && i.t.text().is_empty());
    }

    #[test]
    fn capitals_go_and_come_back() {
        let one = |t: &str| recase(t, None);
        assert_eq!(one("привет"), "ПРИВЕТ");
        assert_eq!(one("ПРИВЕТ"), "привет");
        assert_eq!(one("пРИВЕТ"), "Привет");
        assert_eq!(one("Привет, как дела"), "ПРИВЕТ, КАК ДЕЛА");
        assert_eq!(one("я"), "Я");
        assert_eq!(one("Я"), "я");
        assert_eq!(one("42 !"), "42 !");
        // Pressed again, exactly what stood there.
        let was = ("Привет Мир".to_string(), "ПРИВЕТ МИР".to_string());
        assert_eq!(recase("ПРИВЕТ МИР", Some(&was)), "Привет Мир");
        assert_eq!(recase("СЛОВО", Some(&was)), "слово");
        let mut t = Tracker::new();
        t.emptied();
        "скажи привет ".chars().for_each(|c| t.push(c));
        let edit = t.recase_last(|w| recase(w, None)).unwrap();
        assert_eq!((edit.delete, edit.insert.as_str()), (7, "ПРИВЕТ "));
        assert_eq!(t.text(), "скажи ПРИВЕТ ");
        assert!(!t.ready());
        assert!(Tracker::new().recase_last(|w| w.to_uppercase()).is_none());
    }

    #[test]
    fn only_a_short_press_alone_switches_the_layout() {
        let mut t = Tap::default();
        assert!(!t.key(true, true, 1000, || true));
        // It repeats while held.
        assert!(!t.key(true, true, 1100, || false));
        assert!(t.key(true, false, 1200, || true));
        // Held long, or with another key, or pressed into a chord: nothing.
        t.key(true, true, 2000, || true);
        assert!(!t.key(true, false, 2400, || true));
        t.key(true, true, 3000, || true);
        t.key(false, true, 3050, || true);
        assert!(!t.key(true, false, 3100, || true));
        t.key(true, true, 4000, || false);
        assert!(!t.key(true, false, 4050, || true));
        // The release of another key does not spoil it.
        t.key(true, true, 5000, || true);
        t.key(false, false, 5010, || true);
        assert!(t.key(true, false, 5100, || true));
    }

    #[test]
    fn the_chat_of_a_game_opens_and_closes() {
        let key = |chat, vk, held| game_key(chat, vk, 0, held, false);
        // Playing: movement is no text.
        for vk in [VK_W, VK_A, VK_S, VK_D, VK_SPACE, VK_E, VK_ESCAPE, VK_1] {
            assert_eq!(key(false, vk, false), GameKey::Play, "{vk:?}");
        }
        for vk in [VK_RETURN, VK_T, VK_Y, VK_U] {
            assert_eq!(key(false, vk, false), GameKey::Open(false), "{vk:?}");
            assert_eq!(key(false, vk, true), GameKey::Play, "a held key opens nothing");
        }
        // `/` by its place, in the Russian layout too; Alt+Enter is no chat.
        assert_eq!(game_key(false, VK_OEM_2, 0x35, false, false), GameKey::Open(true));
        assert_eq!(game_key(false, VK_DIVIDE, 0x35, false, false), GameKey::Play);
        assert_eq!(game_key(false, VK_RETURN, 0x1c, false, true), GameKey::Play);
        // Open: all of it is text, T too, and Enter goes the usual way, which closes the chat.
        for vk in [VK_W, VK_T, VK_SPACE, VK_RETURN] {
            assert_eq!(key(true, vk, false), GameKey::Text, "{vk:?}");
        }
        assert_eq!(key(true, VK_ESCAPE, false), GameKey::Close);
        assert_eq!(key(true, VK_W, true), GameKey::Walk);
        assert_eq!(key(true, VK_F, true), GameKey::Held);
        assert_eq!(key(true, VK_BACK, true), GameKey::Text);
    }

    fn what(v: &[INPUT]) -> (u16, u16, bool) {
        let ki = unsafe { v[0].Anonymous.ki };
        (ki.wVk.0, if ki.wVk.0 == 0 { ki.wScan } else { 0 }, ki.dwFlags.contains(KEYEVENTF_KEYUP))
    }

    #[test]
    fn a_game_gets_keys_one_by_one_and_the_persons_keys_wait() {
        let v = steps(2, "да😀", Some(VK_SPACE), &[VK_LSHIFT]);
        // Shift up, two Backspaces of two, three characters, Shift down, space of two.
        assert_eq!(v.len(), 1 + 4 + 3 + 1 + 2);
        assert_eq!((v[5].len(), v[7].len()), (2, 4));
        let typed = |down| Key { vk: VK_F.0 as u32, down, ..Default::default() };
        let mut p = Pace::default();
        assert!(!p.wait(typed(true)), "no line while nothing is sent");
        p.timer = 1;
        p.add(steps(1, "а", None, &[]));
        assert!(p.wait(typed(true)) && p.wait(typed(false)));
        // More of ours, as for a space that waited in line, goes before what waits behind it.
        p.add(steps(0, "б", None, &[]));
        let order: String = p.steps.iter().map(|s| if matches!(s, Step::Ours(_)) { 'o' } else { 't' }).collect();
        assert_eq!(order, "oooott");
        // Given up after the press of Backspace: its release still goes, nothing else of ours.
        p.steps.pop_front();
        let stuck = p.abort().unwrap();
        assert_eq!(what(&stuck), (VK_BACK.0, 0, true));
        assert!(p.steps.iter().all(|s| matches!(s, Step::Theirs(_))));
        assert!(p.abort().is_none());
        p.timer = 0;
        assert_eq!(p.finish(), [typed(true), typed(false)]);
    }

    #[test]
    fn a_dead_hook_is_noticed() {
        let mut h = Health::default();
        // All input was heard, or it is old: no made-up keys.
        assert_eq!(h.check(10_000, 9_900, 9_900, false, true), Pulse::Quiet);
        assert_eq!(h.check(10_000, 5_000, 1_000, false, true), Pulse::Quiet);
        assert_eq!(h.check(10_000, 9_900, 1_000, false, false), Pulse::Quiet);
        // Unheard input: ping. It comes back: alive, and no new ping for a while.
        assert_eq!(h.check(10_000, 9_900, 1_000, false, true), Pulse::Ping);
        assert_eq!(h.check(11_000, 10_900, 10_000, true, true), Pulse::Quiet);
        assert_eq!(h.check(12_000, 11_900, 10_000, false, true), Pulse::Quiet);
        assert_eq!(h.check(13_000, 12_900, 10_000, false, true), Pulse::Ping);
        assert_eq!(h.check(14_000, 13_900, 10_000, false, true), Pulse::Dead);
        // The clock of Windows runs over.
        assert_eq!(Health::default().check(100, 50, u32::MAX - 5_000, false, true), Pulse::Ping);
    }

    /// `nice` became `nNice` where the field had finished the first word by itself.
    #[test]
    fn a_word_at_the_start_is_typed_over_the_fields_own_ending() {
        let mut t = Tracker::new();
        t.lose(true);
        t.emptied();
        "nice".chars().for_each(|c| t.push(c));
        let e = t.replace(0, "Nice");
        assert!(own_ending(e.delete, false, t.replaced_at_start(), false));
        // Nothing to erase, a word in the middle, or a game: typed as it is.
        assert!(!own_ending(0, true, true, false) && !own_ending(4, false, false, false) && !own_ending(4, false, true, true));
    }

    #[test]
    fn return_forces_a_fresh_closed_field_check() {
        let gate = Gate::default();
        gate.hook.store(true, SeqCst);
        gate.app.store(true, SeqCst);
        let mut last_check = Some(Instant::now());
        let mut asked = false;

        let n1 = gate.ask(!asked);
        asked = true;
        assert!(gate.answer(n1, true, false) && gate.open());

        reset_after_return(&mut last_check, &mut asked);
        assert!(last_check.is_none() && !asked);

        let n2 = gate.ask(!asked);
        assert!(n2 > n1 && !gate.open() && !gate.certain());
    }
}
