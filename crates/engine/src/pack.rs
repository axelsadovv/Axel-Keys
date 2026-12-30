//! The model file: a section table followed by raw sections. Big sections stay where they are
//! (inside the executable), so Windows only loads the pages that are really touched.

use crate::vocab;
use std::collections::BTreeMap;

pub const MAGIC: &[u8; 8] = b"AXELKEY2";
/// Files right after training, before `prep` packs them for the program.
const RAW: &[u8; 8] = b"AXELKEY1";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum Sec {
    /// vocab, d, layers, heads, ff, ctx, bits of the matrices: as u32
    Config = 0,
    Words,
    WordOffsets,
    Flags,
    LogCount,
    Sorted,
    Emb,
    EmbScale,
    Bias,
    Dense,
    Valid,
    Yo,
    Trigram,
    Forced,
    // Worked out from the others by `write`, so that the program has nothing to prepare or keep
    // in memory of its own. The words themselves lie in alphabetical order.
    /// Place of each word in that order.
    Rank,
    Letters,
    Lens,
    Marks,
    /// Vectors of the rare words, two numbers in a byte.
    Emb4,
}
const SECTIONS: usize = 19;

pub struct Pack(&'static [u8], [(usize, usize); SECTIONS]);

impl Pack {
    pub fn open(data: &'static [u8]) -> Option<Pack> {
        let sections = match data.get(..8)? {
            m if m == MAGIC => SECTIONS,
            m if m == RAW => 14,
            _ => return None,
        };
        let mut t = [(0, 0); SECTIONS];
        for (i, e) in t.iter_mut().enumerate().take(sections) {
            let p = 8 + i * 16;
            let at = u64::from_le_bytes(data.get(p..p + 8)?.try_into().ok()?) as usize;
            let len = u64::from_le_bytes(data.get(p + 8..p + 16)?.try_into().ok()?) as usize;
            data.get(at..at.checked_add(len)?)?;
            *e = (at, len);
        }
        Some(Pack(data, t))
    }
    pub fn raw(&self, s: Sec) -> &'static [u8] {
        let (at, len) = self.1[s as usize];
        &self.0[at..at + len]
    }
    /// Packed sections are aligned inside the exe. Keep an owned fallback for unaligned readers.
    pub(crate) fn numbers<T: bytemuck::Pod>(
        bytes: &'static [u8],
        decode: impl Fn(&[u8]) -> T,
    ) -> std::borrow::Cow<'static, [T]> {
        #[cfg(target_endian = "little")]
        if let Ok(values) = bytemuck::try_cast_slice(bytes) {
            return std::borrow::Cow::Borrowed(values);
        }
        std::borrow::Cow::Owned(bytes.chunks_exact(size_of::<T>()).map(decode).collect())
    }
    pub fn u32s(&self, s: Sec) -> Vec<u32> {
        self.raw(s).chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
    }
    pub fn f32s(&self, s: Sec) -> Vec<f32> {
        self.raw(s).chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect()
    }
}

/// Put the words into alphabetical order and note what the search asks about each of them.
fn index(all: &mut BTreeMap<u32, Vec<u8>>) {
    let get = |s: Sec| all.get(&(s as u32)).map_or(&[][..], |v| v);
    let ints = |s: Sec| -> Vec<u32> { get(s).as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect() };
    let bytes = |v: &[u32]| -> Vec<u8> { v.iter().flat_map(|x| x.to_le_bytes()).collect() };
    let (text, offs, sorted) = (get(Sec::Words), ints(Sec::WordOffsets), ints(Sec::Sorted));
    let valid = fst::Set::new(get(Sec::Valid)).ok();
    let habits: rustc_hash::FxHashSet<&str> = std::str::from_utf8(get(Sec::Forced))
        .unwrap()
        .lines()
        .filter_map(|l| l.split_once("\t~").map(|x| x.0))
        .collect();
    // Lists of pairs are searched by halving, so they are sorted. The last of equal keys counts.
    let pairs = |s: Sec| -> Vec<u8> {
        let lines = std::str::from_utf8(get(s)).unwrap().lines().filter_map(|l| l.split_once('\t'));
        let sorted: BTreeMap<&str, &str> = lines.collect();
        sorted.iter().flat_map(|(k, v)| format!("{k}\t{v}\n").into_bytes()).collect()
    };
    let (yo, forced) = (pairs(Sec::Yo), pairs(Sec::Forced));
    let (mut words, mut places, mut rank) = (vec![], vec![0u32], vec![0u32; sorted.len()]);
    let (mut letters, mut lens, mut marks) = (vec![], vec![], vec![]);
    for (n, &i) in sorted.iter().enumerate() {
        let w = std::str::from_utf8(&text[offs[i as usize] as usize..offs[i as usize + 1] as usize]).unwrap();
        words.extend_from_slice(w.as_bytes());
        places.push(words.len() as u32);
        rank[i as usize] = n as u32;
        letters.push(w.chars().map(|c| vocab::bit(vocab::code(c))).fold(0, |a, b| a | b));
        lens.push(w.chars().count().min(255) as u8);
        let mark = |on: bool, m: u8| if on { m } else { 0 };
        marks.push(
            mark(crate::style::sensitive(w), vocab::RUDE)
                | mark(valid.as_ref().is_some_and(|v| vocab::valid(v, w)), vocab::VALID)
                | mark(habits.contains(w), vocab::HABIT),
        );
    }
    for (s, v) in [
        (Sec::Words, words),
        (Sec::Yo, yo),
        (Sec::Forced, forced),
        (Sec::WordOffsets, bytes(&places)),
        (Sec::Rank, bytes(&rank)),
        (Sec::Letters, bytes(&letters)),
        (Sec::Lens, lens),
        (Sec::Marks, marks),
    ] {
        all.insert(s as u32, v);
    }
}

/// The finished file. Words come in the order of their ids, as training leaves them.
pub fn write(sections: &[(Sec, Vec<u8>)]) -> Vec<u8> {
    let mut all: BTreeMap<u32, Vec<u8>> = sections.iter().map(|(s, v)| (*s as u32, v.clone())).collect();
    index(&mut all);
    join(MAGIC, &all)
}

/// A finished file again, from the sections of a finished one: the words are in order already.
pub fn rewrite(sections: &[(Sec, Vec<u8>)]) -> Vec<u8> {
    join(MAGIC, &sections.iter().map(|(s, v)| (*s as u32, v.clone())).collect())
}

/// Say anew which words are names: lines `word<tab>1` (always) or `word<tab>4` (depends on the text).
/// Everything else in the file stays as it is.
pub fn name(data: &mut [u8], names: &str) -> Option<usize> {
    let fixed: &'static [u8] = Box::leak(data.to_vec().into_boxed_slice());
    let pack = Pack::open(fixed)?;
    let words = vocab::Vocab::load(&pack);
    let (at, len) = pack.1[Sec::Flags as usize];
    let flags = &mut data[at..at + len];
    for f in flags.iter_mut().filter(|f| matches!(**f, vocab::CAPITALISED | vocab::PERHAPS_NAME)) {
        *f = 0;
    }
    let mut n = 0;
    for (word, flag) in names.lines().filter_map(|l| l.split_once('\t')) {
        let (Some(id), Ok(flag)) = (words.id(word), flag.trim().parse()) else { continue };
        let f = &mut flags[(id - crate::token::FIRST_WORD) as usize];
        if *f == 0 {
            *f = flag;
            n += 1;
        }
    }
    Some(n)
}

/// The same sections as training leaves them, for `prep compact`.
pub fn write_raw(sections: &[(Sec, Vec<u8>)]) -> Vec<u8> {
    join(RAW, &sections.iter().map(|(s, v)| (*s as u32, v.clone())).collect())
}

fn join(magic: &[u8; 8], sections: &BTreeMap<u32, Vec<u8>>) -> Vec<u8> {
    let count = if magic == RAW { 14 } else { SECTIONS };
    let mut out = vec![0u8; 8 + count * 16];
    out[..8].copy_from_slice(magic);
    for (s, data) in sections {
        out.resize(out.len().next_multiple_of(64), 0);
        let p = 8 + *s as usize * 16;
        let at = out.len() as u64;
        out[p..p + 8].copy_from_slice(&at.to_le_bytes());
        out[p + 8..p + 16].copy_from_slice(&(data.len() as u64).to_le_bytes());
        out.extend_from_slice(data);
    }
    out
}
