//! DjVu scans: a wavelet picture behind a layer of small, often repeated marks.
//!
//! The decoding follows DjVuLibre, copyright 1999-2001 LizardTech, Leon Bottou
//! and Yann Le Cun, which may be used under the GPL, version 2 or later.

use std::rc::Rc;

use crate::bytes::Bytes;

/// Chance, threshold, and where to go after the likely and the unlikely bit.
#[rustfmt::skip]
const CHANCES: [(u16, u16, u8, u8); 251] = [(32768, 0, 84, 145),(32768, 0, 3, 4),(32768, 0, 4, 3),(27581, 4261, 5, 1),(27581, 4261, 6, 2),(23877, 7976, 7, 3),(23877, 7976, 8, 4),(20921, 11219, 9, 5),(20921, 11219, 10, 6),(18451, 14051, 11, 7),(18451, 14051, 12, 8),(16341, 16524, 13, 9),(16341, 16524, 14, 10),(14513, 18685, 15, 11),(14513, 18685, 16, 12),(12917, 20573, 17, 13),(12917, 20573, 18, 14),(11517, 22224, 19, 15),(11517, 22224, 20, 16),(10277, 23665, 21, 17),(10277, 23665, 22, 18),(9131, 24923, 23, 19),(9131, 24923, 24, 20),(8071, 26021, 25, 21),(8071, 26021, 26, 22),(7099, 26978, 27, 23),(7099, 26978, 28, 24),(6213, 27810, 29, 25),(6213, 27810, 30, 26),(5411, 28532, 31, 27),(5411, 28532, 32, 28),(4691, 29158, 33, 29),(4691, 29158, 34, 30),(4047, 29700, 35, 31),(4047, 29700, 36, 32),(3477, 30166, 37, 33),(3477, 30166, 38, 34),(2973, 30568, 39, 35),(2973, 30568, 40, 36),(2531, 30914, 41, 37),(2531, 30914, 42, 38),(2145, 31210, 43, 39),(2145, 31210, 44, 40),(1809, 31463, 45, 41),(1809, 31463, 46, 42),(1521, 31678, 47, 43),(1521, 31678, 48, 44),(1273, 31861, 49, 45),(1273, 31861, 50, 46),(1061, 32015, 51, 47),(1061, 32015, 52, 48),(881, 32145, 53, 49),(881, 32145, 54, 50),(729, 32254, 55, 51),(729, 32254, 56, 52),(601, 32346, 57, 53),(601, 32346, 58, 54),(493, 32422, 59, 55),(493, 32422, 60, 56),(403, 32486, 61, 57),(403, 32486, 62, 58),(329, 32538, 63, 59),(329, 32538, 64, 60),(267, 32581, 65, 61),(267, 32581, 66, 62),(213, 32619, 67, 63),(213, 32619, 68, 64),(165, 32653, 69, 65),(165, 32653, 70, 66),(123, 32682, 71, 67),(123, 32682, 72, 68),(87, 32707, 73, 69),(87, 32707, 74, 70),(59, 32727, 75, 71),(59, 32727, 76, 72),(35, 32743, 77, 73),(35, 32743, 78, 74),(19, 32754, 79, 75),(19, 32754, 80, 76),(7, 32762, 81, 77),(7, 32762, 82, 78),(1, 32767, 81, 79),(1, 32767, 82, 80),(22165, 0, 9, 85),(9454, 0, 86, 226),(32768, 0, 5, 6),(3376, 0, 88, 176),(18458, 0, 89, 143),(1153, 0, 90, 138),(13689, 0, 91, 141),(378, 0, 92, 112),(9455, 0, 93, 135),(123, 0, 94, 104),(6520, 0, 95, 133),(40, 0, 96, 100),(4298, 0, 97, 129),(13, 0, 82, 98),(2909, 0, 99, 127),(52, 0, 76, 72),(1930, 0, 101, 125),(160, 0, 70, 102),(1295, 0, 103, 123),(279, 0, 66, 60),(856, 0, 105, 121),(490, 0, 106, 110),(564, 0, 107, 119),(324, 0, 66, 108),(371, 0, 109, 117),(564, 0, 60, 54),(245, 0, 111, 115),(851, 0, 56, 48),(161, 0, 69, 113),(1477, 0, 114, 134),(282, 0, 65, 59),(975, 0, 116, 132),(426, 0, 61, 55),(645, 0, 118, 130),(646, 0, 57, 51),(427, 0, 120, 128),(979, 0, 53, 47),(282, 0, 122, 126),(1477, 0, 49, 41),(186, 0, 124, 62),(2221, 0, 43, 37),(122, 0, 72, 66),(3276, 0, 39, 31),(491, 0, 60, 54),(4866, 0, 33, 25),(742, 0, 56, 50),(7041, 0, 29, 131),(1118, 0, 52, 46),(9455, 0, 23, 17),(1680, 0, 48, 40),(10341, 0, 23, 15),(2526, 0, 42, 136),(14727, 0, 137, 7),(3528, 0, 38, 32),(11417, 0, 21, 139),(4298, 0, 140, 172),(15199, 0, 15, 9),(2909, 0, 142, 170),(22165, 0, 9, 85),(1930, 0, 144, 168),(32768, 0, 141, 248),(1295, 0, 146, 166),(9454, 0, 147, 247),(856, 0, 148, 164),(3376, 0, 149, 197),(564, 0, 150, 162),(1153, 0, 151, 95),(371, 0, 152, 160),(378, 0, 153, 173),(245, 0, 154, 158),(123, 0, 155, 165),(161, 0, 70, 156),(40, 0, 157, 161),(282, 0, 66, 60),(13, 0, 81, 159),(426, 0, 62, 56),(52, 0, 75, 71),(646, 0, 58, 52),(160, 0, 69, 163),(979, 0, 54, 48),(279, 0, 65, 59),(1477, 0, 50, 42),(490, 0, 167, 171),(2221, 0, 44, 38),(324, 0, 65, 169),(3276, 0, 40, 32),(564, 0, 59, 53),(4866, 0, 34, 26),(851, 0, 55, 47),(7041, 0, 30, 174),(1477, 0, 175, 193),(9455, 0, 24, 18),(975, 0, 177, 191),(11124, 0, 178, 222),(645, 0, 179, 189),(8221, 0, 180, 218),(427, 0, 181, 187),(5909, 0, 182, 216),(282, 0, 183, 185),(4023, 0, 184, 214),(186, 0, 69, 61),(2663, 0, 186, 212),(491, 0, 59, 53),(1767, 0, 188, 210),(742, 0, 55, 49),(1174, 0, 190, 208),(1118, 0, 51, 45),(781, 0, 192, 206),(1680, 0, 47, 39),(518, 0, 194, 204),(2526, 0, 41, 195),(341, 0, 196, 202),(3528, 0, 37, 31),(225, 0, 198, 200),(11124, 0, 199, 243),(148, 0, 72, 64),(8221, 0, 201, 239),(392, 0, 62, 56),(5909, 0, 203, 237),(594, 0, 58, 52),(4023, 0, 205, 235),(899, 0, 54, 48),(2663, 0, 207, 233),(1351, 0, 50, 44),(1767, 0, 209, 231),(2018, 0, 46, 38),(1174, 0, 211, 229),(3008, 0, 40, 34),(781, 0, 213, 227),(4472, 0, 36, 28),(518, 0, 215, 225),(6618, 0, 30, 22),(341, 0, 217, 223),(9455, 0, 26, 16),(225, 0, 219, 221),(12814, 0, 20, 220),(148, 0, 71, 63),(17194, 0, 14, 8),(392, 0, 61, 55),(17533, 0, 14, 224),(594, 0, 57, 51),(24270, 0, 8, 2),(899, 0, 53, 47),(32768, 0, 228, 87),(1351, 0, 49, 43),(18458, 0, 230, 246),(2018, 0, 45, 37),(13689, 0, 232, 244),(3008, 0, 39, 33),(9455, 0, 234, 238),(4472, 0, 35, 27),(6520, 0, 138, 236),(6618, 0, 29, 21),(10341, 0, 24, 16),(9455, 0, 25, 15),(14727, 0, 240, 8),(12814, 0, 19, 241),(11417, 0, 22, 242),(17194, 0, 13, 7),(15199, 0, 16, 10),(17533, 0, 13, 245),(22165, 0, 10, 2),(24270, 0, 7, 1),(32768, 0, 244, 83),(32768, 0, 249, 250),(22165, 0, 10, 2),(18458, 0, 89, 143),(18458, 0, 230, 246),];

/// More than any scanned page, in pixels.
const MAX_PAGE: usize = 200_000_000;

// ---- The bit coder ----

struct Coder<'a> {
    d: &'a [u8],
    at: usize,
    a: u32,
    code: u32,
    fence: u32,
    buffer: u32,
    left: u32,
}

impl<'a> Coder<'a> {
    fn new(d: &'a [u8]) -> Coder<'a> {
        let mut c = Coder {
            d,
            at: 0,
            a: 0,
            code: 0,
            fence: 0,
            buffer: 0,
            left: 0,
        };
        c.code = c.byte() << 8 | c.byte();
        c.fill();
        c.fence = c.code.min(0x7fff);
        c
    }

    fn byte(&mut self) -> u32 {
        self.at += 1;
        self.d.get(self.at - 1).copied().unwrap_or(255).into()
    }

    /// Whether far more was asked for than there is, so that what comes out has
    /// no meaning.
    fn over(&self) -> bool {
        self.at > self.d.len() + 64
    }

    fn fill(&mut self) {
        while self.left <= 24 {
            self.buffer = self.buffer << 8 | self.byte();
            self.left += 8;
        }
    }

    fn shift(&mut self, by: u32) {
        self.left -= by;
        self.a = self.a << by & 0xffff;
        self.code = (self.code << by & 0xffff) | (self.buffer >> self.left & ((1 << by) - 1));
        if self.left < 16 {
            self.fill();
        }
        self.fence = self.code.min(0x7fff);
    }

    /// Whether the unlikely bit came up, for a likely part that ends at `z`.
    fn unlikely(&mut self, z: u32) -> bool {
        if z > self.code {
            let z = 0x10000 - z;
            self.a += z;
            self.code += z;
            let by = (!self.a & 0xffff).leading_zeros() - 16;
            self.shift(by);
            true
        } else {
            self.a = z;
            self.shift(1);
            false
        }
    }

    fn bit(&mut self, chance: &mut u8) -> bool {
        let (step, mark, up, down) = CHANCES[usize::from(*chance).min(250)];
        let z = self.a + u32::from(step);
        let usual = *chance & 1 == 1;
        if z <= self.fence {
            self.a = z;
            return usual;
        }
        let z = z.min(0x6000 + ((z + self.a) >> 2));
        let before = self.a;
        if self.unlikely(z) {
            *chance = down;
            !usual
        } else {
            if before >= u32::from(mark) {
                *chance = up;
            }
            usual
        }
    }

    fn plain(&mut self) -> bool {
        self.unlikely(0x8000 + (self.a >> 1))
    }

    fn sign(&mut self) -> bool {
        self.unlikely(0x8000 + ((3 * self.a) >> 3))
    }
}

// ---- Small lists, sorted and packed ----

fn unpack(d: &[u8]) -> Option<Vec<u8>> {
    let mut c = Coder::new(d);
    let mut chances = [0u8; 300];
    let mut out = Vec::new();
    loop {
        let mut size = 0usize;
        for _ in 0..24 {
            size = size << 1 | usize::from(c.plain());
        }
        if size == 0 || c.over() {
            return Some(out);
        }
        if size > 4096 * 1024 || out.len() > 64 << 20 {
            return None;
        }
        let speed = if c.plain() {
            1 + u32::from(c.plain())
        } else {
            0
        };
        let mut order: [u8; 256] = std::array::from_fn(|i| i as u8);
        let mut often = [0u32; 4];
        let mut add = 4u32;
        let mut last = 3usize;
        let mut end = None;
        let mut data = vec![0u8; size];
        for (i, slot) in data.iter_mut().enumerate() {
            if c.over() {
                return None;
            }
            let near = last.min(2);
            last = if c.bit(&mut chances[near]) {
                0
            } else if c.bit(&mut chances[3 + near]) {
                1
            } else {
                let mut from = 6;
                let mut found = 256;
                for bits in 1..8 {
                    if c.bit(&mut chances[from]) {
                        let mut n = 1usize;
                        for _ in 0..bits {
                            n = n << 1 | usize::from(c.bit(&mut chances[from + n]));
                        }
                        found = n;
                        break;
                    }
                    from += 1 << bits;
                }
                found
            };
            if last == 256 {
                end = Some(i);
                continue;
            }
            let v = order[last];
            *slot = v;
            add += add >> speed;
            if add > 0x1000_0000 {
                add >>= 24;
                often.iter_mut().for_each(|f| *f >>= 24);
            }
            let now = add + often.get(last).copied().unwrap_or(0);
            let mut k = last;
            while k >= 4 {
                order[k] = order[k - 1];
                k -= 1;
            }
            while k > 0 && now >= often[k - 1] {
                order[k] = order[k - 1];
                often[k] = often[k - 1];
                k -= 1;
            }
            order[k] = v;
            often[k] = now;
        }
        let end = end.filter(|&e| e > 0)?;
        let mut count = [0u32; 256];
        let mut place = vec![0u32; size];
        for (i, &v) in data.iter().enumerate().filter(|&(i, _)| i != end) {
            place[i] = count[usize::from(v)];
            count[usize::from(v)] += 1;
        }
        let mut sum = 1;
        for n in &mut count {
            (*n, sum) = (sum, sum + *n);
        }
        let start = out.len();
        out.resize(start + size - 1, 0);
        let mut i = 0;
        for slot in out[start..].iter_mut().rev() {
            let v = data[i];
            *slot = v;
            i = (count[usize::from(v)] + place[i]) as usize;
        }
    }
}

// ---- The wavelet picture ----

const STEPS: [i32; 16] = [
    0x4000, 0x8000, 0x8000, 0x10000, 0x10000, 0x10000, 0x20000, 0x20000, 0x20000, 0x40000, 0x40000,
    0x40000, 0x80000, 0x40000, 0x40000, 0x80000,
];
const BANDS: [(usize, usize); 10] = [
    (0, 1),
    (1, 1),
    (2, 1),
    (3, 1),
    (4, 4),
    (8, 4),
    (12, 4),
    (16, 16),
    (32, 16),
    (48, 16),
];
const ZERO: u8 = 1;
const ACTIVE: u8 = 2;
const NEW: u8 = 4;
const UNKNOWN: u8 = 8;

/// One of the up to three parts of the picture: brightness or a colour.
struct Plane {
    width: usize,
    height: usize,
    /// The sizes rounded up to whole blocks of 32.
    wide: usize,
    /// 1024 numbers to a block, from coarse to fine.
    values: Vec<i16>,
    /// Which sixteens of each block have been met yet.
    met: Vec<u64>,
    low: [i32; 16],
    high: [i32; 10],
    band: usize,
    done: bool,
    states: [u8; 256],
    starts: [u8; 16],
    buckets: [[u8; 8]; 10],
    detail: u8,
    root: u8,
}

impl Plane {
    fn new(width: usize, height: usize) -> Plane {
        let wide = width.next_multiple_of(32);
        let blocks = wide / 32 * height.div_ceil(32);
        let mut low = [0; 16];
        for (i, v) in low.iter_mut().enumerate() {
            *v = STEPS[if i < 4 { i } else { 3 + i / 4 }];
        }
        let mut high = [0; 10];
        high[1..].copy_from_slice(&STEPS[7..]);
        Plane {
            width,
            height,
            wide,
            values: vec![0; blocks * 1024],
            met: vec![0; blocks],
            low,
            high,
            band: 0,
            done: false,
            states: [0; 256],
            starts: [0; 16],
            buckets: [[0; 8]; 10],
            detail: 0,
            root: 0,
        }
    }

    /// Makes one band one bit finer.
    fn slice(&mut self, c: &mut Coder) {
        if self.done {
            return;
        }
        let band = self.band;
        let fine = |v: i32| v > 0 && v < 0x8000;
        let wanted = if band == 0 {
            let mut any = false;
            for (state, &step) in self.states.iter_mut().zip(&self.low) {
                *state = if fine(step) { UNKNOWN } else { ZERO };
                any |= fine(step);
            }
            any
        } else {
            fine(self.high[band])
        };
        if wanted {
            for block in 0..self.met.len() {
                if c.over() {
                    break;
                }
                self.block(c, block);
            }
        }
        self.high[band] >>= 1;
        if band == 0 {
            self.low.iter_mut().for_each(|v| *v >>= 1);
        }
        self.band += 1;
        if self.band == BANDS.len() {
            self.band = 0;
            self.done = self.high[9] == 0;
        }
    }

    fn block(&mut self, c: &mut Coder, block: usize) {
        let band = self.band;
        let (first, count) = BANDS[band];
        let v = &mut self.values[block * 1024..][..1024];
        let met = &mut self.met[block];
        let states = &mut self.states;
        let mut buckets = [0u8; 16];
        let mut all = 0;
        for (n, bucket) in buckets.iter_mut().enumerate().take(count) {
            if *met >> (first + n) & 1 == 0 {
                *bucket = UNKNOWN;
            } else {
                for i in 0..16 {
                    let state = &mut states[n * 16 + i];
                    if band != 0 || *state != ZERO {
                        *state = if v[(first + n) * 16 + i] != 0 {
                            ACTIVE
                        } else {
                            UNKNOWN
                        };
                    }
                    *bucket |= *state;
                }
            }
            all |= *bucket;
        }
        if count < 16 || all & ACTIVE != 0 || (all & UNKNOWN != 0 && c.bit(&mut self.root)) {
            all |= NEW;
        }
        if all & NEW != 0 {
            for (n, bucket) in buckets.iter_mut().enumerate().take(count) {
                if *bucket & UNKNOWN == 0 {
                    continue;
                }
                let mut context = 0;
                if band > 0 {
                    // The four coarser numbers that cover the same place.
                    let over = (first + n) * 4;
                    context = v[over..over + 4].iter().filter(|&&v| v != 0).count().min(3);
                }
                if all & ACTIVE != 0 {
                    context |= 4;
                }
                if c.bit(&mut self.buckets[band][context]) {
                    *bucket |= NEW;
                }
            }
            for (n, &bucket) in buckets.iter().enumerate().take(count) {
                if bucket & NEW == 0 {
                    continue;
                }
                let own = &mut states[n * 16..][..16];
                if *met >> (first + n) & 1 == 0 {
                    *met |= 1 << (first + n);
                    for s in own.iter_mut().filter(|s| band != 0 || **s != ZERO) {
                        *s = UNKNOWN;
                    }
                }
                let mut hope = own.iter().filter(|&&s| s & UNKNOWN != 0).count();
                for i in 0..16 {
                    if own[i] & UNKNOWN == 0 {
                        continue;
                    }
                    let step = if band == 0 {
                        self.low[i]
                    } else {
                        self.high[band]
                    };
                    let context = hope.min(7) | if bucket & ACTIVE != 0 { 8 } else { 0 };
                    if c.bit(&mut self.starts[context]) {
                        own[i] |= NEW;
                        let half = step >> 1;
                        let size = (step + half - (half >> 2)) as i16;
                        v[(first + n) * 16 + i] = if c.sign() { size.wrapping_neg() } else { size };
                        hope = 0;
                    } else {
                        hope = hope.saturating_sub(1);
                    }
                }
            }
        }
        if all & ACTIVE != 0 {
            for (n, &bucket) in buckets.iter().enumerate().take(count) {
                if bucket & ACTIVE == 0 {
                    continue;
                }
                for i in 0..16 {
                    if states[n * 16 + i] & ACTIVE == 0 {
                        continue;
                    }
                    let slot = &mut v[(first + n) * 16 + i];
                    let step = if band == 0 {
                        self.low[i]
                    } else {
                        self.high[band]
                    };
                    let mut size = i32::from(*slot).abs();
                    let more = if size <= 3 * step {
                        size += step >> 2;
                        c.bit(&mut self.detail)
                    } else {
                        c.sign()
                    };
                    size += (step >> 1) - if more { 0 } else { step };
                    *slot = if *slot > 0 { size } else { -size } as i16;
                }
            }
        }
    }

    /// The finished plane, from the bottom line up.
    fn finish(&self, half: bool) -> Vec<i8> {
        let (w, h, wide) = (self.width, self.height, self.wide);
        let mut p = vec![0i16; self.values.len()];
        for (b, block) in self.values.chunks_exact(1024).enumerate() {
            if self.met[b] == 0 {
                continue;
            }
            let corner = b / (wide / 32) * 32 * wide + b % (wide / 32) * 32;
            for (n, &v) in block.iter().enumerate().filter(|v| *v.1 != 0) {
                let (mut x, mut y) = (0, 0);
                for i in 0..5 {
                    x = x << 1 | n >> (2 * i) & 1;
                    y = y << 1 | n >> (2 * i + 1) & 1;
                }
                p[corner + y * wide + x] = v;
            }
        }
        let last = if half { 2 } else { 1 };
        let mut scale = 16;
        while scale >= last {
            smooth(
                &mut p,
                scale * wide,
                h.div_ceil(scale),
                1,
                w.div_ceil(scale),
                scale,
            );
            smooth(
                &mut p,
                scale,
                w.div_ceil(scale),
                scale * wide,
                h.div_ceil(scale),
                0,
            );
            scale /= 2;
        }
        let mut out = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let from = if half {
                    (y & !1) * wide + (x & !1)
                } else {
                    y * wide + x
                };
                out.push(((i32::from(p[from]) + 32) >> 6).clamp(-128, 127) as i8);
            }
        }
        out
    }
}

/// Undoes one step of the wavelet along one direction: `count` numbers that are
/// `step` apart, in each of `lines` lines. With `across` zero the lines are
/// `next` apart and worked one by one; else they are `across` apart and worked
/// side by side, which is far kinder to the memory.
fn smooth(p: &mut [i16], step: usize, count: usize, next: usize, lines: usize, across: usize) {
    let (groups, gap, beside, apart) = if across == 0 {
        (lines, next, 1, 1)
    } else {
        (1, 0, lines, across)
    };
    for group in 0..groups {
        let start = group * gap;
        // First the even places, from the odd ones around them.
        for k in (0..count).step_by(2) {
            let at = start + k * step;
            for i in 0..beside {
                let at = at + i * apart;
                let far = |d: usize| -> (i32, i32) {
                    (
                        if k >= d { p[at - d * step].into() } else { 0 },
                        if k + d < count {
                            p[at + d * step].into()
                        } else {
                            0
                        },
                    )
                };
                let (one, three) = (far(1), far(3));
                let (a, b) = (one.0 + one.1, three.0 + three.1);
                p[at] = p[at].wrapping_sub(((9 * a - b + 16) >> 5) as i16);
            }
        }
        // Then the odd places, from the even ones.
        for k in (1..count).step_by(2) {
            let at = start + k * step;
            let whole = k >= 3 && k + 3 < count;
            for i in 0..beside {
                let at = at + i * apart;
                let left = i32::from(p[at - step]);
                let right = if k + 1 < count {
                    p[at + step].into()
                } else {
                    left
                };
                let a = left + right;
                let add = if whole {
                    let b = i32::from(p[at - 3 * step]) + i32::from(p[at + 3 * step]);
                    (9 * a - b + 8) >> 4
                } else {
                    (a + 1) >> 1
                };
                p[at] = p[at].wrapping_add(add as i16);
            }
        }
    }
}

/// A colour picture, its lines from the top down.
struct Picture {
    width: usize,
    height: usize,
    pixels: Vec<[u8; 3]>,
}

fn wavelet(chunks: &[&[u8]]) -> Option<Picture> {
    let mut planes: Vec<Plane> = Vec::new();
    let (mut delay, mut half) = (0, false);
    let mut slices = 0;
    for (i, d) in chunks.iter().enumerate() {
        if usize::from(d.u8(0)?) != i {
            break;
        }
        let end = slices + i32::from(d.u8(1)?);
        let mut at = 2;
        if i == 0 {
            let (major, minor) = (d.u8(2)?, d.u8(3)?);
            let (w, h) = (usize::from(d.be16(4)?), usize::from(d.be16(6)?));
            if major & 0x7f != 1 || w == 0 || h == 0 || w * h > MAX_PAGE {
                return None;
            }
            at = 8;
            if minor >= 2 {
                let v = d.u8(8)?;
                (delay, half) = (i32::from(v & 0x7f), v & 0x80 == 0);
                at = 9;
            }
            let count = if major & 0x80 != 0 { 1 } else { 3 };
            planes = (0..count).map(|_| Plane::new(w, h)).collect();
        }
        let mut c = Coder::new(d.get(at..)?);
        while slices < end && !c.over() {
            let (y, colours) = planes.split_first_mut()?;
            y.slice(&mut c);
            if slices >= delay {
                colours.iter_mut().for_each(|p| p.slice(&mut c));
            }
            slices += 1;
        }
    }
    let first = planes.first()?;
    let (width, height) = (first.width, first.height);
    let bright = first.finish(false);
    let colours: Vec<Vec<i8>> = planes[1..].iter().map(|p| p.finish(half)).collect();
    let mut pixels = Vec::with_capacity(width * height);
    for y in (0..height).rev() {
        for i in y * width..(y + 1) * width {
            let y = i32::from(bright[i]);
            pixels.push(if let [b, r] = colours.as_slice() {
                let (b, r) = (i32::from(b[i]), i32::from(r[i]));
                let t2 = r + (r >> 1);
                let t3 = y + 128 - (b >> 2);
                [y + 128 + t2, t3 - (t2 >> 1), t3 + (b << 1)].map(|v| v.clamp(0, 255) as u8)
            } else {
                [(127 - y) as u8; 3]
            });
        }
    }
    Some(Picture {
        width,
        height,
        pixels,
    })
}

// ---- The marks ----

/// A mark: one byte to a pixel, its lines from the top down.
#[derive(Default)]
struct Mark {
    width: i32,
    height: i32,
    bits: Vec<u8>,
    /// The part with something on it: left, right, bottom and top, counted from
    /// the bottom line.
    ink: [i32; 4],
}

impl Mark {
    /// Counted from the bottom line; nothing outside.
    fn at(&self, x: i32, y: i32) -> usize {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return 0;
        }
        self.bits[((self.height - 1 - y) * self.width + x) as usize].into()
    }

    fn measure(&mut self) {
        let (mut left, mut right, mut bottom, mut top) = (self.width, -1, self.height, -1);
        for (i, _) in self.bits.iter().enumerate().filter(|b| *b.1 != 0) {
            let (x, y) = (
                i as i32 % self.width,
                self.height - 1 - i as i32 / self.width,
            );
            (left, right) = (left.min(x), right.max(x));
            (bottom, top) = (bottom.min(y), top.max(y));
        }
        if right < 0 {
            (left, bottom) = (0, 0);
        }
        self.ink = [left, right, bottom, top];
    }
}

/// A whole number is a walk down a tree of chances that grows as it is used.
#[derive(Default, Clone, Copy)]
struct Node {
    chance: u8,
    next: [u32; 2],
}

struct Marks<'a> {
    c: Coder<'a>,
    nodes: Vec<Node>,
    roots: [u32; 16],
    row: u8,
    refined: u8,
    direct: Vec<u8>,
    cross: Vec<u8>,
    /// Every pixel of every mark counts towards a limit.
    drawn: usize,
}

const MUCH: i32 = 262_142;

// The kinds of number that each have a tree of their own.
const COMMENT: usize = 0;
const COMMENT_SIZE: usize = 1;
const RECORD: usize = 2;
const MATCH: usize = 3;
const PLACE: usize = 4;
const SIZE: usize = 6;
const PAGE: usize = 8;
const SHARED: usize = 9;
const NEXT: usize = 10;
const NEW_ROW: usize = 12;
const CHANGE: usize = 14;

struct Placed {
    mark: Rc<Mark>,
    left: i32,
    bottom: i32,
}

struct Sheet {
    width: i32,
    height: i32,
    marks: Vec<Rc<Mark>>,
    placed: Vec<Placed>,
}

impl Marks<'_> {
    fn number(&mut self, kind: usize, mut low: i32, mut high: i32) -> i32 {
        let mut from: Option<(usize, usize)> = None;
        let mut now = self.roots[kind];
        let mut cut = 0;
        let mut phase = 1;
        let mut range = u32::MAX;
        let mut negative = false;
        while range != 1 {
            if now == 0 {
                now = self.nodes.len() as u32;
                self.nodes.push(Node::default());
                match from {
                    Some((node, side)) => self.nodes[node].next[side] = now,
                    None => self.roots[kind] = now,
                }
            }
            let node = now as usize;
            let yes = if low >= cut {
                true
            } else if high < cut {
                false
            } else {
                self.c.bit(&mut self.nodes[node].chance)
            };
            from = Some((node, usize::from(yes)));
            now = self.nodes[node].next[usize::from(yes)];
            match phase {
                1 => {
                    negative = !yes;
                    if negative {
                        (low, high) = (-high - 1, -low - 1);
                    }
                    phase = 2;
                    cut = 1;
                }
                2 if yes => cut = 2 * cut + 1,
                2 => {
                    phase = 3;
                    range = (cut as u32).div_ceil(2);
                    cut = if range == 1 {
                        0
                    } else {
                        cut - range as i32 / 2
                    };
                }
                _ => {
                    range /= 2;
                    if range != 1 {
                        cut += if yes { 1 } else { -1 } * (range as i32 / 2);
                    } else if !yes {
                        cut -= 1;
                    }
                }
            }
        }
        if negative {
            -cut - 1
        } else {
            cut
        }
    }

    fn sized(&mut self, width: i32, height: i32) -> Option<Mark> {
        let ok = 0..65_536;
        let area = usize::try_from(width.checked_mul(height)?).ok()?;
        self.drawn += area + 64;
        if !ok.contains(&width) || !ok.contains(&height) || self.drawn > MAX_PAGE {
            return None;
        }
        Some(Mark {
            width,
            height,
            bits: vec![0; area],
            ink: [0; 4],
        })
    }

    fn fresh(&mut self) -> Option<Mark> {
        let (w, h) = (self.number(SIZE, 0, MUCH), self.number(SIZE + 1, 0, MUCH));
        let mut m = self.sized(w, h)?;
        let w = w as usize;
        // Three empty lines above and pixels at the sides save looking for the edge.
        let mut lines = [vec![0u8; w + 5], vec![0u8; w + 5], vec![0u8; w + 5]];
        for y in 0..h as usize {
            if self.c.over() {
                return None;
            }
            lines.rotate_left(1);
            let [up2, up1, now] = &mut lines;
            now.fill(0);
            for x in 0..w {
                let bits = |l: &[u8], from: usize, n: usize| {
                    l[x + from..x + from + n]
                        .iter()
                        .fold(0, |v, &b| v << 1 | usize::from(b))
                };
                let context = bits(up2, 1, 3) << 7 | bits(up1, 0, 5) << 2 | bits(now, 0, 2);
                let v = u8::from(self.c.bit(&mut self.direct[context]));
                now[x + 2] = v;
                m.bits[y * w + x] = v;
            }
        }
        m.measure();
        Some(m)
    }

    /// A mark given as the difference from an earlier one.
    fn like(&mut self, old: &Mark) -> Option<Mark> {
        let [left, right, bottom, top] = old.ink;
        let (cw, ch) = (right - left + 1, top - bottom + 1);
        let w = cw + self.number(CHANGE, -MUCH - 1, MUCH);
        let h = ch + self.number(CHANGE + 1, -MUCH - 1, MUCH);
        let mut m = self.sized(w, h)?;
        let dx = (w / 2 - w + 1) - (cw / 2 - right);
        let dy = (h / 2 - h + 1) - (ch / 2 - top);
        for y in (0..h).rev() {
            if self.c.over() {
                return None;
            }
            for x in 0..w {
                let context = [
                    m.at(x - 1, y + 1),
                    m.at(x, y + 1),
                    m.at(x + 1, y + 1),
                    m.at(x - 1, y),
                    old.at(x + dx, y + dy + 1),
                    old.at(x + dx - 1, y + dy),
                    old.at(x + dx, y + dy),
                    old.at(x + dx + 1, y + dy),
                    old.at(x + dx - 1, y + dy - 1),
                    old.at(x + dx, y + dy - 1),
                    old.at(x + dx + 1, y + dy - 1),
                ]
                .iter()
                .fold(0, |v, &b| v << 1 | b);
                let v = self.c.bit(&mut self.cross[context]);
                m.bits[((h - 1 - y) * w + x) as usize] = v.into();
            }
        }
        m.measure();
        Some(m)
    }
}

/// Reads the marks of a page, or with no size, those that pages share.
fn marks(d: &[u8], shared: &[Rc<Mark>]) -> Option<Sheet> {
    let mut r = Marks {
        c: Coder::new(d),
        nodes: vec![Node::default()],
        roots: [0; 16],
        row: 0,
        refined: 0,
        direct: vec![0; 1024],
        cross: vec![0; 2048],
        drawn: 0,
    };
    let mut sheet = Sheet {
        width: 0,
        height: 0,
        marks: Vec::new(),
        placed: Vec::new(),
    };
    // The marks that later ones may refer to.
    let mut known: Vec<Rc<Mark>> = Vec::new();
    let mut started = false;
    let (mut last_right, mut last_bottom) = (0i32, 0i32);
    let (mut row_left, mut row_bottom) = (0i32, 0i32);
    let mut recent = [0i32; 3];
    let mut newest = 0;
    for _ in 0..4_000_000 {
        if r.c.over() {
            break;
        }
        let record = r.number(RECORD, 0, 11);
        // What is new, how much of it is placed, and by its ink or as a whole.
        let mut mark = None;
        match record {
            0 => {
                sheet.width = r.number(PAGE, 0, MUCH);
                sheet.height = r.number(PAGE, 0, MUCH);
                if (sheet.width as usize).checked_mul(sheet.height as usize)? > MAX_PAGE {
                    return None;
                }
                r.c.bit(&mut r.refined);
                row_bottom = sheet.height;
                recent = [row_bottom; 3];
                started = true;
            }
            1..=3 => mark = Some(Rc::new(r.fresh()?)),
            4..=6 => {
                let i = r.number(MATCH, 0, known.len() as i32 - 1);
                let old = known.get(i as usize)?.clone();
                mark = Some(Rc::new(r.like(&old)?));
            }
            7 => {
                let i = r.number(MATCH, 0, known.len() as i32 - 1);
                mark = Some(known.get(i as usize)?.clone());
            }
            8 => {
                let m = r.fresh()?;
                let left = r.number(PLACE, 1, sheet.width) - 1;
                let top = r.number(PLACE + 1, 1, sheet.height);
                let bottom = top - m.height;
                sheet.placed.push(Placed {
                    mark: Rc::new(m),
                    left,
                    bottom,
                });
            }
            9 if !started => {
                let count = r.number(SHARED, 0, MUCH) as usize;
                known = shared.get(..count)?.to_vec();
                sheet.marks = known.clone();
            }
            9 => {
                r.nodes.truncate(1);
                r.roots = [0; 16];
            }
            10 => {
                for _ in 0..r.number(COMMENT_SIZE, 0, MUCH) {
                    if r.c.over() {
                        return None;
                    }
                    r.number(COMMENT, 0, 255);
                }
            }
            _ => break,
        }
        let Some(m) = mark else { continue };
        if matches!(record, 1 | 2 | 4 | 5) {
            known.push(m.clone());
            sheet.marks.push(m.clone());
        }
        if matches!(record, 2 | 5) {
            continue;
        }
        let ink = if record == 7 {
            m.ink
        } else {
            [0, m.width - 1, 0, m.height - 1]
        };
        let (w, h) = (ink[1] - ink[0] + 1, ink[3] - ink[2] + 1);
        let (left, bottom);
        if r.c.bit(&mut r.row) {
            left = row_left.checked_add(r.number(NEW_ROW, -MUCH - 1, MUCH))?;
            let top = row_bottom.checked_add(r.number(NEW_ROW + 1, -MUCH - 1, MUCH))?;
            bottom = top - h + 1;
            row_left = left;
            row_bottom = bottom;
            last_bottom = bottom;
            recent = [bottom; 3];
        } else {
            left = last_right.checked_add(r.number(NEXT, -MUCH - 1, MUCH))?;
            bottom = last_bottom.checked_add(r.number(NEXT + 1, -MUCH - 1, MUCH))?;
            newest = (newest + 1) % 3;
            recent[newest] = bottom;
            let mut sorted = recent;
            sorted.sort_unstable();
            last_bottom = sorted[1];
        }
        last_right = left.checked_add(w - 1)?;
        sheet.placed.push(Placed {
            mark: m,
            left: left - 1 - ink[0],
            bottom: bottom - 1 - ink[2],
        });
    }
    Some(sheet)
}

// ---- The file ----

/// The parts of `d`, by name.
fn chunks(d: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut out = Vec::new();
    let mut at = 0;
    while let (Some(name), Some(size)) = (d.part(at, 4), d.be32(at + 4)) {
        let from = at + 8;
        let end = from.saturating_add(size as usize).min(d.len());
        out.push((name, &d[from..end]));
        at = end.next_multiple_of(2);
    }
    out
}

pub struct Book {
    data: Vec<u8>,
    /// Where each page is.
    pages: Vec<usize>,
    /// Parts that several pages use, by name.
    shared: Vec<(String, usize)>,
}

impl Book {
    pub(crate) fn open(data: Vec<u8>) -> Option<Book> {
        let d = data.as_slice();
        let start = if d.starts_with(b"AT&T") { 4 } else { 0 };
        let mut book = Book {
            pages: Vec::new(),
            shared: Vec::new(),
            data: Vec::new(),
        };
        if d.part(start, 4)? != b"FORM" {
            return None;
        }
        match d.part(start + 8, 4)? {
            b"DJVU" | b"PM44" | b"BM44" => book.pages.push(start),
            b"DJVM" => {
                let inside = d.get(start + 12..)?;
                let (_, list) = *chunks(inside).iter().find(|c| c.0 == b"DIRM")?;
                let count = usize::from(list.be16(1)?);
                if list.u8(0)? & 0x80 == 0 {
                    return None;
                }
                let more = unpack(list.get(3 + count * 4..)?)?;
                let mut names = more.get(count * 4..)?.split(|&b| b == 0);
                for i in 0..count {
                    let at = list.be32(3 + i * 4)? as usize;
                    let flags = more.u8(count * 3 + i)?;
                    let name = String::from_utf8_lossy(names.next()?).into_owned();
                    for extra in [0x80, 0x40] {
                        if flags & extra != 0 {
                            names.next();
                        }
                    }
                    match flags & 0x3f {
                        1 => book.pages.push(at),
                        0 => book.shared.push((name, at)),
                        _ => {}
                    }
                }
            }
            _ => return None,
        }
        book.data = data;
        (!book.pages.is_empty()).then_some(book)
    }

    pub(crate) fn pages(&self) -> usize {
        self.pages.len()
    }

    fn form(&self, at: usize) -> Option<(&[u8], &[u8])> {
        if self.data.part(at, 4)? != b"FORM" {
            return None;
        }
        let size = self.data.be32(at + 4)? as usize;
        let end = (at + 8).checked_add(size)?.min(self.data.len());
        Some((self.data.part(at + 8, 4)?, self.data.get(at + 12..end)?))
    }

    /// A page as width, height and three bytes to a pixel.
    pub(crate) fn page(&self, index: usize) -> Option<(usize, usize, Vec<u8>)> {
        let (kind, body) = self.form(*self.pages.get(index)?)?;
        let parts = chunks(body);
        if kind != b"DJVU" {
            let all: Vec<&[u8]> = parts.iter().map(|c| c.1).collect();
            let p = wavelet(&all)?;
            return Some((p.width, p.height, p.pixels.concat()));
        }
        let find = |n: &[u8]| parts.iter().find(|c| c.0 == n).map(|c| c.1);
        let all =
            |n: &[u8]| -> Vec<&[u8]> { parts.iter().filter(|c| c.0 == n).map(|c| c.1).collect() };
        let jpeg = |n: &[u8]| {
            let p = image::load_from_memory(find(n)?).ok()?.into_rgb8();
            Some(Picture {
                width: p.width() as usize,
                height: p.height() as usize,
                pixels: p.pixels().map(|p| p.0).collect(),
            })
        };
        let info = find(b"INFO")?;
        let (w, h) = (usize::from(info.be16(0)?), usize::from(info.be16(2)?));
        if w == 0 || h == 0 || w * h > MAX_PAGE {
            return None;
        }
        let back = wavelet(&all(b"BG44")).or_else(|| jpeg(b"BGjp"));
        let mut out = vec![[255u8; 3]; w * h];
        if let Some(p) = &back {
            spread(p, w, h, &mut out);
        }
        if let Some(d) = find(b"Sjbz") {
            let mut common = find(b"Djbz").map(<[u8]>::to_vec);
            for name in all(b"INCL") {
                let name = String::from_utf8_lossy(name);
                let at = self
                    .shared
                    .iter()
                    .find(|s| s.0 == name.trim_end())
                    .map(|s| s.1);
                if let Some((_, body)) = at.and_then(|at| self.form(at)) {
                    let inside = chunks(body);
                    let list = inside.iter().find(|c| c.0 == b"Djbz").map(|c| c.1.to_vec());
                    common = common.or(list);
                }
            }
            let shared = common
                .and_then(|d| marks(&d, &[]))
                .map_or(Vec::new(), |s| s.marks);
            if let Some(sheet) = marks(d, &shared) {
                let front = wavelet(&all(b"FG44")).or_else(|| jpeg(b"FGjp"));
                let colours = find(b"FGbz").and_then(palette);
                paint(&sheet, front.as_ref(), colours.as_ref(), w, h, &mut out);
            } else if back.is_none() {
                return None;
            }
        } else if back.is_none() {
            let p = wavelet(&all(b"FG44"));
            // A page may be empty, but not when it holds what cannot be read.
            if p.is_none() && find(b"Smmr").is_some() {
                return None;
            }
        }
        // How the page is turned.
        Some(turned(out, w, h, info.u8(9).unwrap_or(0) & 7))
    }
}

/// The colours of the marks, and which of them each mark has.
fn palette(d: &[u8]) -> Option<(Vec<[u8; 3]>, Vec<usize>)> {
    let count = usize::from(d.be16(1)?);
    let colours = d
        .part(3, count * 3)?
        .chunks_exact(3)
        .map(|c| [c[2], c[1], c[0]])
        .collect();
    let mut which = Vec::new();
    if d.u8(0)? & 0x80 != 0 {
        let list = unpack(d.get(3 + count * 3 + 3..)?)?;
        which = list
            .chunks_exact(2)
            .map(|c| usize::from(c[0]) << 8 | usize::from(c[1]))
            .collect();
    }
    Some((colours, which))
}

/// Draws a smaller picture over the whole page, evened out between its pixels.
fn spread(p: &Picture, w: usize, h: usize, out: &mut [[u8; 3]]) {
    if (p.width, p.height) == (w, h) {
        out.copy_from_slice(&p.pixels);
        return;
    }
    // Each stands for a square of whole pixels; the last may stick out.
    let by = w.div_ceil(p.width).max(1);
    let place = |v: usize, size: usize| {
        let at = ((2 * v + 1) * 128 / by).saturating_sub(128);
        let one = (at / 256).min(size - 1);
        (one, (one + 1).min(size - 1), at % 256)
    };
    let across: Vec<_> = (0..w).map(|x| place(x, p.width)).collect();
    for (y, line) in out.chunks_exact_mut(w).enumerate() {
        let (top, below, down) = place(y, p.height);
        let (top, below) = (&p.pixels[top * p.width..], &p.pixels[below * p.width..]);
        for (slot, &(l, r, over)) in line.iter_mut().zip(&across) {
            *slot = std::array::from_fn(|i| {
                let mix =
                    |a: u8, b: u8, by: usize| usize::from(a) * (256 - by) + usize::from(b) * by;
                let (a, b) = (
                    mix(top[l][i], top[r][i], over),
                    mix(below[l][i], below[r][i], over),
                );
                ((a * (256 - down) + b * down + 32_768) >> 16) as u8
            });
        }
    }
}

fn paint(
    sheet: &Sheet,
    front: Option<&Picture>,
    colours: Option<&(Vec<[u8; 3]>, Vec<usize>)>,
    w: usize,
    h: usize,
    out: &mut [[u8; 3]],
) {
    let by = front.map_or(1, |p| w.div_ceil(p.width).max(1));
    let mut budget = 40 * MAX_PAGE;
    for (n, p) in sheet.placed.iter().enumerate() {
        let m = &p.mark;
        // Marks may be placed again and again; no page needs this much ink.
        budget = budget.saturating_sub(m.bits.len());
        if m.width == 0 || budget == 0 {
            continue;
        }
        let ink = colours.map_or([0; 3], |(list, which)| {
            let i = which.get(n).copied().unwrap_or(0);
            list.get(i).copied().unwrap_or([0; 3])
        });
        // The sheet counts from the bottom, the page from the top.
        let top = i64::from(sheet.height) - i64::from(p.bottom) - i64::from(m.height);
        for (row, bits) in m.bits.chunks_exact(m.width as usize).enumerate() {
            let y = top + row as i64;
            if y < 0 || y >= h as i64 {
                continue;
            }
            let y = y as usize;
            for (x, _) in bits.iter().enumerate().filter(|b| *b.1 != 0) {
                let x = i64::from(p.left) + x as i64;
                if x < 0 || x >= w as i64 {
                    continue;
                }
                let x = x as usize;
                out[y * w + x] = front.map_or(ink, |f| {
                    let (fx, fy) = ((x / by).min(f.width - 1), (y / by).min(f.height - 1));
                    f.pixels[fy * f.width + fx]
                });
            }
        }
    }
}

fn turned(p: Vec<[u8; 3]>, w: usize, h: usize, how: u8) -> (usize, usize, Vec<u8>) {
    let (nw, nh) = if matches!(how, 5 | 6) { (h, w) } else { (w, h) };
    if !matches!(how, 2 | 5 | 6) {
        return (w, h, p.concat());
    }
    let mut out = Vec::with_capacity(p.len() * 3);
    for y in 0..nh {
        for x in 0..nw {
            let (ox, oy) = match how {
                2 => (w - 1 - x, h - 1 - y),
                // A quarter to the left, or to the right.
                6 => (w - 1 - y, x),
                _ => (y, h - 1 - x),
            };
            out.extend(p[oy * w + ox]);
        }
    }
    (nw, nh, out)
}
