//! The benchmark. Five groups of small tests; the total is their sum, and a
//! group is the geometric mean of its tests. A test that takes its reference
//! time scores 1000: that is a good band, not any one device. A picture is drawn 40 times and waited for, which is its time, then
//! 40 times freely for the frame rate, which the screen limits and no score uses.
//!
//! Everything runs as apps do, with the GPU if there is one. The result is also
//! there as a QR code of plain text. On a debug kernel the page then has the
//! kernel time single GPU operations, for a second code that scores nothing.
#![no_std]
mod qr;
mod shapes;
mod toys;
mod ui;
use core::{fmt::Write, hint::black_box};
use kern::{
    bridge,
    graphics::{degrees, sync, Align, Font, Frame, Matrix, Rect, Style, Texture, ONE},
    input::{self, Click, Event, Phase, Press},
    motion::{ease_out, enter, mix, Clock},
    now_ms,
    physics::{water::Liquid, Kind, Link, Water, World},
    space::{Draw, Mesh, Pose, Scene},
    Result, Screen, Single, View,
};
use shapes::{TURN, UNIT};
use toys::*;
use ui::*;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

const TILE: usize = 64;
struct Group {
    name: &'static str,
    /// Name, and the time worth 1000 points in hundredths of a millisecond.
    /// Changing a test or its time makes scores incomparable.
    tests: &'static [(&'static str, u32)],
}
const GROUPS: [Group; 5] = [
    Group { name: "处理器", tests: &[("整数", 400), ("浮点", 400), ("内存", 400), ("游戏逻辑", 500)] },
    Group {
        name: "图形",
        tests: &[("整屏", 200), ("精灵", 600), ("放大", 250), ("旋转", 300), ("遮罩", 350), ("界面", 400)],
    },
    Group { name: "3D", tests: &[("半尺寸", 900), ("原尺寸", 1500), ("小三角形", 1700), ("贴图", 1000)] },
    // A step of 150 drops, and one of 24 balls and boxes.
    Group { name: "物理", tests: &[("水流", 700), ("碰撞", 170)] },
    Group { name: "游戏综合", tests: &[("平均", 1200), ("最慢几帧", 1400)] },
];
/// Where each group's tests start in the list of all.
const FIRST: [usize; 6] = [0, 4, 10, 14, 16, 18];
const TESTS: usize = FIRST[5];
const LOOPS: usize = FIRST[1];
const MEMORY: usize = 2;
/// The last run gives two results.
const FALLS: usize = FIRST[3];
const GAME: usize = FIRST[4];
const RUNS: usize = GAME + 1;

const CHUNKS: u32 = 16;
/// Not counted: the first frames set up memory.
const WARM: u32 = 2;
const FRAMES: u32 = 40;
/// How many of the slowest frames count as such.
const SLOW: usize = 4;
/// How long the name of a test stays up before it runs.
const TITLE_MS: u32 = 400;
/// The tests in a code, in their order. README says what they stand for.
const SHORT: [&str; TESTS] =
    ["IN", "FL", "ME", "LO", "FI", "SP", "ZO", "RO", "MA", "UI", "HA", "FU", "TR", "TX", "WA", "BO", "AV", "SL"];
/// Operations the kernel times, in the order of runtime/debug/debug.h; then the
/// frames that skipped the copy, the faults and the last error.
const TIMED: usize = 16;
const GPU: usize = TIMED + 3;

#[derive(Clone, Copy, PartialEq)]
enum Show {
    Total,
    Group(usize),
    Codes,
}
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Start,
    /// The name of what runs next.
    Title { run: usize, shown: bool },
    /// One frame or one chunk of loops at a time.
    Run { run: usize, step: u32 },
    Result(Show),
}
#[derive(Clone, Copy, Default)]
struct Cost {
    /// Hundredths of a millisecond a frame or chunk, until it is complete.
    time: u32,
    /// Frames a second when nobody waits.
    rate: u32,
}

/// Balls that bounce off the walls and each other, in 1/16 pixels.
struct Bodies {
    at: [[i32; 2]; Self::COUNT],
    speed: [[i32; 2]; Self::COUNT],
}
impl Bodies {
    const COUNT: usize = 48;
    /// The same field on every screen.
    const FIELD: [i32; 2] = [212, 480];
    const SIZE: i32 = 24;
    const fn new() -> Self {
        let (mut at, mut speed) = ([[0; 2]; Self::COUNT], [[0; 2]; Self::COUNT]);
        let mut i = 0;
        while i < Self::COUNT {
            let k = i as i32;
            at[i] = [(k % 6 * 32 + 4) * 16, (k / 6 * 56 + 8) * 16];
            speed[i] = [k * 13 % 41 - 20, k * 29 % 47 - 23];
            i += 1;
        }
        Self { at, speed }
    }
    fn step(&mut self) {
        for (at, speed) in self.at.iter_mut().zip(&mut self.speed) {
            for axis in 0..2 {
                let most = (Self::FIELD[axis] - Self::SIZE) * 16;
                at[axis] += speed[axis];
                if at[axis] < 0 || at[axis] > most {
                    at[axis] = at[axis].clamp(0, most);
                    speed[axis] = -speed[axis];
                }
            }
        }
        for i in 1..Self::COUNT {
            for j in 0..i {
                let (dx, dy) = (self.at[i][0] - self.at[j][0], self.at[i][1] - self.at[j][1]);
                if dx * dx + dy * dy >= (Self::SIZE * 16) * (Self::SIZE * 16) {
                    continue;
                }
                // Balls of one weight that approach each other swap speeds.
                let (a, b) = (self.speed[i], self.speed[j]);
                if dx * (a[0] - b[0]) + dy * (a[1] - b[1]) < 0 {
                    (self.speed[i], self.speed[j]) = (b, a);
                }
            }
        }
    }
}

/// What the physics tests move, and their steps in a picture.
struct Toys {
    world: World<26, 30, 90>,
    water: Water<150, 1400, 800>,
}
const STEPS: u32 = 2;
impl Toys {
    /// The same box on every screen.
    const SIZE: [f32; 2] = [200.0, 300.0];
    /// Water that breaks loose on one side, with two boxes in its way; or a heap
    /// that falls down a slope.
    fn build(&mut self, heap: bool) -> Result<()> {
        let (world, [w, h]) = (&mut self.world, Self::SIZE);
        world.clear();
        world.gravity = [0.0, 600.0];
        self.water.begin(Liquid::WATER, Self::SIZE, 7.0)?;
        let ground = world.body(Kind::Fixed, [0.0; 2], 0)?;
        for (from, to) in [
            ([-4.0, 0.0], [-4.0, h]),
            ([w + 4.0, 0.0], [w + 4.0, h]),
            ([0.0, h + 4.0], [w, h + 4.0]),
            if heap { ([0.0, 170.0], [120.0, 220.0]) } else { ([w, 200.0], [w - 70.0, 225.0]) },
        ] {
            world.wall(ground, from, to, 8.0, STONE)?;
        }
        if heap {
            for i in 0..24 {
                let at = [14.0 + (i % 6) as f32 * 21.0, 20.0 + (i / 6) as f32 * 22.0];
                let body = world.body(Kind::Moving, at, i * 900)?;
                match i % 3 {
                    0 => world.block(body, [0.0; 2], [18.0, 18.0], 0, WOOD)?,
                    _ => world.ball(body, [0.0; 2], 9.0, if i % 3 == 1 { STONE } else { RUBBER })?,
                }
            }
            return Ok(());
        }
        for x in [80.0, 112.0] {
            let body = world.body(Kind::Moving, [x, h - 14.0], 0)?;
            world.block(body, [0.0; 2], [24.0, 24.0], 0, WOOD)?;
        }
        let ball = world.body(Kind::Moving, [150.0, 120.0], 0)?;
        world.ball(ball, [0.0; 2], 13.0, STONE)?;
        world.join(Link::Rope, ground, ball, [[110.0, 20.0], [0.0, -13.0]])?;
        for i in 0..150 {
            self.water.pour([5.0 + (i % 9) as f32 * 7.0, h - 5.0 - (i / 9) as f32 * 7.0], [0.0; 2])?;
        }
        Ok(())
    }
}

struct Page {
    view: View,
    screen: Screen,
    mode: Mode,
    /// Rows of a result page count from 0.
    press: Press<usize>,
    /// What looks pressed, and where the finger went down.
    pressed: Option<usize>,
    down: (i32, i32),
    scroll: Scroll,
    /// Where the total was scrolled to when another page opened.
    kept: i32,
    photo: Texture,
    sprite: Texture,
    mask: Texture,
    dot: Texture,
    ring: Mesh,
    cube: Mesh,
    began: u32,
    /// Milliseconds of the counted frames, and the slowest of them.
    sum: u32,
    slow: [u32; SLOW],
    cost: [Cost; TESTS],
    /// The result, and what the GPU took on a debug kernel.
    codes: [Option<Texture>; 2],
    /// Since this page came up, from above or below, and whether the result is new.
    clock: Clock,
    back: bool,
    fresh: bool,
}
const BUTTON: usize = 100;
/// The way out, on the pages where the swipe leaves too.
const LEAVE: usize = 101;
/// The row under the groups.
const CODES: usize = GROUPS.len();

static PIXELS: Single<([u16; TILE * TILE], [u32; 32 * 32], [u8; TILE * TILE])> =
    Single::new(([0; TILE * TILE], [0; 32 * 32], [0; TILE * TILE]));

/// A picture, a soft sprite and a soft mask, all drawn by arithmetic.
fn textures() -> Result<(Texture, Texture, Texture)> {
    PIXELS.with(|(photo, sprite, mask)| {
        for i in 0..TILE * TILE {
            let (x, y) = (i % TILE, i / TILE);
            let check = (x / 8 + y / 8) % 2 * 8;
            photo[i] = ((x / 2) << 11 | (y / 2 + check) << 6 | (31 - x / 4)) as u16;
            let (dx, dy) = (x as i32 * 2 - 63, y as i32 * 2 - 63);
            mask[i] = (255 - (dx * dx + dy * dy) / 16).clamp(0, 255) as u8;
        }
        for i in 0..32 * 32 {
            let (dx, dy) = ((i % 32) as i32 * 2 - 31, (i / 32) as i32 * 2 - 31);
            let alpha = ((1000 - dx * dx - dy * dy) / 3).clamp(0, 255) as u32;
            sprite[i] = alpha << 24 | 0xe3db70 + (i as u32 % 32) * 3;
        }
        Ok((
            Texture::rgb565(TILE as u16, TILE as u16, photo)?,
            Texture::argb8888(32, 32, sprite)?,
            Texture::a8(TILE as u16, TILE as u16, mask)?,
        ))
    })
}

/// The `n`th root of `p` by Newton's method, from above.
fn root(p: f32, n: usize) -> f32 {
    let mut x = p.max(1.0);
    for _ in 0..80 {
        let power = (1..n).fold(1.0, |v, _| v * x);
        x -= (x * power - p) / (n as f32 * power);
    }
    x
}

/// One chunk of about five milliseconds.
fn run_loop(which: usize, buffer: &mut [u32], bodies: &mut Bodies) {
    match which {
        0 => {
            let mut x = black_box(0x1234_5679u32);
            for i in 0..100_000u32 {
                x ^= x << 13;
                x ^= x >> 17;
                x = (x ^ x << 5).wrapping_add(i);
            }
            black_box(x);
        }
        1 => {
            let (mut x, mut y) = (black_box(0.5f32), black_box(0.25f32));
            for _ in 0..100_000 {
                (x, y) = (x * 0.998 - y * 0.06 + 0.001, y * 0.998 + x * 0.06);
            }
            black_box(x + y);
        }
        2 => {
            let (a, b) = buffer.split_at_mut(2048);
            for _ in 0..32 {
                a.copy_from_slice(black_box(b));
                b.copy_from_slice(black_box(a));
            }
        }
        _ => {
            for _ in 0..24 {
                black_box(&mut *bodies).step();
            }
        }
    }
}
/// Bytes one memory chunk moves.
const MOVED: u32 = 32 * 2 * 8192;

fn name_of(run: usize) -> (&'static str, &'static str) {
    let group = (0..GROUPS.len()).rfind(|&g| FIRST[g] <= run).unwrap_or(0);
    let name = GROUPS[group].tests[run - FIRST[group]].0;
    (GROUPS[group].name, if run == GAME { "" } else { name })
}

impl Page {
    /// Free space above and below a scrolled page.
    fn end(&self) -> i32 {
        if self.screen.is_pill() { 64 } else { 36 }
    }
    const HEAD: i32 = 106;
    const CARD_H: i32 = 86;
    const GAP: i32 = 10;
    const TEST_H: i32 = 72;
    /// Over a code its title, and under it two lines.
    const CAPTION: i32 = 56 + 12 + 60 + 20;
    /// Pixels to a square of a code, and the height of the white around it.
    fn white(&self, code: &Texture) -> (i32, i32) {
        let n = code.size().0 as i32;
        let scale = (self.screen.w / (n + 4)).max(1);
        (scale, n * scale + (self.screen.w - n * scale).min(8 * scale))
    }
    fn content(&self, show: Show) -> i32 {
        let middle = match show {
            Show::Total => {
                Self::HEAD + GROUPS.len() as i32 * (Self::CARD_H + Self::GAP)
                    + if self.codes[0].is_some() { BUTTON_H + Self::GAP } else { 0 }
                    + BUTTON_H + Self::GAP
            }
            Show::Group(g) => 100 + GROUPS[g].tests.len() as i32 * Self::TEST_H + 16,
            Show::Codes => self.codes.iter().flatten().map(|code| Self::CAPTION + self.white(code).1).sum(),
        };
        self.end() * 2 + middle + 6 + BUTTON_H
    }
    /// A box as wide as the page's cards, less `pad` on both sides.
    fn line(&self, y: i32, h: i32, pad: i32) -> Rect {
        let side = if self.screen.is_pill() { 10 } else { 28 } + pad;
        Rect::new(side as i16, y as i16, (self.screen.w - 2 * side) as u16, h as u16)
    }
    fn card(&self, row: usize) -> Rect {
        let y = self.end() + Self::HEAD + row as i32 * (Self::CARD_H + Self::GAP) - self.scroll.y;
        self.line(y, if row < CODES { Self::CARD_H } else { BUTTON_H }, 0)
    }
    fn button(&self) -> Rect {
        let s = &self.screen;
        match self.mode {
            Mode::Result(Show::Total) => {
                let last = self.last(Show::Total);
                Rect { y: last.y - (BUTTON_H + Self::GAP) as i16, ..last }
            }
            Mode::Result(show) => self.last(show),
            Mode::Start => button_at(s, s.h * 55 / 100),
            // Stops the tests.
            _ => button_at(s, s.h / 2 + 52),
        }
    }
    /// The last button of a page of results.
    fn last(&self, show: Show) -> Rect {
        let at = button_at(&self.screen, self.screen.h / 2);
        Rect { y: (self.content(show) - self.end() - BUTTON_H - self.scroll.y) as i16, ..at }
    }
    fn leave(&self) -> Option<Rect> {
        match self.mode {
            Mode::Start => Some(button_at(&self.screen, self.screen.h * 55 / 100 + BUTTON_H + 12)),
            Mode::Result(Show::Total) => Some(self.last(Show::Total)),
            _ => None,
        }
    }
    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        if self.button().contains(x, y) {
            return Some(BUTTON);
        }
        if self.leave().is_some_and(|at| at.contains(x, y)) {
            return Some(LEAVE);
        }
        let rows = if self.mode == Mode::Result(Show::Total) { CODES + self.codes[0].is_some() as usize } else { 0 };
        (0..rows).find(|&row| self.card(row).contains(x, y))
    }

    fn start(&mut self, run: usize) -> Result<()> {
        self.mode = Mode::Title { run, shown: false };
        self.press.cancel();
        self.pressed = None;
        bridge::allow_back(true)?;
        self.view.set_interval(1)
    }
    fn show(&mut self, show: Show) -> Result<()> {
        let paging = matches!(self.mode, Mode::Result(_));
        self.back = paging && show == Show::Total;
        self.fresh &= !paging;
        if self.mode == Mode::Result(Show::Total) {
            self.kept = self.scroll.y;
        }
        self.mode = Mode::Result(show);
        self.scroll = Scroll::default();
        if show == Show::Total {
            self.scroll.y = self.kept;
        }
        self.scroll.set_range(self.content(show), self.screen.h);
        self.clock.restart();
        self.view.set_interval(16)?;
        // On the pages below, the swipe comes here as "back".
        bridge::allow_back(show == Show::Total)
    }
    /// The page hears the total, the groups and every time.
    fn finish(&mut self) -> Result<()> {
        self.kept = 0;
        self.codes[0] = code(&self.note());
        self.mode = Mode::Start;
        self.fresh = true;
        self.show(Show::Total)?;
        let mut data = [0; (1 + GROUPS.len() + TESTS) * 4];
        let mut used = 0;
        let mut put = |v: u32| {
            data[used..used + 4].copy_from_slice(&v.to_le_bytes());
            used += 4;
        };
        put(self.total());
        (0..GROUPS.len()).for_each(|g| put(self.group(g)));
        self.cost.iter().for_each(|c| put(c.time));
        bridge::emit("done", &data[..used])
    }
    /// The first words of a code: what it is from, and on what screen. No device.
    fn note_of(&self, what: &str) -> Note {
        let version = include_str!("../app.json").split("\"version\": \"").nth(1).and_then(|s| s.split('"').next());
        let mut note = Note { bytes: [0; 400], used: 0 };
        let _ = write!(note, "{what} {} {}X{}", version.unwrap_or("0"), self.screen.w, self.screen.h);
        note
    }
    /// The total; then each group with milliseconds and frames a second.
    fn note(&self) -> Note {
        let mut note = self.note_of("KERN");
        let _ = write!(note, " T{}", self.total());
        for (g, name) in ["CPU", "GFX", "3D:", "PHYS", "GAME"].iter().enumerate() {
            let _ = write!(note, " {name}{}", self.group(g));
            for test in FIRST[g]..FIRST[g + 1] {
                let Cost { time, rate } = self.cost[test];
                let _ = write!(note, " {}{}.{:02}", SHORT[test], time / 100, time % 100);
                if rate > 0 {
                    let _ = write!(note, "/{rate}");
                }
            }
        }
        note
    }

    fn ratio(&self, group: usize, test: usize) -> f32 {
        GROUPS[group].tests[test].1 as f32 / self.cost[FIRST[group] + test].time.max(1) as f32
    }
    fn points(&self, group: usize, test: usize) -> u32 {
        (self.ratio(group, test) * 1000.0 + 0.5) as u32
    }
    fn group(&self, group: usize) -> u32 {
        // The roots first: the product of many large ratios overflows an f32.
        let n = GROUPS[group].tests.len();
        let mean: f32 = (0..n).map(|i| root(self.ratio(group, i), n)).product();
        (mean * 1000.0 + 0.5) as u32
    }
    fn total(&self) -> u32 {
        (0..GROUPS.len()).map(|g| self.group(g)).sum()
    }

    /// The six flat scenes.
    fn flat(&self, c: &mut Frame, scene: usize, n: i32) -> Result<()> {
        let (w, h) = (self.screen.w, self.screen.h);
        let tile = Rect::new(0, 0, TILE as u16, TILE as u16);
        match scene {
            0 => c.fill(Rect::new(0, (n * 7 % h) as i16, w as u16, 60), 0xe3db8a)?,
            1 => {
                for i in 0..60 {
                    let (x, y) = (
                        (i * 37 + n * 5) % (w + 32) - 32,
                        (i * 71 + n * 3) % (h + 32) - 32,
                    );
                    c.sprite(
                        self.sprite.id(),
                        Rect::new(0, 0, 32, 32),
                        x as i16,
                        y as i16,
                    )?;
                }
            }
            2 => c.image(self.photo.id(), tile, Rect::new(0, 0, w as u16, h as u16))?,
            3 => {
                let turn = Matrix::translate(w / 2, h / 2).then(&Matrix::scale_rotate(
                    ONE,
                    ONE,
                    degrees(n * 9),
                ));
                let style = Style {
                    transform: Some(c.transform(&turn)?),
                    ..Style::default()
                };
                c.image_with(
                    self.photo.id(),
                    tile,
                    Rect::new(-90, -90, 180, 180),
                    0xffffff,
                    &style,
                )?;
            }
            4 => {
                for i in 0..4 {
                    let at = Rect::new(
                        ((i * 50 + n * 4) % w - 40) as i16,
                        (i * h / 5) as i16,
                        160,
                        160,
                    );
                    let style = Style {
                        alpha: 200,
                        ..Style::default()
                    };
                    c.image_with(
                        self.mask.id(),
                        tile,
                        at,
                        [0xe3db8a, 0xf4f1df, 0x2b2b2b, 0xb3af98][i as usize],
                        &style,
                    )?;
                }
            }
            _ => {
                for i in 0..6 {
                    let y = (i * h / 6 + n % 8) as i16;
                    c.round(
                        Rect::new(8, y, (w - 16) as u16, (h / 6 - 8) as u16),
                        0x42413a,
                        18,
                    )?;
                    c.text(
                        Rect::new(24, y, (w - 48) as u16, (h / 6 - 8) as u16),
                        "深海突围 Kern 0123",
                        Font { size: 20, color: PAPER, align: Align::Left },
                    )?;
                }
            }
        }
        Ok(())
    }

    fn solid(&self, c: &mut Frame, kind: usize, n: i32) -> Result<()> {
        let (w, h) = (self.screen.w as u16, self.screen.h as u16);
        let part = if kind == 1 { 1 } else { 2 };
        let camera = Pose::look_at([0.0, 0.0, 5.6], [0.0; 3], [0.0, 1.0, 0.0]);
        let scene = Scene { focal: (h / part) as f32 * 0.8, sky: None, ..Scene::new(w / part, h / part) };
        c.scene(Rect::new(0, 0, w, h), &scene, &Style::default())?;
        let spin = Pose::turn_z(n * 500).then(&Pose::turn_x(TURN / 5 + n * 300));
        let small = Pose::scale(1.0 / UNIT);
        match kind {
            2 => {
                for i in 0..4 {
                    let place = Pose::at([-0.7, 0.7][i % 2], [-1.2, 1.2][i / 2], 0.0);
                    let pose = camera.then(&place).then(&spin).then(&Pose::scale(0.48 / UNIT));
                    c.mesh(&Draw::new(self.ring.id(), pose))?;
                }
                Ok(())
            }
            3 => {
                let pose = camera.then(&spin).then(&Pose::scale(4.0 / UNIT));
                c.mesh(&Draw { texture: Some(self.photo.id()), ..Draw::new(self.cube.id(), pose) })
            }
            _ => {
                let parent = camera.then(&spin);
                c.mesh(&Draw::new(self.ring.id(), parent.then(&small)))?;
                for i in 0..4 {
                    let orbit = Pose::turn_y(i * TURN / 4 + n * 1500);
                    let pose = parent.then(&orbit).then(&Pose::at(1.95, 0.0, 0.0)).then(&small);
                    let color = [0xe8745a, 0x5ab4e8, 0x7ed08a, 0xc48af0][i as usize];
                    c.mesh(&Draw { color, ..Draw::new(self.cube.id(), pose) })?;
                }
                Ok(())
            }
        }
    }
    /// What a game does in a frame: rules, a 3D object, sprites and a heading.
    fn game(&self, c: &mut Frame, bodies: &mut Bodies, n: i32) -> Result<()> {
        for _ in 0..4 {
            bodies.step();
        }
        self.solid(c, 0, n)?;
        let left = (self.screen.w - Bodies::FIELD[0]) / 2 - 4;
        for at in &bodies.at {
            c.sprite(self.sprite.id(), Rect::new(0, 0, 32, 32), (left + at[0] / 16) as i16, (at[1] / 16) as i16)?;
        }
        let y = if self.screen.is_pill() { 56 } else { 24 };
        c.round(Rect::new((self.screen.w / 2 - 70) as i16, y as i16, 140, 40), DEEP, 12)?;
        let line = Line::of(format_args!("得分 {}", n * 10));
        body(c, self.screen.row(y + 4, 32, 8), line.text(), PAPER, Align::Center)
    }
    fn picture(&self, c: &mut Frame, run: usize, bodies: &mut Bodies, n: i32) -> Result<()> {
        // Every picture repaints the whole view. Light enough to show black
        // corners around the turned picture.
        c.begin(if n % 2 == 0 { 0x6e6942 } else { 0x645f3c });
        match run {
            GAME => self.game(c, bodies, n),
            _ if run >= FIRST[2] => self.solid(c, run - FIRST[2], n),
            _ => self.flat(c, run - FIRST[1], n),
        }
    }

    /// The `i`th thing on a page of results comes in, down from the total and up
    /// on the way back.
    fn come(&self, c: &mut Frame, i: i32) {
        enter(c, self.clock.part(i * 50, 280), 0, if self.back { -36 } else { 36 });
    }
    /// How far a fresh result has counted up, `i` rows down.
    fn counted(&self, i: i32) -> i32 {
        if self.fresh { ease_out(self.clock.part(150 + i * 120, 700)) } else { ONE }
    }
    fn start_page(&self, c: &mut Frame) -> Result<()> {
        c.begin(BACK);
        let s = &self.screen;
        let y = s.h * 17 / 100;
        self.come(c, 0);
        title(c, s.row(y, 40, 8), "性能测试")?;
        self.come(c, 2);
        for (i, text) in ["五项成绩相加", "约需半分钟"].iter().enumerate() {
            body(c, s.row(y + 64 + i as i32 * 36, 28, 4), text, MUTED, Align::Center)?;
        }
        self.come(c, 4);
        button(c, self.button(), "开始", self.pressed == Some(BUTTON))?;
        self.come(c, 5);
        self.way_out(c)
    }
    fn way_out(&self, c: &mut Frame) -> Result<()> {
        self.leave().map_or(Ok(()), |at| quiet(c, at, "返回", self.pressed == Some(LEAVE)))
    }
    fn title_page(&self, c: &mut Frame, run: usize) -> Result<()> {
        c.begin(BACK);
        let s = &self.screen;
        let (group, name) = name_of(run);
        let (at, of) = (run + 1, RUNS);
        // With its button the page is 240 high.
        let y = s.h / 2 - 128;
        title(c, s.row(y, 44, 8), group)?;
        value(c, s.row(y + 52, 36, 8), name, PAPER, Align::Center)?;
        let line = Line::of(format_args!("{at} / {of}"));
        body(c, s.row(y + 100, 30, 8), line.text(), MUTED, Align::Center)?;
        let bar = Rect::new((s.w / 2 - 70) as i16, (y + 144) as i16, 140, 8);
        c.round(bar, CARD, 4)?;
        c.round(Rect { w: (140 * at / of).max(8) as u16, ..bar }, GOLD, 4)?;
        quiet(c, self.button(), "停止测试", self.pressed.is_some())
    }
    fn total_page(&self, c: &mut Frame) -> Result<()> {
        let y = self.end() - self.scroll.y;
        self.come(c, 0);
        body(c, self.line(y, 28, 0), "总分", MUTED, Align::Center)?;
        let line = Line::of(format_args!("{}", mix(0, self.total() as i32, self.counted(0))));
        c.text(self.line(y + 28, 64, 0), line.text(), Font { size: 56, color: GOLD, align: Align::Center })?;
        for (row, group) in GROUPS.iter().enumerate() {
            self.come(c, 1 + row as i32);
            let card = self.card(row);
            let y = card.y as i32;
            c.round(card, if self.pressed == Some(row) { DIM } else { CARD }, 16)?;
            let score = mix(0, self.group(row) as i32, self.counted(row as i32)) as u32;
            let line = Line::of(format_args!("{score}"));
            body(c, self.line(y + 10, 36, 14), group.name, PAPER, Align::Left)?;
            value(c, self.line(y + 10, 36, 14), line.text(), GOLD, Align::Right)?;
            let bar = self.line(y + 58, 12, 14);
            c.round(bar, DEEP, 6)?;
            c.round(Rect { w: (bar.w as u32 * score.min(2000) / 2000).max(12) as u16, ..bar }, GOLD, 6)?;
        }
        if self.codes[0].is_some() {
            self.come(c, 1 + CODES as i32);
            let card = self.card(CODES);
            c.round(card, if self.pressed == Some(CODES) { DIM } else { CARD }, 16)?;
            body(c, self.line(card.y as i32, BUTTON_H, 14), "成绩二维码", PAPER, Align::Center)?;
        }
        self.come(c, 2 + CODES as i32);
        button(c, self.button(), "再测一次", self.pressed == Some(BUTTON))?;
        self.come(c, 3 + CODES as i32);
        self.way_out(c)
    }
    fn group_page(&self, c: &mut Frame, g: usize) -> Result<()> {
        let y = self.end() - self.scroll.y;
        self.come(c, 0);
        title(c, self.line(y, 44, 0), GROUPS[g].name)?;
        let line = Line::of(format_args!("{} 分", self.group(g)));
        value(c, self.line(y + 46, 36, 0), line.text(), PAPER, Align::Center)?;
        let y = y + 100;
        let tests = GROUPS[g].tests;
        self.come(c, 1);
        c.round(self.line(y, tests.len() as i32 * Self::TEST_H + 6, 0), CARD, 16)?;
        for (i, (name, _)) in tests.iter().enumerate() {
            self.come(c, 2 + i as i32);
            let y = y + 6 + i as i32 * Self::TEST_H;
            let (first, second) = (self.line(y, 34, 14), self.line(y + 33, 28, 14));
            let line = Line::of(format_args!("{}", self.points(g, i)));
            body(c, first, name, PAPER, Align::Left)?;
            value(c, first, line.text(), GOLD, Align::Right)?;
            let test = FIRST[g] + i;
            let cost = &self.cost[test];
            let ms = tenths(cost.time);
            let line = match test {
                MEMORY => Line::of(format_args!("{} MB/秒", MOVED / 10 / cost.time.max(1))),
                _ => Line::of(format_args!("{}.{} 毫秒", ms / 10, ms % 10)),
            };
            body(c, second, line.text(), MUTED, Align::Left)?;
            if cost.rate > 0 {
                let line = Line::of(format_args!("{} 帧", cost.rate));
                body(c, second, line.text(), MUTED, Align::Right)?;
            }
        }
        self.come(c, 3 + tests.len() as i32);
        button(c, self.button(), "返回", self.pressed == Some(BUTTON))
    }
    /// Black on white, each square as large as the screen allows.
    fn codes_page(&self, c: &mut Frame) -> Result<()> {
        let mut y = self.end() - self.scroll.y;
        let texts = [("成绩", "手机扫一扫", "就能复制成绩"), ("GPU 明细", "发给开发者", "排查问题用")];
        for (i, (code, (name, first, second))) in self.codes.iter().zip(texts).enumerate() {
            let Some(code) = code else { continue };
            self.come(c, i as i32 * 2);
            title(c, self.line(y, 44, 0), name)?;
            y += 56;
            let (scale, high) = self.white(code);
            let (n, w) = (code.size().0, self.screen.w);
            let side = n as i32 * scale;
            c.fill(Rect::new(0, y as i16, w as u16, high as u16), 0xffffff)?;
            let at = Rect::new(((w - side) / 2) as i16, (y + (high - side) / 2) as i16, side as u16, side as u16);
            c.image_with(code.id(), Rect::new(0, 0, n, n), at, 0, &Style::default())?;
            y += high + 12;
            for text in [first, second] {
                body(c, self.line(y, 28, 0), text, MUTED, Align::Center)?;
                y += 30;
            }
            y += 20;
        }
        self.come(c, 3);
        button(c, self.button(), "返回", self.pressed == Some(BUTTON))
    }

    fn touch(&mut self, t: &input::Touch, dt: i32) -> Result<()> {
        let show = match self.mode {
            Mode::Start => None,
            Mode::Result(show) => Some(show),
            // The button is on the glass between two tests, and works during them.
            _ => {
                let at = self.button();
                if let Click::Clicked(_) = self.press.touch(t, |x, y| at.contains(x, y).then_some(BUTTON)) {
                    self.mode = Mode::Start;
                    self.clock.restart();
                    return self.view.set_interval(33);
                }
                return Ok(());
            }
        };
        let target = self.hit(t.x, t.y);
        let click = self.press.touch(t, |_, _| target);
        let (dx, dy) = (t.x - self.down.0, t.y - self.down.1);
        match t.phase {
            Phase::Down => (self.down, self.pressed) = ((t.x, t.y), target),
            // A finger that moves away scrolls.
            Phase::Move if dx.abs().max(dy.abs()) <= Press::<usize>::SLOP => {}
            _ => self.pressed = None,
        }
        if show.is_some() {
            self.scroll.touch(t, dt);
        }
        let below = matches!(show, Some(Show::Group(_) | Show::Codes));
        match click {
            Click::Clicked(BUTTON) if below => self.show(Show::Total),
            Click::Clicked(BUTTON) => {
                self.codes = [None, None];
                self.start(0)
            }
            Click::Clicked(LEAVE) => self.view.close(),
            Click::Clicked(CODES) => self.show(Show::Codes),
            Click::Clicked(row) => self.show(Show::Group(row)),
            _ => Ok(()),
        }
    }

    /// A picture of the physics. Only its steps count. True after the last.
    fn fall(&mut self, c: &mut Frame, run: usize, toys: &mut Toys, step: u32) -> Result<bool> {
        if step == 0 {
            toys.build(run > FALLS)?;
        }
        let begin = now_ms();
        for _ in 0..STEPS {
            toys.world.step();
            if run == FALLS {
                toys.water.step(&mut toys.world);
            }
        }
        if step >= WARM {
            self.sum += now_ms().wrapping_sub(begin);
        }
        if step == WARM {
            self.began = begin;
        }
        let s = &self.screen;
        let k = (s.w as f32 / Toys::SIZE[0]).min(s.h as f32 * 0.8 / Toys::SIZE[1]);
        let [w, h] = Toys::SIZE.map(|v| v * k);
        let place = Place { left: (s.w as f32 - w) / 2.0, top: (s.h as f32 - h) / 2.0, k };
        c.begin(BACK);
        c.fill(Rect::new(place.left as i16, place.top as i16, w as u16, h as u16), DEEP)?;
        drops(c, &toys.water, &self.dot, &place)?;
        for (i, toy) in toys.world.pieces().enumerate() {
            let color = if i == 3 { DIM } else if toy.material == WOOD { 0xb98a58 } else if toy.material == STONE { MUTED } else { 0xe8745a };
            // The walls are the edge of the picture.
            if i > 2 {
                piece(c, &toy, &place, color)?;
            }
        }
        for (_, _, [p, q], _) in toys.world.joints() {
            bar(c, place.to(p), place.to(q), 3.0, MUTED)?;
        }
        c.submit(self.view)?;
        if step + 1 < WARM + FRAMES {
            return Ok(false);
        }
        let rate = (FRAMES - 1) * 1000 / begin.wrapping_sub(self.began).max(1);
        self.cost[run] = Cost { time: self.sum * 100 / FRAMES / STEPS, rate };
        Ok(true)
    }
    /// One frame of a picture. True after the last.
    fn draw(&mut self, c: &mut Frame, run: usize, bodies: &mut Bodies, step: u32) -> Result<bool> {
        let begin = now_ms();
        self.picture(c, run, bodies, step as i32)?;
        c.submit(self.view)?;
        if step < WARM + FRAMES {
            sync()?;
            let ms = now_ms().wrapping_sub(begin);
            if step >= WARM {
                self.sum += ms;
                // Takes the place of the quickest of the slow ones.
                if let Some(least) = self.slow.iter_mut().min().filter(|v| **v < ms) {
                    *least = ms;
                }
            }
            return Ok(false);
        }
        if step == WARM + FRAMES {
            self.began = begin;
        }
        if step + 1 < WARM + 2 * FRAMES {
            return Ok(false);
        }
        let rate = (FRAMES - 1) * 1000 / begin.wrapping_sub(self.began).max(1);
        self.cost[run] = Cost { time: self.sum * 100 / FRAMES, rate };
        if run == GAME {
            let slow = self.slow.iter().sum::<u32>() * 100 / SLOW as u32;
            self.cost[GAME + 1] = Cost { time: slow, rate: 0 };
        }
        Ok(true)
    }
    fn frame(&mut self, c: &mut Frame, buffer: &mut [u32], bodies: &mut Bodies, toys: &mut Toys, dt: i32) -> Result<()> {
        self.clock.step(dt);
        if self.clock.ms > 1500 {
            self.fresh = false;
        }
        let mut touched = Ok(());
        input::drain(|event| {
            if let (Event::Touch(t), true) = (event, touched.is_ok()) {
                touched = self.touch(&t, dt);
            }
        })?;
        touched?;
        match self.mode {
            Mode::Start => self.start_page(c)?,
            Mode::Result(show) => {
                self.scroll.step(dt);
                c.begin(BACK);
                match show {
                    Show::Total => self.total_page(c)?,
                    Show::Group(g) => self.group_page(c, g)?,
                    Show::Codes => self.codes_page(c)?,
                }
            }
            Mode::Title { run, shown: false } => {
                self.title_page(c, run)?;
                self.began = now_ms();
                self.mode = Mode::Title { run, shown: true };
            }
            Mode::Title { run, .. } => {
                if now_ms().wrapping_sub(self.began) >= TITLE_MS {
                    (self.sum, self.slow) = (0, [0; SLOW]);
                    *bodies = Bodies::new();
                    self.mode = Mode::Run { run, step: 0 };
                }
                return Ok(());
            }
            Mode::Run { run, step } => {
                let done = if run < LOOPS {
                    let begin = now_ms();
                    run_loop(run, buffer, bodies);
                    self.sum += now_ms().wrapping_sub(begin);
                    self.cost[run] = Cost { time: self.sum * 100 / CHUNKS, rate: 0 };
                    step + 1 == CHUNKS
                } else if (FALLS..GAME).contains(&run) {
                    self.fall(c, run, toys, step)?
                } else {
                    self.draw(c, run, bodies, step)?
                };
                if !done {
                    self.mode = Mode::Run { run, step: step + 1 };
                } else if run + 1 == RUNS {
                    return self.finish();
                } else {
                    self.mode = Mode::Title { run: run + 1, shown: false };
                }
                return Ok(());
            }
        }
        c.submit(self.view)
    }
}
/// What goes into a code. Too long ends it.
struct Note {
    bytes: [u8; 400],
    used: usize,
}
impl Write for Note {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let end = self.used + s.len();
        self.bytes.get_mut(self.used..end).ok_or(core::fmt::Error)?.copy_from_slice(s.as_bytes());
        self.used = end;
        Ok(())
    }
}
/// Without memory for it there is no code, and the result is still there.
fn code(note: &Note) -> Option<Texture> {
    let text = core::str::from_utf8(&note.bytes[..note.used]).ok()?;
    CODE.with(|code| {
        code.write(text)?;
        Texture::a8(code.side as u16, code.side as u16, code.cells())
    })
    .ok()
}
static CODE: Single<qr::Code> = Single::new(qr::Code::new());
/// From hundredths, rounded.
fn tenths(v: u32) -> u32 {
    (v + 5) / 10
}

struct Room {
    page: Option<Page>,
    words: [u32; 3000],
    buffer: [u32; 4096],
    bodies: Bodies,
    toys: Toys,
}
static ROOM: Single<Room> =
    Single::new(Room { page: None, words: [0; 3000], buffer: [0; 4096], bodies: Bodies::new(),
        toys: Toys { world: World::new([0.0; 2]), water: Water::new() } });
static SHAPES: Single<shapes::Scratch> = Single::new(shapes::Scratch::new());

fn open(view: View, w: i32, h: i32) -> Result<()> {
    let (photo, sprite, mask) = textures()?;
    let ring = SHAPES.with(shapes::ring)?;
    let cube = shapes::cube()?;
    ROOM.with(|room| {
        let page = Page {
            view,
            screen: Screen::new(w, h),
            mode: Mode::Start,
            press: Press::new(),
            pressed: None,
            down: (0, 0),
            scroll: Scroll::default(),
            kept: 0,
            photo,
            sprite,
            mask,
            dot: disc()?,
            ring,
            cube,
            began: 0,
            sum: 0,
            slow: [0; SLOW],
            cost: Default::default(),
            codes: [None, None],
            clock: Clock::new(),
            back: false,
            fresh: false,
        };
        view.set_interval(33)?;
        let mut c = Frame::new(&mut room.words, BACK);
        page.start_page(&mut c)?;
        c.submit(view)?;
        room.page = Some(page);
        Ok(())
    })
}
fn close(_: View) {
    let _ = ROOM.with(|room| {
        room.page = None;
        Ok(())
    });
}
fn frame(_: View, dt: i32) -> Result<()> {
    ROOM.with(|room| {
        let page = room.page.as_mut().ok_or(-13)?;
        page.frame(&mut Frame::new(&mut room.words, BACK), &mut room.buffer, &mut room.bodies, &mut room.toys, dt)
    })
}
/// "back": the swipe, while it may not leave the page.
/// "tests": what the kernel measured, one u32 of nanoseconds each.
fn invoke(name: &str, data: &[u8]) -> Result<i32> {
    ROOM.with(|room| {
        let page = room.page.as_mut().ok_or(-13)?;
        match name {
            "back" => {
                if matches!(page.mode, Mode::Result(Show::Group(_) | Show::Codes)) {
                    page.show(Show::Total)?;
                }
            }
            "tests" if data.len() == GPU * 4 => {
                let mut note = page.note_of("KERN GPU");
                for (i, word) in data.chunks_exact(4).enumerate() {
                    let v = i32::from_le_bytes([word[0], word[1], word[2], word[3]]);
                    let _ = match i.checked_sub(TIMED) {
                        // Microseconds, named A to P.
                        None => write!(note, " {}{}", (b'A' + i as u8) as char, (v as u32 + 500) / 1000),
                        Some(k) => write!(note, " {}{v}", ["DIRECT", "FAULTS", "ERROR"][k]),
                    };
                }
                page.codes[1] = code(&note);
                if let Mode::Result(show) = page.mode {
                    page.scroll.set_range(page.content(show), page.screen.h);
                }
            }
            _ => return Err(-95),
        }
        Ok(0)
    })
}

kern::exports! {
    open: open,
    close: close,
    pause: |_, _| {},
    frame: frame,
    invoke(112): invoke,
}
