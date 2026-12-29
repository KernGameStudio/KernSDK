//! Liquid made of drops that press on each other, cling together and drag each
//! other along, after "Particle-based Viscoelastic Fluid Simulation" (Clavet,
//! Beaudoin, Poulin 2005). It looks like a liquid; it does not measure one.
use super::{contact::reach, *};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Liquid {
    /// 0 runs like water, 1 creeps like honey and sticks to walls.
    pub viscosity: f32,
    /// How strongly drops pull each other into round puddles: 0 to 1.
    pub tension: f32,
    /// Weight for its size. Bodies with less float.
    pub density: f32,
}
impl Liquid {
    pub const WATER: Self = Self { viscosity: 0.05, tension: 0.4, density: 1.0 };
    pub const HONEY: Self = Self { viscosity: 1.0, tension: 0.8, density: 1.4 };
}

/// A step in two halves: deep water boils otherwise.
const PARTS: usize = 2;
const DT: f32 = STEP / PARTS as f32;
/// Most speed the pressure gives in one step, as a share of the reach. What is
/// more parts drops without making them fly.
const KICK: f32 = 0.15;
/// How much of the speed at which two drops meet is lost: water does not bounce.
const SOAK: f32 = 0.1;
/// Furthest a drop is pushed in one step, as a share of the reach.
const FAR: f32 = 0.15;
/// What a drop counts among neighbours packed as closely as they should be.
const REST: f32 = 0.8;
/// Push for each unit too much, as a share of the reach.
const PRESS: f32 = 0.1;
/// Push that keeps two drops from sitting on one spot.
const PART: f32 = 0.1;

// A band takes some forty instructions to turn a float into an integer the safe
// way. These take the bits of the float instead.
/// 0 to 1 in 16 bits.
fn pack(close: f32) -> u16 {
    ((1.0 + close * 0.99999).to_bits() >> 7) as u16
}
fn unpack(bits: u16) -> f32 {
    f32::from_bits(0x3f80_0000 | (bits as u32) << 7) - 1.0
}
/// The nearest whole number, 0 for anything below. For less than four million.
fn nearest(v: f32) -> usize {
    let v = if v > 0.0 { v } else { 0.0 };
    ((v + 8_388_608.0).to_bits() & 0x7f_ffff) as usize
}

/// Room for `N` drops, `P` pairs of neighbours and `G` grid cells. About eight
/// pairs a drop are enough at rest; pairs beyond `P` are left out, and the
/// liquid gets thinner there. With too few cells the grid gets coarser, which
/// costs time only. It is large: keep it in a static.
pub struct Water<const N: usize, const P: usize, const G: usize> {
    pub liquid: Liquid,
    size: Vec2,
    /// Distance between drops at rest.
    spacing: f32,
    cell: f32,
    columns: usize,
    count: usize,
    at: [Vec2; N],
    last: [Vec2; N],
    /// How crowded it is around each drop: for pressure, and for close contact.
    /// Then, whether a shape has moved it.
    crowd: [Vec2; N],
    /// Where the neighbours push it; then, what of its way is not to become speed.
    shift: [Vec2; N],
    /// Where a drop goes when they are sorted; then, where its neighbours end
    /// in `near`.
    order: [u16; N],
    /// Where each cell begins: drops lie in the order of their cells.
    start: [u16; G],
    /// Neighbours of the first drop, then of the second and so on, each pair
    /// once, and how close they are, as `pack` has it.
    near: [(u16, u16); P],
}

impl<const N: usize, const P: usize, const G: usize> Water<N, P, G> {
    /// All zeros, so that a static takes no room in the app's file. Holds
    /// nothing until `begin`.
    pub const fn new() -> Self {
        Self {
            liquid: Liquid { viscosity: 0.0, tension: 0.0, density: 0.0 },
            size: [0.0; 2],
            spacing: 0.0,
            cell: 0.0,
            columns: 0,
            count: 0,
            at: [[0.0; 2]; N],
            last: [[0.0; 2]; N],
            crowd: [[0.0; 2]; N],
            shift: [[0.0; 2]; N],
            order: [0; N],
            start: [0; G],
            near: [(0, 0); P],
        }
    }
    /// Empties it. Drops live between (0, 0) and `size`, any that leave are
    /// gone. `spacing` is how far apart they lie: each stands for that squared.
    pub fn begin(&mut self, liquid: Liquid, size: Vec2, spacing: f32) -> Result<()> {
        if !(spacing > 0.0 && size[0] > 0.0 && size[1] > 0.0) || G < 2 {
            return Err(-22);
        }
        (self.liquid, self.size, self.spacing, self.count) = (liquid, size, spacing, 0);
        self.cell = self.reach();
        loop {
            self.columns = nearest(size[0] / self.cell) + 1;
            if self.columns * self.rows() < G {
                return Ok(());
            }
            self.cell *= 1.1;
        }
    }
    fn rows(&self) -> usize {
        nearest(self.size[1] / self.cell) + 1
    }
    /// Drops further apart do not feel each other.
    fn reach(&self) -> f32 {
        self.spacing * 2.0
    }
    pub fn spacing(&self) -> f32 {
        self.spacing
    }
    /// `speed` in pixels a second.
    pub fn pour(&mut self, at: Vec2, speed: Vec2) -> Result<()> {
        if self.count == N {
            return Err(-28);
        }
        self.at[self.count] = at;
        self.last[self.count] = sub(at, mul(speed, DT));
        self.count += 1;
        Ok(())
    }
    /// Where they are, in an order that changes from step to step.
    pub fn drops(&self) -> &[Vec2] {
        &self.at[..self.count]
    }
    /// How many drops are in this box.
    pub fn within(&self, low: Vec2, high: Vec2) -> usize {
        self.drops().iter().filter(|p| p[0] >= low[0] && p[1] >= low[1] && p[0] < high[0] && p[1] < high[1]).count()
    }

    /// Moves on by `STEP`. Call it after the world's own step.
    pub fn step<const B: usize, const S: usize, const C: usize>(&mut self, world: &mut World<B, S, C>) {
        for part in 0..PARTS {
            self.part_step(world, part as f32 / PARTS as f32);
        }
    }
    /// `done`: how much of the world's step the drops have already followed.
    fn part_step<const B: usize, const S: usize, const C: usize>(&mut self, world: &mut World<B, S, C>, done: f32) {
        if self.count == 0 {
            return;
        }
        let fall = mul(world.gravity, DT * DT);
        let limit = self.reach() * 1.5;
        let mut i = 0;
        while i < self.count {
            let mut way = add(sub(self.at[i], self.last[i]), fall);
            let square = dot(way, way);
            if square > limit * limit {
                way = mul(way, limit * inverse_root(square));
            }
            // Where it was, not where it goes: a wall there still sends it back.
            let ([x, y], [w, h]) = (self.at[i], self.size);
            if x >= 0.0 && y >= 0.0 && x < w && y < h {
                (self.last[i], self.at[i]) = (self.at[i], add(self.at[i], way));
                i += 1;
            } else {
                self.count -= 1;
                (self.at[i], self.last[i]) = (self.at[self.count], self.last[self.count]);
            }
        }
        self.sort();
        self.meet();
        self.press();
        // Twice, for drops that one wall pushes into another: the second time
        // only those that were pushed.
        // What stands still comes last: nothing squeezes a drop into a wall.
        for c in &mut self.crowd[..self.count] {
            c[0] = 0.0;
        }
        for again in [false, true] {
            for still in [false, true] {
                for i in 0..world.used {
                    let kind = world.bodies[world.shapes[i].body as usize].kind;
                    if (kind == Kind::Fixed) == still {
                        self.collide(world, i, done, again);
                    }
                }
            }
        }
        for (last, shift) in self.last[..self.count].iter_mut().zip(&self.shift) {
            *last = add(*last, *shift);
        }
    }
    /// The cell a place is in, and the last one for what lies beyond.
    fn place(&self, p: Vec2) -> (usize, usize) {
        let over = 1.0 / self.cell;
        (nearest(p[0] * over).min(self.columns - 1), nearest(p[1] * over).min(self.rows() - 1))
    }
    /// Puts the drops in the order of their cells, so that neighbours lie close
    /// together in memory too. They mostly are already.
    #[inline(never)]
    fn sort(&mut self) {
        let cells = self.columns * self.rows();
        self.start[..=cells].fill(0);
        let (over, right, low) = (1.0 / self.cell, self.columns - 1, self.rows() - 1);
        for i in 0..self.count {
            let [x, y] = self.at[i];
            let cell = nearest(y * over).min(low) * self.columns + nearest(x * over).min(right);
            self.order[i] = cell as u16;
            self.start[cell] += 1;
        }
        let mut sum = 0;
        for s in &mut self.start[..=cells] {
            sum += *s;
            *s = sum;
        }
        // From the back: those of one cell keep their order.
        for o in self.order[..self.count].iter_mut().rev() {
            let s = &mut self.start[*o as usize];
            *s -= 1;
            *o = *s;
        }
        for i in 0..self.count {
            loop {
                let to = self.order[i] as usize;
                if to == i {
                    break;
                }
                self.order.swap(i, to);
                self.at.swap(i, to);
                self.last.swap(i, to);
            }
        }
    }
    /// Lists neighbours and counts how crowded each drop is.
    #[inline(never)]
    fn meet(&mut self) {
        let (columns, rows) = (self.columns, self.rows());
        self.crowd[..self.count].fill([0.0; 2]);
        let mut pairs = 0;
        for cell in 0..columns * rows {
            let (from, to) = (self.start[cell] as usize, self.start[cell + 1] as usize);
            if from == to {
                continue;
            }
            let (x, y) = (cell % columns, cell / columns);
            // This cell and the one to its right follow each other, and so do
            // the three below.
            let right = self.start[cell + 1 + (x + 1 < columns) as usize] as usize;
            let (low, high) = if y + 1 < rows {
                let c = cell + columns;
                (self.start[c - (x > 0) as usize] as usize, self.start[c + 1 + (x + 1 < columns) as usize] as usize)
            } else {
                (0, 0)
            };
            for i in from..to {
                pairs = self.around(i, i + 1, right, pairs);
                pairs = self.around(i, low, high, pairs);
                self.order[i] = pairs as u16;
            }
        }
    }
    /// Which of the drops `from..to` are neighbours of drop `i`. A function of
    /// its own, as are the other loops here: only then does all they need stay
    /// in registers.
    #[inline(never)]
    fn around(&mut self, i: usize, from: usize, to: usize, mut pairs: usize) -> usize {
        let Some(others) = self.at.get(from..to) else { return pairs };
        let reach = self.spacing * 2.0;
        let (square, over) = (reach * reach, 1.0 / reach);
        let [x, y] = self.at[i];
        let mut sum = [0.0; 2];
        for (k, other) in others.iter().enumerate() {
            let (dx, dy) = (other[0] - x, other[1] - y);
            let far = dx * dx + dy * dy;
            if far >= square {
                continue;
            }
            let close = if far > 1e-6 { 1.0 - far * inverse_root(far) * over } else { 1.0 };
            let a = close * close;
            let b = a * close;
            sum = [sum[0] + a, sum[1] + b];
            let j = from + k;
            let c = &mut self.crowd[j];
            *c = [c[0] + a, c[1] + b];
            if pairs < P {
                self.near[pairs] = (j as u16, pack(close));
                pairs += 1;
            }
        }
        self.crowd[i] = add(self.crowd[i], sum);
        pairs
    }
    /// Moves neighbours apart where it is crowded, together where it is not,
    /// and evens out their speeds.
    #[inline(never)]
    fn press(&mut self) {
        let reach = self.reach();
        let pull = self.liquid.tension.clamp(0.0, 1.0);
        for c in &mut self.crowd[..self.count] {
            let over = c[0] - REST;
            // Half of it from each of the two.
            c[0] = if over > 0.0 { over } else { over * pull } * PRESS * reach * 0.25;
            c[1] *= PART * reach * 0.25;
        }
        self.shift[..self.count].fill([0.0; 2]);
        let mut from = 0;
        for i in 0..self.count {
            let to = self.order[i] as usize;
            self.part(i, from, to);
            from = to;
        }
        let most = KICK * reach;
        for (at, shift) in self.at[..self.count].iter_mut().zip(&mut self.shift) {
            let mut square = dot(*shift, *shift);
            if square > FAR * FAR * reach * reach {
                *shift = mul(*shift, FAR * reach * inverse_root(square));
                square = FAR * FAR * reach * reach;
            }
            *at = add(*at, *shift);
            let keep = if square > most * most { most * inverse_root(square) } else { 1.0 };
            *shift = mul(*shift, 1.0 - keep);
        }
    }
    /// What drop `i` and its neighbours `from..to` do to each other.
    #[inline(never)]
    fn part(&mut self, i: usize, from: usize, to: usize) {
        let Some(near) = self.near.get(from..to) else { return };
        let reach = self.spacing * 2.0;
        let drag = 0.25 * self.liquid.viscosity.clamp(0.0, 1.0);
        let (at, last, crowd) = (self.at[i], self.last[i], self.crowd[i]);
        let way = sub(at, last);
        let most = 0.25 * reach;
        let mut sum = [0.0; 2];
        for &(j, close) in near {
            let (j, close) = (j as usize, unpack(close));
            let (other, crowd_j) = (self.at[j], self.crowd[j]);
            let far = (1.0 - close) * reach;
            // Two on one spot part sideways.
            let along = if far > 0.01 { mul(sub(other, at), 1.0 / far) } else { [1.0, 0.0] };
            let by = ((crowd[0] + crowd_j[0]) + (crowd[1] + crowd_j[1]) * close) * close;
            let by = if by > most { most } else if by < -most { -most } else { by };
            let speed = sub(sub(other, self.last[j]), way);
            let meeting = dot(speed, along);
            let meeting = if meeting < 0.0 { meeting * SOAK * close } else { 0.0 };
            let move_by = sub(mul(along, by - meeting), mul(speed, drag * close));
            sum = add(sum, move_by);
            self.shift[j] = add(self.shift[j], move_by);
        }
        self.shift[i] = sub(self.shift[i], sum);
    }
    /// Keeps drops out of one shape, and lets them push its body. `again`: only
    /// those that were moved already.
    #[inline(never)]
    fn collide<const B: usize, const S: usize, const C: usize>(
        &mut self, world: &mut World<B, S, C>, i: usize, done: f32, again: bool,
    ) {
        let shape = world.shapes[i];
        let mut piece = world.piece(&shape);
        let body = &mut world.bodies[shape.body as usize];
        let own = sub(shape.at, body.center);
        // Where the shape was before, so that a moving wall takes drops along.
        let pose = |k: f32| {
            let between = |a: Vec2, b: Vec2| add(a, mul(sub(b, a), k));
            let facing = between(body.was.1, body.facing);
            (add(between(body.was.0, body.at), turn(facing, own)), turn(facing, shape.facing))
        };
        let was = if body.kind == Kind::Fixed { (piece.at, piece.facing) } else { pose(done) };
        if body.kind != Kind::Fixed {
            (piece.at, piece.facing) = pose(done + 1.0 / PARTS as f32);
        }
        let radius = self.spacing * 0.45;
        let half = reach(piece.form, piece.facing);
        let room = add(half, [self.cell + radius; 2]);
        let (x0, y0) = self.place(sub(piece.at, room));
        let (x1, y1) = self.place(add(piece.at, room));
        // Drops that stay on one side of this box cannot have touched it.
        let before = reach(piece.form, was.1);
        let edge = |k: usize, side: f32| {
            let (a, b) = (side * piece.at[k] + half[k], side * was.0[k] + before[k]);
            side * (a.max(b) + radius + 0.02)
        };
        let clear = [[edge(0, -1.0), edge(1, -1.0)], [edge(0, 1.0), edge(1, 1.0)]];
        let mut wall = Wall {
            piece,
            was,
            radius,
            mass: self.liquid.density * self.spacing * self.spacing,
            before: *body,
            grip: (shape.material.friction * 0.05 + self.liquid.viscosity * 0.5).min(1.0),
            body,
        };
        // Whole rows follow each other: they are one.
        let rows = if x0 == 0 && x1 + 1 == self.columns { y1 - y0 + 1 } else { 1 };
        for y in (y0..=y1).step_by(rows) {
            let row = y * self.columns;
            let to = self.start[row + (rows - 1) * self.columns + x1 + 1] as usize;
            let mut k = self.start[row + x0] as usize;
            while k < to {
                k = self.next(k, to, &clear, again);
                if k >= to {
                    break;
                }
                if wall.meet(&mut self.at[k], &self.last[k], &mut self.shift[k]) {
                    self.crowd[k][0] = 1.0;
                }
                k += 1;
            }
        }
    }
    /// The first of the drops `from..to` that may touch what lies in this box.
    #[inline(never)]
    fn next(&self, from: usize, to: usize, clear: &[Vec2; 2], again: bool) -> usize {
        let [[x0, y0], [x1, y1]] = *clear;
        for k in from..to.min(N) {
            if again && self.crowd[k][0] == 0.0 {
                continue;
            }
            let ([x, y], [u, v]) = (self.at[k], self.last[k]);
            if !((x < x0 && u < x0) || (x > x1 && u > x1) || (y < y0 && v < y0) || (y > y1 && v > y1)) {
                return k;
            }
        }
        to
    }
}
/// One shape while drops run into it.
struct Wall<'a> {
    piece: Piece,
    /// Where it was and how it was turned.
    was: (Vec2, Vec2),
    /// Of a drop.
    radius: f32,
    mass: f32,
    before: Body,
    /// How much of the way along it a drop loses.
    grip: f32,
    body: &'a mut Body,
}
impl Wall<'_> {
    /// False if the drop does not touch it.
    #[inline(never)]
    fn meet(&mut self, at: &mut Vec2, last: &Vec2, shift: &mut Vec2) -> bool {
        let (piece, radius) = (&self.piece, self.radius);
        let now = unturn(piece.facing, sub(*at, piece.at));
        let old = unturn(self.was.1, sub(*last, self.was.0));
        let Some((to, normal)) = (match piece.form {
            Form::Ball { radius: r } => out_of_ball(now, r + radius),
            Form::Block { half } => out_of_block(old, now, add(half, [radius; 2])),
        }) else {
            return false;
        };
        let by = turn(piece.facing, sub(to, now));
        *at = add(*at, by);
        // Along the wall it is held back.
        let way = sub(to, old);
        let out = dot(way, normal);
        let along = sub(way, mul(normal, out));
        let n = turn(piece.facing, normal);
        // One that was already inside is put outside, not shot out.
        let freed = mul(n, out.max(0.0));
        // What pressed it against the wall must not throw it back later.
        let pressed = dot(*shift, n).min(0.0);
        *shift = add(sub(*shift, mul(n, pressed)), add(turn(piece.facing, mul(along, self.grip)), freed));
        // The body gives way, and by so much less the next drop has to push:
        // many at once must not throw it.
        let body = &mut *self.body;
        if body.light > 0.0 {
            let arm = sub(*at, body.at);
            let need = dot(sub(by, freed), n) / DT + dot(sub(body.moving(arm), self.before.moving(arm)), n);
            if need > 0.0 {
                let lever = cross(arm, n);
                let heavy = 1.0 / (1.0 / self.mass + body.light + body.loose * lever * lever);
                body.hit(arm, mul(n, -need * heavy));
            }
        }
        true
    }
}
impl<const N: usize, const P: usize, const G: usize> Default for Water<N, P, G> {
    fn default() -> Self {
        Self::new()
    }
}

/// Where a drop has to be instead, and which way that is.
fn out_of_ball(p: Vec2, radius: f32) -> Option<(Vec2, Vec2)> {
    if dot(p, p) >= radius * radius {
        return None;
    }
    let (n, _) = split(p);
    Some((mul(n, radius), n))
}
/// A drop leaves by the face it came in through, however thin the block.
fn out_of_block(old: Vec2, now: Vec2, half: Vec2) -> Option<(Vec2, Vec2)> {
    let gap = [half[0] - old[0].abs(), half[1] - old[1].abs()];
    // One that lies on a face counts as inside: it may not slip in from there.
    let axis = if gap[0] > -0.01 && gap[1] > -0.01 {
        let k = (gap[1] < gap[0]) as usize;
        let side = if old[k] < 0.0 { -1.0 } else { 1.0 };
        if now[k] * side >= half[k] || now[1 - k].abs() >= half[1 - k] {
            return None;
        }
        k
    } else {
        // Which face does the way from `old` to `now` cross first?
        let way = sub(now, old);
        let (mut enter, mut leave, mut axis) = (-1.0, 1.0f32, 0);
        for k in 0..2 {
            if way[k].abs() < 1e-6 {
                if gap[k] <= -0.01 {
                    return None;
                }
                continue;
            }
            let side = if way[k] > 0.0 { 1.0 } else { -1.0 };
            let first = (-side * half[k] - old[k]) / way[k];
            if first > enter {
                (enter, axis) = (first, k);
            }
            leave = leave.min((side * half[k] - old[k]) / way[k]);
        }
        if enter < 0.0 || enter >= leave {
            return None;
        }
        axis
    };
    let side = if old[axis] < 0.0 { -1.0 } else { 1.0 };
    let (mut to, mut n) = (now, [0.0; 2]);
    to[axis] = side * half[axis];
    n[axis] = side;
    Some((to, n))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Boxes that crush drops against the walls of a box that is thrown about must
    /// not shoot them out: nothing gets faster than falling makes it.
    #[test]
    fn crushed_water_stays_calm() {
        let (w, h) = (204.0, 292.0);
        let mut world: World<8, 12, 64> = World::new([0.0, 600.0]);
        let mut water: Water<100, 1000, 500> = Water::new();
        let ground = world.body(Kind::Fixed, [0.0; 2], 0).unwrap();
        for (from, to) in [([-9.0, -9.0], [-9.0, h + 9.0]), ([w + 9.0, -9.0], [w + 9.0, h + 9.0]), ([0.0, -9.0], [w, -9.0]), ([0.0, h + 9.0], [w, h + 9.0])] {
            world.wall(ground, from, to, 18.0, Material::default()).unwrap();
        }
        for i in 0..5 {
            let body = world.body(Kind::Moving, [30.0 + i as f32 * 35.0, 150.0], 0).unwrap();
            world.block(body, [0.0; 2], [24.0, 24.0], 0, Material { density: 0.5, ..Material::default() }).unwrap();
        }
        water.begin(Liquid::WATER, [w, h], 8.6).unwrap();
        for i in 0..100 {
            water.pour([30.0 + (i % 17) as f32 * 8.6, h - 6.0 - (i / 17) as f32 * 8.6], [0.0; 2]).unwrap();
        }
        let mut fast = 0;
        for gravity in [[0.0, 600.0], [428.0, 422.0], [-428.0, 422.0], [0.0, 600.0]] {
            world.gravity = gravity;
            for _ in 0..90 {
                world.step();
                water.step(&mut world);
                assert_eq!(water.count, 100);
                // Falling through the whole box makes 5 pixels in half a step.
                fast += (0..100).map(|i| sub(water.at[i], water.last[i])).filter(|way| dot(*way, *way) > 49.0).count();
            }
        }
        assert!(fast < 10, "{fast} of 36000 drops are too fast");
    }
}
