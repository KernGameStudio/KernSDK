//! The meshes that the 3D page and the benchmark share.
#![allow(dead_code)]
use crate::ui::{GOLD, PAPER};
use kern::{
    space::{rgb565, Mesh, Pose, Vertex},
    Result,
};

pub const TURN: i32 = 65536;
const AROUND: usize = 24;
const ACROSS: usize = 12;
pub const RING_FACES: usize = AROUND * ACROSS * 2;
/// Model units in one world unit.
pub const UNIT: f32 = 1000.0;

pub struct Scratch {
    vertices: [Vertex; AROUND * ACROSS],
    indices: [u16; RING_FACES * 3],
}
impl Scratch {
    pub const fn new() -> Self {
        const NONE: Vertex = Vertex { position: [0; 3], color: 0, uv: [0; 2], normal: [0; 3], reserved: 0 };
        Self { vertices: [NONE; AROUND * ACROSS], indices: [0; RING_FACES * 3] }
    }
}

pub fn ring(s: &mut Scratch) -> Result<Mesh> {
    for i in 0..AROUND {
        let turn = Pose::turn_y(i as i32 * TURN / AROUND as i32);
        for j in 0..ACROSS {
            let normal = Pose::turn_z(j as i32 * TURN / ACROSS as i32).apply([1.0, 0.0, 0.0]);
            let point = turn.apply([1050.0 + normal[0] * 400.0, normal[1] * 400.0, 0.0]);
            let normal = turn.apply(normal);
            s.vertices[i * ACROSS + j] = Vertex {
                position: point.map(|v| v as i16),
                color: rgb565(if i % 4 < 2 { GOLD } else { PAPER }),
                normal: normal.map(|v| (v * 127.0) as i8),
                ..Vertex::default()
            };
            let at = |i: usize, j: usize| (i % AROUND * ACROSS + j % ACROSS) as u16;
            let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
            let k = (i * ACROSS + j) * 6;
            s.indices[k..k + 6].copy_from_slice(&[a, b, c, a, c, d]);
        }
    }
    Mesh::new(&s.vertices, &s.indices)
}
/// Six faces with their own corners, so that every edge is sharp. A texture
/// covers each face once.
pub fn cube() -> Result<Mesh> {
    let mut vertices = [Vertex { color: 0xffff, ..Vertex::default() }; 24];
    let mut indices = [0; 36];
    for face in 0..6 {
        let (axis, sign) = (face / 2, if face % 2 == 0 { 1i16 } else { -1 });
        for (corner, out) in vertices[face * 4..face * 4 + 4].iter_mut().enumerate() {
            // Mirrored on the far side, so both run counter-clockwise from outside.
            out.position[axis] = sign * 260;
            out.position[(axis + 1) % 3] = [-260, 260, 260, -260][corner] * sign;
            out.position[(axis + 2) % 3] = [-260, -260, 260, 260][corner];
            out.normal[axis] = sign as i8 * 127;
            out.uv = [[0, 0], [4096, 0], [4096, 4096], [0, 4096]][corner];
        }
        let f = face as u16 * 4;
        indices[face * 6..face * 6 + 6].copy_from_slice(&[f, f + 1, f + 2, f, f + 2, f + 3]);
    }
    Mesh::new(&vertices, &indices)
}
