//! `Uninstall.exe`, next to the program: what "Apps & features" runs. `--quiet` asks nothing and
//! keeps the person's settings and words.
#![cfg_attr(not(test), windows_subsystem = "windows")]

// The setup uses more of this file than removal does.
#[allow(dead_code)]
mod system;

use std::path::Path;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::HSTRING;

/// Everything the program writes into its data folder.
const DATA: [&str; 16] = [
    "programs.json",
    "settings.json",
    "stats.json",
    "drill.json",
    "updates.json",
    "keys.bin",
    "keys-raw.bin",
    "background.bgra",
    "context-model-v2.txt",
    "context-v2.bin",
    "context-phrases-v2.bin",
    "context-slips-v1.bin",
    "model.txt",
    "personal.bin",
    "habits.bin",
    "phrases.bin",
];

fn main() {
    system::system_libraries_only();
    let quiet = std::env::args().skip(1).any(|a| a == "--quiet" || a == "/S");
    let folder = system::folder();
    // Only the uninstaller of this installation removes it: a copy lying elsewhere does nothing.
    let me = std::env::current_exe().ok();
    let Some(me) = me.filter(|m| m.parent().is_some_and(|p| system::same(p, &folder))) else {
        std::process::exit(1);
    };
    let ru = system::russian();
    let tr = |r: &'static str, e: &'static str| if ru { r } else { e };
    let mut wipe = false;
    if !quiet {
        let ask = tr(
            "Удалить Axel Keys?\n\nДа: удалить вместе с настройками, словами, статистикой, своим звуком и фоном.\nНет: удалить программу, но оставить эти данные для будущей установки.",
            "Remove Axel Keys?\n\nYes: also delete settings, words, statistics, your own sound and picture.\nNo: remove the program but keep this data for a future installation.",
        );
        let buttons = MB_YESNOCANCEL | MB_DEFBUTTON2 | MB_ICONQUESTION | MB_SETFOREGROUND;
        match unsafe { MessageBoxW(None, &HSTRING::from(ask), system::NAME, buttons) } {
            IDYES => wipe = true,
            IDNO => {}
            _ => return,
        }
    }
    system::stop_running();
    if system::system() {
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(system::UNINSTALL));
            for key in [system::RUN, system::FSE, system::APPROVED] {
                system::remove_value(key, system::NAME);
            }
        }
        let _ = std::fs::remove_file(system::shortcut());
    }
    if wipe {
        forget(&system::data());
    }
    remove_files(&folder, &me);
    if !quiet {
        let done = HSTRING::from(tr("Axel Keys удалён.", "Axel Keys has been removed."));
        unsafe { MessageBoxW(None, &done, system::NAME, MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND) };
    }
    remove_self(&folder, &me);
}

/// Delete the person's data. The folder goes only if nothing else is in there.
fn forget(data: &Path) {
    for f in DATA {
        let _ = std::fs::remove_file(data.join(f));
        // A half-written one, see `store::write`.
        let _ = std::fs::remove_file(data.join(format!("{f}.new")));
    }
    let _ = std::fs::remove_dir(data);
}

/// The files of the program, all but this one.
fn remove_files(folder: &Path, me: &Path) {
    for f in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        let ours = [
            "AxelKeys.exe",
            "keys.bin",
            "texts.bin",
            "upgrade.txt",
            system::CHOICE,
            "update.exe",
            "update.part",
            "model.new",
            "keys.new",
            "texts.new",
            "AxelKeys.new",
            "Uninstall.new",
        ];
        let model = name.starts_with("model-") && (name.ends_with(".bin") || name.ends_with(".axk"));
        if (model || ours.iter().any(|o| name.eq_ignore_ascii_case(o))) && !system::same(&f.path(), me) {
            let _ = system::patiently(|| std::fs::remove_file(f.path()));
        }
    }
    let _ = std::fs::remove_dir(folder.join("stage"));
}

/// Windows lets a running program be moved but not deleted: this one moves into the temporary
/// folder, which Windows cleans by itself, and its empty folder goes. No helper is started.
fn remove_self(folder: &Path, me: &Path) {
    // The current folder of a process cannot be removed.
    let temp = std::env::temp_dir();
    let _ = std::env::set_current_dir(&temp);
    // A move works only within one disk: the usual temporary folder is next to the program.
    let local = folder.parent().and_then(Path::parent).map(|p| p.join("Temp"));
    for to in [Some(temp), local].into_iter().flatten() {
        let _ = std::fs::create_dir_all(&to);
        if std::fs::rename(me, to.join(format!("AxelKeys-removed-{}.tmp", std::process::id()))).is_ok() {
            break;
        }
    }
    let _ = std::fs::remove_dir(folder);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_and_files_go_but_nothing_else() {
        let root = std::env::temp_dir().join(format!("axelkeys-remove-{}", std::process::id()));
        let (data, folder) = (root.join("data"), root.join("folder"));
        for d in [&data, &folder] {
            std::fs::create_dir_all(d).unwrap();
        }
        for f in DATA {
            std::fs::write(data.join(f), b"x").unwrap();
        }
        std::fs::write(data.join("stats.json.new"), b"x").unwrap();
        forget(&data);
        assert!(!data.exists());
        for f in ["AxelKeys.exe", "model-0123.bin", "model-0123-abcd.axk", "keys.bin", "texts.bin", "update.exe", system::CHOICE, "mine.txt", "Uninstall.exe"] {
            std::fs::write(folder.join(f), b"x").unwrap();
        }
        remove_files(&folder, &folder.join("Uninstall.exe"));
        let mut left: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|f| f.unwrap().file_name()).collect();
        left.sort();
        assert_eq!(left, ["Uninstall.exe", "mine.txt"]);
        std::fs::remove_dir_all(root).unwrap();
    }
}
