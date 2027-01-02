//! The person's own key sound: any recording Windows can play is cut into presses, brought to the
//! loudness of the built-in sets and kept next to the settings. The recording itself is kept too, for
//! those who want to hear it unchanged.
use crate::keysound::RATE;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering::*};
use std::sync::{Arc, Mutex, RwLock};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::core::{HRESULT, HSTRING, Interface, Owned, PCSTR, PCWSTR, s, w};

/// Longer recordings are read only up to here.
const SECONDS: usize = 20;
const MOST: usize = 8;
const RATES: std::ops::RangeInclusive<u32> = 4000..=400_000;

/// The presses of the person's own set, ready to be mixed. One that still sounds outlives its set.
static OWN: RwLock<Vec<Arc<[u8]>>> = RwLock::new(vec![]);
/// The recording as it is in the file, left and right in turn, and its rate. Read only when it is used.
static RAW: RwLock<Option<(Arc<[u8]>, u32)>> = RwLock::new(None);

pub fn press(n: usize) -> Option<Arc<[u8]>> {
    let own = OWN.read().ok()?;
    (!own.is_empty()).then(|| own[n % own.len()].clone())
}
pub fn whole() -> Option<(Arc<[u8]>, u32)> {
    RAW.read().ok()?.clone()
}
/// Sets made by 1.5.0 have no recording next to them.
pub fn has_whole() -> bool {
    raw_file().exists()
}

fn file() -> std::path::PathBuf {
    crate::store::dir().join("keys.bin")
}
fn raw_file() -> std::path::PathBuf {
    crate::store::dir().join("keys-raw.bin")
}

/// Whether the person's own sound should stay in memory for typing right now.
pub fn needed(keys_on: bool, paused: bool, keys_set: u8) -> bool {
    keys_on && !paused && keys_set as usize == crate::keysound::SETS
}

/// Drop the loaded own sound buffers so idle/disabled states do not hold up to 32 MB in RAM.
/// Any voice currently playing keeps its own `Arc<[u8]>` clone until it finishes.
pub fn clear() {
    clear_buffers(&OWN, &RAW);
}

fn clear_buffers(own: &RwLock<Vec<Arc<[u8]>>>, raw: &RwLock<Option<(Arc<[u8]>, u32)>>) {
    if let Ok(mut own) = own.write() {
        own.clear();
        own.shrink_to_fit();
    }
    if let Ok(mut raw) = raw.write() {
        *raw = None;
    }
}

/// Read the set of an earlier day.
pub fn load(raw: bool) {
    // Twenty seconds at the highest rate are 32 MB; nothing of ours is larger.
    let read = |f: std::path::PathBuf| crate::store::read_capped(&f, 48 << 20);
    if let Some(v) = read(file()).and_then(|b| unpack(&b)) {
        put(v);
    }
    if let Ok(mut to) = RAW.write() {
        *to = if raw { read(raw_file()).and_then(unpack_raw) } else { None };
    }
}

fn put(v: Vec<Vec<u8>>) {
    if let Ok(mut own) = OWN.write() {
        *own = v.into_iter().map(Arc::from).collect();
    }
}

fn pack(v: &[Vec<u8>]) -> Vec<u8> {
    let mut out = (v.len() as u32).to_le_bytes().to_vec();
    v.iter().for_each(|p| out.extend((p.len() as u32).to_le_bytes()));
    v.iter().for_each(|p| out.extend(p));
    out
}
fn unpack(b: &[u8]) -> Option<Vec<Vec<u8>>> {
    let number = |i: usize| Some(u32::from_le_bytes(b.get(i * 4..i * 4 + 4)?.try_into().ok()?) as usize);
    let n = number(0).filter(|n| (1..=MOST).contains(n))?;
    let mut at = 4 + n * 4;
    let mut v = vec![];
    for i in 0..n {
        let len = number(1 + i)?;
        v.push(b.get(at..at.checked_add(len)?)?.to_vec());
        at += len;
    }
    Some(v)
}

fn pack_raw(x: &[[f32; 2]], rate: u32) -> Vec<u8> {
    let sample = |v: &f32| ((v.clamp(-1.0, 1.0) * 32768.0).round().min(32767.0) as i16).to_le_bytes();
    let mut out = rate.to_le_bytes().to_vec();
    out.extend(x.iter().flatten().flat_map(sample));
    out
}
fn unpack_raw(mut b: Vec<u8>) -> Option<(Arc<[u8]>, u32)> {
    let (rate, x) = b.split_first_chunk::<4>()?;
    let rate = u32::from_le_bytes(*rate);
    if !RATES.contains(&rate) || x.is_empty() || x.len() % 4 != 0 {
        return None;
    }
    b.drain(..4);
    Some((Arc::from(b), rate))
}

/// 0 nothing to tell, 1 working, 2 done, 3 could not read it.
pub static STATE: AtomicU8 = AtomicU8::new(0);
static NAME: Mutex<(String, bool)> = Mutex::new((String::new(), false));
/// The name of a set that has just been made, and whether it is to be played unchanged.
pub fn new_name() -> Option<(String, bool)> {
    (STATE.load(SeqCst) == 2).then(|| {
        STATE.store(0, SeqCst);
        NAME.lock().map(|n| n.clone()).unwrap_or_default()
    })
}

/// Ask for a file and make a set of it, away from the window.
pub fn choose(raw: bool) {
    if STATE.swap(1, SeqCst) == 1 {
        return;
    }
    let made = std::thread::Builder::new().name("own sound".into()).spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Some(path) = ask() else { return STATE.store(0, SeqCst) };
        let (x, rate) = decode(&path).unwrap_or_default();
        let presses = cut(&mono(&x), rate);
        if presses.is_empty() {
            return STATE.store(3, SeqCst);
        }
        let _ = std::fs::create_dir_all(crate::store::dir());
        if std::fs::write(file(), pack(&presses)).is_err() {
            return STATE.store(3, SeqCst);
        }
        let raw_bytes = pack_raw(&x, rate);
        drop(x);
        let raw_ok = std::fs::write(raw_file(), &raw_bytes).is_ok();
        if !raw_ok {
            // Half a file, or that of another sound, is worse than none.
            let _ = std::fs::remove_file(raw_file());
        }
        put(presses);
        if let Ok(mut to) = RAW.write() {
            *to = if raw && raw_ok { unpack_raw(raw_bytes) } else { None };
        }
        if let Ok(mut n) = NAME.lock() {
            let name = Path::new(&path).file_stem().map(|n| n.to_string_lossy().chars().take(40).collect());
            *n = (name.unwrap_or_default(), raw && raw_ok);
        }
        STATE.store(2, SeqCst);
    });
    if made.is_err() {
        STATE.store(3, SeqCst);
    }
}

unsafe fn ask() -> Option<String> {
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let name = HSTRING::from(crate::tr("Звук", "Sound"));
        let kinds = [COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: w!("*.wav;*.mp3;*.m4a;*.aac;*.flac;*.wma") }];
        let options = d.GetOptions().ok()? | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST;
        d.SetOptions(options).ok()?;
        let _ = d.SetFileTypes(&kinds);
        let _ = d.SetTitle(&HSTRING::from(crate::tr("Звук нажатия клавиши", "The sound of a key")));
        d.Show(None).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        path
    }
}

type Startup = unsafe extern "system" fn(u32, u32) -> HRESULT;
type MakeType = unsafe extern "system" fn(*mut *mut core::ffi::c_void) -> HRESULT;
type Raw = *mut core::ffi::c_void;
type OpenFile = unsafe extern "system" fn(MF_FILE_ACCESSMODE, MF_FILE_OPENMODE, MF_FILE_FLAGS, PCWSTR, *mut Raw) -> HRESULT;
type MakeReader = unsafe extern "system" fn(Raw, Raw, *mut Raw) -> HRESULT;

struct MediaSession(unsafe extern "system" fn() -> HRESULT);
impl Drop for MediaSession {
    fn drop(&mut self) {
        unsafe { let _ = (self.0)(); }
    }
}

/// Read only a file chosen on disk. No URL resolver, even for a misleading file name.
/// Load these optional Windows components on demand so Windows N can run without them.
pub(crate) unsafe fn decode(path: &str) -> Option<(Vec<[f32; 2]>, u32)> {
    let path = Path::new(path);
    if !path.is_absolute() || !path.is_file() {
        return None;
    }
    unsafe {
        let library = |n: PCWSTR| LoadLibraryExW(n, None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok().map(|h| Owned::new(h));
        let (platform, readers) = (library(w!("mfplat.dll"))?, library(w!("mfreadwrite.dll"))?);
        let find = |m, n: PCSTR| GetProcAddress(m, n);
        // SAFETY: the documented signatures in mfapi.h and mfreadwrite.h. The module handles
        // outlive the session, which outlives the reader, stream and media type.
        let startup: Startup = std::mem::transmute(find(*platform, s!("MFStartup"))?);
        let shutdown: unsafe extern "system" fn() -> HRESULT = std::mem::transmute(find(*platform, s!("MFShutdown"))?);
        let make_type: MakeType = std::mem::transmute(find(*platform, s!("MFCreateMediaType"))?);
        let open_file: OpenFile = std::mem::transmute(find(*platform, s!("MFCreateFile"))?);
        let make_reader: MakeReader = std::mem::transmute(find(*readers, s!("MFCreateSourceReaderFromByteStream"))?);
        startup(MF_VERSION, MFSTARTUP_LITE).ok().ok()?;
        let _session = MediaSession(shutdown);
        let mut p = std::ptr::null_mut();
        open_file(MF_ACCESSMODE_READ, MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_FILEFLAGS_NONE,
            PCWSTR(HSTRING::from(path).as_ptr()), &mut p).ok().ok()?;
        let stream = IMFByteStream::from_raw(p);
        let mut p = std::ptr::null_mut();
        make_reader(stream.as_raw(), std::ptr::null_mut(), &mut p).ok().ok()?;
        let reader = IMFSourceReader::from_raw(p);
        let audio = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let _ = reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false);
        reader.SetStreamSelection(audio, true).ok()?;
        let mut p = std::ptr::null_mut();
        make_type(&mut p).ok().ok()?;
        let want = IMFMediaType::from_raw(p);
        want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).ok()?;
        want.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float).ok()?;
        reader.SetCurrentMediaType(audio, None, &want).ok()?;
        let got = reader.GetCurrentMediaType(audio).ok()?;
        let rate = got.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).ok().filter(|r| RATES.contains(r))?;
        let channels = got.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).ok().filter(|c| (1..=16).contains(c))? as usize;
        let mut out: Vec<[f32; 2]> = vec![];
        let limit = rate as usize * SECONDS;
        while out.len() < limit {
            let (mut flags, mut sample) = (0u32, None);
            reader.ReadSample(audio, 0, None, Some(&mut flags), None, Some(&mut sample)).ok()?;
            if let Some(sample) = sample {
                let b = sample.ConvertToContiguousBuffer().ok()?;
                let (mut data, mut n) = (std::ptr::null_mut(), 0u32);
                b.Lock(&mut data, None, Some(&mut n)).ok()?;
                if data.is_null() {
                    let _ = b.Unlock();
                    return None;
                }
                let bytes = std::slice::from_raw_parts(data, n as usize);
                out.extend(bytes.chunks_exact(4 * channels).take(limit - out.len()).map(|f| {
                    let mut v = f.chunks_exact(4).map(|v| f32::from_le_bytes([v[0], v[1], v[2], v[3]]));
                    if channels <= 2 {
                        let left = v.next().unwrap_or(0.0);
                        return [left, v.next().unwrap_or(left)];
                    }
                    [v.sum::<f32>() / channels as f32; 2]
                }));
                let _ = b.Unlock();
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        Some((out, rate))
    }
}

fn mono(x: &[[f32; 2]]) -> Vec<f32> {
    x.iter().map(|[l, r]| (l + r) / 2.0).collect()
}

/// Find the presses in a recording: one, or several with pauses between them.
fn cut(x: &[f32], rate: u32) -> Vec<Vec<u8>> {
    let x: Vec<f32> = x.iter().map(|v| if v.is_finite() { *v } else { 0.0 }).collect();
    let top = x.iter().fold(0f32, |m, v| m.max(v.abs()));
    if top < 0.003 {
        return vec![];
    }
    let ms = |n: usize| rate as usize * n / 1000;
    // A press begins where it gets loud after a quiet tenth of a second.
    let (mut starts, mut loud) = (vec![], None::<usize>);
    for (i, v) in x.iter().enumerate() {
        if v.abs() > top * 0.18 {
            if loud.is_none_or(|l| i - l > ms(70)) {
                starts.push(i.saturating_sub(ms(2)));
            }
            loud = Some(i);
        }
    }
    starts.truncate(MOST);
    let ends: Vec<usize> = starts.iter().skip(1).copied().chain([x.len()]).collect();
    starts.iter().zip(ends).filter_map(|(&a, b)| level(&x[a..b.min(a + ms(350))], rate)).collect()
}

/// One press at our rate, as loud as the others, with a soft end.
fn level(x: &[f32], rate: u32) -> Option<Vec<u8>> {
    let step = rate as f32 / RATE as f32;
    let n = (x.len() as f32 / step) as usize;
    if n < RATE as usize / 200 {
        return None;
    }
    let at = |i: usize| x.get(i).copied().unwrap_or(0.0);
    let mut y: Vec<f32> = (0..n)
        .map(|i| {
            let p = i as f32 * step;
            at(p as usize) * (1.0 - p.fract()) + at(p as usize + 1) * p.fract()
        })
        .collect();
    let fade = n / 2;
    for (k, v) in y[n - fade..].iter_mut().enumerate() {
        *v *= (k as f32 / fade as f32 * std::f32::consts::FRAC_PI_2).cos().powi(2);
    }
    let head = &y[..n.min(RATE as usize / 20)];
    let loud = (head.iter().map(|v| v * v).sum::<f32>() / head.len() as f32).sqrt().max(1e-6);
    let top = y.iter().fold(1e-6f32, |m, v| m.max(v.abs()));
    let gain = (0.115 / loud).min(0.89 / top);
    Some(y.iter().flat_map(|v| ((v * gain * 32767.0) as i16).to_le_bytes()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn click(rate: usize, out: &mut Vec<f32>, gain: f32) {
        out.extend((0..rate / 10).map(|i| (i as f32 * 0.3).sin() * (-(i as f32) / rate as f32 * 60.0).exp() * gain));
        out.extend(vec![0.0; rate / 5]);
    }

    #[test]
    fn a_recording_is_cut_into_presses() {
        let mut x = vec![0.0; 9000];
        (0..3).for_each(|i| click(48_000, &mut x, 0.2 + 0.05 * i as f32));
        let v = cut(&x, 48_000);
        assert_eq!(v.len(), 3);
        for p in &v {
            let top = p.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs()).max().unwrap();
            assert!(top > 6000 && top < 30_000, "{top}");
            // The hit comes within a few thousandths of a second.
            let first = p.chunks_exact(2).position(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs() > top / 4).unwrap();
            assert!(first < 250, "{first}");
        }
        assert_eq!(unpack(&pack(&v)), Some(v));
        assert!(cut(&[0.0; 5000], 44_100).is_empty() && cut(&[], 44_100).is_empty());
        assert!(unpack(&[9, 0, 0, 0]).is_none() && unpack(&[1, 0, 0, 0, 255, 255, 255, 255]).is_none());
    }

    #[test]
    fn the_whole_recording_stays_as_it_is() {
        let x = [[0.5, -0.25], [1.0, -1.0], [0.0, 0.125]];
        let (data, rate) = unpack_raw(pack_raw(&x, 48_000)).unwrap();
        let v: Vec<i16> = data.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        assert_eq!((rate, v), (48_000, vec![16384, -8192, 32767, -32768, 0, 4096]));
        assert!(unpack_raw(vec![]).is_none() && unpack_raw(vec![1, 0, 0, 0, 1, 1, 1, 1]).is_none() && unpack_raw(48_000u32.to_le_bytes().to_vec()).is_none());
    }

    #[test]
    fn loaded_only_when_needed_and_clear_releases_buffers() {
        let own = crate::keysound::SETS as u8;
        assert!(needed(true, false, own));
        assert!(!needed(false, false, own));
        assert!(!needed(true, true, own));
        assert!(!needed(true, false, 0));

        let own = RwLock::new(vec![Arc::<[u8]>::from(vec![1, 2, 3, 4])]);
        let raw = RwLock::new(unpack_raw(pack_raw(&[[0.5, -0.5]], 48_000)));
        assert!(!own.read().unwrap().is_empty() && raw.read().unwrap().is_some());
        clear_buffers(&own, &raw);
        assert!(own.read().unwrap().is_empty() && raw.read().unwrap().is_none());
    }

    #[test]
    fn audio_import_is_file_only() {
        for path in ["https://example.invalid/music.mp3", "file://server/audio.wav", "not-a-local-file"] {
            assert!(unsafe { decode(path) }.is_none());
        }
    }

    /// SOUND=<file> reads a real one.
    #[test]
    fn a_file_is_read() {
        let Ok(path) = std::env::var("SOUND") else { return };
        for path in path.split(';') {
            let (x, rate) = unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                decode(path).expect("cannot read")
            };
            let v = cut(&mono(&x), rate);
            eprintln!("{path}: {} samples at {rate}, {} presses", x.len(), v.len());
            assert!(!v.is_empty());
        }
    }
}
