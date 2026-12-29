//! One frame is one buffer of records. Later records paint over earlier ones.
//! Layers and transforms are named by id, so nothing is opened or closed.
use crate::{
    checked,
    space::{Draw, Fog, Scene},
    Result, View,
};

#[link(wasm_import_module = "kern")]
extern "C" {
    fn submit(view: i32, commands: *const u32, bytes: u32) -> i32;
    fn texture_create(format: i32, w: u32, h: u32, data: *const u8, bytes: u32) -> i32;
    fn texture_update(
        texture: i32,
        x: i32,
        y: i32,
        w: u32,
        h: u32,
        data: *const u8,
        bytes: u32,
    ) -> i32;
    fn texture_destroy(texture: i32) -> i32;
    #[link_name = "sync"]
    fn host_sync() -> i32;
    #[link_name = "text_width"]
    fn host_text_width(size: u32, text: *const u8, bytes: u32) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i16,
    pub y: i16,
    pub w: u16,
    pub h: u16,
}
impl Rect {
    pub const fn new(x: i16, y: i16, w: u16, h: u16) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        let (x, y) = (x - self.x as i32, y - self.y as i32);
        x >= 0 && y >= 0 && x < self.w as i32 && y < self.h as i32
    }
    fn words(self) -> [u32; 2] {
        [
            half(self.x as u16, self.y as u16),
            half(self.w, self.h),
        ]
    }
}
fn half(lo: u16, hi: u16) -> u32 {
    lo as u32 | (hi as u32) << 16
}

/// 16.16 fixed point. x' = a*x + c*y + tx, y' = b*x + d*y + ty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Matrix {
    pub a: i32,
    pub b: i32,
    pub c: i32,
    pub d: i32,
    pub tx: i32,
    pub ty: i32,
}
/// 1.0 in 16.16 fixed point.
pub const ONE: i32 = 1 << 16;
fn narrow(v: i64) -> i32 {
    v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}
impl Matrix {
    pub const IDENTITY: Self = Self {
        a: ONE,
        b: 0,
        c: 0,
        d: ONE,
        tx: 0,
        ty: 0,
    };
    /// Whole pixels.
    pub fn translate(x: i32, y: i32) -> Self {
        Self {
            tx: narrow((x as i64) << 16),
            ty: narrow((y as i64) << 16),
            ..Self::IDENTITY
        }
    }
    /// Scale first, then rotate clockwise by 1/65536 turns.
    pub fn scale_rotate(sx: i32, sy: i32, turns: i32) -> Self {
        let (sin, cos) = (sin(turns), sin(turns.wrapping_add(16384)));
        let m = |p: i32, q: i32| narrow((p as i64 * q as i64) >> 16);
        Self {
            a: m(cos, sx),
            b: m(sin, sx),
            c: -m(sin, sy),
            d: m(cos, sy),
            tx: 0,
            ty: 0,
        }
    }
    /// Apply `inner` first, then `self`.
    pub fn then(&self, inner: &Self) -> Self {
        let dot = |p: i32, u: i32, q: i32, v: i32, t: i32| {
            narrow(((p as i64 * u as i64 + q as i64 * v as i64) >> 16) + t as i64)
        };
        Self {
            a: dot(self.a, inner.a, self.c, inner.b, 0),
            b: dot(self.b, inner.a, self.d, inner.b, 0),
            c: dot(self.a, inner.c, self.c, inner.d, 0),
            d: dot(self.b, inner.c, self.d, inner.d, 0),
            tx: dot(self.a, inner.tx, self.c, inner.ty, self.tx),
            ty: dot(self.b, inner.tx, self.d, inner.ty, self.ty),
        }
    }
}
/// Whole degrees as 1/65536 turns.
pub const fn degrees(v: i32) -> i32 {
    ((v as i64 * 65536) / 360) as i32
}
/// Sine in 16.16 of an angle in 1/65536 turns. Error stays below 0.00015.
/// Integer only: guests need no floating point for this.
pub(crate) fn sin(turns: i32) -> i32 {
    let t = turns & 0xffff;
    let (t, negative) = if t >= 0x8000 { (t - 0x8000, true) } else { (t, false) };
    // z is 0..1 over a quarter turn, in 16.16.
    let z = (if t > 0x4000 { 0x8000 - t } else { t } as i64) << 2;
    let zz = z * z >> 16;
    // Odd fifth-order fit with exact ends.
    let v = z * (102906 - (zz * (42050 - (zz * 4680 >> 16)) >> 16)) >> 16;
    let v = (v as i32).min(ONE);
    if negative {
        -v
    } else {
        v
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layer(u16);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transform(u16);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// Optional attributes of a draw. `Style::default()` is opaque and unclipped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub alpha: u8,
    /// View pixels, after the transform. Zero size means the whole view.
    pub clip: Rect,
    pub layer: Option<Layer>,
    pub transform: Option<Transform>,
    /// Debug node id, 0 for none.
    pub node: u32,
}
impl Default for Style {
    fn default() -> Self {
        Self {
            alpha: 255,
            clip: Rect::default(),
            layer: None,
            transform: None,
            node: 0,
        }
    }
}

/// Text attributes. Size is in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Font {
    pub size: u16,
    pub color: u32,
    pub align: Align,
}

/// A place in a frame, to go back to with `Frame::resume`.
#[derive(Clone, Copy, Debug)]
pub struct Mark {
    len: usize,
    layers: u16,
    transforms: u16,
    side: Option<i32>,
}

/// Command builder over caller-owned words, normally a static: the guest stack
/// is only 8 KiB. A full buffer fails the draw and also the later submit, so a
/// frame is never shown with something silently missing.
pub struct Frame<'a> {
    words: &'a mut [u32],
    len: usize,
    layers: u16,
    transforms: u16,
    full: bool,
    /// Width of the picture while it is drawn on its side.
    side: Option<i32>,
    /// How far everything is moved, and how much of it shows.
    moved: (i32, i32),
    shown: u8,
    /// The last scene record and where it ends, while meshes may follow.
    scene: usize,
    scene_end: usize,
    /// The camera of that scene lies on its side.
    rolled: bool,
}
impl<'a> Frame<'a> {
    /// Colors are 0xRRGGBB everywhere.
    pub fn new(words: &'a mut [u32], background: u32) -> Self {
        let mut frame = Self {
            words,
            len: 0,
            layers: 0,
            transforms: 0,
            full: false,
            side: None,
            moved: (0, 0),
            shown: 255,
            scene: 0,
            scene_end: 0,
            rolled: false,
        };
        frame.begin(background);
        frame
    }
    /// Discard everything and start again.
    pub fn begin(&mut self, background: u32) {
        self.len = 0;
        self.layers = 0;
        self.transforms = 0;
        self.full = false;
        self.side = None;
        self.group(0, 0, 255);
        self.scene_end = 0;
        let _ = self.record(1, &[background]);
    }
    /// For a view held on its side, its left edge up: until the next `begin`
    /// everything is drawn on a picture as wide as the view is high, `width`,
    /// and the other way round. Call it straight after `begin`. Touches still
    /// come in view pixels; `turned` converts them. 3D costs the same as
    /// upright, except with a sky.
    pub fn sideways(&mut self, width: u16) -> Result<()> {
        self.transform(&Matrix { a: 0, b: -ONE, c: ONE, d: 0, tx: 0, ty: (width as i32) << 16 })?;
        self.side = Some(width as i32);
        Ok(())
    }
    /// Everything drawn so far, for `resume`.
    pub fn mark(&self) -> Mark {
        Mark { len: self.len, layers: self.layers, transforms: self.transforms, side: self.side }
    }
    /// Shows again what an earlier frame in the same words had drawn up to
    /// `mark`, instead of drawing it anew; the words must not have been used for
    /// anything else since. A 3D scene that stays exactly the same is not
    /// rendered again either. So a costly picture can stand still while
    /// something moves over it.
    pub fn resume(&mut self, mark: &Mark) {
        if mark.len > self.words.len() {
            self.full = true;
            return;
        }
        (self.len, self.layers, self.transforms, self.side) = (mark.len, mark.layers, mark.transforms, mark.side);
        self.scene_end = 0;
        self.group(0, 0, 255);
    }
    /// Until the next call everything is drawn this far to the right and down,
    /// and with this much of its alpha, transforms declared from now on
    /// included. Clips stay where they are. `group(0, 0, 255)` ends it. See
    /// `motion::enter`.
    pub fn group(&mut self, x: i32, y: i32, alpha: u8) {
        (self.moved, self.shown) = ((x, y), alpha);
    }
    /// Where the group puts something that has no transform of its own.
    fn grouped(&self, r: Rect, s: &Style) -> Rect {
        if s.transform.is_some() {
            return r;
        }
        let add = |a: i16, b: i32| (a as i32 + b).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        Rect { x: add(r.x, self.moved.0), y: add(r.y, self.moved.1), ..r }
    }
    /// Where a rectangle of the picture lies on the view.
    fn placed(&self, r: Rect) -> Rect {
        let Some(width) = self.side else { return r };
        let y = width - r.x as i32 - r.w as i32;
        Rect::new(r.y, y.clamp(i16::MIN as i32, i16::MAX as i32) as i16, r.h, r.w)
    }
    /// The same style for what has to be turned pixel by pixel.
    fn upright(&self, s: &Style) -> Style {
        // `sideways` declared the first transform.
        Style { transform: s.transform.or(self.side.map(|_| Transform(1))), ..*s }
    }
    /// What of the buffer no command has taken yet, to work in until the next one.
    pub fn spare(&mut self) -> &mut [u32] {
        &mut self.words[self.len..]
    }
    /// Bytes used so far, to size the buffer.
    pub fn bytes(&self) -> usize {
        self.len * 4
    }
    fn reserve(&mut self, op: u16, words: usize) -> Result<&mut [u32]> {
        let end = self.len + words;
        if end > self.words.len() || words * 4 > u16::MAX as usize {
            self.full = true;
            return Err(-28);
        }
        let record = &mut self.words[self.len..end];
        record[0] = half(op, words as u16 * 4);
        self.len = end;
        Ok(record)
    }
    fn record(&mut self, op: u16, body: &[u32]) -> Result<()> {
        self.reserve(op, body.len() + 1)?[1..].copy_from_slice(body);
        Ok(())
    }
    fn draw(&mut self, op: u16, extra: usize, s: &Style, color: u32) -> Result<&mut [u32]> {
        let clip = if s.clip.w == 0 || s.clip.h == 0 { s.clip } else { self.placed(s.clip) };
        let shown = self.shown as u32;
        let r = self.reserve(op, 7 + extra)?;
        r[1] = half(s.layer.map_or(0, |v| v.0), s.transform.map_or(0, |v| v.0));
        r[2..4].copy_from_slice(&clip.words());
        r[4] = s.node;
        r[5] = color;
        r[6] = (s.alpha as u32 * shown + 127) / 255;
        Ok(&mut r[7..])
    }

    pub fn fill(&mut self, dst: Rect, color: u32) -> Result<()> {
        self.fill_with(dst, color, 0, &Style::default())
    }
    /// Antialiased corners. The host limits the radius to half the shorter side.
    pub fn round(&mut self, dst: Rect, color: u32, radius: u16) -> Result<()> {
        self.fill_with(dst, color, radius, &Style::default())
    }
    pub fn fill_with(&mut self, dst: Rect, color: u32, radius: u16, style: &Style) -> Result<()> {
        let dst = self.grouped(dst, style);
        let dst = if style.transform.is_none() { self.placed(dst) } else { dst };
        let r = self.draw(4, 3, style, color)?;
        r[..2].copy_from_slice(&dst.words());
        r[2] = radius.into();
        Ok(())
    }
    /// One source pixel per view pixel.
    pub fn sprite(&mut self, texture: TextureId, src: Rect, x: i16, y: i16) -> Result<()> {
        self.image(texture, src, Rect::new(x, y, src.w, src.h))
    }
    /// `src` is scaled to `dst`.
    pub fn image(&mut self, texture: TextureId, src: Rect, dst: Rect) -> Result<()> {
        self.image_with(texture, src, dst, 0xffffff, &Style::default())
    }
    /// The tint colors A8 textures and is ignored by the others.
    pub fn image_with(
        &mut self,
        texture: TextureId,
        src: Rect,
        dst: Rect,
        tint: u32,
        style: &Style,
    ) -> Result<()> {
        self.picture(texture, src, self.grouped(dst, style), tint, &self.upright(style))
    }
    /// For a texture that looks the same when turned, or whose pixels already lie
    /// `sideways`, its rows down the picture: on such a frame no pixel has to be
    /// turned, which is what a large picture costs most. Otherwise like
    /// `image_with`.
    pub fn image_lying(&mut self, texture: TextureId, src: Rect, dst: Rect, tint: u32, style: &Style) -> Result<()> {
        let dst = self.grouped(dst, style);
        let dst = if style.transform.is_none() { self.placed(dst) } else { dst };
        self.picture(texture, src, dst, tint, style)
    }
    fn picture(&mut self, texture: TextureId, src: Rect, dst: Rect, tint: u32, style: &Style) -> Result<()> {
        let r = self.draw(5, 5, style, tint)?;
        r[..2].copy_from_slice(&dst.words());
        r[2..4].copy_from_slice(&src.words());
        r[4] = texture.0 as u32;
        Ok(())
    }
    /// `src` in perspective: its top left, top right, bottom left and bottom
    /// right corners land on `corners`, in 16.16 pixels. The shape must be
    /// convex. Takes no transform.
    pub fn quad(&mut self, texture: TextureId, src: Rect, corners: [[i32; 2]; 4], style: &Style) -> Result<()> {
        let (side, moved) = (self.side, self.moved);
        let r = self.draw(7, 11, style, 0xffffff)?;
        r[..2].copy_from_slice(&src.words());
        r[2] = texture.0 as u32;
        for (i, [x, y]) in corners.into_iter().enumerate() {
            let [x, y] = [x.saturating_add(moved.0 << 16), y.saturating_add(moved.1 << 16)];
            let [x, y] = side.map_or([x, y], |width| [y, (width << 16).saturating_sub(x)]);
            r[3 + i] = x as u32;
            r[7 + i] = y as u32;
        }
        Ok(())
    }
    /// A 3D picture. Add its meshes with `mesh` right after this call.
    pub fn scene(&mut self, dst: Rect, scene: &Scene, style: &Style) -> Result<()> {
        let (top, bottom) = scene.sky.unwrap_or_default();
        // The camera is turned rather than the picture. A sky only goes from
        // top to bottom, so with one it has to be the picture.
        let roll = self.side.is_some() && style.transform.is_none() && scene.sky.is_none();
        let (mut scene, mut dst, mut style) = (*scene, self.grouped(dst, style), *style);
        if roll {
            dst = self.placed(dst);
            let [x, y, z] = scene.light;
            scene.light = [-y, x, z];
            (scene.focal, scene.tall) = (scene.focal * scene.tall, 1.0 / scene.tall);
            scene.size = (scene.size.1, scene.size.0);
        } else {
            style = self.upright(&style);
        }
        self.rolled = roll;
        let r = self.draw(8, 15, &style, bottom)?;
        r[..2].copy_from_slice(&dst.words());
        r[2] = half(scene.size.0, scene.size.1);
        r[3] = half(0, scene.sky.is_none() as u16 | (scene.fog.is_some() as u16) << 1 | (scene.smooth as u16) << 2);
        r[4] = top;
        r[5] = scene.focal.to_bits();
        r[6] = (scene.focal * scene.tall).to_bits();
        r[7] = scene.near.to_bits();
        for (out, v) in r[8..].iter_mut().zip(scene.light) {
            *out = v.to_bits();
        }
        r[11] = scene.ambient.to_bits();
        let fog = scene.fog.unwrap_or(Fog { color: 0, start: 0.0, end: 0.0 });
        r[12] = fog.color;
        r[13] = fog.start.to_bits();
        r[14] = fog.end.to_bits();
        self.scene = self.len - 22;
        self.scene_end = self.len;
        Ok(())
    }
    pub fn mesh(&mut self, draw: &Draw) -> Result<()> {
        // Only straight after its scene, whose record it becomes part of.
        if self.scene_end != self.len || self.len == 0 {
            self.full = true;
            return Err(-22);
        }
        let bytes = (self.len - self.scene + 16) * 4;
        if self.len + 16 > self.words.len() || bytes > u16::MAX as usize {
            self.full = true;
            return Err(-28);
        }
        let mut pose = draw.pose.0;
        if self.rolled {
            for k in 0..4 {
                (pose[k], pose[4 + k]) = (-pose[4 + k], pose[k]);
            }
        }
        let r = &mut self.words[self.len..self.len + 16];
        r[0] = draw.mesh.0 as u32;
        r[1] = draw.texture.map_or(0, |t| t.0 as u32);
        r[2] = draw.color;
        r[3] = draw.two_sided as u32;
        for (out, v) in r[4..].iter_mut().zip(pose) {
            *out = v.to_bits();
        }
        self.len += 16;
        self.scene_end = self.len;
        self.words[self.scene] = half(8, bytes as u16);
        self.words[self.scene + 10] += 1;
        Ok(())
    }
    /// One line, vertically centred in `dst`.
    pub fn text(&mut self, dst: Rect, text: &str, font: Font) -> Result<()> {
        self.text_with(dst, text, font, &Style::default())
    }
    pub fn text_with(&mut self, dst: Rect, text: &str, font: Font, style: &Style) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        let bytes = text.as_bytes();
        // The record length field limits a line to well under 64 KiB.
        if bytes.len() > 60000 {
            return Err(-22);
        }
        let dst = self.grouped(dst, style);
        let r = self.draw(6, 4 + bytes.len().div_ceil(4), &self.upright(style), font.color)?;
        r[..2].copy_from_slice(&dst.words());
        r[2] = half(font.size, bytes.len() as u16);
        r[3] = font.align as u32;
        for (out, chunk) in r[4..].iter_mut().zip(bytes.chunks(4)) {
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            *out = u32::from_le_bytes(word);
        }
        Ok(())
    }
    /// Declare an offscreen layer, composited here. Draws name it in `Style`.
    pub fn layer(
        &mut self,
        bounds: Rect,
        alpha: u8,
        parent: Option<Layer>,
        node: u32,
    ) -> Result<Layer> {
        let id = self.layers.checked_add(1).ok_or(-28)?;
        let [xy, wh] = self.placed(bounds).words();
        self.record(3, &[half(id, parent.map_or(0, |p| p.0)), xy, wh, alpha as u32, node])?;
        self.layers = id;
        Ok(Layer(id))
    }
    /// Declare a transform. Draws name it in `Style`.
    pub fn transform(&mut self, m: &Matrix) -> Result<Transform> {
        let id = self.transforms.checked_add(1).ok_or(-28)?;
        let m = Matrix::translate(self.moved.0, self.moved.1).then(m);
        let m = self.side.map_or(m, |width| {
            Matrix { a: 0, b: -ONE, c: ONE, d: 0, tx: 0, ty: width << 16 }.then(&m)
        });
        self.record(
            2,
            &[
                id as u32, m.a as u32, m.b as u32, m.c as u32, m.d as u32, m.tx as u32,
                m.ty as u32,
            ],
        )?;
        self.transforms = id;
        Ok(Transform(id))
    }
    /// Show the frame. On error the previous one stays visible.
    pub fn submit(&self, view: View) -> Result<()> {
        if self.full {
            return Err(-28);
        }
        checked(unsafe { submit(view.0, self.words.as_ptr(), self.len as u32 * 4) }).map(|_| ())
    }
}

/// A point of the view on a picture of `width` drawn `sideways`.
pub const fn turned(width: i32, x: i32, y: i32) -> (i32, i32) {
    (width - 1 - y, x)
}

/// Waits until everything submitted has been drawn. Frames are finished in the
/// background, so only a benchmark needs this.
pub fn sync() -> Result<()> {
    checked(unsafe { host_sync() }).map(|_| ())
}

/// Advance width of one line in pixels.
pub fn text_width(text: &str, size: u16) -> Result<i32> {
    checked(unsafe { host_text_width(size.into(), text.as_ptr(), text.len() as u32) })
}

/// Names a texture in draws. It does not keep the texture alive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureId(pub(crate) i32);

/// The host keeps its own copy of the pixels. Dropping the handle frees it.
#[derive(Debug, PartialEq, Eq)]
pub struct Texture {
    id: TextureId,
    format: Format,
    w: u16,
    h: u16,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
enum Format {
    Rgb565 = 1,
    Rgb565A8,
    Argb8888,
    A8,
    Index8,
}
fn bytes_of<T>(v: &[T]) -> (*const u8, usize) {
    (v.as_ptr().cast(), core::mem::size_of_val(v))
}
impl Texture {
    /// Tightly packed rows of RGB565.
    pub fn rgb565(w: u16, h: u16, pixels: &[u16]) -> Result<Self> {
        Self::create(Format::Rgb565, w, h, bytes_of(pixels))
    }
    /// All RGB565 rows, then one byte of alpha per pixel.
    pub fn rgb565_a8(w: u16, h: u16, planes: &[u8]) -> Result<Self> {
        Self::create(Format::Rgb565A8, w, h, bytes_of(planes))
    }
    /// 0xAARRGGBB, not premultiplied.
    pub fn argb8888(w: u16, h: u16, pixels: &[u32]) -> Result<Self> {
        Self::create(Format::Argb8888, w, h, bytes_of(pixels))
    }
    /// Coverage only. The color comes from each draw's tint.
    pub fn a8(w: u16, h: u16, coverage: &[u8]) -> Result<Self> {
        Self::create(Format::A8, w, h, bytes_of(coverage))
    }
    /// 256 little-endian ARGB8888 entries, then one index per pixel.
    pub fn index8(w: u16, h: u16, data: &[u8]) -> Result<Self> {
        Self::create(Format::Index8, w, h, bytes_of(data))
    }
    fn create(format: Format, w: u16, h: u16, data: (*const u8, usize)) -> Result<Self> {
        let area = w as usize * h as usize;
        let palette = if format == Format::Index8 { 1024 } else { 0 };
        if area == 0 || data.1 != area * format.bytes() + palette {
            return Err(-22);
        }
        let id = checked(unsafe {
            texture_create(format as i32, w.into(), h.into(), data.0, data.1 as u32)
        })?;
        if id == 0 {
            return Err(-71);
        }
        let id = TextureId(id);
        Ok(Self { id, format, w, h })
    }
    /// Replace a rectangle. `data` uses the texture's own layout, as when it was
    /// created: for index8 the palette comes first.
    pub fn update(&mut self, area: Rect, data: &[u8]) -> Result<()> {
        let palette = if self.format == Format::Index8 { 1024 } else { 0 };
        if area.x < 0
            || area.y < 0
            || area.x as u32 + area.w as u32 > self.w as u32
            || area.y as u32 + area.h as u32 > self.h as u32
            || data.len() != area.w as usize * area.h as usize * self.format.bytes() + palette
        {
            return Err(-22);
        }
        checked(unsafe {
            texture_update(
                self.id.0,
                area.x.into(),
                area.y.into(),
                area.w.into(),
                area.h.into(),
                data.as_ptr(),
                data.len() as u32,
            )
        })
        .map(|_| ())
    }
    pub fn id(&self) -> TextureId {
        self.id
    }
    pub fn size(&self) -> (u16, u16) {
        (self.w, self.h)
    }
}
impl Format {
    fn bytes(self) -> usize {
        match self {
            Self::Rgb565 => 2,
            Self::Rgb565A8 => 3,
            Self::Argb8888 => 4,
            Self::A8 | Self::Index8 => 1,
        }
    }
}
impl Drop for Texture {
    fn drop(&mut self) {
        let _ = unsafe { texture_destroy(self.id.0) };
    }
}
