//! The few vector loops the model spends its time in.
#[cfg(target_arch = "x86_64")]
use std::arch::x86_64::*;

#[inline]
fn wide() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// y = W x, W row-major.
pub fn matvec(w: &[f32], x: &[f32], y: &mut [f32]) {
    debug_assert_eq!(w.len(), x.len() * y.len());
    #[cfg(target_arch = "x86_64")]
    if wide() {
        return unsafe { matvec_avx(w, x, y) };
    }
    for (row, o) in w.chunks_exact(x.len()).zip(y) {
        *o = row.iter().zip(x).map(|(a, b)| a * b).sum();
    }
}

pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut y = [0.0];
    matvec(a, b, &mut y);
    y[0]
}

/// Vectors rounded to 15 bits, so that integer hardware can multiply them. The rounding is a
/// hundred times finer than that of the int8 rows they meet. Each vector has its own step.
#[derive(Default)]
pub struct Whole {
    n: usize,
    v: Vec<i16>,
    step: Vec<f32>,
}

impl Whole {
    /// How many vectors.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.step.len()
    }

    /// `x` holds one or more vectors of `n` numbers.
    pub fn new(x: &[f32], n: usize) -> Whole {
        let mut w = Whole::default();
        w.fill(x, n);
        w
    }

    /// Round `x` into this buffer, reusing its memory across calls.
    pub fn fill(&mut self, x: &[f32], n: usize) {
        self.n = n;
        self.v.resize(x.len(), 0);
        self.step.clear();
        self.step.reserve(x.len() / n);
        for (x, v) in x.chunks_exact(n).zip(self.v.chunks_exact_mut(n)) {
            let top = x.iter().fold(0f32, |m, v| m.max(v.abs()));
            let step = if top > 0.0 { top / 16383.0 } else { 1.0 };
            let by = step.recip();
            for (v, x) in v.iter_mut().zip(x) {
                // Never above 16383 in size, so the plain conversion is safe and quick.
                *v = (x * by + if *x < 0.0 { -0.5 } else { 0.5 }) as i32 as i16;
            }
            self.step.push(step);
        }
    }
}

/// For every int8 row `i` and every vector `k`: out[k * rows + i] = row . vector.
/// A row meets all the vectors at once, so it is fetched from memory a single time.
pub fn matmul_i8(rows: &[i8], x: &Whole, out: &mut [f32]) {
    let (n, many) = (x.n, x.step.len());
    if many == 0 {
        return;
    }
    let count = out.len() / many;
    assert!(rows.len() == n * count && out.len() == count * many && x.v.len() == n * many);
    #[cfg(target_arch = "x86_64")]
    if n.is_multiple_of(16) && wide() {
        let mut k = 0;
        while k + 4 <= many {
            unsafe { rows_avx::<4>(rows, x, k, out) };
            k += 4;
        }
        while k < many {
            unsafe { single_avx(rows, x, k, out) };
            k += 1;
        }
        return;
    }
    for k in 0..many {
        let v = &x.v[k * n..(k + 1) * n];
        for (row, o) in rows.chunks_exact(n).zip(&mut out[k * count..]) {
            *o = row.iter().zip(v).map(|(&a, &b)| a as i32 * b as i32).sum::<i32>() as f32 * x.step[k];
        }
    }
}

/// Safety: needs AVX2, a width that is a multiple of 16 and the sizes `matmul_i8` checks.
/// A sum stays below 2^31 for rows of up to 1024 numbers.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn rows_avx<const K: usize>(rows: &[i8], x: &Whole, from: usize, out: &mut [f32]) {
    let n = x.n;
    let count = rows.len() / n;
    unsafe {
        let v: [*const i16; K] = std::array::from_fn(|k| x.v.as_ptr().add((from + k) * n));
        for r in 0..count {
            let row = rows.as_ptr().add(r * n);
            let mut sum = [_mm256_setzero_si256(); K];
            let mut i = 0;
            while i < n {
                let q = _mm256_cvtepi8_epi16(_mm_loadu_si128(row.add(i).cast()));
                for k in 0..K {
                    let m = _mm256_madd_epi16(q, _mm256_loadu_si256(v[k].add(i).cast()));
                    sum[k] = _mm256_add_epi32(sum[k], m);
                }
                i += 16;
            }
            for k in 0..K {
                let h = _mm_add_epi32(_mm256_castsi256_si128(sum[k]), _mm256_extracti128_si256(sum[k], 1));
                let h = _mm_add_epi32(h, _mm_unpackhi_epi64(h, h));
                let h = _mm_add_epi32(h, _mm_shuffle_epi32(h, 1));
                *out.as_mut_ptr().add((from + k) * count + r) = _mm_cvtsi128_si32(h) as f32 * x.step[from + k];
            }
        }
    }
}

/// The same for a single vector: four rows side by side, so that no sum waits for the one before.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn single_avx(rows: &[i8], x: &Whole, k: usize, out: &mut [f32]) {
    let n = x.n;
    let count = rows.len() / n;
    let fours = count / 4 * 4;
    unsafe {
        let v = x.v.as_ptr().add(k * n);
        let to = out.as_mut_ptr().add(k * count);
        let step = _mm_set1_ps(x.step[k]);
        for r in (0..fours).step_by(4) {
            let row: [*const i8; 4] = std::array::from_fn(|i| rows.as_ptr().add((r + i) * n));
            let mut sum = [_mm256_setzero_si256(); 4];
            for i in (0..n).step_by(16) {
                let x = _mm256_loadu_si256(v.add(i).cast());
                for (sum, row) in sum.iter_mut().zip(row) {
                    let q = _mm256_cvtepi8_epi16(_mm_loadu_si128(row.add(i).cast()));
                    *sum = _mm256_add_epi32(*sum, _mm256_madd_epi16(q, x));
                }
            }
            let s = _mm256_hadd_epi32(_mm256_hadd_epi32(sum[0], sum[1]), _mm256_hadd_epi32(sum[2], sum[3]));
            let s = _mm_add_epi32(_mm256_castsi256_si128(s), _mm256_extracti128_si256(s, 1));
            _mm_storeu_ps(to.add(r), _mm_mul_ps(_mm_cvtepi32_ps(s), step));
        }
        for r in fours..count {
            let row = &rows[r * n..(r + 1) * n];
            let sum: i32 = row.iter().enumerate().map(|(i, &q)| q as i32 * *v.add(i) as i32).sum();
            *to.add(r) = sum as f32 * x.step[k];
        }
    }
}

/// What the sixteen values of half a byte stand for: close together near zero, where most of the
/// numbers are, and wide apart at the ends (the best levels for normally spread numbers).
pub const LEVELS: [i8; 16] = [-127, -97, -75, -58, -44, -31, -18, -6, 6, 18, 31, 44, 58, 75, 97, 127];

/// The product of the vector with one row of four-bit numbers, two in a byte.
pub fn dot_i4(row: &[u8], x: &Whole) -> f32 {
    assert!(x.step.len() == 1 && x.v.len() == row.len() * 2);
    #[cfg(target_arch = "x86_64")]
    if row.len().is_multiple_of(16) && wide() {
        return unsafe { dot_i4_avx(row, &x.v) } as f32 * x.step[0];
    }
    let numbers = row.iter().flat_map(|b| [LEVELS[(b & 15) as usize] as i32, LEVELS[(b >> 4) as usize] as i32]);
    numbers.zip(&x.v).map(|(a, &b)| a * b as i32).sum::<i32>() as f32 * x.step[0]
}

/// Safety: needs AVX2, a row of a multiple of 16 bytes and a vector twice as long.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn dot_i4_avx(row: &[u8], v: &[i16]) -> i32 {
    let (low, levels) = (_mm_set1_epi8(15), unsafe { _mm_loadu_si128(LEVELS.as_ptr().cast()) });
    let mut sum = _mm256_setzero_si256();
    for (i, b) in row.as_chunks::<16>().0.iter().enumerate() {
        unsafe {
            let b = _mm_loadu_si128(b.as_ptr().cast());
            let half = |b| _mm_shuffle_epi8(levels, _mm_and_si128(b, low));
            let (a, b) = (half(b), half(_mm_srli_epi16::<4>(b)));
            let to = v.as_ptr().add(i * 32);
            for (k, q) in [_mm_unpacklo_epi8(a, b), _mm_unpackhi_epi8(a, b)].into_iter().enumerate() {
                let q = _mm256_cvtepi8_epi16(q);
                sum = _mm256_add_epi32(sum, _mm256_madd_epi16(q, _mm256_loadu_si256(to.add(k * 16).cast())));
            }
        }
    }
    let h = _mm_add_epi32(_mm256_castsi256_si128(sum), _mm256_extracti128_si256(sum, 1));
    let h = _mm_add_epi32(h, _mm_unpackhi_epi64(h, h));
    _mm_cvtsi128_si32(_mm_add_epi32(h, _mm_shuffle_epi32(h, 1)))
}

pub fn axpy(a: f32, x: &[f32], y: &mut [f32]) {
    for (o, v) in y.iter_mut().zip(x) {
        *o += a * v;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx")]
fn sum8(v: __m256) -> f32 {
    let q = _mm_add_ps(_mm256_castps256_ps128(v), _mm256_extractf128_ps(v, 1));
    let d = _mm_add_ps(q, _mm_movehl_ps(q, q));
    _mm_cvtss_f32(_mm_add_ss(d, _mm_shuffle_ps(d, d, 1)))
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn matvec_avx(w: &[f32], x: &[f32], y: &mut [f32]) {
    let n = x.len();
    for (row, o) in w.chunks_exact(n).zip(y) {
        let (r, p) = (row.as_ptr(), x.as_ptr());
        let (mut a, mut b) = (_mm256_setzero_ps(), _mm256_setzero_ps());
        let mut i = 0;
        unsafe {
            while i + 16 <= n {
                a = _mm256_fmadd_ps(_mm256_loadu_ps(r.add(i)), _mm256_loadu_ps(p.add(i)), a);
                b = _mm256_fmadd_ps(_mm256_loadu_ps(r.add(i + 8)), _mm256_loadu_ps(p.add(i + 8)), b);
                i += 16;
            }
        }
        let mut s = sum8(_mm256_add_ps(a, b));
        while i < n {
            s += row[i] * x[i];
            i += 1;
        }
        *o = s;
    }
}

/// What a word must be like to be worth comparing letter by letter.
pub struct Sieve {
    /// The letters typed; how many of them the word may lack and how many others it may have.
    pub letters: u32,
    pub lacks: u32,
    pub others: u32,
    /// The shortest and the longest length.
    pub from: u8,
    pub to: u8,
}

impl Sieve {
    fn passes(&self, letters: u32, len: u8) -> bool {
        (self.letters & !letters).count_ones() <= self.lacks
            && (letters & !self.letters).count_ones() <= self.others
            && (self.from..=self.to).contains(&len)
    }
}

/// Calls `found` for every word that passes; `sets` are the letters of the words, `lens` the lengths.
pub fn sift(sets: &[u32], lens: &[u8], sieve: &Sieve, found: &mut dyn FnMut(usize)) {
    assert_eq!(sets.len(), lens.len());
    #[cfg(target_arch = "x86_64")]
    if wide() {
        return unsafe { sift_avx(sets, lens, sieve, found) };
    }
    for (i, (s, l)) in sets.iter().zip(lens).enumerate() {
        if sieve.passes(*s, *l) {
            found(i);
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,popcnt")]
unsafe fn sift_avx(sets: &[u32], lens: &[u8], sieve: &Sieve, found: &mut dyn FnMut(usize)) {
    // How many bits half a byte has.
    let bits = _mm256_setr_epi8(
        0, 1, 1, 2, 1, 2, 2, 3, 1, 2, 2, 3, 2, 3, 3, 4, 0, 1, 1, 2, 1, 2, 2, 3, 1, 2, 2, 3, 2, 3, 3, 4,
    );
    let low = _mm256_set1_epi8(15);
    let ones = |x: __m256i| {
        let n = _mm256_add_epi8(
            _mm256_shuffle_epi8(bits, _mm256_and_si256(x, low)),
            _mm256_shuffle_epi8(bits, _mm256_and_si256(_mm256_srli_epi16::<4>(x), low)),
        );
        _mm256_madd_epi16(_mm256_maddubs_epi16(n, _mm256_set1_epi8(1)), _mm256_set1_epi16(1))
    };
    let want = _mm256_set1_epi32(sieve.letters as i32);
    let (lacks, others) = (_mm256_set1_epi32(sieve.lacks as i32), _mm256_set1_epi32(sieve.others as i32));
    let (from, span) = (_mm_set1_epi8(sieve.from as i8), _mm_set1_epi8(sieve.to.saturating_sub(sieve.from) as i8));
    let (blocks, rest) = sets.as_chunks::<8>();
    let (sizes, _) = lens.as_chunks::<8>();
    for (i, (b, l)) in blocks.iter().zip(sizes).enumerate() {
        let l = _mm_sub_epi8(unsafe { _mm_loadl_epi64(l.as_ptr().cast()) }, from);
        let fits = _mm_movemask_epi8(_mm_cmpeq_epi8(_mm_min_epu8(l, span), l)) & 255;
        if fits == 0 {
            continue;
        }
        let b = unsafe { _mm256_loadu_si256(b.as_ptr().cast()) };
        let out = _mm256_or_si256(
            _mm256_cmpgt_epi32(ones(_mm256_andnot_si256(b, want)), lacks),
            _mm256_cmpgt_epi32(ones(_mm256_andnot_si256(want, b)), others),
        );
        let mut pass = !_mm256_movemask_ps(_mm256_castsi256_ps(out)) & fits;
        while pass != 0 {
            found(i * 8 + pass.trailing_zeros() as usize);
            pass &= pass - 1;
        }
    }
    let done = blocks.len() * 8;
    for (i, s) in rest.iter().enumerate() {
        if sieve.passes(*s, lens[done + i]) {
            found(done + i);
        }
    }
}

/// Sum of exp(y - top), where no `y` is above `top`.
pub fn sum_exp(y: &[f32], top: f32) -> f32 {
    #[cfg(target_arch = "x86_64")]
    if wide() {
        return unsafe { sum_exp_avx(y, top) };
    }
    y.iter().map(|x| (x - top).exp()).sum()
}

/// exp(x) = 2^n * exp(r) with |r| <= ln2 / 2 and a polynomial for the rest, good to 1e-7 or so.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn sum_exp_avx(y: &[f32], top: f32) -> f32 {
    let c = |v: f32| _mm256_set1_ps(v);
    let mut sums = [_mm256_setzero_ps(); 2];
    let (blocks, rest) = y.as_chunks::<8>();
    for (i, b) in blocks.iter().enumerate() {
        let x = _mm256_max_ps(_mm256_sub_ps(unsafe { _mm256_loadu_ps(b.as_ptr()) }, c(top)), c(-80.0));
        let n = _mm256_round_ps::<{ _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC }>(_mm256_mul_ps(x, c(std::f32::consts::LOG2_E)));
        let r = _mm256_fnmadd_ps(n, c(0.693_359_4), x);
        let r = _mm256_fnmadd_ps(n, c(-2.121_944_4e-4), r);
        let mut p = c(1.0 / 720.0);
        for k in [1.0 / 120.0, 1.0 / 24.0, 1.0 / 6.0, 0.5, 1.0, 1.0] {
            p = _mm256_fmadd_ps(p, r, c(k));
        }
        let power = _mm256_slli_epi32::<23>(_mm256_add_epi32(_mm256_cvtps_epi32(n), _mm256_set1_epi32(127)));
        sums[i % 2] = _mm256_fmadd_ps(p, _mm256_castsi256_ps(power), sums[i % 2]);
    }
    sum8(_mm256_add_ps(sums[0], sums[1])) + rest.iter().map(|x| (x - top).exp()).sum::<f32>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_numbers_are_as_good_as_fractions() {
        let mut seed = 7u32;
        let mut next = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 16) as f32 / 32768.0 - 1.0
        };
        let (n, count, many) = (256, 37, 6);
        let rows: Vec<i8> = (0..n * count).map(|_| (next() * 127.0) as i8).collect();
        let x: Vec<f32> = (0..n * many).map(|_| next() * 3.0).collect();
        let mut out = vec![0.0; count * many];
        matmul_i8(&rows, &Whole::new(&x, n), &mut out);
        for k in 0..many {
            for r in 0..count {
                let want: f32 = (0..n).map(|i| rows[r * n + i] as f32 * x[k * n + i]).sum();
                assert!((out[k * count + r] - want).abs() < 0.6, "{} {want}", out[k * count + r]);
            }
        }
        // One vector takes a way of its own.
        let mut one = vec![0.0; count];
        matmul_i8(&rows, &Whole::new(&x[..n], n), &mut one);
        assert_eq!(one, out[..count]);
        let sets: Vec<u32> = (0..203).map(|_| (next() * 1e9) as i32 as u32 & 0xffff).collect();
        let lens: Vec<u8> = (0..203).map(|i| (i * 7 % 23) as u8).collect();
        let sieve = Sieve { letters: 0x3a5c, lacks: 4, others: 3, from: 5, to: 14 };
        let mut found = vec![];
        sift(&sets, &lens, &sieve, &mut |i| found.push(i));
        let want: Vec<usize> = (0..203).filter(|&i| sieve.passes(sets[i], lens[i])).collect();
        assert!(!want.is_empty() && found == want);
        let half: Vec<u8> = (0..n / 2).map(|_| ((next() + 1.0) * 127.9) as u8).collect();
        let level = |i: usize| LEVELS[(half[i / 2] >> (i % 2 * 4) & 15) as usize] as f32;
        let want: f32 = (0..n).map(|i| level(i) * x[i]).sum();
        assert!((dot_i4(&half, &Whole::new(&x[..n], n)) - want).abs() < 0.6);
        let y: Vec<f32> = (0..1003).map(|i| -(i as f32) * 0.03).collect();
        let want: f32 = y.iter().map(|x| x.exp()).sum();
        assert!((sum_exp(&y, 0.0) / want - 1.0).abs() < 1e-5);
        // The narrow way for processors without AVX2 and for tiny tests.
        let mut out = [0.0];
        matmul_i8(&[1, -2, 3], &Whole::new(&[1.0, 2.0, 0.5], 3), &mut out);
        assert!((out[0] + 1.5).abs() < 1e-3);
    }

    #[test]
    fn whole_fill_matches_new_and_reuses_buffers() {
        let mut w = Whole::default();
        let big: Vec<f32> = (0..64).map(|i| (i as f32 - 31.5) * 0.1).collect();
        let small: Vec<f32> = (0..16).map(|i| (i as f32 - 7.0) * 0.25).collect();
        w.fill(&big, 16);
        let fresh = Whole::new(&big, 16);
        assert_eq!((w.n, &w.v, &w.step), (fresh.n, &fresh.v, &fresh.step));
        let cap = (w.v.capacity(), w.step.capacity());
        w.fill(&small, 8);
        let fresh_small = Whole::new(&small, 8);
        assert_eq!((w.n, &w.v, &w.step), (fresh_small.n, &fresh_small.v, &fresh_small.step));
        assert_eq!((w.v.capacity(), w.step.capacity()), cap);
    }
}
