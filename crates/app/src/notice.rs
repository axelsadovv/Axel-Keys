//! Windows notifications for updates. Only versions and times go to disk, independently of settings.
use crate::{probe, setup, shared::lock, store, tr, update};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::*;

const HISTORY: &str = "updates.json";
const DAY: u64 = 24 * 3600;
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
struct History {
    announced: String,
    waiting: Option<(String, u64)>,
    last_warning: Option<u64>,
}

#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub enum Notice {
    Installed,
    Stuck,
}

impl History {
    fn offer(&mut self, version: Option<&str>, now: u64) -> bool {
        if self.waiting.as_ref().map(|(v, _)| v.as_str()) == version {
            return false;
        }
        self.waiting = version.map(|v| (v.to_owned(), now));
        true
    }

    fn due(&self, upgraded: bool, now: u64) -> Option<Notice> {
        if upgraded && self.announced != VERSION {
            return Some(Notice::Installed);
        }
        let (_, since) = self.waiting.as_ref()?;
        (now.saturating_sub(*since) >= 3 * DAY
            && self.last_warning.is_none_or(|last| now.saturating_sub(last) >= 7 * DAY))
        .then_some(Notice::Stuck)
    }

    fn delivered(&mut self, kind: Notice, now: u64) {
        match kind {
            Notice::Installed => self.announced = VERSION.into(),
            Notice::Stuck => self.last_warning = Some(now),
        }
    }

    fn save(&self) {
        if let Ok(data) = serde_json::to_vec(self) {
            store::write(HISTORY, &data);
        }
    }
}

struct Notifications {
    history: History,
    upgraded: bool,
    last: Option<Notice>,
}

static NOTICES: Mutex<Option<Notifications>> = Mutex::new(None);

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

pub fn start() {
    if !setup::running_installed() {
        return;
    }
    let mut history: History = store::read_capped(&store::dir().join(HISTORY), 64 << 10)
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default();
    if history.waiting.as_ref().is_some_and(|(v, _)| !update::newer(v, VERSION)) {
        history.waiting = None;
        history.save();
    }
    // The installer leaves this marker only when replacing an older executable. A fresh install
    // or reinstall of the same version should not be advertised as an update.
    let upgraded = store::read_capped(&setup::folder().join("upgrade.txt"), 64)
        .is_some_and(|v| v.trim_ascii() == VERSION.as_bytes());
    *lock(&NOTICES) = Some(Notifications { history, upgraded, last: None });
}

pub fn offered(version: Option<&str>) {
    if let Some(n) = &mut *lock(&NOTICES)
        && n.history.offer(version, now())
    {
        n.history.save();
    }
}

pub fn clicked() -> Option<Notice> {
    lock(&NOTICES).as_mut()?.last.take()
}

fn text(kind: Notice) -> (String, &'static str) {
    match kind {
        Notice::Installed => (
            format!("{} {VERSION}", tr("Axel Keys обновилась до", "Axel Keys updated to")),
            tr("Меньше сбоев в начале слова и с зависшими программами.", "Fewer glitches at word starts and with hung programs."),
        ),
        Notice::Stuck => (
            "Axel Keys".into(),
            tr("Не удалось обновиться, скачайте с сайта", "Update failed. Download Axel Keys from the website."),
        ),
    }
}

/// Called from the existing tray timer. An offer stays pending across games, restarts and a
/// temporarily unavailable Explorer. Never open a window or a browser without a click.
pub fn tick(window: HWND) {
    let time = now();
    let Some(kind) = lock(&NOTICES).as_ref().and_then(|n| n.history.due(n.upgraded, time)) else { return };
    if !probe::may_notify() {
        return;
    }
    let (title, line) = text(kind);
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        uFlags: NIF_INFO,
        dwInfoFlags: NIIF_INFO | NIIF_RESPECT_QUIET_TIME,
        ..Default::default()
    };
    for (to, from) in data.szInfoTitle.iter_mut().zip(title.encode_utf16()) {
        *to = from;
    }
    for (to, from) in data.szInfo.iter_mut().zip(line.encode_utf16()) {
        *to = from;
    }
    if unsafe { Shell_NotifyIconW(NIM_MODIFY, &data).as_bool() }
        && let Some(n) = &mut *lock(&NOTICES)
    {
        n.last = Some(kind);
        n.history.delivered(kind, time);
        n.history.save();
        if kind == Notice::Installed {
            let _ = std::fs::remove_file(setup::folder().join("upgrade.txt"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_on_fresh_install_and_once_per_upgrade_even_after_restart() {
        let mut h = History::default();
        assert_eq!(h.due(false, 0), None);
        // Deferring while the screen is busy leaves the notification pending.
        assert_eq!(h.due(true, 0), Some(Notice::Installed));
        assert_eq!(h.due(true, DAY), Some(Notice::Installed));
        h.delivered(Notice::Installed, DAY);
        let h: History = serde_json::from_slice(&serde_json::to_vec(&h).unwrap()).unwrap();
        assert_eq!(h.due(true, 2 * DAY), None);
        assert_eq!(h.due(false, 3 * DAY), None);
    }

    #[test]
    fn only_signed_offers_age_and_the_weekly_limit_spans_versions() {
        let mut h = History::default();
        assert_eq!(h.due(false, 90 * DAY), None);
        h.offer(Some("2.0.0"), DAY);
        h.offer(Some("2.0.0"), 2 * DAY);
        assert_eq!(h.due(false, 0), None);
        assert_eq!(h.due(false, 4 * DAY - 1), None);
        assert_eq!(h.due(false, 4 * DAY), Some(Notice::Stuck));
        h.delivered(Notice::Stuck, 4 * DAY);
        let mut h: History = serde_json::from_slice(&serde_json::to_vec(&h).unwrap()).unwrap();
        h.offer(Some("2.0.1"), 5 * DAY);
        assert_eq!(h.due(false, 11 * DAY - 1), None);
        assert_eq!(h.due(false, 11 * DAY), Some(Notice::Stuck));
        h.offer(None, 11 * DAY);
        assert_eq!(h.due(false, 99 * DAY), None);
    }
}
