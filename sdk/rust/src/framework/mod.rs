//! Fixed-capacity 2D world. Handles are local to their originating world.
//! No allocation, runtime registration or extra host imports.
use crate::graphics::{Frame, Rect, TextureId};
mod components;
mod scene;
pub use components::*;

const NONE: u16 = u16::MAX;
const LIVE: u16 = NONE - 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Full,
    Stale,
    DuplicateId,
    InvalidId,
    Cycle,
    InvalidScene,
    NotEmpty,
    UnknownComponent,
    MissingComponent,
    ReadOnly,
    Range,
    Conflict,
    QueueFull,
    Capacity {
        pool: u32,
        needed: usize,
        available: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entity(u32);
impl Entity {
    pub fn raw(self) -> u32 {
        self.0
    }
    fn index(self) -> usize {
        self.0 as u16 as usize
    }
}

/// A view of an entity with a hierarchy entry. Never owns transform data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node(Entity);
impl Node {
    pub fn entity(self) -> Entity {
        self.0
    }
    pub fn position(self, world: &impl Positions) -> Result<Transform2D, Error> {
        world.position(self.0).copied()
    }
    pub fn set_position(self, world: &mut impl Positions, value: Transform2D) -> Result<(), Error> {
        *world.position_mut(self.0)? = value;
        Ok(())
    }
}
pub trait Positions {
    fn position(&self, e: Entity) -> Result<&Transform2D, Error>;
    fn position_mut(&mut self, e: Entity) -> Result<&mut Transform2D, Error>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Transform2D {
    pub x: i16,
    pub y: i16,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Velocity {
    pub dx: i16,
    pub dy: i16,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Sprite2D {
    pub src: Rect,
    pub layer: i16,
}

#[derive(Clone, Copy)]
struct Slot {
    generation: u16,
    next: u16,
    local: Transform2D,
}
#[derive(Clone, Copy)]
struct Link {
    id: u16,
    parent: Option<Node>,
}

// Only owners of a component inhabit its dense prefix. Structural edits require
// &mut World, so a query can never observe a swap-remove in progress.
struct Pool<T, const N: usize, const C: usize> {
    sparse: [u16; N],
    owners: [u16; C],
    data: [T; C],
    len: usize,
}
impl<T: Copy, const N: usize, const C: usize> Pool<T, N, C> {
    const fn new(empty: T) -> Self {
        Self {
            sparse: [NONE; N],
            owners: [0; C],
            data: [empty; C],
            len: 0,
        }
    }
    fn get(&self, i: usize) -> Option<&T> {
        self.data[..self.len].get(self.sparse[i] as usize)
    }
    fn set(&mut self, i: usize, value: Option<T>) -> Result<(), Error> {
        let at = self.sparse[i] as usize;
        if let Some(v) = value {
            if at < self.len {
                self.data[at] = v;
            } else {
                if self.len == C {
                    return Err(Error::Full);
                }
                self.sparse[i] = self.len as u16;
                self.owners[self.len] = i as u16;
                self.data[self.len] = v;
                self.len += 1;
            }
        } else if at < self.len {
            self.len -= 1;
            self.data[at] = self.data[self.len];
            self.owners[at] = self.owners[self.len];
            self.sparse[self.owners[at] as usize] = at as u16;
            self.sparse[i] = NONE;
        }
        Ok(())
    }
    fn iter(&self) -> impl Iterator<Item = (usize, &T)> {
        self.owners[..self.len]
            .iter()
            .map(|&i| i as usize)
            .zip(&self.data[..self.len])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub entities: usize,
    pub nodes: usize,
    pub moving: usize,
    pub sprites: usize,
    pub peak_entities: usize,
    pub retired: usize,
    pub reserved_bytes: usize,
}

/// N entities, H hierarchy entries, V velocities, S sprites. T is optional
/// application data per entity. Prefer static storage for large worlds.
pub struct World<const N: usize, const H: usize, const V: usize = N, const S: usize = N, T = ()> {
    slots: [Slot; N],
    free: u16,
    tail: u16,
    len: usize,
    peak: usize,
    retired: usize,
    links: Pool<Link, N, H>,
    velocities: Pool<Velocity, N, V>,
    sprites: Pool<Sprite2D, N, S>,
    extra: [T; N],
    initial: T,
}
fn handle(index: usize, slot: &Slot) -> Entity {
    Entity(((slot.generation as u32) << 16) | index as u32)
}

impl<const N: usize, const H: usize, const V: usize, const S: usize, T: Default + Copy> Default
    for World<N, H, V, S, T>
{
    fn default() -> Self {
        Self::new()
    }
}
impl<const N: usize, const H: usize, const V: usize, const S: usize, T: Default + Copy>
    World<N, H, V, S, T>
{
    pub fn new() -> Self {
        Self::with_data(T::default())
    }
    /// Const construction lets larger worlds reside in static guest memory
    /// without a temporary of the same size on the WASM stack.
    pub const fn with_data(initial: T) -> Self {
        const {
            assert!(N > 0 && N <= LIVE as usize && H <= N && V <= N && S <= N);
        }
        let mut slots = [Slot {
            generation: 1,
            next: NONE,
            local: Transform2D { x: 0, y: 0 },
        }; N];
        let mut i = 0;
        while i + 1 < N {
            slots[i].next = (i + 1) as u16;
            i += 1;
        }
        Self {
            slots,
            free: 0,
            tail: (N - 1) as u16,
            len: 0,
            peak: 0,
            retired: 0,
            extra: [initial; N],
            initial,
            links: Pool::new(Link {
                id: 0,
                parent: None,
            }),
            velocities: Pool::new(Velocity { dx: 0, dy: 0 }),
            sprites: Pool::new(Sprite2D {
                src: Rect::new(0, 0, 0, 0),
                layer: 0,
            }),
        }
    }
    pub fn stats(&self) -> Stats {
        Stats {
            entities: self.len,
            nodes: self.links.len,
            moving: self.velocities.len,
            sprites: self.sprites.len,
            peak_entities: self.peak,
            retired: self.retired,
            reserved_bytes: core::mem::size_of::<Self>(),
        }
    }
    fn check(&self, e: Entity) -> Result<usize, Error> {
        let i = e.index();
        match self.slots.get(i) {
            Some(s) if s.next == LIVE && handle(i, s) == e => Ok(i),
            _ => Err(Error::Stale),
        }
    }
    pub fn spawn(&mut self, local: Transform2D) -> Result<Entity, Error> {
        let i = self.free as usize;
        let s = self.slots.get_mut(i).ok_or(Error::Full)?;
        self.free = s.next;
        s.next = LIVE;
        s.local = local;
        self.len += 1;
        self.peak = self.peak.max(self.len);
        Ok(handle(i, s))
    }
    pub fn find(&self, id: u16) -> Option<Node> {
        self.links
            .iter()
            .find(|(_, l)| l.id == id)
            .map(|(i, _)| Node(handle(i, &self.slots[i])))
    }
    fn link(&self, node: Node) -> Result<&Link, Error> {
        self.links.get(self.check(node.0)?).ok_or(Error::Stale)
    }
    pub fn attach(&mut self, e: Entity, id: u16, parent: Option<Node>) -> Result<Node, Error> {
        let i = self.check(e)?;
        if id == 0 {
            return Err(Error::InvalidId);
        }
        if self.find(id).is_some() || self.links.get(i).is_some() {
            return Err(Error::DuplicateId);
        }
        if let Some(p) = parent {
            self.link(p)?;
        }
        self.links.set(i, Some(Link { id, parent }))?;
        Ok(Node(e))
    }
    pub fn parent(&self, node: Node) -> Result<Option<Node>, Error> {
        Ok(self.link(node)?.parent)
    }
    pub fn reparent(&mut self, node: Node, parent: Option<Node>) -> Result<(), Error> {
        let id = self.link(node)?.id;
        let mut cursor = parent;
        while let Some(p) = cursor {
            if p == node {
                return Err(Error::Cycle);
            }
            cursor = self.parent(p)?;
        }
        self.links.set(node.0.index(), Some(Link { id, parent }))
    }
    /// Detach direct children, preserving their local coordinates. Never reuse
    /// a wrapped generation: retire the slot instead of reviving a stale handle.
    pub fn despawn(&mut self, e: Entity) -> Result<(), Error> {
        let i = self.check(e)?;
        if self.links.get(i).is_some() {
            for l in &mut self.links.data[..self.links.len] {
                if l.parent == Some(Node(e)) {
                    l.parent = None;
                }
            }
            self.links.set(i, None)?;
        }
        self.velocities.set(i, None)?;
        self.sprites.set(i, None)?;
        self.extra[i] = self.initial;
        let s = &mut self.slots[i];
        if s.generation == u16::MAX {
            s.next = NONE;
            self.retired += 1;
        } else {
            // FIFO spreads generation use across spare slots during churn.
            s.generation += 1;
            s.next = NONE;
            if self.free == NONE {
                self.free = i as u16;
            } else {
                self.slots[self.tail as usize].next = i as u16;
            }
            self.tail = i as u16;
        }
        self.len -= 1;
        Ok(())
    }
    pub fn data(&self, e: Entity) -> Result<&T, Error> {
        Ok(&self.extra[self.check(e)?])
    }
    pub fn data_mut(&mut self, e: Entity) -> Result<&mut T, Error> {
        let i = self.check(e)?;
        Ok(&mut self.extra[i])
    }
    pub fn set_velocity(&mut self, e: Entity, v: Option<Velocity>) -> Result<(), Error> {
        self.velocities.set(self.check(e)?, v)
    }
    pub fn set_sprite(&mut self, e: Entity, v: Option<Sprite2D>) -> Result<(), Error> {
        self.sprites.set(self.check(e)?, v)
    }
    pub fn for_each_moving(
        &mut self,
        mut f: impl FnMut(Entity, &mut Transform2D, &mut Velocity, &mut T),
    ) {
        for j in 0..self.velocities.len {
            let i = self.velocities.owners[j] as usize;
            let s = &mut self.slots[i];
            f(
                handle(i, s),
                &mut s.local,
                &mut self.velocities.data[j],
                &mut self.extra[i],
            );
        }
    }
    pub fn step(&mut self) {
        self.for_each_moving(|_, p, v, _| {
            p.x = p.x.saturating_add(v.dx);
            p.y = p.y.saturating_add(v.dy);
        });
    }
    fn absolute(&self, mut i: usize) -> (i32, i32) {
        let (mut x, mut y) = (0, 0);
        loop {
            let p = self.slots[i].local;
            x += i32::from(p.x);
            y += i32::from(p.y);
            match self.links.get(i).and_then(|l| l.parent) {
                None => return (x, y),
                Some(parent) => i = parent.0.index(),
            }
        }
    }
    pub fn world_position(&self, e: Entity) -> Result<(i32, i32), Error> {
        Ok(self.absolute(self.check(e)?))
    }
    /// One texture, caller-owned frame. Lower layers are drawn first, ties keep
    /// insertion order. Cull before consuming space in the frame.
    pub fn draw(&self, frame: &mut Frame, texture: TextureId, clip: Rect) -> crate::Result<usize> {
        let mut count = 0;
        let mut layer = self.sprites.iter().map(|(_, s)| s.layer).min();
        while let Some(current) = layer {
            layer = None;
            for (i, s) in self.sprites.iter() {
                if s.layer != current {
                    if s.layer > current && layer.is_none_or(|l| s.layer < l) {
                        layer = Some(s.layer);
                    }
                    continue;
                }
                let (x, y) = self.absolute(i);
                if x >= clip.x as i32 + clip.w as i32
                    || y >= clip.y as i32 + clip.h as i32
                    || x + s.src.w as i32 <= clip.x as i32
                    || y + s.src.h as i32 <= clip.y as i32
                {
                    continue;
                }
                frame.sprite(
                    texture,
                    s.src,
                    x.try_into().map_err(|_| -22)?,
                    y.try_into().map_err(|_| -22)?,
                )?;
                count += 1;
            }
        }
        Ok(count)
    }
}
impl<const N: usize, const H: usize, const V: usize, const S: usize, T: Default + Copy> Positions
    for World<N, H, V, S, T>
{
    fn position(&self, e: Entity) -> Result<&Transform2D, Error> {
        Ok(&self.slots[self.check(e)?].local)
    }
    fn position_mut(&mut self, e: Entity) -> Result<&mut Transform2D, Error> {
        let i = self.check(e)?;
        Ok(&mut self.slots[i].local)
    }
}
