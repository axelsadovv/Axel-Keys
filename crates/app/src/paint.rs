//! Draws the window on the processor: for Windows without a graphics card, and for Linux with its all
//! kinds of drivers. The sums are those of `glass.wgsl`, and a test holds the two pictures against
//! each other. Only what changed is drawn, on several threads, a band of rows each.
use crate::areas::*;
use crate::backdrop::{cover, level};
use crate::gfx::{Frame, Quad};
use crate::skin::{Quality, Skin, TABLE};
use std::sync::{Condvar, Mutex};

type Px = [f32; 4];

/// What the picture depends on besides its shapes.
#[derive(Clone, PartialEq)]
pub struct Scene {
    pub skin: Skin,
    /// Economy mode: one plain colour behind plain panes.
    pub eco: bool,
    /// 0 silk, 1 one colour, 2 gradient, 3 the person's picture.
    pub kind: u8,
    pub frozen: bool,
    pub dim: f32,
    pub blur: f32,
    pub tones: Option<[[f32; 4]; 4]>,
    pub light: f32,
    /// Pixels to a point.
    pub scale: f32,
}

struct Small {
    w: usize,
    h: usize,
    px: Vec<Px>,
}
/// Weights of the pixels around for a look between them, when a picture is exactly halved or doubled:
/// the same for all of it.
fn weights<const N: usize>(looks: &[(f32, f32, f32)], down: f32) -> [[f32; N]; N] {
    let mut w = [[0.0; N]; N];
    for &(dx, dy, k) in looks {
        let (x, y) = (dx, dy);
        let (ix, iy) = (x.floor(), y.floor());
        let (fx, fy) = (x - ix, y - iy);
        for (j, ky) in [(0, 1.0 - fy), (1, fy)] {
            for (i, kx) in [(0, 1.0 - fx), (1, fx)] {
                if kx * ky > 0.0 {
                    w[iy as usize + j][ix as usize + i] += kx * ky * k * down;
                }
            }
        }
    }
    w
}

impl Small {
    /// Inside, where all the pixels that weigh are there: their sum.
    fn sum<const N: usize>(&self, x: usize, y: usize, w: &[[f32; N]; N]) -> Px {
        let mut c = [0.0f32; 4];
        for (j, row) in w.iter().enumerate() {
            let line = &self.px[(y + j) * self.w + x..][..N];
            for (p, k) in line.iter().zip(row) {
                for i in 0..4 {
                    c[i] += p[i] * k;
                }
            }
        }
        c
    }
    fn new(w: usize, h: usize) -> Small {
        Small { w: w.max(1), h: h.max(1), px: vec![[0.0; 4]; w.max(1) * h.max(1)] }
    }
    /// The colour at `x`, `y` in shares of the picture, between its pixels.
    fn at(&self, x: f32, y: f32) -> Px {
        let (fx, fy) = ((x * self.w as f32 - 0.5).clamp(0.0, (self.w - 1) as f32), (y * self.h as f32 - 0.5).clamp(0.0, (self.h - 1) as f32));
        let (x0, y0) = (fx as usize, fy as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        let p = &self.px;
        let (a, b, c, d) = (p[y0 * self.w + x0], p[y0 * self.w + x1], p[y1 * self.w + x0], p[y1 * self.w + x1]);
        mix(mix(a, b, tx), mix(c, d, tx), ty)
    }
}

/// A picture of the window with its blurred copies: what the glass looks at.
struct Below {
    sharp: Vec<u32>,
    chain: Vec<Small>,
    mid: Small,
    /// The halving the strong blur is read from.
    stop: usize,
    /// The halving `mid` is as large as: on a fine screen the second.
    middle: usize,
}

/// The person's picture and its halves.
struct Photo {
    levels: Vec<(usize, usize, Vec<u32>)>,
}

pub struct Paint {
    w: usize,
    h: usize,
    pool: std::sync::Arc<Pool>,
    /// The silk, drawn small.
    silk: Small,
    back: Below,
    /// The same for glass that lies on shapes.
    over: Below,
    photo: Option<Photo>,
    grain: Vec<f32>,
    edge: [[f32; 4]; TABLE],
    furthest: f32,
    was: Option<Scene>,
    drawn: f64,
    prev: Vec<Quad>,
    prev_base: usize,
    prev_mouse: [f32; 2],
    whole: bool,
    /// A ready picture for the shape of its kind: width, height, pixels.
    image: (usize, usize, Vec<u32>),
    /// This processor cannot keep up: plainer glass, and the silk moves in fewer steps.
    slow: bool,
    late: u32,
    /// How finely glass was drawn last.
    level: u8,
}

/// Seconds between two pictures of the moving silk: all of the window is drawn for each. And on a
/// processor that is slow at it.
const STEP: f64 = 0.09;
const SLOW_STEP: f64 = 0.33;
/// Milliseconds after which a picture is late. Four slow threads draw all of the window in less.
const LATE: u128 = 100;

#[inline(always)]
fn unpack(v: u32) -> Px {
    const K: f32 = 1.0 / 255.0;
    [(v >> 16 & 255) as f32 * K, (v >> 8 & 255) as f32 * K, (v & 255) as f32 * K, 1.0]
}
#[inline(always)]
fn pack(c: Px) -> u32 {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    0xff00_0000 | b(c[0]) << 16 | b(c[1]) << 8 | b(c[2])
}
#[inline(always)]
fn mix(a: Px, b: Px, t: f32) -> Px {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t, a[3] + (b[3] - a[3]) * t]
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn hash(x: f32, y: f32) -> f32 {
    let mut q = [x, y, x].map(|v| (v * 0.1031).rem_euclid(1.0));
    let d = q[0] * (q[1] + 33.33) + q[1] * (q[2] + 33.33) + q[2] * (q[0] + 33.33);
    q = q.map(|v| v + d);
    ((q[0] + q[1]) * q[2]).rem_euclid(1.0)
}

/// Threads that wait for work as long as the window is open. Starting them for every pass took longer
/// than the passes: each new thread wakes up all the libraries of the graphics driver.
struct Pool {
    desk: std::sync::Arc<Desk>,
    threads: usize,
}
#[derive(Default)]
struct Desk {
    work: Mutex<Work>,
    come: Condvar,
    done: Condvar,
}
type Job = dyn Fn(usize) + Sync;
#[derive(Default)]
struct Work {
    /// Valid while `left` is above zero: `Pool::run` waits for that.
    job: Option<Task>,
    next: usize,
    count: usize,
    left: usize,
    broken: bool,
    stop: bool,
}
#[derive(Clone, Copy)]
struct Task(*const Job);
// The job is `Sync`, and it is only called while `run` keeps it alive.
unsafe impl Send for Task {}

impl Desk {
    fn lock(&self) -> std::sync::MutexGuard<'_, Work> {
        self.work.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Take pieces until none are left. True when this was the last one.
    fn serve(&self) {
        loop {
            let (task, i) = {
                let mut w = self.lock();
                let Some(task) = w.job.filter(|_| w.next < w.count) else { return };
                w.next += 1;
                (task, w.next - 1)
            };
            let fine = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { (*task.0)(i) })).is_ok();
            let mut w = self.lock();
            w.broken |= !fine;
            w.left -= 1;
            if w.left == 0 {
                self.done.notify_all();
            }
        }
    }
}

impl Pool {
    fn new(threads: usize) -> Pool {
        let desk = std::sync::Arc::new(Desk::default());
        let mut made = 1;
        for _ in 1..threads {
            let desk = desk.clone();
            let run = move || {
                loop {
                    {
                        let mut w = desk.lock();
                        while !w.stop && w.next >= w.count {
                            w = desk.come.wait(w).unwrap_or_else(|e| e.into_inner());
                        }
                        if w.stop {
                            return;
                        }
                    }
                    desk.serve();
                }
            };
            made += usize::from(std::thread::Builder::new().name("paint".into()).spawn(run).is_ok());
        }
        Pool { desk, threads: made }
    }

    /// Call `f` with 0, 1 ... `count - 1` on all threads, this one too, and wait for the end.
    fn run(&self, count: usize, f: &(dyn Fn(usize) + Sync)) {
        if count < 2 || self.threads < 2 {
            return (0..count).for_each(f);
        }
        // The pointer outlives nothing: this function returns only when no thread uses it any more.
        let task = Task(unsafe { std::mem::transmute::<*const (dyn Fn(usize) + Sync), *const Job>(f) });
        {
            let mut w = self.desk.lock();
            (w.job, w.next, w.count, w.left, w.broken) = (Some(task), 0, count, count, false);
        }
        self.desk.come.notify_all();
        self.desk.serve();
        let mut w = self.desk.lock();
        while w.left > 0 {
            w = self.desk.done.wait(w).unwrap_or_else(|e| e.into_inner());
        }
        (w.job, w.next, w.count) = (None, 0, 0);
        assert!(!w.broken, "a piece of the picture failed");
    }
}
impl Drop for Pool {
    fn drop(&mut self) {
        self.desk.lock().stop = true;
        self.desk.come.notify_all();
    }
}

/// The threads work on bands of rows; `f` gets the first row of its band and the band. `each`: how
/// many pixels of a row there is work for.
fn bands<T: Send>(data: &mut [T], w: usize, pool: &Pool, from: usize, to: usize, each: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    if to <= from {
        return;
    }
    let part = &mut data[from * w..to * w];
    // Waking a thread is not worth it for a few pixels. More bands than threads: some are heavier.
    let n = ((to - from) * each / 5000).min(pool.threads * 3).min(to - from).max(1);
    if n == 1 {
        return f(from, part);
    }
    let rows = (to - from).div_ceil(n);
    let bands: Vec<Mutex<Option<&mut [T]>>> = part.chunks_mut(rows * w).map(|b| Mutex::new(Some(b))).collect();
    pool.run(bands.len(), &|i| {
        let band = bands[i].lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(band) = band {
            f(from + i * rows, band);
        }
    });
}

/// Smooth noise that repeats after 64 steps; its corners are made once.
struct Noise(Vec<f32>);
impl Noise {
    fn get() -> &'static Noise {
        static ONE: std::sync::OnceLock<Noise> = std::sync::OnceLock::new();
        ONE.get_or_init(|| Noise((0..64 * 64).map(|i| hash((i % 64) as f32, (i / 64) as f32)).collect()))
    }
    fn at(&self, x: f32, y: f32) -> f32 {
        let (ix, iy) = (x.floor(), y.floor());
        let (fx, fy) = (x - ix, y - iy);
        let ease = |f: f32| f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
        let (u, v) = (ease(fx), ease(fy));
        let (x0, y0) = (ix as i32 as usize & 63, iy as i32 as usize & 63);
        let (x1, y1) = ((x0 + 1) & 63, (y0 + 1) & 63);
        let c = |x: usize, y: usize| self.0[y * 64 + x];
        let (a, b) = (c(x0, y0) + (c(x1, y0) - c(x0, y0)) * u, c(x0, y1) + (c(x1, y1) - c(x0, y1)) * u);
        a + (b - a) * v
    }
    fn folds(&self, x: f32, y: f32, d: &[f32; 5]) -> f32 {
        let (mut x, mut y) = (x, y);
        let a = (self.at(x * 0.8, y * 0.8 + d[1]), self.at(x * 0.8 + 5.2, y * 0.8 - d[2]));
        (x, y) = (x + (a.0 - 0.5) * 2.6, y + (a.1 - 0.5) * 2.6);
        let b = (self.at(x * 0.9 + 1.7 + d[3], y * 0.9 + 9.2 + d[3]), self.at(x * 0.9 + 8.3 - d[4], y * 0.9 + 2.8 - d[4]));
        (x, y) = (x + (b.0 - 0.5) * 1.8, y + (b.1 - 0.5) * 1.8);
        self.at(x * 0.75 + d[0], y * 0.75)
    }
}

/// Distance to a rounded box and the way out of it, as `side` in the shader.
fn side(px: f32, py: f32, hx: f32, hy: f32, r0: f32) -> (f32, f32, f32) {
    let short = hx.min(hy);
    let r = r0.min(short);
    let (qx, qy) = (px.abs() - hx + r, py.abs() - hy + r);
    let (wx, wy) = (if px >= 0.0 { 1.0 } else { -1.0 }, if py >= 0.0 { 1.0 } else { -1.0 });
    if qx.min(qy) <= 0.0 {
        return if qx > qy { (qx - r, wx, 0.0) } else { (qy - r, 0.0, wy) };
    }
    if r0 >= short - 0.5 {
        let len = (qx * qx + qy * qy).sqrt();
        return (len - r, wx * qx / len, wy * qy / len);
    }
    let (ax, ay) = (qx.powf(1.35), qy.powf(1.35));
    let sum = ax * qx + ay * qy;
    let len = sum.powf(1.0 / 2.35);
    let (nx, ny) = (ax * len / sum, ay * len / sum);
    let steep = (nx * nx + ny * ny).sqrt();
    ((len - r) / steep, wx * nx / steep, wy * ny / steep)
}

/// One pane, or two drops that run together, as `outline` in the shader.
fn outline(q: &Quad, px: f32, py: f32, r: f32) -> (f32, f32, f32) {
    let (hx, hy) = (q.rect[2] * 0.5, q.rect[3] * 0.5);
    if q.color2[0] <= 0.0 {
        return side(px, py, hx, hy, r);
    }
    let [ax, ay, bx, by] = q.color2.map(|v| v * 0.5);
    let a = side(px + hx - ax, py + hy - ay, ax, ay, r);
    let b = side(px - hx + bx, py - hy + by, bx, by, r);
    let k = ay.min(by) * 1.1;
    let t = (0.5 + 0.5 * (b.0 - a.0) / k).clamp(0.0, 1.0);
    let apart = (((hx - ax) * 2.0 / k).hypot((hy - ay) * 2.0 / k)).clamp(0.0, 1.0);
    let (nx, ny) = (b.1 + (a.1 - b.1) * t, b.2 + (a.2 - b.2) * t);
    let len = nx.hypot(ny).max(1e-3);
    (b.0 + (a.0 - b.0) * t - k * t * (1.0 - t) * apart, nx / len, ny / len)
}

/// Everything a pixel of glass needs that is the same for all of them.
struct Lens<'a> {
    w: usize,
    h: usize,
    skin: &'a Skin,
    edge: &'a [[f32; 4]; TABLE],
    light: f32,
    mouse: [f32; 2],
    level: u8,
    share: f32,
    sun: [f32; 2],
    hand: Px,
    below: &'a Below,
    grain: &'a [f32],
    atlas: &'a [u8],
    image: &'a (usize, usize, Vec<u32>),
    k: f32,
}

const ATLAS: usize = 1024;

impl Lens<'_> {
    fn sharp(&self, x: f32, y: f32) -> Px {
        let (fx, fy) = ((x - 0.5).clamp(0.0, (self.w - 1) as f32), (y - 0.5).clamp(0.0, (self.h - 1) as f32));
        let (x0, y0) = (fx as usize, fy as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        let p = &self.below.sharp;
        let (a, b) = (unpack(p[y0 * self.w + x0]), unpack(p[y0 * self.w + x1]));
        let (c, d) = (unpack(p[y1 * self.w + x0]), unpack(p[y1 * self.w + x1]));
        mix(mix(a, b, tx), mix(c, d, tx), ty)
    }
    fn soft(&self, x: f32, y: f32) -> Px {
        self.below.chain[self.below.stop].at(x / self.w as f32, y / self.h as f32)
    }
    fn mid(&self, x: f32, y: f32) -> Px {
        self.below.mid.at(x / self.w as f32, y / self.h as f32)
    }

    /// A row of the strong blur at height `y` of the window, for its pixels from `x0` to `x1`.
    fn between(&self, y: f32, x0: usize, x1: usize, row: &mut Vec<Px>) {
        let soft = &self.below.chain[self.below.stop];
        let fy = (y * soft.h as f32 / self.h as f32 - 0.5).clamp(0.0, (soft.h - 1) as f32);
        let (a, b) = (fy as usize * soft.w, (fy as usize + 1).min(soft.h - 1) * soft.w);
        row.resize(soft.w, [0.0; 4]);
        let (from, to) = ((x0 * soft.w / self.w).saturating_sub(1), (x1 * soft.w / self.w + 2).min(soft.w));
        for i in from..to {
            row[i] = mix(soft.px[a + i], soft.px[b + i], fy.fract());
        }
    }

    /// `body` in the shader.
    fn body(&self, seen: Px, tint: Px, amount: f32, lens: f32, read: f32) -> Px {
        let fresh = if self.skin.classic { 0.0 } else { 1.0 };
        let gain = 1.0 + 0.22 * lens * fresh * (1.0 - self.light);
        let c = seen.map(|v| v * gain + 0.012 * fresh * (1.0 - self.light));
        let m = mix(c, tint, amount * (1.0 - 0.72 * lens * fresh));
        let away = m.map(|v| v + (1.0 - 2.0 * v) * self.light);
        let lum = away[0] * 0.2126 + away[1] * 0.7152 + away[2] * 0.0722;
        if lum <= 0.30 || read <= 0.0 {
            return m;
        }
        let held = (0.30 + 0.08 * (1.0 - (-(lum - 0.30) / 0.08).exp())) / lum;
        let k = 1.0 + (held - 1.0) * read;
        away.map(|v| v * k).map(|v| v + (1.0 - 2.0 * v) * self.light)
    }

    /// The colour of a pixel of glass and how much of it covers what is there.
    fn glass(&self, q: &Quad, sx: f32, sy: f32, ty: f32, at: usize) -> (Px, f32) {
        let (s, k) = (self.skin, self.k);
        let (hx, hy) = (q.rect[2] * 0.5, q.rect[3] * 0.5);
        let (px, py) = (sx - q.rect[0] - hx, sy - q.rect[1] - hy);
        let old = s.classic;
        let (d, mut nx, mut ny) = outline(q, px, py, q.a[0]);
        let cov = (0.5 - d).clamp(0.0, 1.0);
        let mut fall = 0.0;
        if cov < 1.0 {
            // Out of reach of the shadow, wherever it falls.
            if d > q.a[2] * 1.25 {
                return ([0.0; 4], 0.0);
            }
            let low = if old { 0.0 } else { q.a[2] * 0.22 };
            let far = outline(q, px, py - low, q.a[0]).0;
            let sh = (1.0 - smooth(0.0, q.a[2] - low, far)) * 0.28 * q.color[3];
            fall = (sh * sh * 2.2 * s.shadow).min(1.0) * (1.0 + (0.42 - 1.0) * self.light);
            if cov <= 0.004 {
                return ([0.0; 4], fall);
            }
        }
        let mut short = hx.min(hy);
        if q.color2[0] > 0.0 {
            short = 0.5 * q.color2.iter().fold(f32::MAX, |m, v| m.min(*v));
        }
        let wide = (s.edge * k).min(short * if old { 1.0 } else { 0.92 });
        let mut deep = -d;
        if q.a[0] < wide {
            let r = outline(q, px, py, wide);
            (nx, ny) = (r.1, r.2);
            deep += ((-r.0).max(0.0) - deep) * (deep / wide).clamp(0.0, 1.0);
        }
        let t = (deep / wide).clamp(0.0, 1.0);
        let place = t.sqrt() * (TABLE - 1) as f32;
        let i = (place as usize).min(TABLE - 2);
        let row = mix(self.edge[i], self.edge[i + 1], place - i as f32);
        let lens = if old { 0.0 } else { smooth(0.0, 0.9, 1.0 - t) };
        let much = q.b[0] / 46.0;
        let push = row[0] * much * if old { s.edge * k } else { wide };
        let (x, y) = (sx - nx * push, sy - ny * push);
        let blur = q.b[1].min(1.0) * self.share;
        let frost = blur * if q.b[1] > 1.5 { 1.0 } else { row[3] };
        let mut seen = [0.0; 4];
        if self.level == 0 {
            seen = if blur > 0.5 { self.soft(sx, sy) } else { self.sharp(sx, sy) };
        } else {
            if frost < 0.495 {
                if self.level > 1 {
                    let along = (1.0 + row[1] * much).abs().clamp(1.0, 7.0) * 0.9;
                    let part = s.rainbow * 0.10;
                    let hue = (s.rainbow * 5.0).min(1.0);
                    for k in 0..5 {
                        let f = k as f32;
                        let u = f * 0.5 - 1.0;
                        let aside = [-0.2, 0.4, -0.4, 0.4, -0.2][k] * along;
                        let w = [0.5 - 0.5 / 3.0 * f, 0.5 - 0.25 * (f - 2.0).abs(), 0.5 - 0.5 / 3.0 * (4.0 - f), 0.0].map(|v: f32| 0.2 + (v.max(0.0) - 0.2) * hue);
                        let away = push * (1.0 + part * u) - aside;
                        let c = self.sharp(sx - nx * away, sy - ny * away);
                        (0..3).for_each(|i| seen[i] += w[i] * c[i]);
                    }
                } else {
                    seen = self.sharp(x, y);
                }
            }
            if frost > 0.005 && frost < 0.995 {
                seen = mix(seen, self.mid(x, y), (frost * 2.0).min(1.0));
            }
            if frost > 0.5 {
                seen = mix(seen, self.soft(x, y), (frost * 2.0 - 1.0).min(1.0));
            }
        }
        let clear = if q.a[1] >= 1.5 { 1.0 } else { 0.0 };
        let read = (1.0 - clear) * smooth(3.0, 11.0, -d / k);
        let mut c = self.body(seen, q.color, q.b[2], lens, read);
        let toward = nx * self.sun[0] + ny * self.sun[1];
        let (lit, off) = (toward.max(0.0), (-toward).max(0.0));
        let (mx, my) = (self.mouse[0] - sx, self.mouse[1] - sy);
        let m2 = mx * mx + my * my;
        let far = 300.0 * k * s.near_far.max(0.01);
        // Out of its reach the light of the pointer is less than a step of colour.
        let near = if m2 < far * far * 6.0 { (-m2 / (far * far)).exp() * s.near } else { 0.0 };
        let aim = if near > 0.0 { ((nx * mx + ny * my) / m2.sqrt().max(1e-3)).max(0.0) } else { 0.0 };
        let rim = if d > -9.0 * k { (d.min(0.0) / (1.3 * k)).exp() } else { 0.0 };
        let mut shine = (1.0 - ty) * 0.028;
        let mut hand = 0.0;
        let white = 1.0 + (0.95 - 1.0) * self.light;
        if old {
            shine += (d / (5.0 * k)).exp() * (0.10 * lit + 0.05 * off);
        } else {
            hand += rim * 0.5;
            let up = 1.0 - (1.0 - row[2] * row[2]).max(0.0).sqrt();
            let mirror = 0.04 + 0.96 * up * up * up * up * up;
            let (key, back) = (lit * lit * lit, off * off * off * off);
            shine += mirror * (0.10 + (0.30 * key + 0.18 * back) * lens) + rim * (0.07 + 0.62 * key + 0.34 * back) + if d > -40.0 * k { (d / (5.5 * k)).exp() * (0.11 * key + 0.06 * back) } else { 0.0 };
        }
        if s.outline > 0.0 {
            let line = (1.0 - (d + 0.9 * k).abs() / (1.05 * k)).clamp(0.0, 1.0) * s.outline;
            shine += line * (0.13 + 0.80 * lit.powf(1.6) + 0.38 * off.powf(2.5));
            if old {
                hand += line * 0.75;
                let dim = 1.0 - self.light * line * (0.10 + 0.16 * off) * q.b[3];
                c = c.map(|v| v * dim);
            }
        }
        let most = seen[0].max(seen[1]).max(seen[2]).max(0.05);
        let dye = 0.45 * lens * smooth(0.05, 0.25, most);
        let light = seen.map(|v| 1.0 + ((v / most).min(1.0) - 1.0) * dye);
        c = mix(c, light, (shine * q.b[3] * s.shine).clamp(0.0, 1.0) * white);
        if near > 0.0 {
            c = mix(c, self.hand, (hand * near * aim * aim * q.b[3]).clamp(0.0, 1.0) * white);
        }
        let glow = q.a[1] - 2.0 * clear;
        if glow > 0.0 {
            c = mix(c, self.hand, glow * s.near.min(1.5) * 0.20 * (-m2 / (2600.0 * k * k)).exp());
        }
        if !old && self.light > 0.0 {
            let dim = 1.0 - self.light * rim * (0.08 + 0.12 * off) * q.b[3];
            c = c.map(|v| v * dim);
        }
        let whole = cov * q.color[3];
        let all = whole + (1.0 - whole) * fall;
        let part = whole / all.max(1e-3);
        (c.map(|v| (v + self.grain[at]) * part), all)
    }

    /// Lay shape `q` over the rows of `band`, inside of `area`.
    fn shape(&self, q: &Quad, area: Area, first: usize, band: &mut [u32]) {
        let Some(b) = bounds(q, (self.w as u32, self.h as u32)) else { return };
        let (x0, x1) = (b[0].max(area[0]) as usize, b[2].min(area[2]) as usize);
        let (y0, y1) = ((b[1].max(area[1]) as usize).max(first), (b[3].min(area[3]) as usize).min(first + band.len() / self.w));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let kind = q.a[3];
        let [rx, ry, rw, rh] = q.rect;
        let (hx, hy) = (rw * 0.5, rh * 0.5);
        let fade = if kind == 0.0 && q.b[0] > 0.5 { 1.0 } else { 14.0 * self.k };
        let round = q.a[0].min(hx.min(hy));
        // As far in as this nothing is round, bent or lit.
        let deep = match kind {
            2.0 if q.color2[0] <= 0.0 => round.max(self.skin.edge * self.k) + 2.0,
            0.0 if q.a[1] == 0.0 => round.max(q.a[2]) + 1.0,
            _ => f32::MAX,
        };
        let mut row: Vec<Px> = vec![];
        let soft = &self.below.chain[self.below.stop];
        let step = soft.w as f32 / self.w as f32;
        for y in y0..y1 {
            let sy = y as f32 + 0.5;
            let line = &mut band[(y - first) * self.w..][..self.w];
            let down = (sy - q.clip[1]).min(q.clip[3] - sy);
            if down <= 0.0 {
                continue;
            }
            let ty = ((sy - ry) / rh).clamp(0.0, 1.0);
            let in_y = hy - (sy - ry - hy).abs();
            let shade = mix(q.color, q.color2, ty);
            // The flat middle of a pane: the row between two of the small picture once, then along it.
            let middle = kind == 2.0 && in_y > deep && q.b[1] * self.share >= 0.995;
            if middle {
                self.between(sy, x0, x1, &mut row);
            }
            for x in x0..x1 {
                let sx = x as f32 + 0.5;
                let vis = (down.min(sx - q.clip[0]).min(q.clip[2] - sx) / fade).clamp(0.0, 1.0);
                if vis <= 0.0 {
                    continue;
                }
                let inside = in_y.min(hx - (sx - rx - hx).abs());
                let (c, a) = if kind == 1.0 {
                    let (u, v) = (q.b[0] * ATLAS as f32 + sx - rx, q.b[1] * ATLAS as f32 + sy - ry);
                    let alpha = self.atlas.get(v as usize * ATLAS + u as usize).copied().unwrap_or(0);
                    if alpha == 0 {
                        continue;
                    }
                    (q.color, q.color[3] * f32::from(alpha) / 255.0)
                } else if kind == 4.0 {
                    let (px, py) = (sx - rx - hx, sy - ry - hy);
                    let (ax, ay) = (px - q.b[0], py - q.b[1]);
                    let (bx, by) = (q.b[2] - q.b[0], q.b[3] - q.b[1]);
                    let t = ((ax * bx + ay * by) / (bx * bx + by * by).max(1e-6)).clamp(0.0, 1.0);
                    (q.color, q.color[3] * (q.a[1] + 0.5 - (ax - bx * t).hypot(ay - by * t)).clamp(0.0, 1.0))
                } else if inside > deep {
                    if kind == 0.0 {
                        (shade, shade[3])
                    } else {
                        let frost = q.b[1].min(1.0) * self.share;
                        let mut seen = if middle {
                            let fx = (sx * step - 0.5).clamp(0.0, (soft.w - 1) as f32);
                            let i = fx as usize;
                            mix(row[i], row[(i + 1).min(soft.w - 1)], fx - i as f32)
                        } else if frost > 0.5 {
                            self.soft(sx, sy)
                        } else {
                            self.sharp(sx, sy)
                        };
                        if frost > 0.005 && frost < 0.995 && self.level > 0 {
                            seen = mix(self.mid(sx, sy), seen, (frost * 2.0 - 1.0).abs());
                        }
                        let c = self.body(seen, q.color, q.b[2], 0.0, if q.a[1] >= 1.5 { 0.0 } else { 1.0 });
                        let k = ((1.0 - ty) * 0.028 + 0.004) * q.b[3] * self.skin.shine * (1.0 - 0.05 * self.light);
                        let g = self.grain[y * self.w + x];
                        (c.map(|v| v + (1.0 - v) * k + g), q.color[3])
                    }
                } else if kind == 2.0 {
                    self.glass(q, sx, sy, ty, y * self.w + x)
                } else if kind == 3.0 {
                    let (iw, ih, px) = self.image;
                    let (u, v) = ((((sx - rx) / rw * q.b[0] + q.b[2]) * *iw as f32) as usize, (((sy - ry) / rh * q.b[1] + q.b[3]) * *ih as f32) as usize);
                    let Some(&p) = px.get(v * iw + u.min(iw.saturating_sub(1))) else { continue };
                    let d = side(sx - rx - hx, sy - ry - hy, hx, hy, q.a[0]).0;
                    let own = if q.color2[0] > 0.5 { (p >> 24) as f32 / 255.0 } else { 1.0 };
                    (unpack(p), q.color[3] * own * (0.5 - d).clamp(0.0, 1.0))
                } else {
                    let d = side(sx - rx - hx, sy - ry - hy, hx, hy, q.a[0]).0;
                    let mut cov = (0.5 - d).clamp(0.0, 1.0);
                    if q.a[2] > 0.0 {
                        cov = 1.0 - smooth(-q.a[2], q.a[2], d);
                    }
                    if q.a[1] > 0.0 {
                        cov *= (d + q.a[1] + 0.5).clamp(0.0, 1.0);
                    }
                    (shade, shade[3] * cov)
                };
                let a = a * vis;
                if a >= 0.999 {
                    line[x] = pack(c);
                } else if a > 0.001 {
                    line[x] = pack(mix(unpack(line[x]), c, a));
                }
            }
        }
    }
}

impl Below {
    fn new(w: usize, h: usize, middle: usize) -> Below {
        let chain = (1..=HALVES).map(|i| Small::new(w >> i, h >> i)).collect();
        Below { sharp: vec![0; w * h], chain, mid: Small::new(w >> (middle + 1), h >> (middle + 1)), stop: 0, middle }
    }

    /// The blurred copies around `read`, by the same steps as on the graphics card.
    fn soften(&mut self, w: usize, h: usize, asked: f32, classic: bool, level: u8, read: &[Area], pool: &Pool) {
        let n = asked.ceil() as usize;
        let middle = self.middle;
        self.stop = if !classic && asked >= middle as f32 + 2.5 { middle + 1 } else { 0 };
        let full = (w as u32, h as u32);
        let part = |a: &Area, by: u32, to: &Small| scaled(grow(*a, by, full), full, (to.w as u32, to.h as u32)).map(|v| v as usize);
        for i in 0..n {
            let (done, rest) = self.chain.split_at_mut(i);
            let to = &mut rest[0];
            for a in read {
                let [x0, y0, x1, y1] = part(a, around_down(i, n), to);
                let tw = to.w;
                match done.last() {
                    None => {
                        let src = &self.sharp;
                        // Four pixels weigh five parts each and the twelve around them one. Whole
                        // numbers, two colours to a word: a sum of 32 parts fits.
                        bands(&mut to.px, tw, pool, y0, y1, x1.saturating_sub(x0), |first, band| {
                            let mut sums = vec![[0u32; 4]; w + 3];
                            for (r, line) in band.chunks_mut(tw).enumerate() {
                                let y = ((first + r) * 2) as isize;
                                let row = |i: isize| &src[i.clamp(0, h as isize - 1) as usize * w..][..w];
                                let (a, b, c, d) = (row(y - 1), row(y), row(y + 1), row(y + 2));
                                let (from, to) = ((x0 * 2).saturating_sub(1), (x1 * 2 + 2).min(w));
                                for x in from..to {
                                    const M: u32 = 0x00ff_00ff;
                                    let (o1, o2) = ((a[x] & M) + (d[x] & M), (a[x] >> 8 & M) + (d[x] >> 8 & M));
                                    let (m1, m2) = ((b[x] & M) + (c[x] & M), (b[x] >> 8 & M) + (c[x] >> 8 & M));
                                    sums[x + 1] = [o1 + m1, o2 + m2, o1 + m1 * 5, o2 + m2 * 5];
                                }
                                if from == 0 {
                                    sums[0] = sums[1];
                                }
                                if to == w {
                                    (sums[w + 1], sums[w + 2]) = (sums[w], sums[w]);
                                }
                                for (x, out) in line.iter_mut().enumerate().take(x1).skip(x0) {
                                    let [a, b, c, d] = [sums[x * 2], sums[x * 2 + 1], sums[x * 2 + 2], sums[x * 2 + 3]];
                                    let rb = a[0] + b[2] + c[2] + d[0];
                                    let g = a[1] + b[3] + c[3] + d[1];
                                    const K: f32 = 1.0 / (32.0 * 255.0);
                                    *out = [(rb >> 16) as f32 * K, (g & 0xffff) as f32 * K, (rb & 0xffff) as f32 * K, 1.0];
                                }
                            }
                        });
                    }
                    Some(from) => bands(&mut to.px, tw, pool, y0, y1, x1.saturating_sub(x0), |first, band| {
                        let even = from.w == tw * 2 && from.h == (h >> (i + 1)).max(1) * 2;
                        // Looks at the corner of four pixels, one step around it: a square of four by four.
                        let ready = weights::<5>(&[(1.5, 1.5, 4.0), (0.5, 0.5, 1.0), (2.5, 2.5, 1.0), (2.5, 0.5, 1.0), (0.5, 2.5, 1.0)], 1.0 / 8.0);
                        for (r, line) in band.chunks_mut(tw).enumerate() {
                            let y = (first + r) * 2;
                            let inner = even && y > 0 && y + 4 <= from.h;
                            // An odd size does not halve evenly: between the pixels then.
                            let v = ((first + r) as f32 + 0.5) / (h >> (i + 1)).max(1) as f32;
                            for (x, out) in line.iter_mut().enumerate().take(x1).skip(x0) {
                                if inner && x > 0 && x * 2 + 4 <= from.w {
                                    *out = from.sum(x * 2 - 1, y - 1, &ready);
                                    continue;
                                }
                                let u = (x as f32 + 0.5) / tw as f32;
                                let (hx, hy) = (1.0 / from.w as f32, 1.0 / from.h as f32);
                                let mut c = from.at(u, v).map(|v| v * 4.0);
                                for (dx, dy) in [(-hx, -hy), (hx, hy), (hx, -hy), (-hx, hy)] {
                                    let s = from.at(u + dx, v + dy);
                                    (0..3).for_each(|i| c[i] += s[i]);
                                }
                                *out = c.map(|v| v / 8.0);
                            }
                        }
                    }),
                }
            }
        }
        let up = |from: &Small, to: &mut Small, by: u32, share: f32| {
            for a in read {
                let [x0, y0, x1, y1] = part(a, by, to);
                let (tw, th) = (to.w, to.h);
                let (hx, hy) = (0.5 / from.w as f32, 0.5 / from.h as f32);
                // Four places a pixel can have in the coarser one, each with its weights.
                let even = tw == from.w * 2 && th == from.h * 2;
                let ready: [[[f32; 5]; 5]; 4] = std::array::from_fn(|p| {
                    // From the pixel one before the coarse one it lies in.
                    let (x, y) = (if p & 1 == 0 { 0.75 } else { 1.25 }, if p & 2 == 0 { 0.75 } else { 1.25 });
                    let looks = [(-1.0, 0.0, 1.0), (-0.5, 0.5, 2.0), (0.0, 1.0, 1.0), (0.5, 0.5, 2.0), (1.0, 0.0, 1.0), (0.5, -0.5, 2.0), (0.0, -1.0, 1.0), (-0.5, -0.5, 2.0)];
                    weights(&looks.map(|(dx, dy, k)| (x + dx + 1.0, y + dy + 1.0, k)), 1.0 / 12.0)
                });
                bands(&mut to.px, tw, pool, y0, y1, x1.saturating_sub(x0), |first, band| {
                    for (r, line) in band.chunks_mut(tw).enumerate() {
                        let y = first + r;
                        let inner = even && y >= 4 && y / 2 + 3 <= from.h;
                        let v = (y as f32 + 0.5) / th as f32;
                        for (x, out) in line.iter_mut().enumerate().take(x1).skip(x0) {
                            if inner && x >= 4 && x / 2 + 3 <= from.w {
                                let c = from.sum(x / 2 - 2, y / 2 - 2, &ready[(x & 1) + (y & 1) * 2]);
                                *out = if share >= 1.0 { c } else { mix(*out, c, share) };
                                continue;
                            }
                            let u = (x as f32 + 0.5) / tw as f32;
                            let mut c = [0.0; 4];
                            for (dx, dy, k) in [(-2.0, 0.0, 1.0), (-1.0, 1.0, 2.0), (0.0, 2.0, 1.0), (1.0, 1.0, 2.0), (2.0, 0.0, 1.0), (1.0, -1.0, 2.0), (0.0, -2.0, 1.0), (-1.0, -1.0, 2.0)] {
                                let s = from.at(u + dx * hx, v + dy * hy);
                                (0..3).for_each(|i| c[i] += s[i] * k);
                            }
                            *out = mix(*out, c.map(|v| v / 12.0), share);
                        }
                    }
                });
            }
        };
        if level > 0 && n > 0 {
            if n > middle + 1 {
                up(&self.chain[middle + 1], &mut self.mid, around_up(middle), 1.0);
            } else {
                let from = &self.chain[n - 1];
                let (mw, mh) = (self.mid.w, self.mid.h);
                for (i, to) in self.mid.px.iter_mut().enumerate() {
                    *to = from.at(((i % mw) as f32 + 0.5) / mw as f32, ((i / mw) as f32 + 0.5) / mh as f32);
                }
            }
        }
        for i in (self.stop + 1..n).rev() {
            let (to, from) = self.chain.split_at_mut(i);
            up(&from[0], &mut to[i - 1], around_up(i - 1), (asked - i as f32).min(1.0));
        }
    }
}

impl Paint {
    pub fn new(w: usize, h: usize, scale: f32) -> Paint {
        // Typing goes first: never all of the processor. More than four threads paint slower on
        // Linux; half and one more is much faster than half where there are four or six.
        let all = std::thread::available_parallelism().map_or(2, |n| n.get());
        let threads = (all / 2 + 1).min(all.saturating_sub(1)).clamp(1, 4);
        Paint { pool: std::sync::Arc::new(Pool::new(threads)), ..Paint::sized(w, h, scale) }
    }
    fn sized(w: usize, h: usize, scale: f32) -> Paint {
        let middle = usize::from(scale >= 1.5);
        let part = 4 * (middle + 1);
        Paint {
            w,
            h,
            pool: std::sync::Arc::new(Pool::new(1)),
            silk: Small::new(w.div_ceil(part), h.div_ceil(part)),
            back: Below::new(w, h, middle),
            over: Below::new(w, h, middle),
            photo: None,
            grain: (0..w * h).map(|i| (hash((i % w) as f32 + 0.5, (i / w) as f32 + 0.5) - 0.5) / 255.0).collect(),
            edge: Skin::default().table(),
            furthest: Skin::default().furthest(),
            was: None,
            drawn: -1.0,
            prev: vec![],
            prev_base: 0,
            prev_mouse: [0.0; 2],
            whole: true,
            image: (0, 0, vec![]),
            slow: false,
            late: 0,
            level: 0,
        }
    }

    /// Pixels as blue, green, red and one more, row after row.
    pub fn set_photo(&mut self, w: usize, h: usize, bgra: &[u8]) {
        self.whole = true;
        self.was = None;
        if w == 0 || h == 0 || bgra.len() != w * h * 4 {
            self.photo = None;
            return;
        }
        let px: Vec<u32> = bgra.chunks_exact(4).map(|p| u32::from_le_bytes([p[0], p[1], p[2], 255])).collect();
        let mut levels = vec![(w, h, px)];
        while let Some((w, h, px)) = levels.last().filter(|l| l.0 > 1 || l.1 > 1) {
            let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
            let half: Vec<u32> = (0..nw * nh)
                .map(|i| {
                    let (x, y) = (i % nw * 2, i / nw * 2);
                    let at = |x: usize, y: usize| unpack(px[y.min(h - 1) * w + x.min(w - 1)]);
                    let four = [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)];
                    pack(std::array::from_fn(|c| four.iter().map(|p| p[c]).sum::<f32>() / 4.0))
                })
                .collect();
            levels.push((nw, nh, half));
        }
        self.photo = Some(Photo { levels });
    }
    pub fn set_image(&mut self, w: usize, h: usize, px: &[u32]) {
        self.image = (w, h, px.to_vec());
    }
    /// The same in another size; the person's picture stays.
    pub fn resized(self, w: usize, h: usize, scale: f32) -> Paint {
        Paint { photo: self.photo, slow: self.slow, image: self.image, pool: self.pool, ..Paint::sized(w, h, scale) }
    }
    pub fn is_for(&self, w: usize, h: usize, scale: f32) -> bool {
        (self.w, self.h, self.back.middle) == (w, h, usize::from(scale >= 1.5))
    }

    /// How finely glass is drawn: a processor leaves the finest to those who ask for it.
    pub fn level(&self, s: &Scene) -> u8 {
        match s.skin.quality {
            Quality::Full => 2,
            Quality::Medium => 1,
            Quality::Simple => 0,
            Quality::Auto if self.slow => 0,
            Quality::Auto if s.frozen => 1,
            Quality::Auto => 2,
        }
    }

    pub fn slow(&self) -> bool {
        self.slow
    }

    pub fn moves(&self, s: &Scene) -> bool {
        !s.eco && !s.frozen && s.skin.back_speed > 0.0 && (s.kind == 0 || s.kind == 3 && self.photo.is_none())
    }

    /// Draw a frame into `out`, which must hold what the last call left there. False: nothing in it
    /// has changed.
    pub fn draw(&mut self, f: &Frame, atlas: &[u8], s: &Scene, mouse: [f32; 2], time: f64, out: &mut [u32]) -> bool {
        let start = std::time::Instant::now();
        let (w, h) = (self.w, self.h);
        let size = (w as u32, h as u32);
        let flat = s.eco || !s.skin.glass;
        let mouse = if s.skin.near > 0.0 && !flat { mouse } else { [-1e4; 2] };
        let other = self.was.as_ref() != Some(s);
        let due = (time - self.drawn).abs() / f64::from(s.skin.back_speed.max(0.01)) > if self.slow { SLOW_STEP } else { STEP };
        let level = self.level(s);
        // Plainer glass is plainer everywhere, not only where something has changed.
        let other = other || level != self.level;
        self.level = level;
        let again = other || self.drawn < 0.0 || self.moves(s) && due;
        let asked = s.skin.halvings(s.scale);
        let all = [[0, 0, size.0, size.1]];
        if again {
            if self.was.as_ref().is_none_or(|w| w.skin != s.skin) {
                (self.edge, self.furthest) = (s.skin.table(), s.skin.furthest());
            }
            self.background(s, time);
            if !flat {
                self.back.soften(w, h, asked, s.skin.classic, level, &all, &self.pool);
            }
            (self.was, self.drawn, self.whole) = (Some(s.clone()), time.max(0.0), true);
        }
        let base = f.snaps.iter().copied().find(|&n| n > 0).unwrap_or(f.quads.len() as u32) as usize;
        let areas = if self.whole {
            all.to_vec()
        } else if mouse == self.prev_mouse && !differs(&self.prev, &f.quads) {
            return false;
        } else {
            damage(&self.prev, &f.quads, self.prev_base, base, (mouse != self.prev_mouse).then_some(s.scale), size)
        };
        #[cfg(test)]
        if std::env::var_os("AXELKEYS_TIMES").is_some() {
            println!("  background {:.1} ms", start.elapsed().as_secs_f64() * 1e3);
        }
        self.whole = false;
        self.prev.clone_from(&f.quads);
        (self.prev_base, self.prev_mouse) = (base, mouse);
        if areas.is_empty() {
            return false;
        }
        let reach = Reach { edge: s.skin.edge * s.scale, furthest: if level == 0 { 0.0 } else { self.furthest }, classic: s.skin.classic };
        for &[x0, y0, x1, y1] in &areas {
            for y in y0 as usize..y1 as usize {
                let row = y * w + x0 as usize..y * w + x1 as usize;
                out[row.clone()].copy_from_slice(&self.back.sharp[row]);
            }
        }
        let total = f.quads.len();
        let mut from = 0;
        let mut on_shapes = false;
        for (i, &to) in f.snaps.iter().chain([&(total as u32)]).enumerate() {
            let to = to as usize;
            self.shapes(&f.quads[from..to], &areas, s, mouse, level, asked, atlas, on_shapes, out);
            from = to;
            if to > 0 && to < total {
                let until = f.snaps.get(i + 1).map_or(total, |v| *v as usize);
                let read = under_glass(&f.quads[to..until], &areas, &reach, size);
                if !read.is_empty() {
                    let n = asked.ceil() as usize;
                    for &a in &read {
                        let [x0, y0, x1, y1] = grow(a, if n == 0 { 4 } else { around_sharp(n) }, size);
                        for y in y0 as usize..y1 as usize {
                            let row = y * w + x0 as usize..y * w + x1 as usize;
                            self.over.sharp[row.clone()].copy_from_slice(&out[row]);
                        }
                    }
                    self.over.soften(w, h, asked, s.skin.classic, level, &read, &self.pool);
                }
                on_shapes = true;
            }
        }
        // Too many late pictures: this processor gets plainer glass for as long as the window is open.
        self.late = if start.elapsed().as_millis() > LATE { self.late + 2 } else { self.late.saturating_sub(1) };
        self.slow |= self.late >= 16;
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn shapes(&self, quads: &[Quad], areas: &[Area], s: &Scene, mouse: [f32; 2], level: u8, asked: f32, atlas: &[u8], on_shapes: bool, out: &mut [u32]) {
        if quads.is_empty() {
            return;
        }
        let hand = s.skin.near_colour.map_or([1.0; 3], |c| c.map(|v| f32::from(v) / 255.0));
        let lens = Lens {
            w: self.w,
            h: self.h,
            skin: &s.skin,
            edge: &self.edge,
            light: s.light,
            mouse,
            level,
            share: asked.min(1.0),
            sun: s.skin.sun(),
            hand: [hand[0], hand[1], hand[2], 1.0],
            below: if on_shapes { &self.over } else { &self.back },
            grain: &self.grain,
            atlas,
            image: &self.image,
            k: s.scale,
        };
        // All parts at once: starting the threads anew for each would take longer than the drawing.
        let (top, bottom) = areas.iter().fold((self.h, 0), |(t, b), a| (t.min(a[1] as usize), b.max(a[3] as usize)));
        let each = areas.iter().map(|&a| surface_of(a) as usize).sum::<usize>() / (bottom - top).max(1);
        bands(out, self.w, &self.pool, top, bottom, each, |first, band| {
            let last = first + band.len() / self.w;
            for &a in areas.iter().filter(|a| (a[1] as usize) < last && a[3] as usize > first) {
                for q in quads {
                    lens.shape(q, a, first, band);
                }
            }
        });
    }

    /// What is behind all the panes, into `back.sharp`.
    fn background(&mut self, s: &Scene, time: f64) {
        let (w, h, light) = (self.w, self.h, s.light);
        if s.eco {
            let c = match s.tones {
                Some(t) => std::array::from_fn(|i| t[0][i] + (t[2][i] - t[0][i]) * light),
                None => [0.055 + 0.875 * light; 4],
            };
            return self.back.sharp.fill(pack(c));
        }
        let gain = s.skin.back_bright;
        let bright = move |c: Px| -> Px { c.map(|v| (v * gain * (1.0 - light) + (1.0 - (1.0 - v) * (2.0 - gain)) * light).clamp(0.0, 1.0)) };
        let grain = &self.grain;
        if let (3, Some(photo)) = (s.kind, &self.photo) {
            let first = (photo.levels[0].0 as u32, photo.levels[0].1 as u32);
            let window = (w as u32, h as u32);
            let (fit, lod) = (cover(window, first), level(window, first, s.blur));
            let read = |u: f32, v: f32, lod: f32| -> Px {
                let i = (lod.max(0.0) as usize).min(photo.levels.len() - 1);
                let one = |i: usize| {
                    let (w, h, px) = &photo.levels[i];
                    let (fx, fy) = ((u * *w as f32 - 0.5).clamp(0.0, (w - 1) as f32), (v * *h as f32 - 0.5).clamp(0.0, (h - 1) as f32));
                    let (x0, y0) = (fx as usize, fy as usize);
                    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
                    let (a, b) = (mix(unpack(px[y0 * w + x0]), unpack(px[y0 * w + x1]), fx.fract()), mix(unpack(px[y1 * w + x0]), unpack(px[y1 * w + x1]), fx.fract()));
                    mix(a, b, fy.fract())
                };
                let t = (lod - i as f32).clamp(0.0, 1.0);
                if t < 0.01 { one(i) } else { mix(one(i), one((i + 1).min(photo.levels.len() - 1)), t) }
            };
            bands(&mut self.back.sharp, w, &self.pool, 0, h, w, |first_row, band| {
                for (r, line) in band.chunks_mut(w).enumerate() {
                    let y = first_row + r;
                    let v = 0.5 + ((y as f32 + 0.5) / h as f32 - 0.5) * fit[1];
                    for (x, out) in line.iter_mut().enumerate() {
                        let u = 0.5 + ((x as f32 + 0.5) / w as f32 - 0.5) * fit[0];
                        let c = if lod < 1.0 {
                            read(u, v, lod)
                        } else {
                            let near = lod - 1.0;
                            let (dx, dy) = (near.exp2() / first.0 as f32, near.exp2() / first.1 as f32);
                            let mut c = [0.0; 4];
                            for (j, ky) in [(-1.0, 1.0), (0.0, 2.0), (1.0, 1.0)] {
                                for (i, kx) in [(-1.0, 1.0), (0.0, 2.0), (1.0, 1.0)] {
                                    let p = read(u + i * dx, v + j * dy, near);
                                    (0..3).for_each(|n| c[n] += p[n] * kx * ky / 16.0);
                                }
                            }
                            c
                        };
                        let c = bright(mix(c, [light; 4], s.dim));
                        *out = pack(c.map(|v| v + grain[y * w + x]));
                    }
                }
            });
            return;
        }
        let kind = if s.kind == 3 { 0 } else { s.kind };
        let at = if self.moves(s) { time } else { 0.0 };
        let drift = [0.03, 0.11, 0.09, 0.05, 0.06].map(|speed: f64| (at * speed % 64.0) as f32);
        let tones = s.tones;
        let paint = move |dark: f32, white: f32| -> Px {
            match tones {
                Some(t) => {
                    let night = mix(t[0], t[1], ((dark - 0.022) * 1.3).clamp(0.0, 1.0));
                    let day = mix(t[2], t[3], ((1.0 - white) / 0.42).clamp(0.0, 1.0));
                    mix(night, day, light)
                }
                None => [dark + (white - dark) * light; 4],
            }
        };
        let asp = w as f32 / h as f32;
        let own = tones.is_some();
        let noise = Noise::get();
        let (sw, sh) = (self.silk.w, self.silk.h);
        let norm = |a: [f32; 3]| {
            let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
            a.map(|v| v / l)
        };
        let (l1, l2) = (norm([-0.55, -0.75, 0.5]), norm([0.85, 0.35, 0.35]));
        bands(&mut self.silk.px, sw, &self.pool, 0, sh, sw * 4, |first, band| {
            for (r, line) in band.chunks_mut(sw).enumerate() {
                let v = ((first + r) as f32 + 0.5) / sh as f32;
                for (x, out) in line.iter_mut().enumerate() {
                    let u = (x as f32 + 0.5) / sw as f32;
                    *out = match kind {
                        1 if own => paint(0.022, 1.0),
                        1 => [0.055 + 0.875 * light; 4],
                        2 => {
                            let across = smooth(0.0, 1.0, u * 0.45 + v * 0.55);
                            let lamp = 1.0 - smooth(0.0, 0.9, (u - 0.8).hypot(v - 0.15));
                            let dark = 0.02 + 0.10 * across + 0.09 * lamp;
                            let white = 0.82 + 0.10 * (1.0 - across) + 0.08 * lamp;
                            if own { paint(dark * 3.0, 1.0 - (1.0 - white) * 2.0) } else { paint(dark, white) }
                        }
                        _ => {
                            let (px, py) = (u * asp * 1.55, v * 1.55);
                            const E: f32 = 0.012;
                            let h0 = noise.folds(px, py, &drift);
                            let (dx, dy) = (noise.folds(px + E, py, &drift) - h0, noise.folds(px, py + E, &drift) - h0);
                            let n = norm([-dx / E * 1.05, -dy / E * 1.05, 1.0]);
                            let dot = |l: [f32; 3]| (n[0] * l[0] + n[1] * l[1] + n[2] * l[2]).max(0.0);
                            let (a, b) = (dot(l1), dot(l2));
                            let silk = a * a * a * 0.85 + b.powi(7) * 0.55;
                            let edge = 1.0 - smooth(0.25, 1.25, (u - 0.62).hypot(v - 0.42));
                            let steep = dx.hypot(dy) / E;
                            let bump = |x: f32| (-x * x).exp();
                            let thread = bump((h0 - 0.50) / (0.010 + 0.012 * steep)) * 0.5 + bump((h0 - 0.63) / (0.006 + 0.010 * steep)) * 0.35;
                            let dark = 0.022 + (silk * 0.80 + thread * smooth(0.15, 1.1, steep) * 0.55) * (0.45 + 0.55 * edge);
                            let white = 1.0 - (1.0 - (a * 0.75 + 0.42).clamp(0.0, 1.0).powf(1.4)) * 0.42 * (0.6 + 0.4 * edge);
                            paint(dark / (1.0 + dark * 0.35), white)
                        }
                    };
                }
            }
        });
        if s.skin.back_blur > 0.0 {
            // The same spiral of looks as in the shader.
            let far = s.skin.back_blur * 0.09;
            let looks: Vec<(f32, f32, f32)> = (1..=28)
                .map(|i| {
                    let (k, turn) = ((i as f32 / 28.0).sqrt(), i as f32 * 2.39996);
                    (turn.cos() * k * far * h as f32 / w as f32, turn.sin() * k * far, (-2.2 * k * k).exp())
                })
                .collect();
            let sum: f32 = 1.0 + looks.iter().map(|l| l.2).sum::<f32>();
            let from = std::mem::replace(&mut self.silk, Small::new(sw, sh));
            bands(&mut self.silk.px, sw, &self.pool, 0, sh, sw * 4, |first, band| {
                for (r, line) in band.chunks_mut(sw).enumerate() {
                    let v = ((first + r) as f32 + 0.5) / sh as f32;
                    for (x, out) in line.iter_mut().enumerate() {
                        let u = (x as f32 + 0.5) / sw as f32;
                        let mut c = from.at(u, v);
                        for &(dx, dy, k) in &looks {
                            let p = from.at(u + dx, v + dy);
                            (0..3).for_each(|i| c[i] += p[i] * k);
                        }
                        *out = c.map(|v| v / sum);
                    }
                }
            });
        }
        let silk = &self.silk;
        bands(&mut self.back.sharp, w, &self.pool, 0, h, w, |first, band| {
            for (r, line) in band.chunks_mut(w).enumerate() {
                let y = first + r;
                let v = (y as f32 + 0.5) / h as f32;
                // The row between two of the small picture first, then along it.
                let fy = (v * silk.h as f32 - 0.5).clamp(0.0, (silk.h - 1) as f32);
                let (y0, y1) = (fy as usize, (fy as usize + 1).min(silk.h - 1));
                let row: Vec<Px> = (0..silk.w).map(|i| bright(mix(silk.px[y0 * silk.w + i], silk.px[y1 * silk.w + i], fy.fract()))).collect();
                let step = silk.w as f32 / w as f32;
                let grain = &grain[y * w..][..w];
                for (x, out) in line.iter_mut().enumerate() {
                    let fx = ((x as f32 + 0.5) * step - 0.5).clamp(0.0, (silk.w - 1) as f32);
                    let i = fx as usize;
                    let c = mix(row[i], row[(i + 1).min(silk.w - 1)], fx - i as f32);
                    let g = grain[x];
                    *out = pack(c.map(|v| v + g));
                }
            }
        });
    }
}
