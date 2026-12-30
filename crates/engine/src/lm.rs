//! The word model: a small causal transformer that remembers what it already read,
//! so each new word costs one step instead of a whole pass.
//!
//! It reads two kinds of files. The classic one has learned places, squared-ReLU layers and as many
//! key heads as query heads. The other (WordLM by Bromnza and Helix611) turns queries and keys by
//! their place (RoPE), shares each key head between several query heads (GQA), normalizes queries
//! and keys, and has SwiGLU layers. Everything else is the same, so the weights can be replaced by
//! another file of the same kind.
use crate::pack::{Pack, Sec};
use crate::simd::*;
use std::sync::Arc;
type Weights = std::borrow::Cow<'static, [f32]>;

fn weights(bytes: &'static [u8]) -> Weights {
    Pack::numbers(bytes, |v| f32::from_le_bytes(v.try_into().unwrap()))
}

/// Full numbers of the older files, or int8 rows with a step of their own.
enum Matrix {
    Full(Weights),
    Small(&'static [i8], Weights),
}

impl Matrix {
    /// Several inputs at once, one after another in `input`.
    fn apply(&self, input: &[f32], width: usize, output: &mut [f32]) {
        let many = input.len() / width;
        let rows = output.len() / many;
        match self {
            Self::Full(w) => {
                for (x, y) in input.chunks_exact(width).zip(output.chunks_exact_mut(rows)) {
                    matvec(w, x, y);
                }
            }
            Self::Small(w, step) => {
                matmul_i8(w, &Whole::new(input, width), output);
                for y in output.chunks_exact_mut(rows) {
                    y.iter_mut().zip(step.iter()).for_each(|(y, s)| *y *= s);
                }
            }
        }
    }
}

fn small(bytes: &'static [u8]) -> &'static [i8] {
    bytemuck::cast_slice(bytes)
}

/// A vector for every word: int8 for the frequent ones, half as many bits for the long tail.
#[derive(Clone)]
struct Vectors {
    d: usize,
    common: &'static [i8],
    /// Two numbers in a byte, the first in the low half. `LEVELS` says what they mean.
    rare: &'static [u8],
}

impl Vectors {
    /// How many words have full vectors.
    fn split(&self) -> usize {
        self.common.len() / self.d
    }

    fn unpack(&self, rows: std::ops::Range<usize>) -> Vec<i8> {
        let bytes = &self.rare[rows.start * self.d / 2..rows.end * self.d / 2];
        bytes.iter().flat_map(|b| [LEVELS[(b & 15) as usize], LEVELS[(b >> 4) as usize]]).collect()
    }

    /// Products of the words from `from` on with every hidden vector, as `matmul_i8` lays them.
    fn times(&self, from: usize, h: &Whole, out: &mut [f32]) {
        let n = out.len() / h.len();
        let (d, split) = (self.d, self.split());
        if from + n <= split {
            matmul_i8(&self.common[from * d..(from + n) * d], h, out);
        } else if from >= split {
            matmul_i8(&self.unpack(from - split..from - split + n), h, out);
        } else {
            let mut rows = self.common[from * d..].to_vec();
            rows.extend(self.unpack(0..from + n - split));
            matmul_i8(&rows, h, out);
        }
    }
}

/// The sizes written in the file.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub vocab: usize,
    pub d: usize,
    pub layers: usize,
    pub heads: usize,
    pub ff: usize,
    pub ctx: usize,
    /// The matrices are int8 rows with a step each.
    pub compact: bool,
    /// Key heads of the rotary model; none in the classic one.
    pub kv_heads: Option<usize>,
    pub theta: f32,
}

/// One part of the dense weights, in the order of the file.
pub struct Part {
    pub rows: usize,
    pub width: usize,
    /// A matrix may be stored as int8, the rest always stays as it is.
    pub matrix: bool,
}

impl Shape {
    pub fn read(config: &[u32]) -> Shape {
        let n = |i: usize| config[i] as usize;
        Shape {
            vocab: n(0),
            d: n(1),
            layers: n(2),
            heads: n(3),
            ff: n(4),
            ctx: n(5),
            compact: config.get(6) == Some(&8),
            kv_heads: config.get(7).map(|&v| v as usize).filter(|&v| v > 0),
            theta: config.get(8).map_or(10_000.0, |&v| v as f32),
        }
    }

    /// Numbers of one query head.
    fn head(&self) -> usize {
        self.d / self.heads
    }

    /// Numbers of the keys (and of the values) of one word.
    fn kv(&self) -> usize {
        self.kv_heads.map_or(self.d, |k| k * self.head())
    }

    pub fn parts(&self) -> Vec<Part> {
        let Shape { d, ff, ctx, layers, .. } = *self;
        let vector = |width| Part { rows: 1, width, matrix: false };
        let matrix = |rows, width| Part { rows, width, matrix: true };
        let rotary = self.kv_heads.is_some();
        let mut all = vec![];
        if !rotary {
            all.push(vector(ctx * d));
        }
        for _ in 0..layers {
            all.extend([vector(d), vector(d)]);
            if rotary {
                all.extend([vector(self.head()), vector(self.head())]);
            }
            all.extend([matrix(d + 2 * self.kv(), d), matrix(d, d)]);
            if rotary {
                all.extend([matrix(2 * ff, d), matrix(d, ff)]);
            } else {
                all.extend([matrix(ff, d), vector(ff), matrix(d, ff)]);
            }
        }
        all.push(vector(d));
        all
    }
}

/// How a word learns its place in the text.
enum Places {
    /// A vector added to the word's own.
    Learned(Weights),
    /// Queries and keys are turned by it: cosine and sine for every place and pair of numbers.
    Rotary(Vec<f32>, Vec<f32>),
}

impl Places {
    fn rotary(s: &Shape) -> Places {
        let half = s.head() / 2;
        let angle = |t: usize, i: usize| t as f32 * s.theta.powf(-((2 * i) as f32) / s.head() as f32);
        let all = || (0..s.ctx).flat_map(move |t| (0..half).map(move |i| angle(t, i)));
        Places::Rotary(all().map(f32::cos).collect(), all().map(f32::sin).collect())
    }
}

/// Turn neighbouring pairs of numbers by the angles of place `t`.
fn turn(x: &mut [f32], cos: &[f32], sin: &[f32], t: usize) {
    let from = t * x.len() / 2;
    for ((pair, c), s) in x.chunks_exact_mut(2).zip(&cos[from..]).zip(&sin[from..]) {
        let (a, b) = (pair[0], pair[1]);
        pair[0] = a * c - b * s;
        pair[1] = b * c + a * s;
    }
}

#[derive(Clone)]
pub struct Lm {
    pub vocab: usize,
    pub d: usize,
    layers: usize,
    heads: usize,
    ff: usize,
    pub ctx: usize,
    /// Numbers of the keys (and of the values) of one word: `d`, or less with shared key heads.
    kv: usize,
    emb: Vectors,
    // Training borrows the frozen network from another thread, without copying these buffers.
    scale: Arc<Weights>,
    bias: Arc<Weights>,
    places: Arc<Places>,
    blocks: Arc<Vec<Block>>,
    norm: Arc<Weights>,
}
struct Block {
    n1: Weights,
    n2: Weights,
    /// Gains of the queries' and the keys' own normalization, in the rotary model.
    qk: Option<(Weights, Weights)>,
    qkv: Matrix,
    out: Matrix,
    /// Into the middle layer; in SwiGLU the gate comes first, then what it lets through.
    up: Matrix,
    /// Added before the squared ReLU of the classic model; empty for SwiGLU.
    up_bias: Weights,
    down: Matrix,
}

/// Cached keys and values for the words read so far.
pub struct LmState {
    origin: usize,
    tokens: Vec<u32>,
    k: Vec<Vec<f32>>,
    v: Vec<Vec<f32>>,
    hidden: Vec<f32>,
}

fn rms(x: &[f32], g: &[f32], out: &mut [f32]) {
    let s = (dot(x, x) / x.len() as f32 + 1e-5).sqrt().recip();
    for ((o, v), g) in out.iter_mut().zip(x).zip(g) {
        *o = v * s * g;
    }
}

impl Lm {
    pub fn load(p: &Pack) -> Lm {
        let shape = Shape::read(&p.u32s(Sec::Config));
        let Shape { vocab, d, layers, heads, ff, ctx, compact, .. } = shape;
        let rotary = shape.kv_heads.is_some();
        let dense = p.raw(Sec::Dense);
        let mut at = 0;
        let mut take = |bytes: usize| {
            at += bytes;
            &dense[at - bytes..at]
        };
        let mut parts = shape.parts().into_iter();
        let mut next = || {
            let part = parts.next().unwrap();
            let n = part.rows * part.width;
            if part.matrix && compact {
                let step = weights(take(part.rows * 4));
                Matrix::Small(small(take(n)), step)
            } else {
                Matrix::Full(weights(take(n * 4)))
            }
        };
        let vector = |m: Matrix| match m {
            Matrix::Full(w) => w,
            Matrix::Small(..) => unreachable!("vectors are never packed"),
        };
        let places = if rotary { Places::rotary(&shape) } else { Places::Learned(vector(next())) };
        let blocks = (0..layers)
            .map(|_| {
                let (n1, n2) = (vector(next()), vector(next()));
                let qk = rotary.then(|| (vector(next()), vector(next())));
                let (qkv, out, up) = (next(), next(), next());
                let up_bias = if rotary { Weights::default() } else { vector(next()) };
                Block { n1, n2, qk, qkv, out, up, up_bias, down: next() }
            })
            .collect();
        let norm = vector(next());
        let emb = Vectors { d, common: small(p.raw(Sec::Emb)), rare: p.raw(Sec::Emb4) };
        Lm {
            vocab,
            d,
            layers,
            heads,
            ff,
            ctx,
            kv: shape.kv(),
            emb,
            scale: Arc::new(weights(p.raw(Sec::EmbScale))),
            bias: Arc::new(weights(p.raw(Sec::Bias))),
            places: Arc::new(places),
            blocks: Arc::new(blocks),
            norm: Arc::new(norm),
        }
    }

    /// Whether this is the model the trained layers on top of it were made for.
    pub fn classic(&self) -> bool {
        matches!(*self.places, Places::Learned(_))
    }

    pub fn state(&self) -> LmState {
        LmState {
            origin: 0,
            tokens: vec![],
            k: vec![vec![0.0; self.ctx * self.kv]; self.layers],
            v: vec![vec![0.0; self.ctx * self.kv]; self.layers],
            hidden: vec![0.0; self.ctx * self.d],
        }
    }

    pub fn vector(&self, id: u32, out: &mut [f32]) {
        let (i, s) = (id as usize, self.scale[id as usize]);
        let split = self.emb.split();
        if i < split {
            for (o, &q) in out.iter_mut().zip(&self.emb.common[i * self.d..]) {
                *o = q as f32 * s;
            }
        } else {
            for (o, q) in out.iter_mut().zip(self.emb.unpack(i - split..i - split + 1)) {
                *o = q as f32 * s;
            }
        }
    }

    /// The word's vector as the first layer takes it, for place `t`.
    fn enter(&self, token: u32, t: usize, x: &mut [f32]) {
        let s = (self.d as f32).sqrt();
        self.vector(token, x);
        match &*self.places {
            Places::Learned(pos) => x.iter_mut().zip(&pos[t * self.d..]).for_each(|(x, p)| *x = *x * s + p),
            Places::Rotary(..) => x.iter_mut().for_each(|x| *x *= s),
        }
    }

    /// Ready the queries and keys of the word at place `t`, as `qkv` holds them one after another.
    fn aim(&self, b: &Block, qkv: &mut [f32], t: usize, scratch: &mut [f32]) {
        let (Places::Rotary(cos, sin), Some((q_norm, k_norm))) = (&*self.places, &b.qk) else { return };
        let (q, rest) = qkv.split_at_mut(self.d);
        for (x, gain) in [(q, q_norm), (&mut rest[..self.kv], k_norm)] {
            for x in x.chunks_exact_mut(gain.len()) {
                scratch[..x.len()].copy_from_slice(x);
                rms(&scratch[..x.len()], gain, x);
                turn(x, cos, sin, t);
            }
        }
    }

    /// The middle layer's activation, in place. Returns what goes down: `ff` numbers for every word.
    fn fire<'a>(&self, b: &Block, up: &'a mut [f32]) -> &'a [f32] {
        let ff = self.ff;
        if self.classic() {
            for up in up.chunks_exact_mut(ff) {
                for (u, b) in up.iter_mut().zip(b.up_bias.iter()) {
                    let r = (*u + b).max(0.0);
                    *u = r * r;
                }
            }
            return up;
        }
        let many = up.len() / (2 * ff);
        for j in 0..many {
            for i in 0..ff {
                let (gate, pass) = (up[j * 2 * ff + i], up[j * 2 * ff + ff + i]);
                up[j * ff + i] = gate / (1.0 + (-gate).exp()) * pass;
            }
        }
        &up[..many * ff]
    }

    /// Attention of one word, its queries in `q`, over the words up to place `w.len() - 1`.
    fn look<'a>(&self, q: &[f32], w: &mut [f32], kv: impl Fn(usize) -> (&'a [f32], &'a [f32]), out: &mut [f32]) {
        let hd = self.d / self.heads;
        let root = (hd as f32).sqrt().recip();
        let share = self.heads / (self.kv / hd);
        for h in 0..self.heads {
            let (r, s) = (h * hd..(h + 1) * hd, h / share * hd..(h / share + 1) * hd);
            let word = |i: usize| {
                let (k, v) = kv(i);
                (&k[s.clone()], &v[s.clone()])
            };
            attend(&q[r.clone()], w, root, word, &mut out[r]);
        }
    }

    /// Hidden vectors, ready to be asked about words.
    pub fn whole(&self, h: &[f32]) -> Whole {
        Whole::new(h, self.d)
    }

    pub fn logit(&self, h: &Whole, id: u32) -> f32 {
        let i = id as usize;
        let split = self.emb.split();
        let y = if i < split {
            let mut y = [0.0];
            self.emb.times(i, h, &mut y);
            y[0]
        } else {
            dot_i4(&self.emb.rare[(i - split) * self.d / 2..(i - split + 1) * self.d / 2], h)
        };
        y * self.scale[i] + self.bias[i]
    }

    /// Scores of ids 0..n (the most frequent ones).
    pub fn head(&self, h: &Whole, n: usize) -> Vec<f32> {
        self.part(h, 0, n.min(self.vocab))
    }

    /// Scores of `n` words starting at id `from`, for each of the hidden vectors.
    pub fn part(&self, h: &Whole, from: usize, n: usize) -> Vec<f32> {
        let mut y = vec![0.0; n * h.len()];
        self.emb.times(from, h, &mut y);
        for y in y.chunks_exact_mut(n) {
            for ((y, s), b) in y.iter_mut().zip(&self.scale[from..]).zip(&self.bias[from..]) {
                *y = *y * s + b;
            }
        }
        y
    }

    /// Hidden vector after the last of `tokens`. Only words not seen last time are computed.
    pub fn read<'s>(&self, st: &'s mut LmState, tokens: &[u32]) -> &'s [f32] {
        assert!(!tokens.is_empty());
        let len = tokens.len();
        let same = st.tokens.len().min(len.saturating_sub(st.origin));
        let keep = if st.origin < len && len - st.origin <= self.ctx {
            (0..same).take_while(|&i| st.tokens[i] == tokens[st.origin + i]).count()
        } else {
            0
        };
        if keep == 0 {
            st.origin = if len <= self.ctx { 0 } else { len - self.ctx / 2 };
        }
        let want = &tokens[st.origin..];
        if keep == want.len() {
            // Seen before. What was read after it stays: it is often asked for next.
            return &st.hidden[(keep - 1) * self.d..keep * self.d];
        }
        st.tokens.truncate(keep);
        if want.len() - keep > 1 {
            // Many words at once, after a jump of the window: every pass over the weights serves all.
            self.fill(st, keep, &want[keep..]);
        } else {
            for &t in &want[keep..] {
                self.step(st, t);
            }
        }
        let n = st.tokens.len();
        &st.hidden[(n - 1) * self.d..n * self.d]
    }

    fn step(&self, st: &mut LmState, token: u32) {
        let t = st.tokens.len();
        let h = self.after(st, t, &[token], true);
        st.hidden[t * self.d..(t + 1) * self.d].copy_from_slice(&h);
        st.tokens.push(token);
    }

    /// Read `tokens` in at places `t0..`, all in one go: each sees itself and those before it.
    fn fill(&self, st: &mut LmState, t0: usize, tokens: &[u32]) {
        let (d, kv, many) = (self.d, self.kv, tokens.len());
        let (wide_qkv, wide_up) = (d + 2 * kv, if self.classic() { self.ff } else { 2 * self.ff });
        let mut x = vec![0.0; many * d];
        for (j, (x, &token)) in x.chunks_exact_mut(d).zip(tokens).enumerate() {
            self.enter(token, t0 + j, x);
        }
        let (mut n, mut a, mut o) = (vec![0.0; many * d], vec![0.0; many * d], vec![0.0; many * d]);
        let (mut qkv, mut up) = (vec![0.0; many * wide_qkv], vec![0.0; many * wide_up]);
        let (mut w, mut scratch) = (vec![0.0; t0 + many], vec![0.0; d]);
        let norm = |x: &[f32], g: &[f32], n: &mut [f32]| {
            x.chunks_exact(d).zip(n.chunks_exact_mut(d)).for_each(|(x, n)| rms(x, g, n))
        };
        for (l, b) in self.blocks.iter().enumerate() {
            norm(&x, &b.n1, &mut n);
            b.qkv.apply(&n, d, &mut qkv);
            for (j, qkv) in qkv.chunks_exact_mut(wide_qkv).enumerate() {
                self.aim(b, qkv, t0 + j, &mut scratch);
                let t = (t0 + j) * kv;
                st.k[l][t..t + kv].copy_from_slice(&qkv[d..d + kv]);
                st.v[l][t..t + kv].copy_from_slice(&qkv[d + kv..]);
            }
            a.fill(0.0);
            for (j, (qkv, a)) in qkv.chunks_exact(wide_qkv).zip(a.chunks_exact_mut(d)).enumerate() {
                let (k, v) = (&st.k[l], &st.v[l]);
                let word = |i: usize| (&k[i * kv..(i + 1) * kv], &v[i * kv..(i + 1) * kv]);
                self.look(&qkv[..d], &mut w[..t0 + j + 1], word, a);
            }
            b.out.apply(&a, d, &mut o);
            axpy(1.0, &o, &mut x);
            norm(&x, &b.n2, &mut n);
            b.up.apply(&n, d, &mut up);
            b.down.apply(self.fire(b, &mut up), self.ff, &mut o);
            axpy(1.0, &o, &mut x);
        }
        norm(&x, &self.norm, &mut n);
        st.hidden[t0 * d..(t0 + many) * d].copy_from_slice(&n);
        st.tokens.extend_from_slice(tokens);
    }

    /// Hidden vectors after `tokens` followed by each of `next` in turn, without reading them in.
    /// Much cheaper than one by one: they share the text and every pass over the weights.
    pub fn peek(&self, st: &mut LmState, tokens: &[u32], next: &[u32]) -> Vec<f32> {
        if next.is_empty() {
            return vec![];
        }
        self.read(st, tokens);
        let t = tokens.len() - st.origin;
        if t < self.ctx {
            return self.after(st, t, next, false);
        }
        // The window is full: it has to move, as it would for a word that is read in.
        let mut longer = tokens.to_vec();
        longer.push(next[0]);
        st.origin = usize::MAX;
        self.read(st, &longer);
        self.after(st, longer.len() - 1 - st.origin, next, false)
    }

    /// One word more at place `t`, for several words at once.
    fn after(&self, st: &mut LmState, t: usize, tokens: &[u32], keep: bool) -> Vec<f32> {
        let (d, kv, many) = (self.d, self.kv, tokens.len());
        let (wide_qkv, wide_up) = (d + 2 * kv, if self.classic() { self.ff } else { 2 * self.ff });
        let mut x = vec![0.0; many * d];
        for (x, &token) in x.chunks_exact_mut(d).zip(tokens) {
            self.enter(token, t, x);
        }
        let (mut n, mut a, mut o) = (vec![0.0; many * d], vec![0.0; many * d], vec![0.0; many * d]);
        let (mut qkv, mut up) = (vec![0.0; many * wide_qkv], vec![0.0; many * wide_up]);
        let (mut w, mut scratch) = (vec![0.0; t + 1], vec![0.0; d]);
        let norm = |x: &[f32], g: &[f32], n: &mut [f32]| {
            x.chunks_exact(d).zip(n.chunks_exact_mut(d)).for_each(|(x, n)| rms(x, g, n))
        };
        for (l, b) in self.blocks.iter().enumerate() {
            norm(&x, &b.n1, &mut n);
            b.qkv.apply(&n, d, &mut qkv);
            a.fill(0.0);
            for (qkv, a) in qkv.chunks_exact_mut(wide_qkv).zip(a.chunks_exact_mut(d)) {
                self.aim(b, qkv, t, &mut scratch);
                let (q, rest) = qkv.split_at(d);
                let (k, v) = rest.split_at(kv);
                if keep {
                    st.k[l][t * kv..(t + 1) * kv].copy_from_slice(k);
                    st.v[l][t * kv..(t + 1) * kv].copy_from_slice(v);
                }
                let word = |i: usize| {
                    if i == t {
                        (k, v)
                    } else {
                        (&st.k[l][i * kv..(i + 1) * kv], &st.v[l][i * kv..(i + 1) * kv])
                    }
                };
                self.look(q, &mut w, word, a);
            }
            b.out.apply(&a, d, &mut o);
            axpy(1.0, &o, &mut x);
            norm(&x, &b.n2, &mut n);
            b.up.apply(&n, d, &mut up);
            b.down.apply(self.fire(b, &mut up), self.ff, &mut o);
            axpy(1.0, &o, &mut x);
        }
        norm(&x, &self.norm, &mut n);
        n
    }
}

/// One head of attention over the words so far. `kv` gives the key and the value of word `i`.
fn attend<'a>(q: &[f32], w: &mut [f32], root: f32, kv: impl Fn(usize) -> (&'a [f32], &'a [f32]), out: &mut [f32]) {
    let mut top = f32::MIN;
    for (i, w) in w.iter_mut().enumerate() {
        *w = dot(q, kv(i).0) * root;
        top = top.max(*w);
    }
    let mut z = 0.0;
    for w in w.iter_mut() {
        *w = (*w - top).exp();
        z += *w;
    }
    for (i, w) in w.iter().enumerate() {
        axpy(w / z, kv(i).1, out);
    }
}

#[cfg(test)]
mod fill_tests {
    #[test]
    #[ignore = "requires the release language model"]
    fn many_at_once_reads_like_one_by_one() {
        let bytes = std::fs::read(std::env::var("MODEL").unwrap()).unwrap();
        let e = crate::Engine::open(Box::leak(bytes.into_boxed_slice())).unwrap();
        let lm = &e.lm;
        let tokens: Vec<u32> = (0..lm.ctx as u32 + 40).map(|i| 50 + (i * 7919) % 5000).collect();
        let mut a = lm.state();
        let t = std::time::Instant::now();
        let fast = lm.read(&mut a, &tokens).to_vec();
        let took = t.elapsed();
        let mut b = lm.state();
        b.origin = tokens.len() - lm.ctx / 2;
        let t = std::time::Instant::now();
        for &x in &tokens[b.origin..] {
            lm.step(&mut b, x);
        }
        eprintln!("together {took:?}, one by one {:?}", t.elapsed());
        let slow = &b.hidden[(b.tokens.len() - 1) * lm.d..b.tokens.len() * lm.d];
        let gap = fast.iter().zip(slow).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
        assert!(gap < 1e-3, "{gap}");
    }
}

#[cfg(test)]
mod rotary_tests {
    use super::*;
    use crate::pack::write_raw;

    /// The tiny model and PyTorch's answers come from `train/rope_fixture.py`.
    fn model() -> Lm {
        let part = |s: Sec, bytes: &[u8]| (s, bytes.to_vec());
        let file = write_raw(&[
            part(Sec::Config, include_bytes!("../fixtures/rope/config.u32")),
            part(Sec::Emb, include_bytes!("../fixtures/rope/emb.i8")),
            part(Sec::EmbScale, include_bytes!("../fixtures/rope/scale.f32")),
            part(Sec::Bias, include_bytes!("../fixtures/rope/bias.f32")),
            part(Sec::Dense, include_bytes!("../fixtures/rope/dense.f32")),
        ]);
        Lm::load(&Pack::open(file.leak()).unwrap())
    }

    /// Scores of every word after the first `n` tokens, as PyTorch has them.
    fn expected(n: usize) -> Vec<f32> {
        let all = include_bytes!("../fixtures/rope/logits.f32");
        let row = all.len() / 16;
        all[(n - 1) * row..n * row].chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect()
    }

    fn close(lm: &Lm, h: &[f32], n: usize) {
        let got = lm.head(&lm.whole(h), usize::MAX);
        let gap = got.iter().zip(expected(n)).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(gap < 2e-2, "after {n} words: {gap}");
    }

    #[test]
    fn answers_as_pytorch_does() {
        let lm = model();
        assert!(!lm.classic());
        let tokens: Vec<u32> = (0..16).map(|i| (5 + i * 11) % 48).collect();
        // All at once, then one word after another from the cache, then several words asked about.
        let mut whole = lm.state();
        close(&lm, &lm.read(&mut whole, &tokens).to_vec(), 16);
        let mut one = lm.state();
        for n in 1..=16 {
            close(&lm, &lm.read(&mut one, &tokens[..n]).to_vec(), n);
        }
        for n in 1..16 {
            let h = lm.peek(&mut lm.state(), &tokens[..n], &[tokens[n], 1]);
            close(&lm, &h[..lm.d], n + 1);
        }
    }
}
