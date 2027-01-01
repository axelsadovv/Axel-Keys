//! Both update paths use this single worker. A click can promote a background download to an
//! immediate install, including while the verified file is waiting for a pause.
use crate::{notice, setup, shared::lock, tr, window, worker};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Cryptography::*;
use windows::core::{HSTRING, PCWSTR, w};

const FEED: &str = "https://axelsadovv.github.io/axelkeys/latest.txt";
/// The public half of the key in `.keys`, see `train/release.py`.
const KEY: &str = "1b836e6e923efc460482d4a346538282c60463bc22e9b0da4400572c4ea450c763c7cf35d05909c74aae314bf557a4ce28bc6fed43bc238c22909ad86b47834b";
const EVERY: Duration = Duration::from_secs(4 * 3600);
/// No installer is this large.
const MOST: usize = 300 << 20;

const RETRY: Duration = Duration::from_secs(600);
/// The slowest download still waited for, in bytes a second: the installer of 60 MB has over four hours.
const SLOWEST: u64 = 4096;
const CHUNK: usize = 64 << 10;

#[derive(Clone, Debug, PartialEq)]
enum State {
    Idle,
    Checking,
    Current,
    Downloading(String),
    Waiting(String),
    Installing(String),
    Offline,
    Invalid,
    Failed,
    NotInstalled,
}

impl State {
    fn text(&self) -> String {
        match self {
            Self::Idle => tr("При запуске и каждые 4 часа", "At startup and every 4 hours").into(),
            Self::Checking => tr("Проверяю…", "Checking…").into(),
            Self::Current => tr("У вас последняя версия", "You're up to date").into(),
            Self::Downloading(v) => format!("{} {v}", tr("Скачиваю", "Downloading")),
            Self::Waiting(v) => format!("{v} {}", tr("установится в паузе", "will install when idle")),
            Self::Installing(v) => format!("{} {v}", tr("Устанавливаю", "Installing")),
            Self::Offline => tr("Нет связи, попробуйте позже", "No connection, try again later").into(),
            Self::Invalid => tr("Обновление не прошло проверку", "Update verification failed").into(),
            Self::NotInstalled => tr("Сначала установите Axel Keys", "Install Axel Keys first").into(),
            Self::Failed => tr("Не удалось установить обновление", "Couldn't install the update").into(),
        }
    }
}

struct Control {
    state: State,
    manual: bool,
}
impl Control {
    const fn new() -> Self {
        Self { state: State::Idle, manual: false }
    }
    /// Repeated clicks belong to the same check. Never let a click get queued for after it.
    fn request(&mut self) -> bool {
        if self.manual || matches!(self.state, State::Installing(_) | State::NotInstalled) {
            return false;
        }
        self.manual = true;
        if !matches!(self.state, State::Downloading(_) | State::Waiting(_)) {
            self.state = State::Checking;
        }
        true
    }
    fn finish(&mut self, state: State) {
        self.manual = false;
        self.state = state;
    }
}

static CONTROL: Mutex<Control> = Mutex::new(Control::new());
static WAKE: Condvar = Condvar::new();

pub fn label() -> &'static str {
    tr("Проверить обновления", "Check for updates")
}

pub fn status() -> String {
    lock(&CONTROL).state.text()
}

pub fn request() {
    if lock(&CONTROL).request() {
        WAKE.notify_one();
        window::updates_changed();
    }
}

fn show(state: State) {
    lock(&CONTROL).state = state;
    window::updates_changed();
}

/// Returns immediately for a pending manual check. No polling thread while the machine is idle.
fn wait_for_click(delay: Duration) -> bool {
    let (guard, _) = WAKE.wait_timeout_while(lock(&CONTROL), delay, |c| !c.manual).unwrap_or_else(|e| e.into_inner());
    guard.manual
}

struct News {
    version: String,
    url: String,
    size: usize,
    sha: [u8; 32],
}

fn hex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim().as_bytes();
    (s.len() % 2 == 0).then_some(())?;
    s.chunks(2).map(|p| u8::from_str_radix(std::str::from_utf8(p).ok()?, 16).ok()).collect()
}

fn sha(data: &[u8]) -> Option<[u8; 32]> {
    let mut out = [0; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out).is_ok().then_some(out) }
}

/// Is this signed by the author? ECDSA on P-256, checked by Windows.
fn signed(text: &[u8], signature: &[u8], key: &str) -> bool {
    let (Some(key), Some(hash)) = (hex(key).filter(|k| k.len() == 64), sha(text)) else { return false };
    let mut blob = BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes().to_vec();
    blob.extend(32u32.to_le_bytes());
    blob.extend(key);
    unsafe {
        let mut k = BCRYPT_KEY_HANDLE::default();
        if !BCryptImportKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, None, BCRYPT_ECCPUBLIC_BLOB, &mut k, &blob, 0).is_ok() {
            return false;
        }
        let ok = signature.len() == 64 && BCryptVerifySignature(k, None, &hash, signature, BCRYPT_FLAGS(0)).is_ok();
        let _ = BCryptDestroyKey(k);
        ok
    }
}

/// Four lines and their signature. Nothing when a single letter is wrong.
fn read_note(note: &str, key: &str) -> Option<News> {
    let end = note.match_indices('\n').nth(3)?.0 + 1;
    let (text, signature) = note.split_at(end);
    signed(text.as_bytes(), &hex(signature)?, key).then_some(())?;
    let mut l = text.lines();
    let version = l.next()?.to_owned();
    version_numbers(&version)?;
    let url = l.next()?.to_owned();
    if !release_url(&version, &url) {
        return None;
    }
    let size = l.next()?.parse().ok().filter(|n| (1..MOST).contains(n))?;
    let sha = hex(l.next()?)?.try_into().ok()?;
    Some(News { version, url, size, sha })
}

/// Even a correctly signed production note may only name the versioned installer
/// in our public release repository. Local fixtures never work in release builds.
fn release_url(version: &str, url: &str) -> bool {
    url == format!("https://github.com/axelsadovv/Axel-Keys/releases/download/v{version}/AxelKeysSetup.exe")
        || cfg!(debug_assertions)
            && url
                .strip_prefix("http://127.0.0.1:")
                .and_then(|s| s.split_once('/'))
                .is_some_and(|(port, _)| port.parse::<u16>().is_ok())
}

fn version_numbers(v: &str) -> Option<[u32; 3]> {
    let mut parts = v.split('.');
    let mut next = || {
        let part = parts.next()?;
        part.bytes().all(|b| b.is_ascii_digit()).then(|| part.parse::<u32>().ok())?
    };
    let numbers = [next()?, next()?, next()?];
    parts.next().is_none().then_some(numbers)
}

pub(super) fn newer(a: &str, b: &str) -> bool {
    matches!((version_numbers(a), version_numbers(b)), (Some(x), Some(y)) if x > y)
}

struct Handle(*mut core::ffi::c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// The whole time a file of `size` bytes may take. WinHTTP's own limits are for one step each, so a
/// server or a network that lets a byte through now and then would hold the only update thread for good.
fn allowed(size: usize) -> Duration {
    Duration::from_secs(60 + size as u64 / SLOWEST)
}

/// Fetch a file of at most `most` bytes within `time`. Redirects are followed (never from https to
/// http, the default of WinHTTP), certificates are checked.
fn get(url: &str, most: usize, time: Duration, mut out: impl Write) -> Option<usize> {
    let end = Instant::now() + time;
    let (secure, rest) = match url.strip_prefix("https://") {
        Some(r) => (true, r),
        // Only for tests on this very computer.
        None => (false, url.strip_prefix("http://").filter(|s| cfg!(debug_assertions) && s.starts_with("127.0.0.1:"))?),
    };
    let (host, path) = rest.split_once('/')?;
    let (host, port) = match host.split_once(':') {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (host, if secure { 443 } else { 80 }),
    };
    let (host, path) = (HSTRING::from(host), HSTRING::from(format!("/{path}")));
    unsafe {
        let open = |h: *mut core::ffi::c_void| (!h.is_null()).then_some(Handle(h));
        let session =
            open(WinHttpOpen(w!("AxelKeys"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        let _ = WinHttpSetTimeouts(session.0, 15_000, 15_000, 30_000, 60_000);
        let to = open(WinHttpConnect(session.0, &host, port, 0))?;
        let flags = if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let flags = WINHTTP_OPEN_REQUEST_FLAGS(flags.0 | WINHTTP_FLAG_REFRESH.0);
        let r =
            open(WinHttpOpenRequest(to.0, w!("GET"), &path, PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags))?;
        WinHttpSendRequest(r.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut()).ok()?;
        let (mut code, mut n) = (0u32, 4u32);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        WinHttpQueryHeaders(r.0, what, PCWSTR::null(), Some(&mut code as *mut _ as _), &mut n, std::ptr::null_mut())
            .ok()?;
        if code != 200 {
            return None;
        }
        let mut total = 0usize;
        let mut part = [0u8; CHUNK];
        loop {
            // Ask only for what has come: a read of a whole chunk waits until it is full.
            let mut there = 0;
            WinHttpQueryDataAvailable(r.0, &mut there).ok()?;
            let mut n = 0;
            WinHttpReadData(r.0, part.as_mut_ptr() as _, there.min(part.len() as u32), &mut n).ok()?;
            if Instant::now() > end {
                return None;
            }
            if n == 0 {
                return Some(total);
            }
            total = total.checked_add(n as usize)?;
            if total > most {
                return None;
            }
            out.write_all(&part[..n as usize]).ok()?;
        }
    }
}

fn file() -> PathBuf {
    setup::folder().join("update.exe")
}

/// The version this program takes itself for; a test may make it older.
fn mine() -> &'static str {
    if cfg!(debug_assertions)
        && let Some(v) = option_env!("AXELKEYS_AS")
    {
        return v;
    }
    env!("CARGO_PKG_VERSION")
}

/// Hold the file open without write/delete sharing from verification until CreateProcess returns.
/// Hash in small chunks, so an update never needs the size of the installer again in RAM.
fn verified(path: &Path, news: &News) -> Option<File> {
    use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
    let mut file = File::options().read(true).share_mode(FILE_SHARE_READ.0).open(path).ok()?;
    if file.metadata().ok()?.len() != news.size as u64 {
        return None;
    }
    let mut h = BCRYPT_HASH_HANDLE::default();
    unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut h, None, None, 0).ok().ok()? };
    let valid = (|| {
        let mut data = [0; CHUNK];
        loop {
            let n = file.read(&mut data).ok()?;
            if n == 0 {
                break;
            }
            unsafe { BCryptHashData(h, &data[..n], 0).ok().ok()? };
        }
        let mut out = [0; 32];
        unsafe { BCryptFinishHash(h, &mut out, 0).ok().ok()? };
        (out == news.sha).then_some(())
    })();
    unsafe {
        let _ = BCryptDestroyHash(h);
    }
    valid.map(|_| file)
}

fn download(news: &News, path: &Path) -> Result<File, State> {
    if let Some(f) = verified(path, news) {
        return Ok(f);
    }
    let part = path.with_extension("part");
    let result = (|| {
        let _ = fs::remove_file(&part);
        let mut tmp = File::create_new(&part).map_err(|_| State::Failed)?;
        let n = get(&news.url, news.size, allowed(news.size), &mut tmp).ok_or(State::Offline)?;
        if n != news.size {
            return Err(State::Invalid);
        }
        tmp.sync_all().map_err(|_| State::Failed)?;
        drop(tmp);
        // Only a complete file with the signed digest gets an executable name. Reopen
        // and check under a read-only sharing lock after the rename, up to process launch.
        drop(verified(&part, news).ok_or(State::Invalid)?);
        fs::rename(&part, path).map_err(|_| State::Failed)?;
        verified(path, news).ok_or(State::Invalid)
    })();
    if result.is_err() {
        let _ = fs::remove_file(part);
        let _ = fs::remove_file(path);
    }
    result
}

/// Another feed, for tests on this very computer. The release program does not even know the name.
#[cfg(debug_assertions)]
fn test_feed() -> Option<String> {
    std::env::var("AXELKEYS_FEED").ok()
}
#[cfg(not(debug_assertions))]
fn test_feed() -> Option<String> {
    None
}

/// Only a signed offer starts the three-day clock. A network error is not an offer.
fn check() -> Result<Option<(News, File)>, State> {
    show(State::Checking);
    let mut note = Vec::new();
    get(test_feed().as_deref().unwrap_or(FEED), 4096, allowed(4096), &mut note).ok_or(State::Offline)?;
    let news = std::str::from_utf8(&note).ok().and_then(|s| read_note(s, KEY)).ok_or(State::Invalid)?;
    if !newer(&news.version, mine()) {
        notice::offered(None);
        return Ok(None);
    }
    notice::offered(Some(&news.version));
    show(State::Downloading(news.version.clone()));
    let checked = download(&news, &file())?;
    Ok(Some((news, checked)))
}

/// Nobody is typing, no window of ours is open: a restart goes by unnoticed.
fn pause() -> bool {
    let idle = worker::idle_ms();
    idle > 20_000
        && (!window::is_shown() || idle > 600_000)
        && !worker::TUNING.load(std::sync::atomic::Ordering::Relaxed)
}

fn install_args(manual: bool, auto: bool) -> Vec<&'static str> {
    let mut args = vec!["--install", "--start"];
    if !auto {
        args.push("--no-autostart");
    }
    if manual {
        args.push("--updates");
    }
    args
}

/// A waiting installer must not block the four-hour check or miss a manual wake-up.
fn apply(news: News, checked: File, test: bool, next: Instant) -> State {
    show(State::Waiting(news.version.clone()));
    while !test && !pause() && !lock(&CONTROL).manual {
        let left = next.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return State::Waiting(news.version);
        }
        wait_for_click(left.min(Duration::from_secs(3)));
    }
    let manual = {
        let mut c = lock(&CONTROL);
        c.state = State::Installing(news.version);
        c.manual
    };
    window::updates_changed();
    let child = std::process::Command::new(file()).args(install_args(manual, setup::autostart())).spawn();
    drop(checked);
    if let Ok(mut child) = child {
        // The installer asks us to save and quit. If we're still running when it exits, it failed.
        let _ = child.wait();
    }
    State::Failed
}

pub fn run() {
    let test = test_feed().is_some();
    if !setup::running_installed() && !test {
        lock(&CONTROL).finish(State::NotInstalled);
        return;
    }
    // A download cut off by a shutdown; a finished one goes below.
    let _ = fs::remove_file(file().with_extension("part"));
    // Give the previous installer time to exit. Never delete another installation's download.
    for _ in 0..10 {
        if fs::remove_file(file()).is_ok() || !file().exists() || wait_for_click(Duration::from_secs(1)) {
            break;
        }
    }
    let mut next = Instant::now() + Duration::from_secs(if test { 1 } else { 8 });
    // Each failure in a row waits twice as long: 10 minutes, 20, 40 and so on up to `EVERY`.
    let mut fails = 0u32;
    loop {
        wait_for_click(next.saturating_duration_since(Instant::now()));
        next = Instant::now() + EVERY;
        let result = match check() {
            Ok(Some((news, checked))) => apply(news, checked, test, next),
            Ok(None) => State::Current,
            Err(error) => error,
        };
        if matches!(result, State::Waiting(_)) {
            // A manual request that raced the deadline still belongs to this check.
            continue;
        }
        if result == State::Current {
            fails = 0;
        } else {
            next = next.min(Instant::now() + RETRY * (1 << fails.min(5)));
            fails += 1;
        }
        lock(&CONTROL).finish(result);
        window::updates_changed();
        // The network libraries stay loaded; with no window the rest goes back to Windows at once.
        // `is_open` would not do: it answers only on the window's own thread.
        if !window::is_shown() {
            crate::release_memory();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTE: &str = "0.0.1\nhttps://github.com/axelsadovv/Axel-Keys/releases/download/v0.0.1/AxelKeysSetup.exe\n5\n2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824\nacdc1aabfef7fe0babcf3533421da300bc2e93b6f8544ace646d05c91b659c20e762d5cfa1f879e025972ab89a75fcbe58864b6200dc150341e5d2711701132c\n";

    #[test]
    fn only_the_right_signature_counts() {
        let n = read_note(NOTE, KEY).expect("signed with the real key");
        assert_eq!((n.version.as_str(), n.size, n.sha.len()), ("0.0.1", 5, 32));
        assert!(n.url.starts_with("https://github.com/axelsadovv/Axel-Keys/"));
        for (a, b) in [("0.0.1", "9.0.1"), ("\n5\n", "\n6\n"), ("github", "gitlab")] {
            assert!(read_note(&NOTE.replacen(a, b, 1), KEY).is_none(), "{a}");
        }
        assert!(read_note(NOTE, &KEY.replace('a', "b")).is_none());
        assert!(
            read_note("", KEY).is_none()
                && read_note("1\n2\n3\n4\n", KEY).is_none()
                && read_note("1\n2\n3\n4\nzz", KEY).is_none()
        );
    }

    #[test]
    fn only_the_exact_release_asset_is_accepted() {
        let installer = NOTE.lines().nth(1).unwrap();
        assert!(release_url("0.0.1", installer));
        assert!(!release_url("0.0.2", installer));
        assert!(!release_url("0.0.1", &installer.replace("https:", "http:")));
        assert!(!release_url("0.0.1", &installer.replace("github.com", "github.com.example.invalid")));
        assert!(!release_url("0.0.1", &installer.replace("AxelKeysSetup.exe", "other.exe")));
        assert!(version_numbers("1.5.+2").is_none());
    }

    /// A note for 1.7.4 in the form every copy since 1.5.0 reads: served to a newer program it offers
    /// nothing.
    #[test]
    fn the_published_note_is_read_and_cannot_downgrade() {
        const PUBLISHED: &str = "1.7.4\nhttps://github.com/axelsadovv/Axel-Keys/releases/download/v1.7.4/AxelKeysSetup.exe\n5\n2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824\nfc88b2b2ee515daf42f187ddbccfb8d429c4ff1c3408a822a4d8f804b50718e1cdeaf62bba9613ee99d3bffb96172adae33f65981882f58138f6142ec22bab80\n";
        let n = read_note(PUBLISHED, KEY).expect("the published note");
        assert!(newer(&n.version, "1.7.3"));
        assert!(!newer(&n.version, "1.7.4") && !newer(&n.version, "1.8.0"));
        assert!(read_note(&format!("{PUBLISHED}more\n"), KEY).is_none());
    }

    /// One answer to one request on this computer, sent in pieces with a rest before each.
    fn serve(body: &[u8], piece: usize, rest: Duration) -> String {
        let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/AxelKeysSetup.exe", at.local_addr().unwrap().port());
        let body = body.to_vec();
        std::thread::spawn(move || {
            let (mut to, _) = at.accept().unwrap();
            let _ = to.read(&mut [0; 4096]);
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = to.write_all(head.as_bytes());
            for p in body.chunks(piece) {
                std::thread::sleep(rest);
                if to.write_all(p).is_err() {
                    break;
                }
            }
        });
        url
    }

    #[test]
    fn a_download_has_an_end() {
        let body = vec![7u8; 1 << 20];
        let fast = |time| get(&serve(&body, CHUNK, Duration::ZERO), body.len(), time, std::io::sink());
        assert_eq!(fast(allowed(body.len())), Some(body.len()));
        assert_eq!(get(&serve(&body, CHUNK, Duration::ZERO), body.len() - 1, allowed(0), std::io::sink()), None);
        // A trickle: every piece is in time for WinHTTP, the whole never is.
        let url = serve(&body, 16, Duration::from_millis(100));
        let started = Instant::now();
        assert_eq!(get(&url, body.len(), Duration::from_secs(1), std::io::sink()), None);
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        assert!(allowed(60_201_472) > Duration::from_secs(4 * 3600) && allowed(4096) <= Duration::from_secs(61));
    }

    #[test]
    fn only_the_signed_bytes_get_a_program_name() {
        let folder = std::env::temp_dir().join(format!("axelkeys-download-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("update.exe");
        let good = vec![5u8; 200_000];
        let fetch = |body: &[u8]| {
            let url = serve(body, CHUNK, Duration::ZERO);
            download(&News { version: "9.0.0".into(), url, size: good.len(), sha: sha(&good).unwrap() }, &path)
        };
        let mut wrong = good.clone();
        wrong[100_000] ^= 1;
        for bad in [&wrong[..], &good[1..], &[&good[..], b"x"].concat()] {
            assert!(fetch(bad).is_err());
            assert_eq!(fs::read_dir(&folder).unwrap().count(), 0, "nothing stays after a bad download");
        }
        // A stale or planted file under the name is not trusted: it is replaced by the right one.
        fs::write(&path, &wrong).unwrap();
        let held = fetch(&good).ok().unwrap();
        assert!(fs::rename(&path, folder.join("aside")).is_err(), "not swapped while held");
        drop(held);
        assert_eq!(fs::read(&path).unwrap(), good);
        // A program that still has it open for writing could change it after the check.
        let writer = File::options().write(true).open(&path).unwrap();
        let news = News { version: "9.0.0".into(), url: String::new(), size: good.len(), sha: sha(&good).unwrap() };
        assert!(verified(&path, &news).is_none());
        drop(writer);
        assert!(verified(&path, &news).is_some());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(newer("1.10.0", "1.9.9") && newer("2.0.0", "1.99.0") && newer("1.5.1", "1.5.0"));
        assert!(!newer("1.5.0", "1.5.0") && !newer("1.4.9", "1.5.0") && !newer("junk", "1.0.0"));
    }

    #[test]
    fn a_click_joins_the_worker_and_bypasses_only_the_pause() {
        for state in [State::Idle, State::Checking, State::Downloading("2.0.0".into()), State::Waiting("2.0.0".into())]
        {
            let mut c = Control { state: state.clone(), manual: false };
            assert!(c.request() && c.manual);
            assert!(!c.request());
            if matches!(state, State::Downloading(_) | State::Waiting(_)) {
                assert_eq!(c.state, state);
            }
            c.finish(State::Offline);
            assert!(!c.manual && c.request());
        }
        let mut installing = Control { state: State::Installing("2.0.0".into()), manual: false };
        assert!(!installing.request());
        assert_eq!(install_args(false, true), ["--install", "--start"]);
        assert_eq!(install_args(true, false), ["--install", "--start", "--no-autostart", "--updates"]);
        assert_eq!(EVERY.as_secs(), 4 * 3600);
    }

    #[test]
    fn cached_download_is_checked_and_kept_read_only_during_install() {
        let news = read_note(NOTE, KEY).unwrap();
        let path = std::env::temp_dir().join(format!("axelkeys-cache-{}.tmp", std::process::id()));
        fs::write(&path, b"hello").unwrap();
        let held = verified(&path, &news).unwrap();
        assert!(fs::write(&path, b"other").is_err());
        assert!(fs::remove_file(&path).is_err());
        drop(held);
        for bad in [&b"Hello"[..], b"hell", b"hello!"] {
            fs::write(&path, bad).unwrap();
            assert!(verified(&path, &news).is_none());
        }
        fs::remove_file(path).unwrap();
    }
}
