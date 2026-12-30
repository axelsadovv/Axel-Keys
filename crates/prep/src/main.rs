//! Offline data preparation: count words, then encode text with a chosen vocabulary.
use engine::token::*;
use flate2::read::MultiGzDecoder;
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::Path;

mod compact;
mod pack;

/// count, capitalised mid-sentence, all caps, seen mid-sentence
type Count = [u32; 4];
type Counts = FxHashMap<Box<str>, Count>;

fn open(path: &Path) -> Box<dyn Read + Send> {
    let f = File::open(path).unwrap();
    match path.extension().and_then(|e| e.to_str()) {
        Some("gz") => Box::new(MultiGzDecoder::new(f)),
        Some("zst") => Box::new(zstd::Decoder::new(f).unwrap()),
        _ => Box::new(f),
    }
}

/// Batches of lines; a truncated archive simply ends early.
fn batches(path: &Path) -> impl Iterator<Item = Vec<u8>> + Send + use<> {
    let mut r = BufReader::with_capacity(1 << 20, open(path));
    std::iter::from_fn(move || {
        let mut buf = vec![0u8; 8 << 20];
        let mut n = 0;
        while n < buf.len() {
            match r.read(&mut buf[n..]) {
                Ok(0) | Err(_) => break,
                Ok(k) => n += k,
            }
        }
        buf.truncate(n);
        if n == 0 {
            return None;
        }
        let _ = r.read_until(b'\n', &mut buf);
        Some(buf)
    })
}

fn each_line(json: bool, batch: &[u8], mut f: impl FnMut(&str)) {
    for raw in batch.split(|&b| b == b'\n') {
        let Ok(s) = std::str::from_utf8(raw) else { continue };
        if !json {
            f(s.trim());
            continue;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(s) else { continue };
        for key in ["question", "answer", "itn", "text", "line"] {
            if let Some(t) = v.get(key).and_then(|t| t.as_str()) {
                for l in t.lines() {
                    f(l.trim());
                }
            }
        }
    }
}

fn is_json(p: &Path) -> bool {
    p.to_string_lossy().contains("jsonl")
}

fn count_batch(json: bool, b: &[u8]) -> Counts {
    let mut m = Counts::default();
    each_line(json, b, |l| {
        let mut start = true;
        tokenize(l, |t| match t {
            Tok::Word(w, _) => {
                let e = m.entry(fold(w).into_boxed_str()).or_default();
                e[0] += 1;
                if !start {
                    e[3] += 1;
                    let mut cs = w.chars();
                    let up = cs.next().is_some_and(|c| c.is_uppercase());
                    let rest = cs.clone().next().is_some() && cs.all(|c| !c.is_lowercase());
                    e[1] += (up && !rest) as u32;
                    e[2] += (up && rest) as u32;
                }
                start = false;
            }
            Tok::Punct(p) => start = !matches!(PUNCT[p as usize - 4], ',' | ';'),
            _ => start = false,
        });
    });
    m
}

fn merge(a: &mut Counts, b: Counts) {
    for (k, v) in b {
        let e = a.entry(k).or_default();
        for i in 0..4 {
            e[i] = e[i].saturating_add(v[i]);
        }
    }
}

fn count(out: &str, files: &[String]) {
    let mut all = Counts::default();
    for f in files {
        let p = Path::new(f);
        let json = is_json(p);
        let mut m = batches(p)
            .par_bridge()
            .fold(Counts::default, |mut a, b| {
                merge(&mut a, count_batch(json, &b));
                a
            })
            .reduce(Counts::default, |a, b| {
                let (mut big, small) = if a.len() > b.len() { (a, b) } else { (b, a) };
                merge(&mut big, small);
                big
            });
        let total: u64 = m.values().map(|v| v[0] as u64).sum();
        println!("{f}: {total} words, {} forms", m.len());
        m.retain(|_, v| v[0] > 1);
        merge(&mut all, m);
    }
    let mut v: Vec<_> = all.into_iter().filter(|(_, c)| c[0] >= 5).collect();
    v.sort_by(|a, b| b.1[0].cmp(&a.1[0]).then(a.0.cmp(&b.0)));
    let mut w = BufWriter::new(File::create(out).unwrap());
    for (k, c) in &v {
        writeln!(w, "{k}\t{}\t{}\t{}\t{}", c[0], c[1], c[2], c[3]).unwrap();
    }
    println!("kept {} forms", v.len());
}

fn encode(vocab: &str, out: &str, files: &[String]) {
    let ids: FxHashMap<Box<str>, u32> = std::fs::read_to_string(vocab)
        .unwrap()
        .lines()
        .enumerate()
        .map(|(i, l)| (l.split('\t').next().unwrap().into(), FIRST_WORD + i as u32))
        .collect();
    for f in files {
        let p = Path::new(f);
        let json = is_json(p);
        let name = p.file_name().unwrap().to_string_lossy().split('.').next().unwrap().to_string();
        // Rude lines begin with a doubled start mark: that is how the model is told the style.
        let troll = name.starts_with("troll");
        let mut w = BufWriter::with_capacity(8 << 20, File::create(format!("{out}/{name}.u32")).unwrap());
        let (mut n, mut unk) = (0u64, 0u64);
        let mut it = batches(p);
        loop {
            let group: Vec<_> = it.by_ref().take(24).collect();
            if group.is_empty() {
                break;
            }
            let enc: Vec<Vec<u32>> = group
                .par_iter()
                .map(|b| {
                    let mut v = vec![];
                    each_line(json, b, |l| {
                        let at = v.len();
                        v.push(BOS);
                        if troll {
                            v.push(BOS);
                        }
                        tokenize(l, |t| {
                            v.push(match t {
                                Tok::Word(w, _) => ids.get(fold(w).as_str()).copied().unwrap_or(UNK),
                                Tok::Num => NUM,
                                Tok::Punct(p) => p,
                                Tok::Other => OTHER,
                            })
                        });
                        // Lines that are mostly code, links or foreign text teach nothing.
                        let line = &v[at + 1 + troll as usize..];
                        let bad = line.iter().filter(|&&t| t == UNK || t == OTHER || t == NUM).count();
                        if line.is_empty() || bad * 3 > line.len() {
                            v.truncate(at);
                        }
                    });
                    v
                })
                .collect();
            for v in enc {
                n += v.len() as u64;
                unk += v.iter().filter(|&&t| t == UNK).count() as u64;
                let b: Vec<u8> = v.iter().flat_map(|t| t.to_le_bytes()).collect();
                w.write_all(&b).unwrap();
            }
        }
        println!("{name}: {n} tokens, unk {:.2}%", 100.0 * unk as f64 / n.max(1) as f64);
    }
}

#[path = "../../model_stamp.rs"]
mod model_stamp;
/// The setup is a program of its own (`crates/setup`) with the finished program, the uninstaller,
/// the packed model, the sounds and the texts compiled in as compressed Windows resources. No
/// finished exe is changed and nothing is appended after one. The setup and the uninstaller are
/// built here, next to the program (CARGO_TARGET_DIR, or target/clean).
fn installer(program: &str, model: &str, to: &str) {
    use std::{env, fs, path::Path, path::PathBuf, process::Command};

    let app = fs::canonicalize(program).expect("build axelkeys first");
    let data = fs::canonicalize(model).expect("missing model");
    let dest = std::path::absolute(to).expect("installer path");
    let bin = fs::read(&app).unwrap();
    let model = fs::read(&data).unwrap();
    let stamp = format!("{:016x}", model_stamp::stamp(&model));
    assert!(!model.is_empty() && bin.windows(stamp.len()).any(|w| w == stamp.as_bytes()), "wrong model for this build");
    assert!(dest != app && dest != data, "choose a separate output path");

    let root = std::path::absolute(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap();
    let target = env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target/clean"), PathBuf::from);
    let target = std::path::absolute(target).unwrap();
    let payload = target.join("payload");
    fs::create_dir_all(&payload).unwrap();
    let pack = |name: &str, bytes: &[u8]| {
        let packed = xz(bytes, name == "model");
        fs::write(payload.join(format!("{name}.xz")), &packed).unwrap();
        println!("{name}: {} -> {}", bytes.len(), packed.len());
    };
    // One of the two programs of `crates/setup`, without the user's name in it.
    let build = |name: &str, payload: Option<&Path>| {
        let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
        cargo.current_dir(&root);
        cargo.args(["build", "--release", "-p", "axelkeys-setup", "--bin", name, "--target-dir"]).arg(&target);
        let home = env::var("USERPROFILE").expect("USERPROFILE");
        let given = env::var("CARGO_ENCODED_RUSTFLAGS").ok();
        let flags = setup_flags(given.as_deref(), &env::var("RUSTFLAGS").unwrap_or_default(), &home);
        // The setup alone goes without the PE checksum: with it Microsoft, and with some builds
        // Trapmine too, flagged the 1.7.4 setup on VirusTotal; without it nobody did (25.12.2026).
        let flags: Vec<String> = flags.into_iter().filter(|f| !(name == "axelkeys-setup" && f.contains("/RELEASE"))).collect();
        cargo.env("RUSTC_BOOTSTRAP", "1");
        cargo.env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"));
        match payload {
            Some(p) => cargo.env("AXELKEYS_PAYLOAD", p),
            None => cargo.env_remove("AXELKEYS_PAYLOAD"),
        };
        assert!(cargo.status().expect("cargo").success(), "building {name} failed");
        fs::read(target.join("release").join(format!("{name}.exe"))).unwrap()
    };

    // The uninstaller of an earlier release while its code is the same, see `kept` in
    // train/build_release.py; otherwise a new one.
    let uninstaller = match env::var_os("AXELKEYS_UNINSTALLER") {
        Some(kept) => {
            let bytes = fs::read(kept).expect("AXELKEYS_UNINSTALLER");
            fs::write(target.join("release/uninstall.exe"), &bytes).unwrap();
            bytes
        }
        None => build("uninstall", None),
    };
    pack("uninstall", &uninstaller);
    let assets = root.join("crates/app/assets");
    pack("app", &bin);
    pack("model", &model);
    pack("keys", &fs::read(assets.join("keys.bin")).expect("keys.bin"));
    pack("texts", &fs::read(assets.join("texts.bin")).expect("texts.bin"));
    fs::write(payload.join("stamp.txt"), format!("{stamp} {}", model.len())).unwrap();
    let setup = build("axelkeys-setup", Some(&payload));
    fs::write(&dest, &setup).unwrap();
    println!("{}: {} bytes, the program {}, stamp {stamp}", dest.display(), setup.len(), bin.len());
}

/// The compiler flags of the setup and the uninstaller: the caller's own, then those a release must
/// not lose. 1.7.3 went out without Control Flow Guard in both, because RUSTFLAGS was set only for
/// the command that builds the program.
fn setup_flags(encoded: Option<&str>, plain: &str, home: &str) -> Vec<String> {
    let mut all: Vec<String> = match encoded {
        Some(e) => e.split('\x1f').filter(|f| !f.is_empty()).map(String::from).collect(),
        None => plain.split_whitespace().map(String::from).collect(),
    };
    let remap = format!("--remap-path-prefix={home}=");
    if !all.iter().any(|f| f.starts_with(&remap)) {
        all.push(format!("{remap}src"));
    }
    // The last `-C` of a kind wins, and the linker takes a repeated switch once.
    for f in ["-Ccontrol-flow-guard=yes", "-Clink-arg=/CETCOMPAT", "-Clink-arg=/RELEASE"] {
        all.push(f.into());
    }
    // No names of source files in the panic messages of these two.
    if !all.iter().any(|f| f.contains("location-detail")) {
        all.push("-Zlocation-detail=none".into());
    }
    all
}

/// xz at its strongest: the model comes out a fifth smaller than with LZMS. `quads`: the data is
/// mostly numbers laid out in fours, as in the model, which then comes out smaller still.
fn xz(data: &[u8], quads: bool) -> Vec<u8> {
    use std::io::Write;
    use xz2::stream::{Check, Filters, LzmaOptions, Stream};
    let mut how = LzmaOptions::new_preset(9 | 0x8000_0000).expect("xz preset");
    if quads {
        how.literal_context_bits(0).literal_position_bits(2).position_bits(2);
    }
    let mut filters = Filters::new();
    filters.lzma2(&how);
    let stream = Stream::new_stream_encoder(&filters, Check::Crc64).expect("xz");
    let mut e = xz2::write::XzEncoder::new_stream(Vec::new(), stream);
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a[0].as_str() {
        "count" => count(&a[1], &a[2..]),
        "encode" => encode(&a[1], &a[2], &a[3..]),
        "pack" => pack::pack(&a[1], &a[2], &a[3], &a[4]),
        "compact" => compact::compact(&a[1], &a[2], &a[3]),
        "weights" => compact::weights(&a[1], &a[2], &a[3], &a[4]),
        "installer" => installer(&a[1], &a[2], &a[3]),
        "names" => {
            let mut data = std::fs::read(&a[1]).unwrap();
            let n = engine::pack::name(&mut data, &std::fs::read_to_string(&a[2]).unwrap()).expect("bad model file");
            std::fs::write(a.get(3).unwrap_or(&a[1]), data).unwrap();
            println!("{n} names");
        }
        _ => panic!("count | encode | pack | compact | names | installer"),
    }
}

#[cfg(test)]
mod tests {
    use super::setup_flags;

    #[test]
    fn the_setup_never_loses_its_protection() {
        let has = |all: &[String], f: &str| all.iter().filter(|x| *x == f).count();
        for all in [
            setup_flags(None, "", "H"),
            setup_flags(None, "--remap-path-prefix=H=src -C control-flow-guard=no", "H"),
            setup_flags(Some("--remap-path-prefix=a b=c"), "-Cignored", "H"),
        ] {
            assert_eq!(all.iter().filter(|f| f.starts_with("--remap-path-prefix=H=")).count(), 1);
            assert_eq!(has(&all, "-Ccontrol-flow-guard=yes"), 1);
            assert_eq!(has(&all, "-Clink-arg=/CETCOMPAT"), 1);
            assert_eq!(has(&all, "-Zlocation-detail=none"), 1);
        }
        let encoded = setup_flags(Some("--remap-path-prefix=a b=c"), "-Cignored", "H");
        assert_eq!(encoded[0], "--remap-path-prefix=a b=c");
        assert!(!encoded.iter().any(|f| f == "-Cignored"));
    }
}
