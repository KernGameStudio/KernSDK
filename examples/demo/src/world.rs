//! 3D: a ring with four moons over a floor. The floor and the sky are pictures
//! in perspective, which the GPU draws at full size; the meshes are rendered on
//! top of them with a depth buffer, at half size or whole. Drag to look around,
//! tap to change the size,
//! swipe from the left edge to leave.
#![no_std]
mod shapes;
mod ui;
use kern::{
    bridge,
    graphics::{Align, Frame, Rect, Style, Texture},
    input::{self, Event, Phase},
    now_ms,
    space::{rgb565, unit, Draw, Mesh, Pose, Scene},
    Result, Screen, Single, View,
};
use shapes::{cube, ring, RING_FACES, TURN, UNIT};
use ui::*;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

const FACES: usize = RING_FACES + 4 * 12;
const FLOOR: f32 = -1.7;

struct World {
    view: View,
    screen: Screen,
    ring: Mesh,
    cube: Mesh,
    tile: Texture,
    sky: Texture,
    whole: bool,
    yaw: i32,
    pitch: i32,
    time: i32,
    finger: Option<(i32, i32)>,
    moved: i32,
    /// The finger came down on the button and is still there.
    leaving: bool,
    /// Frames since `since`, and what the last half second came to.
    frames: u32,
    since: u32,
    rate: u32,
    /// Milliseconds inside `frame`: summed, and per frame in tenths.
    busy: u32,
    cost: u32,
    opening: Opening,
}

struct Scratch {
    shapes: shapes::Scratch,
    pixels: [u16; 64 * 64],
}
static SCRATCH: Single<Scratch> = Single::new(Scratch { shapes: shapes::Scratch::new(), pixels: [0; 64 * 64] });

fn textures(s: &mut Scratch) -> Result<(Texture, Texture)> {
    for (i, p) in s.pixels.iter_mut().enumerate() {
        let (x, y) = (i % 64, i / 64);
        let line = x < 2 || y < 2;
        *p = rgb565(if line { GOLD } else if (x / 32 + y / 32) % 2 == 0 { 0x3a3a34 } else { CARD });
    }
    let tile = Texture::rgb565(64, 64, &s.pixels)?;
    for (i, p) in s.pixels[..16 * 64].iter_mut().enumerate() {
        let y = (i / 16) as u32;
        // From BACK at the top to a warm horizon.
        *p = rgb565((0x1e + y) << 16 | (0x1e + y * 7 / 8) << 8 | (0x20 + y / 3));
    }
    Ok((tile, Texture::rgb565(16, 64, &s.pixels[..16 * 64])?))
}

impl World {
    /// The way out, over the scene.
    fn leave(&self) -> Rect {
        Rect::new((self.screen.w / 2 - 48) as i16, if self.screen.is_pill() { 40 } else { 20 }, 96, 50)
    }
    fn touch(&mut self) -> Result<()> {
        let mut back = Ok(());
        let leave = self.leave();
        input::drain(|event| {
            let Event::Touch(t) = event else { return };
            match t.phase {
                Phase::Down => {
                    self.leaving = leave.contains(t.x, t.y);
                    if self.leaving {
                        return;
                    }
                    (self.finger, self.moved) = (Some((t.x, t.y)), 0);
                    // A swipe turns the view; only one from the left edge leaves.
                    back = bridge::allow_back(t.x < self.screen.w / 4);
                }
                Phase::Move if self.leaving => self.leaving = leave.contains(t.x, t.y),
                Phase::Up if self.leaving => {
                    self.leaving = false;
                    back = self.view.close();
                }
                Phase::Move => {
                    if let Some((x, y)) = self.finger.replace((t.x, t.y)) {
                        let (dx, dy) = (t.x - x, t.y - y);
                        self.moved += dx.abs() + dy.abs();
                        self.yaw = self.yaw.wrapping_sub(dx * 90);
                        self.pitch = (self.pitch + dy * 60).clamp(600, 12000);
                    }
                }
                Phase::Up => {
                    if self.finger.take().is_some() && self.moved < 12 {
                        self.whole = !self.whole;
                    }
                }
                Phase::Cancel => (self.finger, self.leaving) = (None, false),
            }
        })
        .and(back)
    }
    fn paint(&self, c: &mut Frame) -> Result<()> {
        let (w, h) = (self.screen.w as u16, self.screen.h as u16);
        let part = if self.whole { 1 } else { 2 };
        let turn = Pose::turn_y(self.yaw).then(&Pose::turn_x(-self.pitch));
        let eye = turn.apply([0.0, 0.0, 5.6]);
        let camera = Pose::look_at(eye, [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let scene = Scene {
            focal: (h / part) as f32 * 0.8,
            light: camera.direction(unit([0.5, 0.8, 0.35])),
            sky: None,
            ..Scene::new(w / part, h / part)
        };
        // The horizon is where a far point at eye level lands.
        let level = unit([-eye[0], 0.0, -eye[2]]).map(|v| v * 1000.0);
        let far = camera.apply([eye[0] + level[0], eye[1], eye[2] + level[2]]);
        let horizon = scene.project(far, w, h).map_or(0, |p| p[1] >> 16).clamp(0, h as i32);
        c.begin(0x34342f);
        if horizon > 0 {
            c.image(self.sky.id(), Rect::new(0, 0, 16, 64), Rect::new(0, 0, w, horizon as u16))?;
        }
        // Floor tiles that reach behind the viewer are left to the background.
        for i in 0..36 {
            let (x, z) = ((i % 6 - 3) as f32 * 2.5, (i / 6 - 3) as f32 * 2.5);
            let mut corners = [[0; 2]; 4];
            let seen = corners.iter_mut().enumerate().all(|(k, out)| {
                let p = camera.apply([x + (k % 2) as f32 * 2.5, FLOOR, z + (k / 2) as f32 * 2.5]);
                scene.project(p, w, h).map(|p| *out = p).is_some()
            });
            if seen {
                c.quad(self.tile.id(), Rect::new(0, 0, 64, 64), corners, &Style::default())?;
            }
        }
        c.scene(Rect::new(0, 0, w, h), &scene, &Style::default())?;
        let small = Pose::scale(1.0 / UNIT);
        let spin = Pose::turn_z(self.time * 3).then(&Pose::turn_x(TURN / 5));
        let parent = camera.then(&spin);
        c.mesh(&Draw::new(self.ring.id(), parent.then(&small)))?;
        for i in 0..4 {
            // Moons are children of the ring: they turn with it and on their own.
            let orbit = Pose::turn_y(i * TURN / 4 + self.time * 9);
            let place = Pose::at(1.95, 0.0, 0.0);
            let pose = parent.then(&orbit).then(&place).then(&Pose::turn_x(self.time * 20)).then(&small);
            c.mesh(&Draw { color: [0xe8745a, 0x5ab4e8, 0x7ed08a, 0xc48af0][i as usize], ..Draw::new(self.cube.id(), pose) })?;
        }
        let line = Line::of(format_args!("{} 帧 {}.{} 毫秒", self.rate, self.cost / 10, self.cost % 10));
        // Under the button that leaves: a hand comes from below.
        let leave = self.leave();
        let y = leave.y as i32 + leave.h as i32 + 8;
        c.round(Rect::new((self.screen.w / 2 - 94) as i16, y as i16, 188, 68), DEEP, 12)?;
        let y = y + 4;
        body(c, self.screen.row(y, 30, 8), line.text(), PAPER, Align::Center)?;
        let size = Line::of(format_args!("{FACES} 面 {}", if self.whole { "原尺寸" } else { "半尺寸" }));
        body(c, self.screen.row(y + 30, 30, 8), size.text(), GOLD, Align::Center)?;
        quiet(c, self.leave(), "返回", self.leaving)?;
        self.opening.draw(c, &self.screen)
    }
    fn frame(&mut self, c: &mut Frame, dt: i32) -> Result<()> {
        self.touch()?;
        self.opening.step(dt);
        // One full turn of the ring in about seven seconds.
        // It waits for the page to open: a scene that stands still costs nothing.
        if !self.opening.on() {
            self.time = self.time.wrapping_add(dt.clamp(0, 100) * 3);
        }
        self.frames += 1;
        let now = now_ms();
        let passed = now.wrapping_sub(self.since);
        if passed >= 500 {
            self.rate = (self.frames * 1000 + passed / 2) / passed;
            self.cost = self.busy * 10 / self.frames;
            (self.frames, self.busy, self.since) = (0, 0, now);
        }
        self.paint(c)?;
        c.submit(self.view)?;
        self.busy += now_ms().wrapping_sub(now);
        Ok(())
    }
}

static WORLD: Single<(Option<World>, [u32; 2048])> = Single::new((None, [0; 2048]));

fn open(view: View, w: i32, h: i32) -> Result<()> {
    let (ring, (tile, sky)) = SCRATCH.with(|s| Ok((ring(&mut s.shapes)?, textures(s)?)))?;
    let cube = cube()?;
    WORLD.with(|(slot, words)| {
        view.set_interval(1)?;
        let world = World {
            view,
            screen: Screen::new(w, h),
            ring,
            cube,
            tile,
            sky,
            whole: false,
            yaw: 5000,
            pitch: 3600,
            time: 0,
            finger: None,
            moved: 0,
            leaving: false,
            frames: 0,
            since: now_ms(),
            rate: 0,
            busy: 0,
            cost: 0,
            opening: Opening::new(),
        };
        let mut c = Frame::new(words, BACK);
        world.paint(&mut c)?;
        c.submit(view)?;
        *slot = Some(world);
        Ok(())
    })
}
fn close(_: View) {
    let _ = WORLD.with(|(slot, _)| {
        *slot = None;
        Ok(())
    });
}
fn frame(_: View, dt: i32) -> Result<()> {
    WORLD.with(|(slot, words)| slot.as_mut().ok_or(-13)?.frame(&mut Frame::new(words, BACK), dt))
}

kern::exports! {
    open: open,
    close: close,
    pause: |_, _| {},
    frame: frame,
}
