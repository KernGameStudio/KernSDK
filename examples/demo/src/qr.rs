//! QR codes of capitals, digits and ` $%*+-./:`, which take 5.5 bits each. Only
//! sizes 5 to 9 with the least error correction: a clean screen needs no more,
//! and larger squares are easier to scan.
use kern::Result;

/// Characters, by their number.
const LETTERS: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";
/// All bytes, check bytes of a block, blocks, and where the small squares sit,
/// from size 5 on. The blocks of one size are equally long.
const SIZES: [(usize, usize, usize, &[usize]); 5] = [
    (134, 26, 1, &[6, 30]),
    (172, 18, 2, &[6, 34]),
    (196, 20, 2, &[6, 22, 38]),
    (242, 24, 2, &[6, 24, 42]),
    (292, 30, 2, &[6, 26, 46]),
];
const MOST: usize = 53;

const DARK: u8 = 1;
/// Not free for data.
const FIXED: u8 = 2;

/// Squares in rows of `side`: once written, 255 is dark and 0 light.
pub struct Code {
    pub side: usize,
    cells: [u8; MOST * MOST],
    bytes: [u8; 292],
}
impl Code {
    pub const fn new() -> Self {
        Self { side: 0, cells: [0; MOST * MOST], bytes: [0; 292] }
    }
    pub fn cells(&self) -> &[u8] {
        &self.cells[..self.side * self.side]
    }
    /// -90 when it does not fit, -22 for a character there is no number for.
    pub fn write(&mut self, text: &str) -> Result<()> {
        let bits = 13 + text.len() / 2 * 11 + text.len() % 2 * 6;
        let size = SIZES.iter().position(|s| bits <= (s.0 - s.1 * s.2) * 8).ok_or(-90)?;
        self.side = 37 + size * 4;
        self.pack(text.as_bytes(), SIZES[size])?;
        self.cells.fill(0);
        self.frame(size + 5, SIZES[size].3);
        self.fill(SIZES[size].0);
        let mut best = (u32::MAX, 0);
        for mask in 0..8 {
            self.mask(mask);
            best = best.min((self.faults(), mask));
            self.mask(mask);
        }
        self.mask(best.1);
        self.cells.iter_mut().for_each(|c| *c = if *c & DARK != 0 { 255 } else { 0 });
        Ok(())
    }
    /// The text as bits, then check bytes, dealt out from the blocks in turn.
    fn pack(&mut self, text: &[u8], (all, check, blocks, _): (usize, usize, usize, &[usize])) -> Result<()> {
        let room = all - check * blocks;
        let mut data = [0u8; 292];
        let mut at = 0;
        let mut put = |value: usize, bits: usize| {
            for i in (0..bits).rev() {
                if at < room * 8 {
                    data[at / 8] |= ((value >> i & 1) as u8) << (7 - at % 8);
                }
                at += 1;
            }
        };
        put(2, 4);
        put(text.len(), 9);
        let number = |c: u8| LETTERS.iter().position(|&l| l == c).ok_or(-22);
        for pair in text.chunks(2) {
            match *pair {
                [a, b] => put(number(a)? * 45 + number(b)?, 11),
                _ => put(number(pair[0])?, 6),
            }
        }
        put(0, 4);
        let used = at.div_ceil(8);
        for (i, byte) in data[..room].iter_mut().skip(used).enumerate() {
            *byte = if i % 2 == 0 { 0xec } else { 0x11 };
        }
        let mut divisor = [0u8; 30];
        divisor[check - 1] = 1;
        let mut power = 1;
        for _ in 0..check {
            for i in 0..check {
                divisor[i] = times(divisor[i], power) ^ if i + 1 < check { divisor[i + 1] } else { 0 };
            }
            power = times(power, 2);
        }
        let each = room / blocks;
        for (b, block) in data[..room].chunks(each).enumerate() {
            let mut rest = [0u8; 31];
            for (i, &byte) in block.iter().enumerate() {
                self.bytes[i * blocks + b] = byte;
                let factor = byte ^ rest[0];
                for k in 0..check {
                    rest[k] = rest[k + 1] ^ times(divisor[k], factor);
                }
            }
            for (i, &byte) in rest[..check].iter().enumerate() {
                self.bytes[room + i * blocks + b] = byte;
            }
        }
        Ok(())
    }
    fn set(&mut self, x: usize, y: usize, dark: bool) {
        self.cells[y * self.side + x] = FIXED | dark as u8;
    }
    fn is_dark(&self, x: usize, y: usize) -> bool {
        self.cells[y * self.side + x] & DARK != 0
    }
    /// Everything that is the same whatever the text.
    fn frame(&mut self, version: usize, spots: &[usize]) {
        let n = self.side;
        for i in 0..n {
            self.set(i, 6, i % 2 == 0);
            self.set(6, i, i % 2 == 0);
        }
        // The three eyes with a light edge.
        for (left, top) in [(0, 0), (n - 7, 0), (0, n - 7)] {
            for y in top.max(1) - 1..(top + 8).min(n) {
                for x in left.max(1) - 1..(left + 8).min(n) {
                    let far = (x as i32 - left as i32 - 3).abs().max((y as i32 - top as i32 - 3).abs());
                    self.set(x, y, far != 2 && far != 4);
                }
            }
        }
        let last = spots.len() - 1;
        for (i, &cx) in spots.iter().enumerate() {
            for (j, &cy) in spots.iter().enumerate() {
                if (i, j) == (0, 0) || (i, j) == (0, last) || (i, j) == (last, 0) {
                    continue;
                }
                for y in 0..5 {
                    for x in 0..5usize {
                        self.set(cx + x - 2, cy + y - 2, x.abs_diff(2).max(y.abs_diff(2)) != 1);
                    }
                }
            }
        }
        // Keeps the place of what `mask` writes.
        self.format(0);
        if version >= 7 {
            let mut rest = version as u32;
            for _ in 0..12 {
                rest = rest << 1 ^ (rest >> 11) * 0x1f25;
            }
            let bits = (version as u32) << 12 | rest;
            for i in 0..18 {
                let (a, b) = (n - 11 + i % 3, i / 3);
                self.set(a, b, bits >> i & 1 == 1);
                self.set(b, a, bits >> i & 1 == 1);
            }
        }
    }
    fn format(&mut self, mask: u32) {
        let n = self.side;
        let data = 1 << 3 | mask;
        let mut rest = data;
        for _ in 0..10 {
            rest = rest << 1 ^ (rest >> 9) * 0x537;
        }
        let bits = (data << 10 | rest) ^ 0x5412;
        let bit = |i: usize| bits >> i & 1 == 1;
        for i in 0..15 {
            // Down beside the first eye and along under it, then the other two.
            match i {
                0..=5 => self.set(8, i, bit(i)),
                6 | 7 => self.set(8, i + 1, bit(i)),
                8 => self.set(7, 8, bit(i)),
                _ => self.set(14 - i, 8, bit(i)),
            }
            if i < 8 {
                self.set(n - 1 - i, 8, bit(i));
            } else {
                self.set(8, n - 15 + i, bit(i));
            }
        }
        self.set(8, n - 8, true);
    }
    /// In columns of two from the right, up and down in turn.
    fn fill(&mut self, bytes: usize) {
        let n = self.side;
        let mut i = 0;
        for column in 0..(n - 1) / 2 {
            let right = n - 1 - column * 2;
            let right = if right <= 6 { right - 1 } else { right };
            for k in 0..n {
                let y = if column % 2 == 0 { n - 1 - k } else { k };
                for x in [right, right - 1] {
                    if self.cells[y * n + x] & FIXED == 0 {
                        let dark = i < bytes * 8 && self.bytes[i / 8] >> (7 - i % 8) & 1 == 1;
                        self.cells[y * n + x] = dark as u8;
                        i += 1;
                    }
                }
            }
        }
    }
    /// Turns the data over in one of eight patterns; again takes it back.
    fn mask(&mut self, mask: u32) {
        let n = self.side;
        for y in 0..n {
            for x in 0..n {
                let turn = match mask {
                    0 => (x + y) % 2,
                    1 => y % 2,
                    2 => x % 3,
                    3 => (x + y) % 3,
                    4 => (x / 3 + y / 2) % 2,
                    5 => x * y % 2 + x * y % 3,
                    6 => (x * y % 2 + x * y % 3) % 2,
                    _ => ((x + y) % 2 + x * y % 3) % 2,
                } == 0;
                if turn && self.cells[y * n + x] & FIXED == 0 {
                    self.cells[y * n + x] ^= DARK;
                }
            }
        }
        self.format(mask);
    }
    /// How much there is that confuses a reader: long runs, blocks, what looks
    /// like an eye, and more dark than light.
    fn faults(&self) -> u32 {
        let n = self.side;
        let (mut sum, mut dark) = (0, 0);
        for a in 0..n {
            for across in [true, false] {
                let at = |b: usize| if across { self.is_dark(b, a) } else { self.is_dark(a, b) };
                let (mut run, mut seen) = (0, 0u32);
                for b in 0..n {
                    run = if b > 0 && at(b) == at(b - 1) { run + 1 } else { 1 };
                    sum += match run { 5 => 3, 6.. => 1, _ => 0 };
                    seen = (seen << 1 | at(b) as u32) & 0x7ff;
                    if b >= 10 && (seen == 0b10111010000 || seen == 0b00001011101) {
                        sum += 40;
                    }
                }
            }
        }
        for y in 0..n {
            for x in 0..n {
                let here = self.is_dark(x, y);
                dark += here as u32;
                if x > 0 && y > 0 && here == self.is_dark(x - 1, y) && here == self.is_dark(x, y - 1) && here == self.is_dark(x - 1, y - 1) {
                    sum += 3;
                }
            }
        }
        let all = (n * n) as u32;
        sum + (dark * 20).abs_diff(all * 10) / all * 10
    }
}
/// In the field of 256 that the check bytes use.
fn times(a: u8, b: u8) -> u8 {
    let mut out = 0u32;
    for i in (0..8).rev() {
        out = out << 1 ^ (out >> 7) * 0x11d;
        out ^= (b as u32 >> i & 1) * a as u32;
    }
    out as u8
}
