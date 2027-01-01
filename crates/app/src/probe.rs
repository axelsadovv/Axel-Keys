//! Looks at the program in front: may we work in it, is the field a password box, and where is the
//! text cursor. Runs apart from the keyboard, because other programs may answer slowly.
use crate::apps::{self, Class};
use crate::input;
use crate::shared::*;
use crate::store::{GameMode, LayoutKey, Settings};
use std::sync::atomic::{AtomicIsize, AtomicU32, AtomicUsize, Ordering::*};
use std::sync::mpsc::Receiver;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PWSTR};

/// Path of the program that owns a window. Store apps are looked up behind their frame.
pub fn program(w: HWND) -> String {
    unsafe {
        let p = path_of(w);
        if apps::name_of(&p) != "applicationframehost" {
            return p;
        }
        let mut found = String::new();
        unsafe extern "system" fn child(w: HWND, out: LPARAM) -> windows::core::BOOL {
            let p = path_of(w);
            if !p.is_empty() && apps::name_of(&p) != "applicationframehost" {
                unsafe { *(out.0 as *mut String) = p };
                return false.into();
            }
            true.into()
        }
        let _ = EnumChildWindows(Some(w), Some(child), LPARAM(&mut found as *mut _ as isize));
        if found.is_empty() { p } else { found }
    }
}

fn path_of(w: HWND) -> String {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(w, Some(&mut pid));
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = [0u16; 600];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(h);
        if ok { String::from_utf16_lossy(&buf[..n as usize]) } else { String::new() }
    }
}

/// The window of the game in front, or 0. A game is never asked about its fields, never read and,
/// unless the person wants it, never photographed or drawn over: all of that costs it frames.
static GAME: AtomicIsize = AtomicIsize::new(0);

/// Is the window in front right now that of a game?
pub fn in_game() -> bool {
    let game = GAME.load(SeqCst);
    game != 0 && unsafe { GetForegroundWindow() }.0 as isize == game
}

/// Windows itself says that a game owns the screen.
fn plays_alone() -> bool {
    unsafe { SHQueryUserNotificationState().is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN) }
}

fn window_class(w: HWND) -> String {
    let mut class = [0u16; 128];
    let n = unsafe { GetClassNameW(w, &mut class) } as usize;
    String::from_utf16_lossy(&class[..n])
}

/// The window covers its screen, taskbar and all.
pub fn covers(w: HWND) -> bool {
    unsafe {
        let mut r = RECT::default();
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetWindowRect(w, &mut r).is_err()
            || !GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), &mut m).as_bool()
        {
            return false;
        }
        let s = m.rcMonitor;
        let covers = r.left <= s.left && r.top <= s.top && r.right >= s.right && r.bottom >= s.bottom;
        covers && GetWindowLongW(w, GWL_STYLE) as u32 & WS_CAPTION.0 != WS_CAPTION.0
    }
}

/// Keep update notifications out of games (including windowed games), presentations and full
/// screen video, even in applications where typing assistance was explicitly enabled.
pub fn may_notify() -> bool {
    unsafe {
        if !SHQueryUserNotificationState().is_ok_and(|s| s == QUNS_ACCEPTS_NOTIFICATIONS) {
            return false;
        }
        let w = GetForegroundWindow();
        if w.is_invalid() {
            return false;
        }
        let class = window_class(w);
        if matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            return true;
        }
        if covers(w) {
            return false;
        }
        let path = program(w);
        !path.is_empty() && apps::classify(&path, apps::plays(&path, &class)) != Class::Game
    }
}

/// How the help works in one program.
#[derive(PartialEq, Debug)]
struct Mode {
    /// Keys are read and words corrected.
    on: bool,
    /// Keys sound.
    sounds: bool,
    /// A game with its chat corrected: keys are text only while the chat is open.
    chat: bool,
    why: Why,
}

/// What the person has chosen comes first, then what is usual for this kind of program. `known`:
/// Windows told the path of the program; `whole`: it covers the screen.
fn mode(set: &Settings, name: &str, class: Class, known: bool, whole: bool) -> Mode {
    let (on, sounds, why) = match class {
        Class::Passwords => (false, false, Why::Passwords),
        // Nothing else of a game is looked at: not its size on the screen, not its fields.
        Class::Game => match set.game_mode(name) {
            GameMode::Off => (false, false, Why::GameOff),
            GameMode::Sound => (false, true, Why::GameSound),
            GameMode::Chat => (true, true, Why::GameChat),
        },
        _ => {
            let choice = set.apps.get(name).copied();
            let usual = apps::on_by_default(class) && (set.full_screen || !whole);
            let on = choice.unwrap_or(usual);
            let why = match choice {
                _ if on => Why::Working,
                Some(_) => Why::Off,
                None if !apps::on_by_default(class) => Why::OffByDefault,
                None => Why::FullScreen,
            };
            // Keys sound everywhere but where the person has switched the program off.
            (on, choice.unwrap_or(true), why)
        }
    };
    // No path means a program with higher rights: Windows hides its keys from us anyway.
    let live = !set.paused && known;
    Mode {
        on: on && live,
        sounds: sounds && set.keys_on && live,
        chat: on && live && class == Class::Game,
        why: if known { why } else { Why::Admin },
    }
}

/// The person has chosen how this game behaves: it stays a game also while it runs in a window.
fn chosen(set: &Settings, name: &str, class: Class) -> Class {
    let game = set.game_modes.contains_key(name) || set.game_sound.iter().any(|n| n == name);
    if game && class == Class::Normal { Class::Game } else { class }
}

/// Whether a process runs with administrator rights; nothing when Windows does not let us ask,
/// which it does not for processes above us.
fn elevated(process: HANDLE) -> Option<bool> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let mut is = TOKEN_ELEVATION::default();
        let (to, size) = (Some(&mut is as *mut _ as *mut _), size_of::<TOKEN_ELEVATION>() as u32);
        let asked = GetTokenInformation(token, TokenElevation, to, size, &mut 0);
        let _ = CloseHandle(token);
        asked.ok().map(|_| is.TokenIsElevated != 0)
    }
}

/// The program of this window has higher rights than we do. Some games are closed to questions
/// for other reasons, so for them silence proves nothing.
fn above_us(w: HWND, class: Class) -> bool {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(w, Some(&mut pid));
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let theirs = elevated(h);
        let _ = CloseHandle(h);
        theirs.unwrap_or(class != Class::Game) && elevated(GetCurrentProcess()) == Some(false)
    }
}

/// The desktop, the taskbar and the menus of Windows: one passes them on the way to our window.
fn shell(window: &str, name: &str) -> bool {
    matches!(
        window,
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
    ) || matches!(name, "shellexperiencehost" | "startmenuexperiencehost")
}

/// Decide for the program in front and switch the keyboard hook on or off.
/// `moved`: another window came to the front, so the text typed so far belongs elsewhere.
pub fn refresh(moved: bool) {
    let s = shared();
    let w = unsafe { GetForegroundWindow() };
    if w.is_invalid() {
        return;
    }
    let path = program(w);
    let name = apps::name_of(&path);
    let whole = covers(w);
    let window = window_class(w);
    let class = apps::classify(&path, plays_alone() || apps::plays_window(&path, &window, whole));
    let set = read(&s.settings);
    let class = chosen(&set, &name, class);
    let mut m = mode(&set, &name, class, !path.is_empty(), whole);
    // The key that switches the layout needs the hook also where the help is off.
    let layout = set.layout_key != LayoutKey::Off && !set.paused && !path.is_empty()
        && !matches!(class, Class::Game | Class::Passwords);
    drop(set);
    if m.why != Why::Passwords && m.why != Why::Admin && above_us(w, class) {
        m.why = Why::Admin;
    }
    if name != "axelkeys" && !shell(&window, &name) {
        *lock(&s.front) = (name.clone(), m.why);
    }
    // While developing: work in one test program only, so nobody's real typing is touched.
    let here = !cfg!(debug_assertions) || std::env::var("AXELKEYS_ONLY").map_or(true, |o| o == name);
    let (on, sounds) = (m.on && here, m.sounds && here);
    if !path.is_empty() && class != Class::Remote && name != "axelkeys" {
        let moved = crate::icons::note(&name, &path);
        let changed = {
            let mut seen = lock(&SEEN);
            (remember(&mut seen, &name, class) || moved).then(|| seen.clone())
        };
        if let Some(seen) = changed {
            crate::store::save_programs(&seen);
        }
    }
    GAME.store(if class == Class::Game { w.0 as isize } else { 0 }, SeqCst);
    let hook = on || sounds || layout && here;
    let (hook_changed, lose) = switch_gate(&s.gate, on, m.chat && here, !sounds, hook, moved);
    if hook_changed {
        // In games and other closed programs the hook is removed altogether: no delay, no trace.
        input::post(if hook { input::MSG_HOOK } else { input::MSG_UNHOOK });
    } else if lose {
        input::post_with(input::MSG_LOSE, input::NEW_WINDOW, 0);
    }
}

/// Close the gate before flipping `app` on a window switch so pending keys cannot inherit the
/// previous window's verdict while `MSG_LOSE(NEW_WINDOW)` is still queued.
fn switch_gate(gate: &crate::shared::Gate, on: bool, chat: bool, mute: bool, hook: bool, moved: bool) -> (bool, bool) {
    // Before the gate opens, so that no key of a game is taken for ordinary text.
    if chat {
        gate.game.store(true, SeqCst);
    }
    let was = gate.app.load(SeqCst);
    if moved || on != was {
        gate.address.store(false, SeqCst);
        gate.ask(true);
    }
    let was = gate.app.swap(on, SeqCst);
    gate.game.store(chat, SeqCst);
    gate.mute.store(mute, SeqCst);
    let hook_changed = gate.hook.swap(hook, SeqCst) != hook;
    (hook_changed, on != was || hook && moved)
}

/// Programs seen, newest first, for the list in settings; kept between starts.
pub static SEEN: std::sync::Mutex<Vec<(String, Class)>> = std::sync::Mutex::new(vec![]);
const REMEMBERED: usize = 40;

/// Put the program at the head of the list. True when the list has something new to keep: a
/// program or its kind. The order alone is not worth writing a file for.
fn remember(v: &mut Vec<(String, Class)>, name: &str, class: Class) -> bool {
    let was = v.iter().position(|n| n.0 == name).map(|i| v.remove(i).1);
    // A game seen in a window now and then is still a game.
    let class = if was == Some(Class::Game) && class == Class::Normal { Class::Game } else { class };
    v.insert(0, (name.to_string(), class));
    if v.len() > REMEMBERED {
        // Games are kept longest: they are the hardest to bring up again.
        let oldest = v.iter().skip(1).rposition(|n| n.1 != Class::Game).map_or(v.len() - 1, |i| i + 1);
        v.remove(oldest);
    }
    was != Some(class)
}

/// Most threads asking fields at once, those held by hung programs included.
const MAX_PROBES: usize = 6;
static LIVE_PROBES: AtomicUsize = AtomicUsize::new(0);
/// The process in front for each question a probe thread is busy with right now.
static ASKING: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

struct LiveProbe;
impl Drop for LiveProbe {
    fn drop(&mut self) {
        LIVE_PROBES.fetch_sub(1, SeqCst);
    }
}

struct Busy(u32);
impl Busy {
    fn on(process: u32) -> Busy {
        lock(&ASKING).push(process);
        Busy(process)
    }
}
impl Drop for Busy {
    fn drop(&mut self) {
        let mut asking = lock(&ASKING);
        if let Some(i) = asking.iter().position(|&p| p == self.0) {
            asking.swap_remove(i);
        }
    }
}

fn front_process() -> u32 {
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process)) };
    process
}

/// Two threads held by one program are enough: the one that hung and the one that tried again.
/// The rest are left for the other programs, so their fields are still checked.
fn holds_enough(asking: &[u32], process: u32) -> bool {
    asking.iter().filter(|&&p| p == process).count() >= 2
}

fn may_revive(live: usize, asking: &[u32], front: u32) -> bool {
    live < MAX_PROBES && !holds_enough(asking, front)
}

/// Start the thread that asks other programs about their fields.
pub fn start() -> std::sync::mpsc::Sender<Ask> {
    let (tx, rx) = std::sync::mpsc::channel();
    LIVE_PROBES.fetch_add(1, SeqCst);
    let guard = LiveProbe;
    let _ = std::thread::Builder::new().name("probe".into()).spawn(move || {
        let _guard = guard;
        run(rx);
    });
    tx
}

/// A program that hangs can hold our question for ever, and without answers nothing is corrected.
/// Called every few seconds: the same question open twice in a row gets a fresh thread.
pub fn revive() {
    static LAST: AtomicU32 = AtomicU32::new(0);
    let s = shared();
    // Only a question someone will answer: with the hook in for the layout key alone, none is asked.
    let asked = s.gate.hook.load(SeqCst) && (s.gate.app.load(SeqCst) || !s.gate.mute.load(SeqCst));
    let open = s.gate.waiting().filter(|_| asked).unwrap_or(0);
    if LAST.swap(open, SeqCst) == open
        && open != 0
        && may_revive(LIVE_PROBES.load(SeqCst), &lock(&ASKING), front_process())
    {
        *lock(&s.probe) = start();
        s.ask(Ask::Field(open, s.gate.app.load(SeqCst)));
        LAST.store(0, SeqCst);
    }
}

fn run(rx: Receiver<Ask>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let uia: Option<IUIAutomation> = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
            .or_else(|_| CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER))
            .ok();
        if let Some(u) = uia.as_ref().and_then(|u| u.cast::<IUIAutomation2>().ok()) {
            let _ = u.SetConnectionTimeout(400);
            let _ = u.SetTransactionTimeout(400);
        }
        while let Ok(first) = rx.recv() {
            // A program that holds two threads already is not asked by a third: the question waits.
            let front = front_process();
            let held = holds_enough(&lock(&ASKING), front);
            if held {
                continue;
            }
            let _busy = Busy::on(front);
            // Only the newest question of each kind matters.
            let (mut field, mut before, mut tail, mut marked) = (None, false, None, None);
            let mut next = Some(first);
            while let Some(a) = next {
                match a {
                    Ask::Field(n, b) => {
                        field = Some(n);
                        before |= b;
                    }
                    Ask::Tail(v) => tail = Some(v),
                    Ask::Selection(n) => marked = Some(n),
                }
                next = rx.try_recv().ok();
            }
            if let Some(q) = marked {
                *lock(&input::SELECTION) = Some((q, selected(uia.as_ref())));
                input::post_with(input::MSG_SELECTION, q as usize, 0);
            }
            let Some(n) = field else {
                // The key is on its way to the browser; give it a moment to answer.
                if tail.is_none() {
                    continue;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
                if let Some(v) = tail
                    && shared().gate.open()
                    && shared().gate.address.load(SeqCst)
                    && no_tail(uia.as_ref())
                {
                    shared().gate.bare.store(v, SeqCst);
                }
                continue;
            };
            let start = std::time::Instant::now();
            let gate = &shared().gate;
            if !gate.current(n) {
                continue;
            }
            // Check and read the very same element. A change of focus between two separate
            // GetFocusedElement calls must never carry a previous field's permission over.
            let quick = classic_box();
            // A game is answered at once: asking it costs frames, and it has nothing to tell. The
            // window is compared here, so an old answer cannot reach the program that came after.
            let playing = in_game();
            let element = if playing || quick == Some(false) || crate::window::FOCUSED.load(Relaxed) {
                None
            } else {
                uia.as_ref().and_then(|u| u.GetFocusedElement().ok())
            };
            let kind = match quick {
                Some(false) => Kind::Secret,
                _ if playing => Kind::Ordinary,
                _ => kind(element.as_ref()),
            };
            let ok = kind != Kind::Secret;
            if !gate.answer(n, ok, kind == Kind::Address) {
                continue;
            }
            input::post_with(input::MSG_KIND, n as usize, (kind == Kind::Address) as isize);
            if cfg!(debug_assertions) {
                eprintln!("field {n}: {kind:?} in {} ms", start.elapsed().as_millis());
            }
            if before {
                let context = if ok && !playing {
                    before_cursor(uia.as_ref(), element, || gate.current(n))
                } else {
                    None
                };
                if gate.current(n) {
                    *lock(&input::BEFORE) = Some((n, context));
                    input::post_with(input::MSG_BEFORE, n as usize, 0);
                }
            }
        }
    }
}

/// Milliseconds to wait before asking a silent field once more. A browser may still be building
/// its picture of the page when the first question comes.
const AGAIN: [u64; 2] = [15, 35];

/// Ask until there is an answer, while the question still matters. An answer that says nothing
/// (no text, but not the beginning either) is asked again too, and kept if nothing better comes.
fn insist(
    pauses: &[u64],
    current: impl Fn() -> bool,
    mut ask: impl FnMut() -> Option<(String, bool)>,
) -> Option<(String, bool)> {
    let tells = |a: &Option<(String, bool)>| a.as_ref().is_some_and(|a| a.1 || !a.0.is_empty());
    let mut best = ask();
    for ms in pauses {
        if tells(&best) || !current() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(*ms));
        if !current() {
            break;
        }
        best = ask().or(best);
    }
    best
}

/// What stands before the cursor, asked of the element that was just checked, and of the focused
/// one anew while it is silent. Every new element is checked for itself before it is read.
fn before_cursor(
    uia: Option<&IUIAutomation>,
    mut element: Option<IUIAutomationElement>,
    current: impl Fn() -> bool,
) -> Option<(String, bool)> {
    let mut first = true;
    insist(&AGAIN, current, || {
        if !std::mem::take(&mut first) {
            element = uia
                .and_then(|u| unsafe { u.GetFocusedElement().ok() })
                .filter(|e| kind(Some(e)) != Kind::Secret);
        }
        element.as_ref().and_then(stands_before)
    })
}

/// Pictures count as spaces, invisible marks as nothing.
fn clean(text: &[u16]) -> String {
    String::from_utf16_lossy(text).replace('\u{fffc}', " ").replace(['\r', '\u{feff}', '\u{200b}'], "")
}

/// Is the text before the cursor all there is? `ahead`: where the returned range starts compared
/// to the field (negative: outside it, in the page around), `moved`: how many characters it went
/// back, `empty`: asked only in doubt, whether the field has nothing before the cursor.
fn whole(ahead: i32, moved: i32, empty: impl FnOnce() -> bool) -> bool {
    if ahead <= 0 {
        return true;
    }
    // Stopped short of what was asked: the text ends there. Not a single step, though, is also what
    // a program that cannot go back says, so the field itself is asked then.
    if moved < 0 { moved > -MOST } else { empty() }
}

const MOST: i32 = 40;

/// The last characters before the cursor, and whether the field begins with them. The focus may
/// jump after the first letter of a word, and the cursor may be put into the middle of one: only
/// the field itself knows. Nothing when it does not tell.
fn stands_before(e: &IUIAutomationElement) -> Option<(String, bool)> {
    if crate::window::FOCUSED.load(Relaxed) || !shared().gate.open() || !readable(e) {
        return None;
    }
    unsafe {
        let described = || {
            let t = e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)?;
            let r = t.GetSelection()?.GetElement(0)?;
            let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
            r.MoveEndpointByRange(end, &r, start)?;
            let cursor = r.Clone()?;
            let moved = r.MoveEndpointByUnit(start, TextUnit_Character, -MOST)?;
            // Browsers let a range run out of the field into the page around it.
            let field = t.DocumentRange()?;
            let ahead = r.CompareEndpoints(start, &field, start)?;
            if ahead < 0 {
                r.MoveEndpointByRange(start, &field, start)?;
            }
            let whole = whole(ahead, moved, || {
                let head = || {
                    let head = field.Clone()?;
                    head.MoveEndpointByRange(end, &cursor, start)?;
                    head.GetText(8)
                };
                head().is_ok_and(|h| clean(&h).is_empty())
            });
            windows::core::Result::Ok((r.GetText(MOST * 2)?, whole))
        };
        // Never fall back to ValuePattern.CurrentValue, which can return an entire document.
        let (text, whole) = described().ok()?;
        Some((clean(&text), whole))
    }
}

/// For a plain Windows text box: is it an ordinary one, not for passwords?
fn classic_box() -> Option<bool> {
    unsafe {
        let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        GetGUIThreadInfo(0, &mut g).ok()?;
        if g.hwndFocus.is_invalid() {
            return None;
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(g.hwndFocus, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..n]).to_lowercase();
        // ES_PASSWORD
        class.contains("edit").then(|| GetWindowLongW(g.hwndFocus, GWL_STYLE) & 0x20 == 0)
    }
}

/// The text marked in the field being written in. Nothing for a password box, a page that is only
/// read (letters are commands there), or a program that does not tell.
fn selected(uia: Option<&IUIAutomation>) -> Option<String> {
    if crate::window::FOCUSED.load(Relaxed) || in_game() {
        return None;
    }
    unsafe {
        let e = uia?.GetFocusedElement().ok()?;
        if !shared().gate.open() || !readable(&e) || kind(Some(&e)) != Kind::Ordinary {
            return None;
        }
        let t = e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).ok()?;
        let r = t.GetSelection().ok()?.GetElement(0).ok()?;
        let edit = e.CurrentControlType().is_ok_and(|t| t == UIA_EditControlTypeId);
        let read_only = r.GetAttributeValue(UIA_IsReadOnlyAttributeId).ok().and_then(|v| bool::try_from(&v).ok());
        if !edit && read_only != Some(false) {
            return None;
        }
        Some(String::from_utf16_lossy(&r.GetText(input::CAPS_MOST as i32 * 2 + 2).ok()?))
    }
}

/// True when nothing is selected, so the browser did not finish the word by itself.
fn no_tail(uia: Option<&IUIAutomation>) -> bool {
    unsafe {
        let Some(e) = uia.and_then(|u| u.GetFocusedElement().ok()) else { return false };
        if !readable(&e) || kind(Some(&e)) != Kind::Address {
            return false;
        }
        let empty = || {
            let t = e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)?;
            let range = t.GetSelection()?.GetElement(0)?;
            range.CompareEndpoints(TextPatternRangeEndpoint_Start, &range, TextPatternRangeEndpoint_End)
        };
        matches!(empty(), Ok(0))
    }
}

/// Do not request any text if the provider cannot establish that this element still has focus
/// and is not a password field. Plain typing assistance does not require reading a document.
fn readable(e: &IUIAutomationElement) -> bool {
    unsafe {
        e.CurrentHasKeyboardFocus().is_ok_and(|f| f.as_bool())
            && e.CurrentIsPassword().is_ok_and(|password| !password.as_bool())
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Ordinary,
    Address,
    Secret,
}

fn kind(element: Option<&IUIAutomationElement>) -> Kind {
    unsafe {
        // In our own window only the practice line is a text field; asking ourselves through the
        // accessibility service would just wait for our own frames.
        if crate::window::FOCUSED.load(Relaxed) {
            return if crate::window::PRACTICE.load(Relaxed) { Kind::Ordinary } else { Kind::Secret };
        }
        // Only a password box is secret. A program on the whole screen with fields of its own
        // making is an ordinary program.
        let Some(e) = element else { return Kind::Ordinary };
        if !e.CurrentIsPassword().is_ok_and(|p| !p.as_bool()) {
            return Kind::Secret;
        }
        let text = |r: windows::core::Result<windows::core::BSTR>| {
            r.map(|s| String::from_utf16_lossy(&s).to_lowercase()).unwrap_or_default()
        };
        let class = text(e.CurrentClassName());
        let (name, auto) = (text(e.CurrentName()), text(e.CurrentAutomationId()));
        if class.contains("omnibox")
            || auto.contains("urlbar-input")
            || [
                "address and search",
                "адресная строка",
                "search or enter address",
                "запрос или адрес",
                "адрес или запрос",
                "поиск или адрес",
                "адрес и поиск",
            ].iter().any(|w| name.contains(w))
        {
            return Kind::Address;
        }
        // A password box switched to "show password" is still a password box.
        let names = format!("{name} {auto}");
        let edit = e.CurrentControlType().is_ok_and(|t| t == UIA_EditControlTypeId);
        if edit && names_secret(&names) { Kind::Secret } else { Kind::Ordinary }
    }
}

/// What a text field for something secret calls itself, in lower case.
fn names_secret(names: &str) -> bool {
    const SIGNS: &[&str] = &[
        "password", "passwd", "passphrase", "passcode", "парол", "pin code", "pin-код", "пин-код", "пин код", "пинкод",
        "cvv", "cvc", "security code", "card number", "card-number", "cardnumber", "cc-number", "номер карты",
        // The words that open a wallet are ordinary words, so only the field can tell.
        "seed phrase", "recovery phrase", "secret phrase", "mnemonic", "private key", "сид-фраз", "сид фраз",
        "seed-фраз", "секретная фраза", "секретную фразу", "фраза восстановления", "фразу восстановления",
        "мнемоническ", "приватный ключ",
    ];
    SIGNS.iter().any(|w| names.contains(w))
}

/// A field a few lines high at most: a message box or a search box, not a page or a document.
fn holds_words(r: RECT) -> bool {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    (80..=4000).contains(&w) && (14..=240).contains(&h)
}

/// `word` is the last one of `text`, with at most punctuation and spaces after it.
fn ends_with_word(text: &str, word: &str) -> bool {
    let trim = |s: &str| s.trim_end_matches(|c: char| !c.is_alphanumeric()).to_string();
    let word = trim(word);
    !word.is_empty() && trim(text).ends_with(&word)
}

pub enum Place {
    At(RECT),
    /// The program has not taken in our letters yet.
    NotYet,
    Unknown,
}

/// Screen rectangle of the text cursor, when the program tells it.
pub struct Caret {
    uia: Option<IUIAutomation>,
}
impl Caret {
    pub fn new() -> Caret {
        let uia: Option<IUIAutomation> = unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok() };
        if let Some(u) = uia.as_ref().and_then(|u| u.cast::<IUIAutomation2>().ok()) {
            unsafe {
                let _ = u.SetConnectionTimeout(200);
                let _ = u.SetTransactionTimeout(200);
            }
        }
        Caret { uia }
    }

    pub fn find(&self) -> Option<RECT> {
        let r = self.classic().or_else(|| self.accessible()).or_else(|| self.automation())?;
        let h = r.bottom - r.top;
        (4..200).contains(&h).then_some(r)
    }

    /// Place of a word just typed before the cursor, for programs that describe their text.
    pub fn word(&self, word: &str) -> Place {
        self.described(word).unwrap_or(Place::Unknown)
    }

    fn described(&self, word: &str) -> Option<Place> {
        if crate::window::FOCUSED.load(Relaxed) {
            return None;
        }
        unsafe {
            let e = self.uia.as_ref()?.GetFocusedElement().ok()?;
            if !shared().gate.open() || !readable(&e) || kind(Some(&e)) == Kind::Secret {
                return None;
            }
            let t = e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).ok()?;
            let r = t.GetSelection().ok()?.GetElement(0).ok()?;
            let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
            r.MoveEndpointByRange(end, &r, start).ok()?;
            let n = word.chars().count();
            // A few letters more: the person may already be typing on.
            r.MoveEndpointByUnit(start, TextUnit_Character, -(n as i32 + 12)).ok()?;
            let text = String::from_utf16_lossy(&r.GetText(((n + 12) * 2) as i32).ok()?);
            let Some(at) = text.rfind(word) else { return Some(Place::NotYet) };
            let before = text[..at].chars().count() as i32;
            let after = text.chars().count() as i32 - before - n as i32;
            r.MoveEndpointByUnit(start, TextUnit_Character, before).ok()?;
            r.MoveEndpointByUnit(end, TextUnit_Character, -after).ok()?;
            let p = rect(&r)?;
            let (w, h) = (p.right - p.left, p.bottom - p.top);
            // Some programs answer with the whole line or with nothing.
            let fits = (8..200).contains(&h) && w > h / 5 && w < h * (n as i32 + 1);
            fits.then_some(Place::At(p))
        }
    }

    /// For a program that tells no place of its cursor (Discord): the text field with the focus,
    /// to look for the corrected word on its picture. With `true` the program has also confirmed
    /// in words that `word` is the last thing typed there; without that the picture has to be
    /// plain. Nothing for a password box, a whole page, or when the cursor is inside older text.
    pub fn field(&self, word: &str) -> Option<(RECT, bool)> {
        if crate::window::FOCUSED.load(Relaxed) || in_game() {
            return None;
        }
        unsafe {
            let e = self.uia.as_ref()?.GetFocusedElement().ok()?;
            if !shared().gate.open() || !readable(&e) || kind(Some(&e)) != Kind::Ordinary {
                return None;
            }
            let kind = e.CurrentControlType().ok()?;
            if kind != UIA_EditControlTypeId && kind != UIA_DocumentControlTypeId {
                return None;
            }
            let r = e.CurrentBoundingRectangle().ok()?;
            if !holds_words(r) {
                return None;
            }
            let Ok(t) = e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) else {
                return Some((r, false));
            };
            let last = || {
                let range = t.GetSelection()?.GetElement(0)?;
                let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
                if range.CompareEndpoints(start, &range, end)? != 0 {
                    return windows::core::Result::Ok(false);
                }
                let after = t.DocumentRange()?;
                after.MoveEndpointByRange(start, &range, end)?;
                if !clean(&after.GetText(8)?).trim().is_empty() {
                    return Ok(false);
                }
                range.MoveEndpointByUnit(start, TextUnit_Character, -(word.chars().count() as i32 + 8))?;
                Ok(ends_with_word(&clean(&range.GetText(120)?), word))
            };
            // A text pattern that does not answer is as good as none.
            match last() {
                Ok(true) => Some((r, true)),
                Ok(false) => None,
                Err(_) => Some((r, false)),
            }
        }
    }

    fn classic(&self) -> Option<RECT> {
        unsafe {
            let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
            GetGUIThreadInfo(0, &mut g).ok()?;
            if g.hwndCaret.is_invalid() || g.rcCaret.bottom <= g.rcCaret.top {
                return None;
            }
            let mut a = POINT { x: g.rcCaret.left, y: g.rcCaret.top };
            let mut b = POINT { x: g.rcCaret.right, y: g.rcCaret.bottom };
            (ClientToScreen(g.hwndCaret, &mut a).as_bool() && ClientToScreen(g.hwndCaret, &mut b).as_bool())
                .then_some(RECT { left: a.x, top: a.y, right: b.x, bottom: b.y })
        }
    }

    /// Chromium, Electron and Firefox describe their cursor this way.
    fn accessible(&self) -> Option<RECT> {
        unsafe {
            let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
            GetGUIThreadInfo(0, &mut g).ok()?;
            let w = if g.hwndFocus.is_invalid() { g.hwndActive } else { g.hwndFocus };
            let mut p: *mut core::ffi::c_void = std::ptr::null_mut();
            AccessibleObjectFromWindow(w, OBJID_CARET.0 as u32, &IAccessible::IID, &mut p).ok()?;
            let a = IAccessible::from_raw(p);
            let (mut x, mut y, mut cx, mut cy) = (0, 0, 0, 0);
            a.accLocation(&mut x, &mut y, &mut cx, &mut cy, &VARIANT::from(0i32)).ok()?;
            (cy > 0 && (x, y) != (0, 0)).then_some(RECT { left: x, top: y, right: x + cx.max(1), bottom: y + cy })
        }
    }

    fn automation(&self) -> Option<RECT> {
        unsafe {
            let e = self.uia.as_ref()?.GetFocusedElement().ok()?;
            let range = e
                .GetCurrentPatternAs::<IUIAutomationTextPattern2>(UIA_TextPattern2Id)
                .ok()
                .and_then(|t| {
                    let mut active = Default::default();
                    t.GetCaretRange(&mut active).ok()
                })
                .or_else(|| {
                    let t = e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).ok()?;
                    t.GetSelection().ok()?.GetElement(0).ok()
                })?;
            if let Some(r) = rect(&range) {
                return Some(r);
            }
            // An empty range has no rectangle: take the character before it and use its right edge.
            range.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -1).ok()?;
            let r = rect(&range)?;
            Some(RECT { left: r.right, ..r })
        }
    }
}

fn rect(range: &IUIAutomationTextRange) -> Option<RECT> {
    unsafe {
        let a = range.GetBoundingRectangles().ok()?;
        let n = SafeArrayGetUBound(a, 1).ok()? + 1;
        let mut v = [0f64; 4];
        let ok = n >= 4 && (0..4).all(|i| SafeArrayGetElement(a, &i, &mut v[i as usize] as *mut f64 as *mut _).is_ok());
        let _ = SafeArrayDestroy(a);
        ok.then(|| RECT {
            left: v[0] as i32,
            top: v[1] as i32,
            right: (v[0] + v[2]) as i32,
            bottom: (v[1] + v[3]) as i32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_person_chose_comes_first() {
        let mut set = Settings::default();
        set.keys_on = true;
        let m = |set: &Settings, name: &str, class, whole| {
            let m = mode(set, name, class, true, whole);
            (m.on, m.sounds, m.chat, m.why)
        };
        // A game by default only sounds, whatever the size of its window.
        assert_eq!(m(&set, "game", Class::Game, true), (false, true, false, Why::GameSound));
        assert_eq!(m(&set, "game", Class::Game, false), (false, true, false, Why::GameSound));
        set.game_modes.insert("game".into(), GameMode::Chat);
        assert_eq!(m(&set, "game", Class::Game, true), (true, true, true, Why::GameChat));
        set.game_modes.insert("game".into(), GameMode::Off);
        assert_eq!(m(&set, "game", Class::Game, true), (false, false, false, Why::GameOff));
        // The choice made before 1.7.3, and the choice for all games.
        set.apps.insert("old".into(), true);
        assert_eq!(m(&set, "old", Class::Game, true), (true, true, true, Why::GameChat));
        set.games = GameMode::Off;
        assert_eq!(m(&set, "another", Class::Game, true), (false, false, false, Why::GameOff));
        // Ordinary programs, also on the whole screen.
        assert_eq!(m(&set, "editor", Class::Normal, true), (true, true, false, Why::Working));
        set.full_screen = false;
        assert_eq!(m(&set, "editor", Class::Normal, true), (false, true, false, Why::FullScreen));
        set.apps.insert("editor".into(), true);
        assert_eq!(m(&set, "editor", Class::Normal, true), (true, true, false, Why::Working));
        set.apps.insert("editor".into(), false);
        assert_eq!(m(&set, "editor", Class::Normal, false), (false, false, false, Why::Off));
        assert_eq!(m(&set, "code", Class::Code, false), (false, true, false, Why::OffByDefault));
        // Password managers are closed whatever is said.
        set.apps.insert("keepass".into(), true);
        assert_eq!(m(&set, "keepass", Class::Passwords, false), (false, false, false, Why::Passwords));
        // A program of higher rights, the help switched off, keys without sound.
        let unknown = mode(&set, "", Class::Normal, false, false);
        assert_eq!((unknown.on, unknown.sounds, unknown.why), (false, false, Why::Admin));
        set.paused = true;
        assert_eq!(m(&set, "code", Class::Code, false), (false, false, false, Why::OffByDefault));
        set.paused = false;
        set.keys_on = false;
        set.games = GameMode::Sound;
        assert_eq!(m(&set, "another", Class::Game, true), (false, false, false, Why::GameSound));
    }

    #[test]
    fn a_chosen_game_stays_one_in_a_window() {
        let mut set = Settings::default();
        assert_eq!(chosen(&set, "javaw", Class::Normal), Class::Normal);
        set.game_modes.insert("javaw".into(), GameMode::Chat);
        assert_eq!(chosen(&set, "javaw", Class::Normal), Class::Game);
        assert_eq!(chosen(&set, "javaw", Class::Code), Class::Code);
        set.game_sound.push("osu".into());
        assert_eq!(chosen(&set, "osu", Class::Normal), Class::Game);
    }

    #[test]
    fn the_list_is_written_only_when_it_changes() {
        let mut v = vec![];
        assert!(remember(&mut v, "game", Class::Game));
        assert!(remember(&mut v, "chat", Class::Normal));
        assert!(!remember(&mut v, "game", Class::Game) && !remember(&mut v, "chat", Class::Normal));
        // Seen in a window, a game stays one.
        assert!(!remember(&mut v, "game", Class::Normal) && v[0] == ("game".into(), Class::Game));
        assert!(remember(&mut v, "chat", Class::Game));
        // Programs that are not games leave the full list first.
        for i in 0..100 {
            assert!(remember(&mut v, &format!("p{i}"), Class::Normal));
        }
        assert_eq!(v.len(), REMEMBERED);
        assert!(v.iter().any(|n| n.0 == "game") && v.iter().any(|n| n.0 == "chat") && v[0].0 == "p99");
    }

    #[test]
    fn a_silent_field_is_asked_again_while_it_matters() {
        let ask = |answers: &[Option<(&str, bool)>], alive: usize| {
            let asked = std::cell::Cell::new(0);
            let got = insist(&[0, 0], || asked.get() < alive, || {
                asked.set(asked.get() + 1);
                answers[asked.get() - 1].map(|a| (a.0.to_string(), a.1))
            });
            (got, asked.get())
        };
        let yes = |t: &str, w| Some((t.to_string(), w));
        assert_eq!(ask(&[Some(("Привет ", false))], 9), (yes("Привет ", false), 1));
        assert_eq!(ask(&[None, Some(("", true))], 9), (yes("", true), 2));
        assert_eq!(ask(&[None, None, Some(("п", true))], 9), (yes("п", true), 3));
        assert_eq!(ask(&[None, None, None], 9), (None, 3));
        // Nothing said at all: asked again, and the answer is kept when no better one comes.
        assert_eq!(ask(&[Some(("", false)), None, None], 9), (yes("", false), 3));
        // The focus has gone elsewhere.
        assert_eq!(ask(&[None, Some(("п", true))], 1), (None, 1));
    }

    #[test]
    fn the_beginning_of_a_field_is_known_only_for_sure() {
        let never = || panic!("asked without doubt");
        // At the start, or the range ran out into the page around the field.
        assert!(whole(0, 0, never) && whole(-1, -MOST, never) && whole(0, -3, never));
        // The text ended before forty characters.
        assert!(whole(1, -5, never));
        // More text behind.
        assert!(!whole(1, -MOST, never));
        // Not a step back: the field itself decides.
        assert!(whole(1, 0, || true) && !whole(1, 0, || false));
        assert_eq!(clean(&"\u{feff}a\u{fffc}\r\nb\u{200b}".encode_utf16().collect::<Vec<_>>()), "a \nb");
    }

    #[test]
    fn a_word_is_looked_for_in_a_field_only_when_it_ends_the_text() {
        assert!(ends_with_word("ну как дела ", "дела") && ends_with_word("привет, ", "привет,"));
        assert!(ends_with_word("да\n", "да") && !ends_with_word("как дела у тебя", "дела"));
        assert!(!ends_with_word("", "дела") && !ends_with_word("дела", ", "));
        let r = |w, h| RECT { left: 10, top: 10, right: 10 + w, bottom: 10 + h };
        assert!(holds_words(r(600, 44)) && !holds_words(r(1200, 900)) && !holds_words(r(40, 30)));
    }

    #[test]
    fn a_secret_field_is_known_by_its_name() {
        for name in ["password", "повторите пароль", "enter your passphrase", "seed phrase", "введите сид-фразу",
            "фраза восстановления", "cardnumber", "пин код", "private key"] {
            assert!(names_secret(name), "{name}");
        }
        for name in ["сообщение", "message #general", "pinned messages", "search", "напишите фразу", "карта сайта"] {
            assert!(!names_secret(name), "{name}");
        }
    }

    #[test]
    fn our_own_rights_can_be_read() {
        assert!(elevated(unsafe { GetCurrentProcess() }).is_some());
    }

    #[test]
    fn switching_windows_closes_the_gate_before_msg_lose() {
        let gate = crate::shared::Gate::default();
        gate.hook.store(true, SeqCst);
        gate.app.store(true, SeqCst);
        let n = gate.ask(true);
        assert!(gate.answer(n, true, true));
        assert!(gate.open() && gate.certain() && gate.address.load(SeqCst));

        // Timer refresh on the same window leaves the verdict untouched.
        assert_eq!(switch_gate(&gate, true, false, false, true, false), (false, false));
        assert!(gate.open() && gate.certain() && gate.address.load(SeqCst));

        // Switching to another normal window invalidates the old verdict immediately.
        assert_eq!(switch_gate(&gate, true, false, false, true, true), (false, true));
        assert!(!gate.open() && !gate.certain() && !gate.address.load(SeqCst));
        assert!(!gate.answer(n, true, false));

        // Coming back from a probed terminal (app=false, hook=true) must not inherit its verdict.
        let gate = crate::shared::Gate::default();
        gate.hook.store(true, SeqCst);
        let n = gate.ask(true);
        assert!(gate.answer(n, true, false));
        assert_eq!(switch_gate(&gate, true, false, false, true, false), (false, true));
        assert!(!gate.open() && !gate.certain() && !gate.answer(n, true, false));
    }

    #[test]
    fn a_program_that_hangs_does_not_take_every_probe_thread() {
        // The first thread hangs on program 7: one more tries.
        assert!(may_revive(1, &[7], 7));
        // Both are held by it: no third, however long it stays in front.
        assert!(!may_revive(2, &[7, 7], 7));
        // Another program in front still gets a thread of its own.
        assert!(may_revive(2, &[7, 7], 8));
        assert!(may_revive(3, &[7, 7, 8], 8));
        assert!(!may_revive(MAX_PROBES, &[7, 7, 8, 8, 9], 10));
    }
}
