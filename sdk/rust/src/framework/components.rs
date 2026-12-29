use super::*;

#[derive(Clone, Copy)]
pub struct Field {
    pub id: u16,
    pub min: i32,
    pub max: i32,
    pub default: i32,
    pub signed: bool,
    pub transient: bool,
    pub access: u8,
}
impl Field {
    pub(super) fn decode(self, v: u16) -> i32 {
        if self.signed {
            v as i16 as i32
        } else {
            v as i32
        }
    }
    pub(super) fn validate(self, v: i32) -> Result<(), Error> {
        if (self.min..=self.max).contains(&v) {
            Ok(())
        } else {
            Err(Error::Range)
        }
    }
}

#[derive(Clone, Copy)]
pub struct Component {
    pub id: u32,
    pub version: u16,
    pub dense: bool,
    pub capacity: usize,
    pub fields: &'static [Field],
    pub offset: usize,
    pub revision: usize,
}
#[derive(Clone, Copy)]
pub struct Registry {
    pub version: u32,
    pub hash: u32,
    pub components: &'static [Component],
}
impl Registry {
    pub(super) fn component(self, id: u32) -> Result<Component, Error> {
        self.components
            .iter()
            .find(|c| c.id == id)
            .copied()
            .ok_or(Error::UnknownComponent)
    }
}

#[derive(Clone, Copy)]
pub enum Change {
    Attach(Entity, u32),
    Remove(Entity, u32),
    Despawn(Entity),
}
pub struct Commands<const Q: usize> {
    items: [Option<Change>; Q],
    len: usize,
    pub overflows: usize,
}
impl<const Q: usize> Default for Commands<Q> {
    fn default() -> Self {
        Self {
            items: [None; Q],
            len: 0,
            overflows: 0,
        }
    }
}
impl<const Q: usize> Commands<Q> {
    pub fn push(&mut self, item: Change) -> Result<(), Error> {
        if self.len == Q {
            self.overflows += 1;
            return Err(Error::QueueFull);
        }
        self.items[self.len] = Some(item);
        self.len += 1;
        Ok(())
    }
}

/// The generated registry fixes every offset. No arena allocation, pointers into
/// movable pools or mutable World escape. R=0 removes the revision array.
pub struct SceneWorld<
    const N: usize,
    const H: usize,
    const V: usize,
    const S: usize,
    const W: usize,
    const R: usize,
> {
    pub(super) world: World<N, H, V, S, u32>,
    pub(super) registry: Registry,
    words: [u16; W],
    revisions: [u32; R],
    revision: u32,
    pub spawned: usize,
    pub destroyed: usize,
}
impl<
        const N: usize,
        const H: usize,
        const V: usize,
        const S: usize,
        const W: usize,
        const R: usize,
    > SceneWorld<N, H, V, S, W, R>
{
    pub const fn new(registry: Registry) -> Self {
        let (mut offset, mut revision) = (0, 0);
        let mut i = 0;
        while i < registry.components.len() {
            let c = registry.components[i];
            assert!(c.offset == offset && c.revision == revision);
            assert!(c.id > 3 && (i == 0 || registry.components[i - 1].id < c.id) && c.version != 0);
            let mut j = 0;
            while j < c.fields.len() {
                let f = c.fields[j];
                assert!(f.id != 0 && (j == 0 || c.fields[j - 1].id < f.id));
                assert!(f.min <= f.default && f.default <= f.max && f.access <= 2);
                assert!(if f.signed {
                    f.min >= -32768 && f.max <= 32767
                } else {
                    f.min >= 0 && f.max <= 65535
                });
                j += 1;
            }
            assert!(c.capacity > 0 && c.capacity <= 65534 && (!c.dense || c.capacity == N));
            offset += 2 + N + if c.dense { 0 } else { c.capacity } + c.capacity * c.fields.len();
            revision += c.capacity * c.fields.len();
            i += 1;
        }
        assert!(offset == W && (R == 0 || R == revision));
        Self {
            world: World::with_data(0),
            registry,
            words: [0; W],
            revisions: [0; R],
            revision: 0,
            spawned: 0,
            destroyed: 0,
        }
    }
    /// Start a new World lifetime in static storage without a second set of pools.
    /// Clients must discard all handles and change the debug World ID.
    pub fn reset(&mut self) {
        self.world = World::with_data(0);
        self.words.fill(0);
        self.revisions.fill(0);
        self.revision = 0;
        self.spawned = 0;
        self.destroyed = 0;
    }
    pub fn world(&self) -> &World<N, H, V, S, u32> {
        &self.world
    }
    pub fn entity(&self, raw: u32) -> Result<Entity, Error> {
        self.world.check(Entity(raw))?;
        Ok(Entity(raw))
    }
    pub fn at(&self, index: usize) -> Option<Entity> {
        self.world
            .slots
            .get(index)
            .filter(|s| s.next == LIVE)
            .map(|s| handle(index, s))
    }
    pub fn spawn(&mut self, p: Transform2D) -> Result<Entity, Error> {
        let e = self.world.spawn(p)?;
        self.spawned += 1;
        Ok(e)
    }
    pub fn set_position(&mut self, e: Entity, p: Transform2D) -> Result<(), Error> {
        *self.world.position_mut(e)? = p;
        Ok(())
    }
    pub fn step(&mut self) {
        self.world.step()
    }
    pub fn for_each_moving(&mut self, mut f: impl FnMut(Entity, &mut Transform2D, &mut Velocity)) {
        self.world.for_each_moving(|e, t, v, _| f(e, t, v))
    }
    pub fn pool(&self, id: u32) -> Result<(usize, usize), Error> {
        let c = self.registry.component(id)?;
        Ok((
            self.words[c.offset] as usize,
            self.words[c.offset + 1] as usize,
        ))
    }
    fn index(&self, i: usize, c: Component) -> Option<usize> {
        (self.words[c.offset + 2 + i] as usize).checked_sub(1)
    }
    fn start(c: Component, index: usize) -> usize {
        c.offset + 2 + N + (if c.dense { 0 } else { c.capacity }) + index * c.fields.len()
    }
    pub fn has(&self, e: Entity, id: u32) -> bool {
        let Ok(i) = self.world.check(e) else {
            return false;
        };
        match id {
            1 => true,
            2 => self.world.velocities.get(i).is_some(),
            3 => self.world.sprites.get(i).is_some(),
            _ => self
                .registry
                .component(id)
                .is_ok_and(|c| self.index(i, c).is_some()),
        }
    }
    pub fn node(&self, e: Entity) -> Option<Node> {
        self.world
            .links
            .get(self.world.check(e).ok()?)
            .map(|_| Node(e))
    }
    pub fn attach(&mut self, e: Entity, id: u32) -> Result<(), Error> {
        let i = self.world.check(e)?;
        let c = self.registry.component(id)?;
        if self.index(i, c).is_some() {
            return Err(Error::DuplicateId);
        }
        let len = self.words[c.offset] as usize;
        if len >= c.capacity {
            return Err(Error::Full);
        }
        let index = if c.dense {
            i
        } else {
            self.words[c.offset + 2 + N + len] = i as u16;
            len
        };
        self.words[c.offset] += 1;
        self.words[c.offset + 1] = self.words[c.offset + 1].max(self.words[c.offset]);
        self.words[c.offset + 2 + i] = (index + 1) as u16;
        for (j, f) in c.fields.iter().enumerate() {
            self.words[Self::start(c, index) + j] = f.default as u16;
            self.bump(c, index, j);
        }
        Ok(())
    }
    pub fn remove(&mut self, e: Entity, id: u32) -> Result<(), Error> {
        let i = self.world.check(e)?;
        let c = self.registry.component(id)?;
        let index = self.index(i, c).ok_or(Error::MissingComponent)?;
        self.words[c.offset] -= 1;
        let last = self.words[c.offset] as usize;
        if !c.dense && last != index {
            let owners = c.offset + 2 + N;
            let moved = self.words[owners + last] as usize;
            self.words[owners + index] = moved as u16;
            self.words[c.offset + 2 + moved] = (index + 1) as u16;
            let size = c.fields.len();
            let src = Self::start(c, last);
            self.words
                .copy_within(src..src + size, Self::start(c, index));
            if R > 0 {
                let src = c.revision + last * size;
                self.revisions
                    .copy_within(src..src + size, c.revision + index * size);
            }
        }
        self.words[c.offset + 2 + i] = 0;
        Ok(())
    }
    pub fn despawn(&mut self, e: Entity) -> Result<(), Error> {
        let i = self.world.check(e)?;
        for &c in self.registry.components {
            if self.index(i, c).is_some() {
                self.remove(e, c.id)?
            }
        }
        self.world.despawn(e)?;
        self.destroyed += 1;
        Ok(())
    }
    pub fn destroy_instance(&mut self, root: Entity) -> Result<(), Error> {
        if *self.world.data(root)? != root.raw() {
            return Err(Error::InvalidId);
        }
        for i in 0..N {
            if self.world.extra[i] == root.raw() {
                self.despawn(self.at(i).ok_or(Error::Stale)?)?;
            }
        }
        Ok(())
    }
    fn locate(&self, e: Entity, id: u32, field: u16) -> Result<(Component, usize, usize), Error> {
        let c = self.registry.component(id)?;
        let index = self
            .index(self.world.check(e)?, c)
            .ok_or(Error::MissingComponent)?;
        let j = c
            .fields
            .iter()
            .position(|f| f.id == field)
            .ok_or(Error::InvalidId)?;
        Ok((c, index, j))
    }
    fn bump(&mut self, c: Component, index: usize, j: usize) {
        if R > 0 {
            self.revision = self.revision.wrapping_add(1);
            self.revisions[c.revision + index * c.fields.len() + j] = self.revision;
        }
    }
    pub fn get(&self, e: Entity, id: u32, field: u16) -> Result<(i32, u32), Error> {
        let (c, index, j) = self.locate(e, id, field)?;
        let v = c.fields[j].decode(self.words[Self::start(c, index) + j]);
        Ok((
            v,
            if R == 0 {
                0
            } else {
                self.revisions[c.revision + index * c.fields.len() + j]
            },
        ))
    }
    pub fn set(&mut self, e: Entity, id: u32, field: u16, value: i32) -> Result<(), Error> {
        let (c, index, j) = self.locate(e, id, field)?;
        c.fields[j].validate(value)?;
        self.words[Self::start(c, index) + j] = value as u16;
        self.bump(c, index, j);
        Ok(())
    }
    pub fn inspect(&self, e: Entity, id: u32, field: u16) -> Result<(i32, u32), Error> {
        let (c, _, j) = self.locate(e, id, field)?;
        if R == 0 || c.fields[j].access == 0 {
            return Err(Error::ReadOnly);
        }
        self.get(e, id, field)
    }
    pub fn debug_set(
        &mut self,
        e: Entity,
        id: u32,
        field: u16,
        value: i32,
        expected: u32,
    ) -> Result<(), Error> {
        let (c, _, j) = self.locate(e, id, field)?;
        if R == 0 || c.fields[j].access != 2 {
            return Err(Error::ReadOnly);
        }
        if self.get(e, id, field)?.1 != expected {
            return Err(Error::Conflict);
        }
        self.set(e, id, field, value)
    }
    /// Structural edits cannot borrow the world during iteration. Submit them
    /// in order after the system, reporting the first rejected command.
    pub fn query<const Q: usize>(
        &mut self,
        ids: &[u32],
        queue: &mut Commands<Q>,
        mut visit: impl FnMut(&Self, Entity, &mut Commands<Q>),
    ) -> Result<usize, Error> {
        let mut smallest = None;
        let mut size = N;
        let mut builtin = None;
        for &id in ids {
            if id == 1 {
                continue;
            }
            if id == 2 || id == 3 {
                let owners = if id == 2 {
                    &self.world.velocities.owners[..self.world.velocities.len]
                } else {
                    &self.world.sprites.owners[..self.world.sprites.len]
                };
                if owners.len() < size {
                    size = owners.len();
                    smallest = None;
                    builtin = Some(owners);
                }
                continue;
            }
            let c = self.registry.component(id)?;
            let len = self.words[c.offset] as usize;
            if !c.dense && len < size {
                builtin = None;
                smallest = Some(c);
                size = len
            }
        }
        let mut count = 0;
        for k in 0..size {
            let i = if let Some(owners) = builtin {
                owners[k] as usize
            } else {
                smallest.map_or(k, |c| self.words[c.offset + 2 + N + k] as usize)
            };
            if let Some(e) = self.at(i) {
                if ids.iter().all(|&id| self.has(e, id)) {
                    visit(self, e, queue);
                    count += 1;
                }
            }
        }
        let len = core::mem::take(&mut queue.len);
        for item in &mut queue.items[..len] {
            match item.take().unwrap() {
                Change::Attach(e, id) => self.attach(e, id)?,
                Change::Remove(e, id) => self.remove(e, id)?,
                Change::Despawn(e) => self.despawn(e)?,
            }
        }
        Ok(count)
    }
}
