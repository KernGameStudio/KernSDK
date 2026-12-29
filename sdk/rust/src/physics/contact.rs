//! Where shapes touch, and what keeps them apart.
use super::*;

/// Shapes this close already count: they then meet softly.
const NEAR: f32 = 1.0;

#[derive(Clone, Copy)]
pub(super) struct Contact {
    /// Shapes and corner, to find it again in the next step.
    key: u32,
    pub(super) bodies: [u16; 2],
    pub(super) at: Vec2,
    /// From the first body to the second.
    normal: Vec2,
    arms: [Vec2; 2],
    pub(super) push: f32,
    grip: f32,
    mass: f32,
    side: f32,
    aim: f32,
    friction: f32,
}
impl Contact {
    pub(super) const NONE: Self = Self {
        key: 0,
        bodies: [0; 2],
        at: [0.0; 2],
        normal: [0.0; 2],
        arms: [[0.0; 2]; 2],
        push: 0.0,
        grip: 0.0,
        mass: 0.0,
        side: 0.0,
        aim: 0.0,
        friction: 0.0,
    };
    /// What it held a moment ago, it most likely holds again.
    pub(super) fn hold(&self, a: &mut Body, b: &mut Body) {
        let n = self.normal;
        let by = add(mul(n, self.push), mul([-n[1], n[0]], self.grip));
        a.hit(self.arms[0], mul(by, -1.0));
        b.hit(self.arms[1], by);
    }
    pub(super) fn solve(&mut self, a: &mut Body, b: &mut Body) {
        let n = self.normal;
        let t = [-n[1], n[0]];
        let speed = sub(b.moving(self.arms[1]), a.moving(self.arms[0]));
        let push = (self.push + (self.aim - dot(speed, n)) * self.mass).max(0.0);
        let by = mul(n, push - self.push);
        self.push = push;
        a.hit(self.arms[0], mul(by, -1.0));
        b.hit(self.arms[1], by);
        let speed = sub(b.moving(self.arms[1]), a.moving(self.arms[0]));
        let most = self.friction * self.push;
        let grip = (self.grip - dot(speed, t) * self.side).clamp(-most, most);
        let by = mul(t, grip - self.grip);
        self.grip = grip;
        a.hit(self.arms[0], mul(by, -1.0));
        b.hit(self.arms[1], by);
    }
}

/// Up to two points: where, how deep, and which corner.
type Points = ([(Vec2, f32, u32); 2], usize);

fn balls(a: Vec2, ra: f32, b: Vec2, rb: f32) -> (Vec2, Points) {
    let (n, far) = split(sub(b, a));
    let depth = ra + rb - far;
    (n, ([(add(a, mul(n, ra - depth / 2.0)), depth, 0); 2], (depth > -NEAR) as usize))
}
/// Normal from the block to the ball.
fn block_ball(at: Vec2, facing: Vec2, half: Vec2, ball: Vec2, radius: f32) -> (Vec2, Points) {
    let p = unturn(facing, sub(ball, at));
    let on = [p[0].clamp(-half[0], half[0]), p[1].clamp(-half[1], half[1])];
    let (n, far) = if on == p {
        // The middle is inside: out by the nearest face.
        let gap = [half[0] - p[0].abs(), half[1] - p[1].abs()];
        let k = (gap[1] < gap[0]) as usize;
        let mut n = [0.0; 2];
        n[k] = if p[k] < 0.0 { -1.0 } else { 1.0 };
        (n, -gap[k])
    } else {
        split(sub(p, on))
    };
    let depth = radius - far;
    let n = turn(facing, n);
    let point = sub(ball, mul(n, radius - depth / 2.0));
    (n, ([(point, depth, 0); 2], (depth > -NEAR) as usize))
}
fn blocks(a: Vec2, fa: Vec2, ha: Vec2, b: Vec2, fb: Vec2, hb: Vec2) -> (Vec2, Points) {
    const NONE: (Vec2, Points) = ([0.0; 2], ([([0.0; 2], 0.0, 0); 2], 0));
    let way = sub(b, a);
    // The axis along which they overlap least. An axis has to be clearly better
    // to replace an earlier one, so resting blocks do not change their minds.
    let (mut best, mut most) = (0, f32::MIN);
    for axis in 0..4 {
        let (own, own_half, other, other_half) = if axis < 2 { (fa, ha, fb, hb) } else { (fb, hb, fa, ha) };
        let n = if axis % 2 == 0 { own } else { [-own[1], own[0]] };
        let reach = other_half[0] * dot(n, other).abs() + other_half[1] * cross(n, other).abs();
        let gap = dot(way, n).abs() - own_half[axis % 2] - reach;
        if gap > NEAR {
            return NONE;
        }
        if gap > most + if axis == 0 { 0.0 } else { 0.05 + 0.02 * most.abs() } {
            (best, most) = (axis, gap);
        }
    }
    // The face on one block, and the edge of the other that meets it.
    let swapped = best >= 2;
    let (at, own, half, other_at, other, other_half) =
        if swapped { (b, fb, hb, a, fa, ha) } else { (a, fa, ha, b, fb, hb) };
    let k = best % 2;
    let mut n = if k == 0 { own } else { [-own[1], own[0]] };
    if dot(sub(other_at, at), n) < 0.0 {
        n = mul(n, -1.0);
    }
    let local = unturn(other, n);
    let edge = (local[1].abs() > local[0].abs()) as usize;
    let (mut p, mut q) = (other_half, other_half);
    let sign = if local[edge] > 0.0 { -1.0 } else { 1.0 };
    p[edge] *= sign;
    q[edge] *= sign;
    q[1 - edge] = -q[1 - edge];
    let mut ends = [p, q].map(|v| add(other_at, turn(other, v)));
    // Cut off what lies beside the face.
    let side = [-n[1], n[0]];
    let limit = half[1 - k];
    for sign in [1.0, -1.0] {
        let over = ends.map(|p| dot(sub(p, at), side) * sign - limit);
        if over[0] > 0.0 && over[1] > 0.0 {
            return NONE;
        }
        for i in 0..2 {
            if over[i] > 0.0 {
                let cut = over[i] / (over[i] - over[1 - i]);
                ends[i] = add(ends[i], mul(sub(ends[1 - i], ends[i]), cut));
            }
        }
    }
    let mut out = NONE.1;
    for (i, p) in ends.into_iter().enumerate() {
        let depth = half[k] - dot(sub(p, at), n);
        if depth > -NEAR {
            let key = i as u32 | (swapped as u32) << 1 | (edge as u32) << 2 | ((sign > 0.0) as u32) << 3;
            out.0[out.1] = (add(p, mul(n, depth / 2.0)), depth, key);
            out.1 += 1;
        }
    }
    (if swapped { mul(n, -1.0) } else { n }, out)
}

/// Half the size of the upright box around a piece.
pub(super) fn reach(form: Form, facing: Vec2) -> Vec2 {
    match form {
        Form::Ball { radius } => [radius; 2],
        Form::Block { half } => {
            let [c, s] = [facing[0].abs(), facing[1].abs()];
            [c * half[0] + s * half[1], s * half[0] + c * half[1]]
        }
    }
}

impl<const B: usize, const S: usize, const C: usize> World<B, S, C> {
    /// The first shape from `from` on whose box touches that of shape `i`.
    #[inline(never)]
    fn close(&self, i: usize, from: usize) -> usize {
        let (at, half) = self.boxes[i];
        let half = add(half, [NEAR; 2]);
        for (j, (other, size)) in self.boxes[..self.used].iter().enumerate().skip(from) {
            let way = sub(*other, at);
            if way[0].abs() <= half[0] + size[0] && way[1].abs() <= half[1] + size[1] {
                return j;
            }
        }
        self.used
    }
    /// Finds every touching point, with what it held before.
    pub(super) fn meet(&mut self, dt: f32) {
        let known = self.touching;
        for (h, c) in self.held.iter_mut().zip(&self.contacts[..known]) {
            *h = (c.key, c.push, c.grip);
        }
        self.touching = 0;
        for i in 0..self.used {
            let p = self.piece(&self.shapes[i]);
            self.boxes[i] = (p.at, reach(p.form, p.facing));
        }
        // Points come in the order of their keys, now as before.
        let mut seen = 0;
        for i in 0..self.used {
            let p = self.piece(&self.shapes[i]);
            let mut j = i;
            loop {
                j = self.close(i, j + 1);
                if j == self.used {
                    break;
                }
                let (ia, ib) = (self.shapes[i].body as usize, self.shapes[j].body as usize);
                if ia == ib || self.bodies[ia].light + self.bodies[ib].light == 0.0 {
                    continue;
                }
                let q = self.piece(&self.shapes[j]);
                if self.joints.iter().any(|j| {
                    j.live && j.link == Link::Hinge && (j.bodies == [ia as u16, ib as u16] || j.bodies == [ib as u16, ia as u16])
                }) {
                    continue;
                }
                let (n, (points, count)) = match (p.form, q.form) {
                    (Form::Ball { radius: a }, Form::Ball { radius: b }) => balls(p.at, a, q.at, b),
                    (Form::Block { half }, Form::Ball { radius }) => block_ball(p.at, p.facing, half, q.at, radius),
                    (Form::Ball { radius }, Form::Block { half }) => {
                        let (n, points) = block_ball(q.at, q.facing, half, p.at, radius);
                        (mul(n, -1.0), points)
                    }
                    (Form::Block { half: a }, Form::Block { half: b }) => blocks(p.at, p.facing, a, q.at, q.facing, b),
                };
                let rough = p.material.friction * q.material.friction;
                let friction = if rough > 0.0 { rough * inverse_root(rough) } else { 0.0 };
                let bounce = p.material.bounce.max(q.material.bounce);
                for &(at, depth, corner) in &points[..count] {
                    if self.touching == C {
                        return;
                    }
                    let key = (i as u32) << 18 | (j as u32) << 4 | corner;
                    let (a, b) = pair(&mut self.bodies, ia, ib);
                    let arms = [sub(at, a.at), sub(at, b.at)];
                    let t = [-n[1], n[0]];
                    let coming = dot(sub(b.moving(arms[1]), a.moving(arms[0])), n);
                    let mut aim = if depth < 0.0 { depth / dt } else { ((depth - SLOP).max(0.0) * 0.2 / dt).min(120.0) };
                    // Slower than this it lies still rather than trembles.
                    if coming < -40.0 && depth > coming * dt {
                        aim = aim.max(-bounce * coming);
                    }
                    while seen < known && self.held[seen].0 >> 4 < key >> 4 {
                        seen += 1;
                    }
                    // Up to two points of these two shapes.
                    let old = self.held[..known].iter().skip(seen).take(2).find(|h| h.0 == key);
                    let (_, push, grip) = old.copied().unwrap_or_default();
                    self.contacts[self.touching] = Contact {
                        key,
                        bodies: [ia as u16, ib as u16],
                        at,
                        normal: n,
                        arms,
                        push,
                        grip,
                        mass: resistance(a, b, arms, n),
                        side: resistance(a, b, arms, t),
                        aim,
                        friction,
                    };
                    self.touching += 1;
                }
            }
        }
    }
}
