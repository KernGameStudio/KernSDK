//! How the physics page and the benchmark draw balls, planks and water.
#![allow(dead_code)]
use crate::ui::*;
use kern::{
    graphics::{Frame, Matrix, Rect, Style, Texture},
    physics::{split, Form, Material, Piece, Vec2, Water},
    Result,
};

pub const WATER: u32 = 0x5ab4e8;
pub const WOOD: Material = Material { friction: 0.4, bounce: 0.1, density: 0.5 };
pub const STONE: Material = Material { friction: 0.5, bounce: 0.1, density: 2.5 };
pub const RUBBER: Material = Material { friction: 0.6, bounce: 0.75, density: 0.4 };

/// Where the world lies on the glass, and how much it is enlarged.
#[derive(Clone, Copy)]
pub struct Place {
    pub left: f32,
    pub top: f32,
    pub k: f32,
}
impl Place {
    pub fn to(&self, p: Vec2) -> Vec2 {
        [self.left + p[0] * self.k, self.top + p[1] * self.k]
    }
    pub fn from(&self, x: i32, y: i32) -> Vec2 {
        [(x as f32 - self.left) / self.k, (y as f32 - self.top) / self.k]
    }
}

/// A soft-edged disc for the drops.
pub fn disc() -> Result<Texture> {
    let mut a = [0u8; 16 * 16];
    for (i, a) in a.iter_mut().enumerate() {
        let (x, y) = ((i % 16) as i32 * 2 - 15, (i / 16) as i32 * 2 - 15);
        *a = ((250 - x * x - y * y) * 255 / 60).clamp(0, 255) as u8;
    }
    Texture::a8(16, 16, &a)
}
pub fn drops<const N: usize, const P: usize, const G: usize>(
    c: &mut Frame, water: &Water<N, P, G>, dot: &Texture, place: &Place,
) -> Result<()> {
    let side = ((water.spacing() * place.k * 1.9) as i32).max(5);
    for p in water.drops() {
        let [x, y] = place.to(*p).map(|v| (v + 0.5) as i32 - side / 2);
        let at = Rect::new(x as i16, y as i16, side as u16, side as u16);
        c.image_with(dot.id(), Rect::new(0, 0, 16, 16), at, WATER, &Style::default())?;
    }
    Ok(())
}
/// A ball has a dot that shows how it rolls, wood a lighter middle.
pub fn piece(c: &mut Frame, piece: &Piece, place: &Place, color: u32) -> Result<()> {
    let k = place.k;
    let [x, y] = place.to(piece.at);
    match piece.form {
        Form::Ball { radius } => {
            let mut round = |x: f32, y: f32, r: f32, color: u32| {
                let (x, y, r) = ((x + 0.5) as i32, (y + 0.5) as i32, (r + 0.5) as i32);
                c.round(Rect::new((x - r) as i16, (y - r) as i16, 2 * r as u16, 2 * r as u16), color, r as u16)
            };
            round(x, y, radius * k, color)?;
            let out = radius * 0.5 * k;
            round(x + piece.facing[0] * out, y + piece.facing[1] * out, radius * 0.22 * k, BACK)
        }
        Form::Block { half } => {
            let mut plank = |half: Vec2, color: u32| {
                let along = [piece.facing[0] * half[0] * k, piece.facing[1] * half[0] * k];
                bar(c, [x - along[0], y - along[1]], [x + along[0], y + along[1]], half[1] * 2.0 * k, color)
            };
            plank(half, color)?;
            if piece.material != WOOD || half[1] < 8.0 {
                return Ok(());
            }
            plank([half[0] - 3.0, half[1] - 3.0], 0xd2a56f)
        }
    }
}
/// A bar of this thickness from `p` to `q`, turned as they lie.
pub fn bar(c: &mut Frame, p: Vec2, q: Vec2, thick: f32, color: u32) -> Result<()> {
    let (dir, length) = split([q[0] - p[0], q[1] - p[1]]);
    let fixed = |v: f32| (v * 65536.0) as i32;
    let turn = c.transform(&Matrix {
        a: fixed(dir[0]),
        b: fixed(dir[1]),
        c: fixed(-dir[1]),
        d: fixed(dir[0]),
        tx: fixed(p[0] + dir[1] * thick / 2.0),
        ty: fixed(p[1] - dir[0] * thick / 2.0),
    })?;
    let (w, h) = ((length + 0.5) as u16, (thick + 0.5) as u16);
    c.fill_with(Rect::new(0, 0, w, h), color, (h / 2).min(4), &Style { transform: Some(turn), ..Style::default() })
}
