//! 3D: meshes, poses and a camera. The host takes a flat list of meshes, each
//! with one matrix; parents, joints and cameras are poses multiplied here.
//!
//! The world is right-handed with y up, and triangles run counter-clockwise
//! seen from the front. Angles are 1/65536 turns, as in `graphics`.
use crate::{checked, graphics::sin, graphics::{Rect, TextureId}, Result};

#[link(wasm_import_module = "kern")]
extern "C" {
    fn mesh_create(vertices: *const Vertex, count: u32, indices: *const u16, index_count: u32) -> i32;
    fn mesh_destroy(mesh: i32) -> i32;
}

/// Positions are whole numbers: model in small units and scale the pose down.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Vertex {
    pub position: [i16; 3],
    /// RGB565.
    pub color: u16,
    /// 4096 is the whole texture.
    pub uv: [i16; 2],
    /// Length 127. Zero is not lit.
    pub normal: [i8; 3],
    pub reserved: i8,
}
/// 0xRRGGBB to a vertex color.
pub const fn rgb565(c: u32) -> u16 {
    ((c >> 8 & 0xf800) | (c >> 5 & 0x7e0) | (c >> 3 & 31)) as u16
}

/// Names a mesh in draws. It does not keep the mesh alive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeshId(pub(crate) i32);
/// The host keeps its own copy. Dropping the handle frees it.
#[derive(Debug, PartialEq, Eq)]
pub struct Mesh(MeshId);
impl Mesh {
    /// Three indices to a triangle, at most 16384 vertices.
    pub fn new(vertices: &[Vertex], indices: &[u16]) -> Result<Self> {
        let id = checked(unsafe {
            mesh_create(vertices.as_ptr(), vertices.len() as u32, indices.as_ptr(), indices.len() as u32)
        })?;
        Ok(Self(MeshId(id)))
    }
    pub fn id(&self) -> MeshId {
        self.0
    }
}
impl Drop for Mesh {
    fn drop(&mut self) {
        let _ = unsafe { mesh_destroy(self.0 .0) };
    }
}

fn wave(turns: i32) -> f32 {
    sin(turns) as f32 / 65536.0
}
/// 1/sqrt(x) for x > 0: core has no square root.
pub(crate) fn inverse_root(x: f32) -> f32 {
    let mut v = f32::from_bits(0x5f37_59df - (x.to_bits() >> 1));
    for _ in 0..3 {
        v *= 1.5 - 0.5 * x * v * v;
    }
    v
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
/// Length 1, or zero for a vector too short to have a direction.
pub fn unit(v: [f32; 3]) -> [f32; 3] {
    let square = dot(v, v);
    let k = if square > 1e-12 { inverse_root(square) } else { 0.0 };
    v.map(|x| x * k)
}

/// Where something is, how it is turned and how large: rows of a 3x4 matrix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose(pub [f32; 12]);
impl Pose {
    pub const IDENTITY: Self = Self([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    pub const fn at(x: f32, y: f32, z: f32) -> Self {
        Self([1.0, 0.0, 0.0, x, 0.0, 1.0, 0.0, y, 0.0, 0.0, 1.0, z])
    }
    pub const fn scale(k: f32) -> Self {
        Self([k, 0.0, 0.0, 0.0, 0.0, k, 0.0, 0.0, 0.0, 0.0, k, 0.0])
    }
    pub fn turn_x(turns: i32) -> Self {
        let (s, c) = (wave(turns), wave(turns.wrapping_add(16384)));
        Self([1.0, 0.0, 0.0, 0.0, 0.0, c, -s, 0.0, 0.0, s, c, 0.0])
    }
    pub fn turn_y(turns: i32) -> Self {
        let (s, c) = (wave(turns), wave(turns.wrapping_add(16384)));
        Self([c, 0.0, s, 0.0, 0.0, 1.0, 0.0, 0.0, -s, 0.0, c, 0.0])
    }
    pub fn turn_z(turns: i32) -> Self {
        let (s, c) = (wave(turns), wave(turns.wrapping_add(16384)));
        Self([c, -s, 0.0, 0.0, s, c, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0])
    }
    /// Apply `inner` first, then `self`: `parent.then(&child)`.
    pub fn then(&self, inner: &Self) -> Self {
        let (a, b) = (&self.0, &inner.0);
        let mut out = [0.0; 12];
        for (i, v) in out.iter_mut().enumerate() {
            let (row, k) = (i / 4 * 4, i % 4);
            *v = a[row] * b[k] + a[row + 1] * b[4 + k] + a[row + 2] * b[8 + k];
            if k == 3 {
                *v += a[row + 3];
            }
        }
        Self(out)
    }
    pub fn apply(&self, p: [f32; 3]) -> [f32; 3] {
        let row = |i: usize| dot([self.0[i], self.0[i + 1], self.0[i + 2]], p) + self.0[i + 3];
        [row(0), row(4), row(8)]
    }
    /// Directions ignore the position.
    pub fn direction(&self, v: [f32; 3]) -> [f32; 3] {
        let row = |i: usize| dot([self.0[i], self.0[i + 1], self.0[i + 2]], v);
        [row(0), row(4), row(8)]
    }
    /// From the world to a camera at `eye`: x right, y up, z ahead. Put it in
    /// front of every pose: `camera.then(&pose)`.
    pub fn look_at(eye: [f32; 3], target: [f32; 3], up: [f32; 3]) -> Self {
        let z = unit([target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]]);
        let x = unit(cross(z, up));
        let y = cross(x, z);
        Self([
            x[0], x[1], x[2], -dot(x, eye), y[0], y[1], y[2], -dot(y, eye), z[0], z[1], z[2], -dot(z, eye),
        ])
    }
}

/// Colors fade into this one with the distance ahead of the camera: not at all
/// up to `start`, completely from `end` on. 0 <= start < end <= 1e6.
///
/// Between vertices the change is straight, so split triangles much longer than
/// the fog is deep. Meshes behind the end are drawn in the color of the fog.
/// Where the background has that color too, they can be left out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    pub color: u32,
    pub start: f32,
    pub end: f32,
}

/// Everything about a 3D picture except its meshes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scene {
    /// Pixels to render, scaled to the size on screen. Half of it costs a quarter.
    pub size: (u16, u16),
    /// Distance in those pixels at which one unit is one pixel. `focal(size)`
    /// suits most scenes.
    pub focal: f32,
    /// How much taller than wide those pixels are drawn: 1 unless `fit` had to
    /// round the size.
    pub tall: f32,
    /// Nothing closer is drawn.
    pub near: f32,
    /// Towards the light, in camera space, length 1. See `Pose::direction`.
    pub light: [f32; 3],
    /// Brightness of what faces away from it, 0..1.
    pub ambient: f32,
    /// Background from top to bottom. `None` shows what was painted below.
    pub sky: Option<(u32, u32)>,
    pub fog: Option<Fog>,
    /// Enlarge by blending neighbours, not in blocks. The outermost pixels fade,
    /// so draw a little beyond the view, as `fit` does.
    pub smooth: bool,
}
impl Scene {
    pub fn new(w: u16, h: u16) -> Self {
        Self {
            size: (w, h),
            focal: w.max(h) as f32,
            tall: 1.0,
            near: 0.1,
            light: [-0.48, 0.64, -0.6],
            ambient: 0.35,
            sky: Some((0, 0)),
            fog: None,
            smooth: false,
        }
    }
    /// A picture for all of a view of `w` x `h`, with `scale` pixels to one of the
    /// view (0.1 to 2), and the box to draw it in. `focal` is in pixels of the
    /// view, so the same things are seen at any scale. The box reaches beyond the
    /// view where the edge of an enlarged picture would fade.
    pub fn fit(w: u16, h: u16, scale: f32, focal: f32) -> (Self, Rect) {
        let scale = scale.clamp(0.1, 2.0);
        let same = scale > 0.995 && scale < 1.005;
        let beyond = if same { 0 } else { (1.0 / scale + 0.999) as u16 };
        let (wide, high) = (w + 2 * beyond, h + 2 * beyond);
        let pixels = |side: u16| if same { side } else { (side as f32 * scale + 0.5) as u16 }.clamp(1, 1024);
        let size = (pixels(wide), pixels(high));
        let (kx, ky) = (size.0 as f32 / wide as f32, size.1 as f32 / high as f32);
        let scene = Self { focal: focal * kx, tall: ky / kx, smooth: !same, ..Self::new(size.0, size.1) };
        (scene, Rect::new(-(beyond as i16), -(beyond as i16), wide, high))
    }
    /// Where a camera-space point lands in a box of `dst` size, in 16.16 pixels
    /// from its corner, for `Frame::quad`. `None` behind the near plane.
    pub fn project(&self, p: [f32; 3], w: u16, h: u16) -> Option<[i32; 2]> {
        if p[2] < self.near {
            return None;
        }
        let (kx, ky) = (w as f32 / self.size.0 as f32, h as f32 / self.size.1 as f32);
        let x = w as f32 * 0.5 + p[0] / p[2] * self.focal * kx;
        let y = h as f32 * 0.5 - p[1] / p[2] * self.focal * self.tall * ky;
        // The host takes no coordinate beyond 16383 pixels.
        (x.abs() < 16000.0 && y.abs() < 16000.0).then(|| [(x * 65536.0) as i32, (y * 65536.0) as i32])
    }
}

/// One mesh in a scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Draw {
    pub mesh: MeshId,
    /// RGB565 only.
    pub texture: Option<TextureId>,
    /// Multiplies the mesh's own colors.
    pub color: u32,
    /// Mesh to camera: `camera.then(&pose)`.
    pub pose: Pose,
    pub two_sided: bool,
}
impl Draw {
    pub fn new(mesh: MeshId, pose: Pose) -> Self {
        Self { mesh, texture: None, color: 0xffffff, pose, two_sided: false }
    }
}
