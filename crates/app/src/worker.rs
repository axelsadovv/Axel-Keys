//! Suggestions, learning and saving, away from the keyboard thread. Sleeps when nobody types.
//! Training runs beside it in short steps with long rests, so nobody notices it.
use crate::shared::*;
use crate::store;
use engine::Field;
use engine::personal::{TuneReport, Tuned, contextual_training_phrases, enough, tune};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

/// A pause in typing this long is enough to begin training. The mouse does not matter: the steps
/// are too small to be felt.
const PAUSE: Duration = Duration::from_secs(15);
/// Enough fresh phrases for a training session to be worth it.
const ENOUGH: usize = 30;
/// More phrases wait for the next session.
const MOST: usize = 200;

/// Training must stop: its phrases are gone or the program ends.
static STOP: AtomicBool = AtomicBool::new(false);
pub static TUNING: AtomicBool = AtomicBool::new(false);
pub static PENDING: AtomicU32 = AtomicU32::new(0);
/// How many phrases were waiting when they turned out too few to train on, so that the page can
/// say so instead of offering a button that does nothing. Zero: nothing of the kind.
pub static TOO_FEW: AtomicU32 = AtomicU32::new(0);
pub static LAST_TUNE: std::sync::Mutex<Option<TuneReport>> = std::sync::Mutex::new(None);

pub fn idle_ms() -> u32 {
    unsafe {
        let mut i = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        let _ = GetLastInputInfo(&mut i);
        GetTickCount().wrapping_sub(i.dwTime)
    }
}

/// A bad moment for training: a game or film on the whole screen, a laptop on battery, or a
/// computer that has enough to do already.
fn bad_moment() -> bool {
    unsafe {
        let mut p = SYSTEM_POWER_STATUS::default();
        if GetSystemPowerStatus(&mut p).is_ok() && p.ACLineStatus == 0 {
            return true;
        }
        let w = windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow();
        if !w.is_invalid() && crate::probe::covers(w) {
            return true;
        }
    }
    if cfg!(debug_assertions) && std::env::var_os("AXELKEYS_BUSY").is_some() {
        return false;
    }
    let Some((idle, all)) = times() else { return false };
    std::thread::sleep(Duration::from_millis(300));
    times().is_some_and(|(i, a)| a > all && (i - idle) * 100 < (a - all) * 15)
}

/// Processor time spent idle and altogether.
fn times() -> Option<(u64, u64)> {
    unsafe {
        let (mut idle, mut kernel, mut user) = Default::default();
        GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()?;
        let n = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
        Some((n(idle), n(kernel) + n(user)))
    }
}

pub fn run(rx: &Receiver<Job>) {
    let s = shared();
    let mut pending = store::load_pending();
    if cfg!(debug_assertions)
        && let Some(t) = std::env::var_os("AXELKEYS_PHRASES").and_then(|p| std::fs::read_to_string(p).ok())
    {
        pending.phrases.extend(t.lines().map(str::to_string));
    }
    // Which phrases are in a running job, and when training was last put off.
    let mut active: Option<TrainingRun> = None;
    let mut put_off: Option<Instant> = None;
    let mut last_typed = Instant::now();
    PENDING.store(pending.phrases.len() as u32, Relaxed);
    let asleep = {
        let set = read(&s.settings);
        set.eco || set.paused
    };
    if !asleep {
        // Warm the normal mode; the economy mode starts without eagerly reading model pages.
        for (before, word) in [("я ", "првиет"), ("i ", "helo")] {
            let f = Field { before, from_start: true, troll: false };
            lock(&s.engine).correct_base(&f, word, &read(&s.settings).options);
        }
    }
    let mut dirty = false;
    let mut counted = lock(&s.stats).total();
    let mut saved = Instant::now();
    let mut typed: Option<(String, String, bool, u64)> = None;
    loop {
        let wait = if typed.is_some() {
            // A pause this long means the person stopped to think, so a suggestion may appear.
            Duration::from_millis(read(&s.settings).suggest_delay.clamp(5.0, 1000.0) as u64)
        } else if active.is_none() && pending.phrases.len() >= ENOUGH && read(&s.settings).training_allowed() {
            Duration::from_secs(if put_off.is_some() { 120 } else { 16 })
        } else if dirty {
            Duration::from_secs(60)
        } else {
            Duration::from_secs(3600)
        };
        let job = match rx.recv_timeout(wait) {
            Ok(j) => Some(j),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        match job {
            Some(Job::Typed { before, chunk, from_start, version }) => {
                typed = Some((before, chunk, from_start, version));
                last_typed = Instant::now();
            }
            Some(Job::Learn(text)) => {
                last_typed = Instant::now();
                let revision = read(&s.settings).training_revision();
                if let Some(revision) = revision {
                    let e = lock(&s.engine);
                    let clean = contextual_training_phrases(&text, |w| {
                        e.vocab.is_valid(w) && e.vocab.id(w).is_some() && !e.vocab.restricted_word(w)
                    });
                    drop(e);
                    let settings = read(&s.settings);
                    if !clean.is_empty() && settings.training_revision() == Some(revision) {
                        pending.phrases.extend(clean);
                        // Old phrases give way to new ones; the file never grows without limit.
                        let extra = pending.phrases.len().saturating_sub(3000);
                        let running = active.map_or(0, |run| run.phrases);
                        pending.phrases.drain(running..running + extra);
                        dirty = true;
                    }
                }
            }
            Some(Job::Slips(pairs)) => {
                // The person's own slips weigh more in the search for the meant word.
                if read(&s.settings).local_tuning() {
                    let mut e = lock(&s.engine);
                    let mut me = write(&s.me);
                    let mut learned = 0;
                    for (wanted, typed) in &pairs {
                        let (w, t) = (engine::habits::bare(wanted), engine::habits::bare(typed));
                        if w != t && e.vocab.is_valid(&w) && !e.vocab.is_valid(&t) && engine::habits::near(&t, &w) {
                            me.habits.slipped(&w, &t);
                            learned += 1;
                        }
                    }
                    if learned > 0 {
                        e.suit_slips(&me.habits);
                        dirty = true;
                    }
                }
            }
            Some(Job::Forget) => {
                *write(&s.me) = Default::default();
                lock(&s.engine).suit_slips(&Default::default());
                STOP.store(true, SeqCst);
                pending.phrases.clear();
                TOO_FEW.store(0, Relaxed);
                active = None;
                *lock(&LAST_TUNE) = None;
                store::forget_everything();
                // And what only memory holds.
                typed = None;
                lock(&crate::window::FIXED).clear();
                crate::input::post(crate::input::MSG_FORGET);
                dirty = false;
            }
            Some(Job::Count) => {
                let now = lock(&s.stats).total();
                if now != counted {
                    {
                    let copy = lock(&s.stats).clone();
                    store::save_stats(&copy);
                }
                    counted = now;
                }
            }
            Some(Job::Save) => {
                // Written from a copy: a slow disk must not hold up the window and the keyboard.
                let copy = read(&s.settings).clone();
                store::save_settings(&copy);
            }
            Some(Job::TuneNow) => {
                if active.is_none() && read(&s.settings).training_allowed() {
                    active = begin(&pending, false);
                }
            }
            Some(Job::Trained(result)) => {
                TUNING.store(false, Relaxed);
                if let Some(run) = active.take() {
                    // Keep this guard through the commit. An opt-out that has already been
                    // published must not save a late result or consume its waiting phrases.
                    let settings = read(&s.settings);
                    if settings.training_revision() == Some(run.revision) {
                        if let Some((report, layer, n)) = result {
                            let mut me = write(&s.me);
                            if report.kept {
                                me.tuned = Some(*layer);
                            }
                            me.tuned_on += n;
                            me.habits.session(report.before, report.after, report.kept);
                            drop(me);
                            *lock(&LAST_TUNE) = Some(report);
                            pending.phrases.drain(..run.phrases);
                            save(&pending);
                        } else {
                            put_off = Some(Instant::now());
                        }
                    }
                    drop(settings);
                }
            }
            Some(Job::Quit(done)) => {
                STOP.store(true, SeqCst);
                save(&pending);
                let _ = done.send(());
                return;
            }
            None => {
                if let Some((before, chunk, from_start, version)) = typed.take() {
                    suggest(&before, &chunk, from_start, version);
                }
                let rested = put_off.is_none_or(|t| t.elapsed() > Duration::from_secs(110));
                if active.is_none()
                    && pending.phrases.len() >= ENOUGH
                    && rested
                    && last_typed.elapsed() > PAUSE
                    && read(&s.settings).training_allowed()
                {
                    if bad_moment() {
                        if cfg!(debug_assertions) {
                            eprintln!("training put off");
                        }
                        put_off = Some(Instant::now());
                    } else {
                        put_off = None;
                        active = begin(&pending, true);
                    }
                }
            }
        }
        PENDING.store(pending.phrases.len() as u32, Relaxed);
        if dirty && saved.elapsed() > Duration::from_secs(60) {
            save(&pending);
            dirty = false;
            saved = Instant::now();
        }
    }
}

fn save(p: &store::Pending) {
    let s = shared();
    store::save_personal(&read(&s.me));
    store::save_pending(p);
    {
                    let copy = lock(&s.stats).clone();
                    store::save_stats(&copy);
                }
}

fn suggest(before: &str, chunk: &str, from_start: bool, version: u64) {
    let s = shared();
    if s.requested.load(SeqCst) != version || !s.gate.open() || s.gate.address.load(SeqCst)
        || engine::secrets::looks_secret(chunk) || engine::token::is_junk_chunk(chunk) {
        return;
    }
    let set = read(&s.settings).clone();
    let f = Field { before, from_start, troll: false };
    let local = read(&s.me);
    let base = engine::Personal::default();
    let me = if set.local_tuning() { &*local } else { &base };
    if lock(&s.live).watching {
        let next = lock(&s.engine).next_keys(&f, chunk, me);
        let mut l = lock(&s.live);
        l.next = next;
        l.tick += 1;
    }
    // Another key while the keyboard was being predicted: the ending would be stale, and the model
    // must be free for the key that finishes the word.
    if !set.suggest || s.requested.load(SeqCst) != version || !s.gate.open() || s.gate.address.load(SeqCst) {
        return;
    }
    let Some(c) = lock(&s.engine).complete(&f, chunk, me, &set.options) else { return };
    let mut slot = lock(&s.suggestion);
    if s.requested.load(SeqCst) != version || !s.gate.open() || s.gate.address.load(SeqCst) {
        return;
    }
    *slot = Some(Suggestion { rest: c.rest.clone(), correction: None, version, shown: false });
    s.overlay.send(Show::Suggest { rest: c.rest, version });
}

#[derive(Clone, Copy)]
struct TrainingRun {
    phrases: usize,
    revision: u64,
}

/// Start training on the oldest waiting phrases, with the current settings revision.
fn begin(p: &store::Pending, gently: bool) -> Option<TrainingRun> {
    let revision = read(&shared().settings).training_revision()?;
    let phrases: Vec<String> = p.phrases.iter().take(MOST).cloned().collect();
    let n = phrases.len();
    if n == 0 || TUNING.swap(true, SeqCst) {
        return None;
    }
    if cfg!(debug_assertions) {
        eprintln!("training begins");
    }
    STOP.store(false, SeqCst);
    let go = move || {
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
            // Slow, economical cores at a low clock are just right for this.
            let eco = THREAD_POWER_THROTTLING_STATE {
                Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
                ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
                StateMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
            };
            let size = size_of_val(&eco) as u32;
            if gently {
                let _ = SetThreadInformation(GetCurrentThread(), ThreadPowerThrottling, &eco as *const _ as _, size);
            }
        }
        let _ = shared().worker.send(Job::Trained(train(&phrases, gently, revision)));
    };
    if std::thread::Builder::new().name("training".into()).spawn(go).is_err() {
        TUNING.store(false, SeqCst);
        return None;
    }
    Some(TrainingRun { phrases: n, revision })
}

fn train(phrases: &[String], gently: bool, revision: u64) -> Option<(TuneReport, Box<Tuned>, u32)> {
    let s = shared();
    let mut worked = Instant::now();
    let mut looked = Instant::now();
    // After every few milliseconds of work comes a rest, longer while the person is at the keyboard.
    let mut step = || {
        if STOP.load(Relaxed) || read(&s.settings).training_revision() != Some(revision) {
            return false;
        }
        let t = worked.elapsed();
        if gently && t > Duration::from_millis(8) {
            std::thread::sleep(t.min(Duration::from_millis(400)) * if idle_ms() < 5000 { 12 } else { 5 });
            if looked.elapsed() > Duration::from_secs(5) {
                // A game was started: stand still until it is over.
                while bad_moment() {
                    for _ in 0..10 {
                        std::thread::sleep(Duration::from_secs(1));
                        if STOP.load(Relaxed) || read(&s.settings).training_revision() != Some(revision) {
                            return false;
                        }
                    }
                }
                looked = Instant::now();
            }
            worked = Instant::now();
        }
        true
    };
    let start = load_start(&s.me, &s.engine, |me| me.tuned.clone(), |e| e.base.clone());
    let lm = lock(&s.engine).lm.clone();
    let mut state = lm.state();
    let mut ex = vec![];
    for phrase in phrases {
        if !step() {
            return None;
        }
        let (tokens, _) = lock(&s.engine).tokens(&Field { before: phrase, from_start: true, troll: false });
        ex.extend(engine::Engine::training_examples(&lm, &mut state, &tokens));
        if ex.len() > 4000 {
            break;
        }
    }
    let n = ex.len() as u32;
    TOO_FEW.store(if enough(&ex) { 0 } else { phrases.len() as u32 }, Relaxed);
    let r = tune(&lm, start.as_ref(), &ex, step);
    if cfg!(debug_assertions) {
        eprintln!("trained on {n}: {:?}", r.as_ref().map(|r| r.0));
    }
    r.map(|(report, layer)| (report, Box::new(layer), n))
}

/// Release `me` before locking `engine` so this matches `Job::Slips` (`engine` -> `me`).
fn load_start<M, E, T>(
    me: &std::sync::RwLock<M>,
    engine: &std::sync::Mutex<E>,
    tuned: impl FnOnce(&M) -> Option<T>,
    base: impl FnOnce(&E) -> Option<T>,
) -> Option<T> {
    let saved = tuned(&read(me));
    saved.or_else(|| base(&lock(engine)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier, Mutex, RwLock, mpsc};

    #[test]
    fn load_start_does_not_deadlock_against_engine_then_me() {
        let pair = Arc::new((Mutex::new(Some(7)), RwLock::new(None::<i32>)));
        let gate = Arc::new(Barrier::new(2));
        let (done_tx, done_rx) = mpsc::channel();

        let p1 = pair.clone();
        let g1 = gate.clone();
        let tx1 = done_tx.clone();
        std::thread::spawn(move || {
            for _ in 0..2000 {
                g1.wait();
                let e = lock(&p1.0);
                let mut m = write(&p1.1);
                *m = None;
                drop(m);
                drop(e);
            }
            let _ = tx1.send(());
        });

        let p2 = pair.clone();
        let g2 = gate.clone();
        std::thread::spawn(move || {
            for _ in 0..2000 {
                g2.wait();
                assert_eq!(load_start(&p2.1, &p2.0, |m| *m, |e| *e), Some(7));
            }
            let _ = done_tx.send(());
        });

        done_rx.recv_timeout(Duration::from_secs(5)).expect("deadlock on thread 1");
        done_rx.recv_timeout(Duration::from_secs(5)).expect("deadlock on thread 2");
    }
}
