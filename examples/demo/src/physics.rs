//! A box of toys with water in it. Down is where the band says it is: tilt it
//! and everything slides, shake it and everything flies. A finger takes hold of
//! what it touches; where there is nothing it stirs the water. Two fingers do so
//! at once. How fast this is, the benchmark says.
#![no_std]
mod toys;
mod ui;
use kern::{
    bridge,
    graphics::{Align, Frame, Rect, Style, Texture},
    input::{self, Event, Phase, Touch},
    now_ms,
    physics::{split, water::Liquid, BodyId, Form, Kind, Link, Vec2, Water, World, STEP},
    Result, Screen, Single, View,
};
use toys::*;
use ui::*;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

const DROPS: usize = 100;
/// How far apart they lie: together they fill an eighth of the box.
const SPACING: f32 = 8.6;
/// What the box measures, whatever the glass: only its shape differs.
const AREA: f32 = 60_000.0;
/// Pixels a second faster every second, for each mm/s². More than looks right
/// upright, since a band is mostly held rather flat.
const FALL: f32 = 800.0 / 9807.0;
const TIP: f32 = 13.0;
/// The toys in the order they are made: colours.
const COLORS: [u32; 8] = [GOLD, GOLD, 0xe3db8a, 0xe8745a, 0xaab4bc, 0xb98a58, 0xb98a58, 0x7ed08a];

type Bodies = World<11, 32, 64>;
type Drops = Water<DROPS, 1000, 500>;

#[derive(Clone, Copy)]
enum Hold {
    /// A piece, by its place in the list, and where on it.
    Toy(BodyId, usize, Vec2),
    /// A ball at the tip of the finger.
    Stir(BodyId),
    Button,
    Leave,
    Nothing,
}

struct Page {
    view: View,
    screen: Screen,
    place: Place,
    size: Vec2,
    dot: Texture,
    /// Pieces of the box itself. The toys come after them.
    walls: usize,
    hands: [Option<(Hold, Vec2)>; 2],
    down: Vec2,
    /// Time not yet played, in milliseconds.
    owed: i32,
    since: u32,
    frames: u32,
    steps: u32,
    busy: u32,
    rate: u32,
    /// Microseconds a step.
    cost: u32,
    opening: Opening,
}

/// All zeros: it takes no room in the file.
struct State {
    world: Bodies,
    water: Drops,
    words: [u32; 2600],
}
static STATE: Single<State> =
    Single::new(State { world: World::new([0.0; 2]), water: Water::new(), words: [0; 2600] });
static PAGE: Single<Option<Page>> = Single::new(None);

fn turn(r: Vec2, v: Vec2) -> Vec2 {
    [r[0] * v[0] - r[1] * v[1], r[1] * v[0] + r[0] * v[1]]
}
fn unturn(r: Vec2, v: Vec2) -> Vec2 {
    [r[0] * v[0] + r[1] * v[1], r[0] * v[1] - r[1] * v[0]]
}
/// No longer than `most`.
fn within(v: Vec2, most: f32) -> Vec2 {
    let (dir, length) = split(v);
    dir.map(|d| d * length.min(most))
}

impl Page {
    /// The box, with the glass' round corners, and everything in it.
    fn build(&mut self, world: &mut Bodies, water: &mut Drops) -> Result<()> {
        world.clear();
        world.gravity = self.down;
        (self.hands, self.owed) = ([None; 2], 0);
        let [w, h] = self.size;
        let ground = world.body(Kind::Fixed, [0.0; 2], 0)?;
        let r = self.screen.corner as f32 / self.place.k;
        // Corners as straight pieces: cosines of 0, 30, 60 and 90 degrees.
        let arc: &[f32] = if self.screen.is_pill() { &[1.0, 0.866, 0.5, 0.0] } else { &[1.0, 0.707, 0.0] };
        self.walls = 0;
        let mut wall = |from: Vec2, to: Vec2| {
            // The inner face is on the line, and nothing gets through that much.
            // Past the ends it stays outside, and leaves no way around it.
            let (dir, _) = split([to[0] - from[0], to[1] - from[1]]);
            let out = |p: Vec2, on: f32| [p[0] + dir[1] * 20.0 + dir[0] * on, p[1] - dir[0] * 20.0 + dir[1] * on];
            self.walls += 1;
            world.wall(ground, out(from, -30.0), out(to, 30.0), 40.0, STONE)
        };
        wall([0.0, 0.0], [w, 0.0])?;
        wall([w, 0.0], [w, h])?;
        wall([w, h], [0.0, h])?;
        wall([0.0, h], [0.0, 0.0])?;
        for (i, mid) in [[r, r], [w - r, r], [w - r, h - r], [r, h - r]].into_iter().enumerate() {
            for k in 1..arc.len() {
                // From the left edge to the top one, then turned by quarters.
                let on = |k: usize| {
                    let (x, y) = (-arc[k] * r, -arc[arc.len() - 1 - k] * r);
                    let [x, y] = [[x, y], [-y, x], [-x, -y], [y, -x]][i];
                    [mid[0] + x, mid[1] + y]
                };
                wall(on(k - 1), on(k))?;
            }
        }

        let wheel = world.body(Kind::Moving, [w / 2.0, h * 0.5], 4000)?;
        world.block(wheel, [0.0; 2], [88.0, 7.0], 0, WOOD)?;
        world.block(wheel, [0.0; 2], [7.0, 88.0], 0, WOOD)?;
        world.join(Link::Hinge, ground, wheel, [[w / 2.0, h * 0.5], [0.0; 2]])?;
        for (at, radius, material) in [
            ([w * 0.32, h * 0.22], 15.0, WOOD),
            ([w * 0.62, h * 0.16], 11.0, RUBBER),
            ([w * 0.76, h * 0.27], 8.0, kern::physics::Material { density: 4.0, ..STONE }),
        ] {
            let ball = world.body(Kind::Moving, at, 0)?;
            world.ball(ball, [0.0; 2], radius, material)?;
        }
        for (at, size, turns) in [
            ([w * 0.24, h * 0.72], [26.0, 26.0], 2000),
            ([w * 0.77, h * 0.70], [26.0, 26.0], -3000),
            ([w * 0.52, h * 0.76], [48.0, 10.0], 1000),
        ] {
            let block = world.body(Kind::Moving, at, turns)?;
            world.block(block, [0.0; 2], size, 0, if size[1] > 20.0 { WOOD } else { RUBBER })?;
        }

        water.begin(Liquid::WATER, self.size, SPACING)?;
        // Rows from the bottom up, clear of the corners.
        let (mut x, mut y) = (0.0, h - 5.0);
        for _ in 0..DROPS {
            let side = |y: f32| r - half_chord(r, (r - (h - y)).max(0.0)) + 6.0;
            x = side(y).max(x);
            water.pour([x, y], [0.0; 2])?;
            x += SPACING;
            if x > w - side(y) {
                (x, y) = (0.0, y - SPACING);
            }
        }
        self.measure();
        Ok(())
    }
    fn measure(&mut self) {
        (self.since, self.frames, self.steps, self.busy) = (now_ms(), 0, 0, 0);
    }
    fn button(&self) -> Rect {
        let y = if self.screen.is_pill() { 68 } else { 46 };
        Rect::new((self.screen.w / 2 + 4) as i16, y, 84, 48)
    }
    fn leave(&self) -> Rect {
        Rect { x: (self.screen.w / 2 - 88) as i16, ..self.button() }
    }
    /// From here a swipe leaves the page; elsewhere it stirs the water.
    fn edge(&self) -> i32 {
        self.screen.w / 5
    }

    /// What lies under a finger, or just beside it.
    fn find(&self, world: &Bodies, p: Vec2) -> Option<Hold> {
        let mut best = (9.0, None);
        for (i, piece) in world.pieces().enumerate().skip(self.walls) {
            let at = unturn(piece.facing, [p[0] - piece.at[0], p[1] - piece.at[1]]);
            let far = match piece.form {
                Form::Ball { radius } => split(at).1 - radius,
                Form::Block { half } => (at[0].abs() - half[0]).max(at[1].abs() - half[1]),
            };
            if far < best.0 {
                best = (far, Some(Hold::Toy(piece.body, i, at)));
            }
        }
        best.1
    }
    fn touch(&mut self, t: Touch, world: &mut Bodies, water: &mut Drops) -> Result<()> {
        let p = self.place.from(t.x, t.y);
        let hand = (t.finger != 0) as usize;
        match t.phase {
            Phase::Down => {
                // A swipe from the edge leaves; any other one is for the toys.
                if hand == 0 {
                    bridge::allow_back(t.x < self.edge())?;
                }
                self.let_go(hand, world);
                let hold = if self.button().contains(t.x, t.y) {
                    Hold::Button
                } else if self.leave().contains(t.x, t.y) {
                    Hold::Leave
                } else if let Some(toy) = self.find(world, p) {
                    toy
                } else if t.x < self.edge() {
                    Hold::Nothing
                } else {
                    let tip = world.body(Kind::Driven, p, 0)?;
                    world.ball(tip, [0.0; 2], TIP, RUBBER)?;
                    Hold::Stir(tip)
                };
                self.hands[hand] = Some((hold, p));
            }
            Phase::Move => {
                if let Some((_, to)) = &mut self.hands[hand] {
                    *to = p;
                }
            }
            Phase::Up | Phase::Cancel => {
                let again = matches!(self.hands[hand], Some((Hold::Button, _)));
                let leave = matches!(self.hands[hand], Some((Hold::Leave, _)));
                self.let_go(hand, world);
                if leave && t.phase == Phase::Up && self.leave().contains(t.x, t.y) {
                    return self.view.close();
                }
                if again && t.phase == Phase::Up && self.button().contains(t.x, t.y) {
                    return self.build(world, water);
                }
            }
        }
        Ok(())
    }
    fn let_go(&mut self, hand: usize, world: &mut Bodies) {
        if let Some((Hold::Stir(tip), _)) = self.hands[hand].take() {
            let _ = world.remove(tip);
        }
    }
    /// At rest the sensor shows where up is: x to the right, y to the top and z
    /// out of the glass.
    fn tilt(&mut self, x: i32, y: i32) {
        let to = within([-x as f32 * FALL, y as f32 * FALL], 1200.0);
        for (now, to) in self.down.iter_mut().zip(to) {
            *now += (to - *now) * 0.35;
        }
    }
    /// The fingers pull at what they hold.
    fn pull(&self, world: &mut Bodies) -> Result<()> {
        for (hold, to) in self.hands.iter().flatten() {
            match *hold {
                Hold::Toy(id, piece, at) => {
                    let Some(piece) = world.pieces().nth(piece) else { continue };
                    let arm = turn(piece.facing, at);
                    let p = [piece.at[0] + arm[0], piece.at[1] + arm[1]];
                    let (speed, turns) = world.speed(id)?;
                    let spin = turns as f32 * 6.283_185_5 / 65536.0;
                    let want = within([(to[0] - p[0]) * 14.0, (to[1] - p[1]) * 14.0], 900.0);
                    let mass = world.mass(id)? * 0.3;
                    let blow = [
                        (want[0] - speed[0] + spin * arm[1]) * mass,
                        (want[1] - speed[1] - spin * arm[0]) * mass,
                    ];
                    world.push(id, p, blow)?;
                }
                Hold::Stir(tip) => {
                    let at = world.at(tip)?;
                    let k = 0.5 / STEP;
                    world.set_speed(tip, within([(to[0] - at[0]) * k, (to[1] - at[1]) * k], 900.0), 0)?;
                }
                _ => {}
            }
        }
        Ok(())
    }
    fn advance(&mut self, world: &mut Bodies, water: &mut Drops, dt: i32) -> Result<()> {
        // Nothing falls before the box is open. A slow band plays slower rather
        // than falling behind further.
        if self.opening.on() {
            return Ok(());
        }
        self.owed = (self.owed + dt.clamp(0, 100) * 3).min(150);
        world.gravity = self.down;
        let before = now_ms();
        while self.owed >= 50 {
            self.owed -= 50;
            self.pull(world)?;
            world.step();
            water.step(world);
            self.steps += 1;
        }
        self.busy += now_ms().wrapping_sub(before);
        Ok(())
    }
    fn count(&mut self) {
        self.frames += 1;
        let passed = now_ms().wrapping_sub(self.since);
        if passed >= 500 {
            self.rate = (self.frames * 1000 + passed / 2) / passed;
            self.cost = self.busy * 1000 / self.steps.max(1);
            self.measure();
        }
    }

    fn paint(&mut self, c: &mut Frame, world: &Bodies, water: &Drops) -> Result<()> {
        c.begin(DEEP);
        let s = &self.screen;
        // Behind the toys: they pass in front of it.
        let line = Line::of(format_args!("{} 帧 {}.{} 毫秒", self.rate, self.cost / 1000, self.cost / 100 % 10));
        body(c, s.row(if s.is_pill() { 36 } else { 14 }, 30, 4), line.text(), MUTED, Align::Center)?;
        let held = |leave| self.hands.iter().flatten().any(|h| if leave { matches!(h.0, Hold::Leave) } else { matches!(h.0, Hold::Button) });
        for (at, name, leave) in [(self.leave(), "返回", true), (self.button(), "重置", false)] {
            c.round(at, if held(leave) { DIM } else { CARD }, 14)?;
            body(c, at, name, GOLD, Align::Center)?;
        }

        drops(c, water, &self.dot, &self.place)?;
        for (toy, color) in world.pieces().skip(self.walls).zip(COLORS) {
            piece(c, &toy, &self.place, color)?;
        }
        let round = |c: &mut Frame, p: Vec2, r: f32, color: u32, alpha: u8| {
            let ([x, y], r) = (self.place.to(p).map(|v| v as i32), (r * self.place.k) as i32);
            let at = Rect::new((x - r) as i16, (y - r) as i16, 2 * r as u16, 2 * r as u16);
            c.fill_with(at, color, r as u16, &Style { alpha, ..Style::default() })
        };
        round(c, [self.size[0] / 2.0, self.size[1] / 2.0], 7.0, DIM, 255)?;
        for (hold, _) in self.hands.iter().flatten() {
            if let Hold::Stir(tip) = hold {
                round(c, world.at(*tip)?, TIP, PAPER, 70)?;
            }
        }
        self.opening.draw(c, &self.screen)
    }
}
/// Half the width of a circle at this distance from its middle.
fn half_chord(r: f32, far: f32) -> f32 {
    let square = (r * r - far * far).max(0.0);
    let mut x = r.max(1.0);
    for _ in 0..12 {
        x = (x + square / x) / 2.0;
    }
    x
}

fn open(view: View, w: i32, h: i32) -> Result<()> {
    STATE.with(|s| {
        view.set_interval(1)?;
        // Without a sensor down stays down.
        let _ = view.set_accelerometer(20);
        // An older kernel knows nothing of a second finger.
        let _ = view.set_fingers(2);
        let mut k = 1.5;
        for _ in 0..8 {
            k = (k + (w * h) as f32 / AREA / k) / 2.0;
        }
        let mut page = Page {
            view,
            screen: Screen::new(w, h),
            place: Place { left: 0.0, top: 0.0, k },
            size: [w as f32 / k, h as f32 / k],
            dot: disc()?,
            walls: 0,
            hands: [None; 2],
            down: [0.0, 500.0],
            owed: 0,
            since: 0,
            frames: 0,
            steps: 0,
            busy: 0,
            rate: 0,
            cost: 0,
            opening: Opening::new(),
        };
        page.build(&mut s.world, &mut s.water)?;
        let mut c = Frame::new(&mut s.words, DEEP);
        page.paint(&mut c, &s.world, &s.water)?;
        c.submit(view)?;
        PAGE.with(|slot| {
            *slot = Some(page);
            Ok(())
        })
    })
}
fn close(_: View) {
    let _ = PAGE.with(|page| {
        *page = None;
        Ok(())
    });
}
fn frame(_: View, dt: i32) -> Result<()> {
    STATE.with(|State { world, water, words }| PAGE.with(|page| {
        let page = page.as_mut().ok_or(-13)?;
        let mut done = Ok(());
        input::drain(|event| match event {
            Event::Touch(t) => done = done.and(page.touch(t, world, water)),
            Event::Accel { x, y, .. } => page.tilt(x, y),
            _ => {}
        })?;
        done?;
        page.opening.step(dt);
        page.advance(world, water, dt)?;
        let mut c = Frame::new(words, DEEP);
        page.paint(&mut c, world, water)?;
        c.submit(page.view)?;
        page.count();
        Ok(())
    }))
}

kern::exports! {
    open: open,
    close: close,
    pause: |_, _| {},
    frame: frame,
}
