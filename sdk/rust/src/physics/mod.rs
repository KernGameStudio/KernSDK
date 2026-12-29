//! Optional 2D physics: rigid bodies made of balls and boxes, materials, ropes,
//! rods and hinges, and in `water` drops that flow. An app that does not use it
//! pays nothing; the host knows nothing of it.
//!
//! Lengths are pixels, y points down, times are seconds, turns are 1/65536 of a
//! full one and go clockwise, as in `graphics::Matrix` and `tree::Local`.
//!
//! ```ignore
//! let mut world = World::<16, 24, 48>::new([0.0, 600.0]);
//! let floor = world.body(Kind::Fixed, [100.0, 300.0], 0)?;
//! world.block(floor, [0.0, 0.0], [200.0, 8.0], 0, Material::default())?;
//! let ball = world.body(Kind::Moving, [100.0, 50.0], 0)?;
//! world.ball(ball, [0.0, 0.0], 12.0, Material { bounce: 0.6, ..Material::default() })?;
//! world.step();                       // a sixtieth of a second
//! let at = world.at(ball)?;
//! ```
use crate::{graphics::sin, space::inverse_root, Result};
mod contact;
pub mod water;
use contact::Contact;
pub use water::Water;

pub type Vec2 = [f32; 2];
/// One step, in seconds.
pub const STEP: f32 = 1.0 / 60.0;
const ROUNDS: usize = 8;
/// Bodies may overlap this much, so that resting ones keep touching.
const SLOP: f32 = 0.2;
const RADIANS: f32 = 6.283_185_5 / 65536.0;

pub(crate) fn add(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] + b[0], a[1] + b[1]]
}
pub(crate) fn sub(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] - b[0], a[1] - b[1]]
}
pub(crate) fn mul(a: Vec2, k: f32) -> Vec2 {
    [a[0] * k, a[1] * k]
}
pub(crate) fn dot(a: Vec2, b: Vec2) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}
fn cross(a: Vec2, b: Vec2) -> f32 {
    a[0] * b[1] - a[1] * b[0]
}
/// Direction and length; a vector too short to have a direction points up.
pub fn split(v: Vec2) -> (Vec2, f32) {
    let square = dot(v, v);
    if square < 1e-8 {
        return ([0.0, -1.0], 0.0);
    }
    let k = inverse_root(square);
    (mul(v, k), square * k)
}
/// `v` turned by a direction that is (cos, sin).
pub(crate) fn turn(r: Vec2, v: Vec2) -> Vec2 {
    [r[0] * v[0] - r[1] * v[1], r[1] * v[0] + r[0] * v[1]]
}
pub(crate) fn unturn(r: Vec2, v: Vec2) -> Vec2 {
    [r[0] * v[0] + r[1] * v[1], r[0] * v[1] - r[1] * v[0]]
}
fn direction(turns: i32) -> Vec2 {
    [sin(turns.wrapping_add(16384)) as f32 / 65536.0, sin(turns) as f32 / 65536.0]
}

/// What a surface is made of. Two that touch slide by the geometric mean of
/// their frictions and bounce by the greater of their bounces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// 0 is ice; 1 holds on a slope of 45 degrees.
    pub friction: f32,
    /// 0 stays down, 1 comes back as fast as it came.
    pub bounce: f32,
    /// Weight for its size. Water is 1, so what is lighter floats.
    pub density: f32,
}
impl Default for Material {
    fn default() -> Self {
        Self { friction: 0.5, bounce: 0.1, density: 1.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Never moves: ground and walls.
    Fixed,
    /// Moves only by the speed it is given and pushes what is in its way.
    Driven,
    /// Falls, bounces and is pushed.
    Moving,
}

/// Stale once its body is removed, even if the slot is used again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BodyId(u16, u16);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JointId(u16, u16);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form {
    Ball { radius: f32 },
    /// Half the width and half the height.
    Block { half: Vec2 },
}
/// One piece of a body, as it now lies in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub body: BodyId,
    pub form: Form,
    pub at: Vec2,
    /// Cosine and sine of its turn.
    pub facing: Vec2,
    pub material: Material,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    /// Keeps the ends from going further apart.
    Rope,
    /// Keeps the ends exactly as far apart.
    Rod,
    /// Keeps the ends on one point; the bodies turn around it.
    Hinge,
}

#[derive(Clone, Copy)]
struct Body {
    live: bool,
    serial: u16,
    kind: Kind,
    /// Centre of mass, in the world and in the body.
    at: Vec2,
    center: Vec2,
    angle: f32,
    facing: Vec2,
    speed: Vec2,
    spin: f32,
    mass: f32,
    inertia: f32,
    /// One over them, 0 unless it moves freely.
    light: f32,
    loose: f32,
    /// Where it was a step ago, for the water.
    was: (Vec2, Vec2),
}
#[derive(Clone, Copy)]
struct Shape {
    body: u16,
    form: Form,
    at: Vec2,
    facing: Vec2,
    material: Material,
}
#[derive(Clone, Copy)]
struct Joint {
    live: bool,
    serial: u16,
    link: Link,
    bodies: [u16; 2],
    /// On the bodies, from their centres of mass at the time of joining.
    ends: [Vec2; 2],
    length: f32,
    held: Vec2,
    /// For this step: arms, direction, mass, speed to aim for.
    arms: [Vec2; 2],
    along: Vec2,
    mass: f32,
    aim: Vec2,
}

const NOBODY: Body = Body {
    live: false,
    serial: 0,
    kind: Kind::Fixed,
    at: [0.0; 2],
    center: [0.0; 2],
    angle: 0.0,
    facing: [0.0; 2],
    speed: [0.0; 2],
    spin: 0.0,
    mass: 0.0,
    inertia: 0.0,
    light: 0.0,
    loose: 0.0,
    was: ([0.0; 2], [0.0; 2]),
};
const NOTHING: Shape = Shape {
    body: 0,
    form: Form::Ball { radius: 0.0 },
    at: [0.0; 2],
    facing: [0.0; 2],
    material: Material { friction: 0.0, bounce: 0.0, density: 0.0 },
};
const LOOSE: Joint = Joint {
    live: false,
    serial: 0,
    link: Link::Rope,
    bodies: [0; 2],
    ends: [[0.0; 2]; 2],
    length: 0.0,
    held: [0.0; 2],
    arms: [[0.0; 2]; 2],
    along: [0.0; 2],
    mass: 0.0,
    aim: [0.0; 2],
};

impl Body {
    fn moving(&self, arm: Vec2) -> Vec2 {
        [self.speed[0] - self.spin * arm[1], self.speed[1] + self.spin * arm[0]]
    }
    fn hit(&mut self, arm: Vec2, by: Vec2) {
        self.speed = add(self.speed, mul(by, self.light));
        self.spin += cross(arm, by) * self.loose;
    }
    fn go(&mut self, dt: f32) {
        self.at = add(self.at, mul(self.speed, dt));
        self.angle += self.spin * dt;
        const HALF: f32 = 32768.0 * RADIANS;
        if self.angle > HALF {
            self.angle -= 2.0 * HALF;
        } else if self.angle < -HALF {
            self.angle += 2.0 * HALF;
        }
        self.facing = direction((self.angle / RADIANS) as i32);
    }
}
/// How hard two bodies are to push apart along `n`.
fn resistance(a: &Body, b: &Body, arms: [Vec2; 2], n: Vec2) -> f32 {
    let (ca, cb) = (cross(arms[0], n), cross(arms[1], n));
    let k = a.light + b.light + ca * ca * a.loose + cb * cb * b.loose;
    if k > 0.0 {
        1.0 / k
    } else {
        0.0
    }
}
/// Two different bodies at once.
fn pair(bodies: &mut [Body], a: usize, b: usize) -> (&mut Body, &mut Body) {
    if a < b {
        let (low, high) = bodies.split_at_mut(b);
        (&mut low[a], &mut high[0])
    } else {
        let (low, high) = bodies.split_at_mut(a);
        (&mut high[0], &mut low[b])
    }
}

/// Room for `B` bodies and as many joints, `S` shapes and `C` touching points
/// (a ball touches with one, a box with two). It is large: keep it in a static.
/// Points beyond `C` are left out, and bodies then sink into each other.
pub struct World<const B: usize, const S: usize, const C: usize> {
    pub gravity: Vec2,
    bodies: [Body; B],
    shapes: [Shape; S],
    used: usize,
    joints: [Joint; B],
    contacts: [Contact; C],
    touching: usize,
    /// The upright box around each shape: middle, half the size.
    boxes: [(Vec2, Vec2); S],
    /// What each point held a moment ago: its key, push and grip.
    held: [(u32, f32, f32); C],
}

impl<const B: usize, const S: usize, const C: usize> World<B, S, C> {
    /// Downwards 600 pixels a second faster every second looks natural on a band.
    /// For a static give 0 and set `gravity` later: all zeros take no room in
    /// the app's file.
    pub const fn new(gravity: Vec2) -> Self {
        Self {
            gravity,
            bodies: [NOBODY; B],
            shapes: [NOTHING; S],
            used: 0,
            joints: [LOOSE; B],
            contacts: [Contact::NONE; C],
            touching: 0,
            boxes: [([0.0; 2], [0.0; 2]); S],
            held: [(0, 0.0, 0.0); C],
        }
    }
    /// Empty again. Every handle becomes stale.
    pub fn clear(&mut self) {
        (self.used, self.touching) = (0, 0);
        for b in &mut self.bodies {
            b.serial = b.serial.wrapping_add(b.live as u16);
            b.live = false;
        }
        for j in &mut self.joints {
            j.serial = j.serial.wrapping_add(j.live as u16);
            j.live = false;
        }
    }

    /// A body without a shape yet: give it one before the next step.
    pub fn body(&mut self, kind: Kind, at: Vec2, turns: i32) -> Result<BodyId> {
        let i = self.bodies.iter().position(|b| !b.live).ok_or(-28)?;
        let serial = self.bodies[i].serial;
        let facing = direction(turns);
        // Within half a turn either way.
        let angle = turns as i16 as f32 * RADIANS;
        self.bodies[i] = Body { live: true, serial, kind, at, angle, facing, was: (at, facing), ..NOBODY };
        Ok(BodyId(i as u16, serial))
    }
    pub fn ball(&mut self, body: BodyId, at: Vec2, radius: f32, material: Material) -> Result<()> {
        if !(radius > 0.0) {
            return Err(-22);
        }
        let area = 3.141_592_7 * radius * radius;
        self.shape(body, Form::Ball { radius }, at, [1.0, 0.0], material, area, radius * radius / 2.0)
    }
    /// `at` is its middle. Both are relative to the place given to `body`.
    pub fn block(&mut self, body: BodyId, at: Vec2, size: Vec2, turns: i32, material: Material) -> Result<()> {
        self.plank(body, at, size, direction(turns), material)
    }
    /// A block of this thickness whose middle line goes from `from` to `to`.
    pub fn wall(&mut self, body: BodyId, from: Vec2, to: Vec2, thick: f32, material: Material) -> Result<()> {
        let (along, length) = split(sub(to, from));
        self.plank(body, mul(add(from, to), 0.5), [length, thick], along, material)
    }
    fn plank(&mut self, body: BodyId, at: Vec2, size: Vec2, facing: Vec2, material: Material) -> Result<()> {
        let [w, h] = size;
        if !(w > 0.0 && h > 0.0) {
            return Err(-22);
        }
        self.shape(body, Form::Block { half: mul(size, 0.5) }, at, facing, material, w * h, (w * w + h * h) / 12.0)
    }
    #[allow(clippy::too_many_arguments)]
    fn shape(&mut self, id: BodyId, form: Form, at: Vec2, facing: Vec2, material: Material, area: f32, spread: f32) -> Result<()> {
        let i = self.find(id)?;
        if self.used == S {
            return Err(-28);
        }
        if !(material.density > 0.0 && material.friction >= 0.0 && material.bounce >= 0.0) {
            return Err(-22);
        }
        self.shapes[self.used] = Shape { body: id.0, form, at, facing, material };
        self.used += 1;
        // The centre of mass moves towards the new piece, the body does not.
        let b = &mut self.bodies[i];
        let (mass, before) = (material.density * area, b.center);
        let whole = b.mass + mass;
        b.center = mul(add(mul(before, b.mass), mul(at, mass)), 1.0 / whole);
        let (d, e) = (sub(before, b.center), sub(at, b.center));
        b.inertia += b.mass * dot(d, d) + mass * (spread + dot(e, e));
        b.mass = whole;
        b.at = add(b.at, turn(b.facing, sub(b.center, before)));
        b.was = (b.at, b.facing);
        if b.kind == Kind::Moving {
            (b.light, b.loose) = (1.0 / b.mass, 1.0 / b.inertia);
        }
        Ok(())
    }
    /// Its shapes and joints go with it.
    pub fn remove(&mut self, id: BodyId) -> Result<()> {
        let i = self.find(id)?;
        self.bodies[i].live = false;
        self.bodies[i].serial = id.1.wrapping_add(1);
        let mut kept = 0;
        for k in 0..self.used {
            if self.shapes[k].body != id.0 {
                self.shapes[kept] = self.shapes[k];
                kept += 1;
            }
        }
        self.used = kept;
        for j in self.joints.iter_mut().filter(|j| j.live && j.bodies.contains(&id.0)) {
            (j.live, j.serial) = (false, j.serial.wrapping_add(1));
        }
        // They name shapes by place, and those have moved.
        self.touching = 0;
        Ok(())
    }

    /// `ends` are relative to the places given to `body`. A rope or a rod is as
    /// long as its ends are now apart. Bodies on one hinge pass through each
    /// other, all others still collide.
    pub fn join(&mut self, link: Link, a: BodyId, b: BodyId, ends: [Vec2; 2]) -> Result<JointId> {
        let (ia, ib) = (self.find(a)?, self.find(b)?);
        if ia == ib {
            return Err(-22);
        }
        let i = self.joints.iter().position(|j| !j.live).ok_or(-28)?;
        let serial = self.joints[i].serial;
        let ends = [sub(ends[0], self.bodies[ia].center), sub(ends[1], self.bodies[ib].center)];
        let mut j = Joint { live: true, serial, link, bodies: [a.0, b.0], ends, ..LOOSE };
        let [p, q] = self.ends(&j);
        j.length = if link == Link::Hinge { 0.0 } else { split(sub(q, p)).1 };
        self.joints[i] = j;
        Ok(JointId(i as u16, serial))
    }
    /// Makes a rope or a rod longer or shorter.
    pub fn set_length(&mut self, id: JointId, length: f32) -> Result<()> {
        let j = self.joints.get_mut(id.0 as usize).filter(|j| j.live && j.serial == id.1).ok_or(-13)?;
        j.length = length.max(0.0);
        Ok(())
    }
    pub fn part(&mut self, id: JointId) -> Result<()> {
        let j = self.joints.get_mut(id.0 as usize).filter(|j| j.live && j.serial == id.1).ok_or(-13)?;
        (j.live, j.serial) = (false, id.1.wrapping_add(1));
        Ok(())
    }
    /// Cuts every rope this stroke crosses, and says how many.
    pub fn cut(&mut self, from: Vec2, to: Vec2) -> usize {
        let stroke = sub(to, from);
        let mut count = 0;
        for i in 0..B {
            let j = self.joints[i];
            if !j.live || j.link != Link::Rope {
                continue;
            }
            let [p, q] = self.ends(&j);
            let rope = sub(q, p);
            let apart = |a: f32, b: f32| (a > 0.0) != (b > 0.0);
            if apart(cross(stroke, sub(p, from)), cross(stroke, sub(q, from)))
                && apart(cross(rope, sub(from, p)), cross(rope, sub(to, p)))
            {
                self.joints[i].live = false;
                self.joints[i].serial = j.serial.wrapping_add(1);
                count += 1;
            }
        }
        count
    }
    fn ends(&self, j: &Joint) -> [Vec2; 2] {
        [0, 1].map(|k| {
            let b = &self.bodies[j.bodies[k] as usize];
            add(b.at, turn(b.facing, j.ends[k]))
        })
    }
    /// Every joint: what it is, where its ends are and how long it may be.
    pub fn joints(&self) -> impl Iterator<Item = (JointId, Link, [Vec2; 2], f32)> + '_ {
        self.joints.iter().enumerate().filter(|(_, j)| j.live).map(|(i, j)| {
            (JointId(i as u16, j.serial), j.link, self.ends(j), j.length)
        })
    }

    fn find(&self, id: BodyId) -> Result<usize> {
        let i = id.0 as usize;
        self.bodies.get(i).filter(|b| b.live && b.serial == id.1).map(|_| i).ok_or(-13)
    }
    /// Where the place given to `body` now is.
    pub fn at(&self, id: BodyId) -> Result<Vec2> {
        let b = &self.bodies[self.find(id)?];
        Ok(sub(b.at, turn(b.facing, b.center)))
    }
    pub fn turns(&self, id: BodyId) -> Result<i32> {
        Ok((self.bodies[self.find(id)?].angle / RADIANS) as i32)
    }
    /// Pixels a second, and turns a second.
    pub fn speed(&self, id: BodyId) -> Result<(Vec2, i32)> {
        let b = &self.bodies[self.find(id)?];
        Ok((b.speed, (b.spin / RADIANS) as i32))
    }
    pub fn set_speed(&mut self, id: BodyId, speed: Vec2, turns: i32) -> Result<()> {
        let i = self.find(id)?;
        if self.bodies[i].kind == Kind::Fixed {
            return Err(-22);
        }
        (self.bodies[i].speed, self.bodies[i].spin) = (speed, turns as f32 * RADIANS);
        Ok(())
    }
    /// Puts it somewhere else at once.
    pub fn place(&mut self, id: BodyId, at: Vec2, turns: i32) -> Result<()> {
        let i = self.find(id)?;
        let b = &mut self.bodies[i];
        (b.angle, b.facing) = (turns as i16 as f32 * RADIANS, direction(turns));
        b.at = add(at, turn(b.facing, b.center));
        b.was = (b.at, b.facing);
        Ok(())
    }
    /// A blow at a point of the world: mass times the speed it gives.
    pub fn push(&mut self, id: BodyId, at: Vec2, blow: Vec2) -> Result<()> {
        let i = self.find(id)?;
        let arm = sub(at, self.bodies[i].at);
        self.bodies[i].hit(arm, blow);
        Ok(())
    }
    pub fn mass(&self, id: BodyId) -> Result<f32> {
        Ok(self.bodies[self.find(id)?].mass)
    }
    /// Every piece of every body, in the order they were made.
    pub fn pieces(&self) -> impl Iterator<Item = Piece> + '_ {
        self.shapes[..self.used].iter().map(|s| self.piece(s))
    }
    fn piece(&self, s: &Shape) -> Piece {
        let b = &self.bodies[s.body as usize];
        Piece {
            body: BodyId(s.body, b.serial),
            form: s.form,
            at: add(b.at, turn(b.facing, sub(s.at, b.center))),
            facing: turn(b.facing, s.facing),
            material: s.material,
        }
    }
    /// The bodies that touched in the last step, where, and how hard they pushed.
    pub fn touching(&self) -> impl Iterator<Item = (BodyId, BodyId, Vec2, f32)> + '_ {
        self.contacts[..self.touching].iter().filter(|c| c.push > 0.0).map(|c| {
            let id = |i: u16| BodyId(i, self.bodies[i as usize].serial);
            (id(c.bodies[0]), id(c.bodies[1]), c.at, c.push)
        })
    }

    /// Moves everything on by `STEP`.
    pub fn step(&mut self) {
        for b in self.bodies.iter_mut().filter(|b| b.live) {
            b.was = (b.at, b.facing);
        }
        // Nothing may pass through a wall between two looks.
        let mut parts = 1;
        for s in &self.shapes[..self.used] {
            let b = &self.bodies[s.body as usize];
            let small = match s.form {
                Form::Ball { radius } => radius,
                Form::Block { half } => half[0].min(half[1]),
            };
            let way = (b.speed[0].abs() + b.speed[1].abs()) * STEP;
            parts = parts.max((way / small.max(1.0)) as i32 + 1);
        }
        let parts = parts.min(4);
        for _ in 0..parts {
            self.part_step(STEP / parts as f32);
        }
    }
    fn part_step(&mut self, dt: f32) {
        let gravity = mul(self.gravity, dt);
        for b in self.bodies.iter_mut().filter(|b| b.live && b.kind == Kind::Moving && b.mass > 0.0) {
            b.speed = mul(add(b.speed, gravity), 1.0 - 0.05 * dt);
            b.spin *= 1.0 - 0.5 * dt;
        }
        self.meet(dt);
        self.ready(dt);
        for c in &self.contacts[..self.touching] {
            let (a, b) = pair(&mut self.bodies, c.bodies[0] as usize, c.bodies[1] as usize);
            c.hold(a, b);
        }
        for _ in 0..ROUNDS {
            self.pull();
            for c in &mut self.contacts[..self.touching] {
                let (a, b) = pair(&mut self.bodies, c.bodies[0] as usize, c.bodies[1] as usize);
                c.solve(a, b);
            }
        }
        for b in self.bodies.iter_mut().filter(|b| b.live && b.kind != Kind::Fixed) {
            b.go(dt);
        }
    }
    /// Joints: arms, directions and what they held last time.
    fn ready(&mut self, dt: f32) {
        for j in self.joints.iter_mut().filter(|j| j.live) {
            let (a, b) = pair(&mut self.bodies, j.bodies[0] as usize, j.bodies[1] as usize);
            j.arms = [turn(a.facing, j.ends[0]), turn(b.facing, j.ends[1])];
            let gap = sub(add(b.at, j.arms[1]), add(a.at, j.arms[0]));
            if j.link == Link::Hinge {
                j.aim = mul(gap, -0.2 / dt);
            } else {
                let (along, length) = split(gap);
                (j.along, j.mass) = (along, resistance(a, b, j.arms, along));
                let over = length - j.length;
                // A slack rope may straighten just as far as it goes.
                let part = if over < 0.0 && j.link == Link::Rope { 1.0 } else { 0.2 };
                j.aim = [-over * part / dt, 0.0];
            }
            let held = if j.link == Link::Hinge { j.held } else { mul(j.along, j.held[0]) };
            a.hit(j.arms[0], mul(held, -1.0));
            b.hit(j.arms[1], held);
        }
    }
    fn pull(&mut self) {
        for j in self.joints.iter_mut().filter(|j| j.live) {
            let (a, b) = pair(&mut self.bodies, j.bodies[0] as usize, j.bodies[1] as usize);
            let speed = sub(b.moving(j.arms[1]), a.moving(j.arms[0]));
            let by = if j.link == Link::Hinge {
                // Both directions at once.
                let [ra, rb] = j.arms;
                let k = a.light + b.light;
                let xx = k + a.loose * ra[1] * ra[1] + b.loose * rb[1] * rb[1];
                let yy = k + a.loose * ra[0] * ra[0] + b.loose * rb[0] * rb[0];
                let xy = -a.loose * ra[0] * ra[1] - b.loose * rb[0] * rb[1];
                let det = xx * yy - xy * xy;
                if det <= 0.0 {
                    continue;
                }
                let need = sub(j.aim, speed);
                let by = mul([yy * need[0] - xy * need[1], xx * need[1] - xy * need[0]], 1.0 / det);
                j.held = add(j.held, by);
                by
            } else {
                let mut by = (j.aim[0] - dot(speed, j.along)) * j.mass;
                if j.link == Link::Rope {
                    // It pulls, it never pushes.
                    by = (j.held[0] + by).min(0.0) - j.held[0];
                }
                j.held[0] += by;
                mul(j.along, by)
            };
            a.hit(j.arms[0], mul(by, -1.0));
            b.hit(j.arms[1], by);
        }
    }
}
