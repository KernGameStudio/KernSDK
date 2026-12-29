use super::*;

fn word(r: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([r[i], r[i + 1]])
}
fn long(r: &[u8], i: usize) -> u32 {
    u32::from(word(r, i)) | u32::from(word(r, i + 2)) << 16
}
fn capacity(pool: u32, needed: usize, available: usize) -> Result<(), Error> {
    if needed > available {
        Err(Error::Capacity {
            pool,
            needed,
            available,
        })
    } else {
        Ok(())
    }
}

struct Scene<'a> {
    records: &'a [u8],
    groups: &'a [u8],
    fields: &'a [u8],
}
impl<'a> Scene<'a> {
    fn parse(bytes: &'a [u8], registry: Registry, atlas: (u16, u16)) -> Result<Self, Error> {
        let bad = Error::InvalidScene;
        if bytes.len() < 32
            || &bytes[..8] != b"KNS2\x02\0\x20\0"
            || long(bytes, 8) != registry.version
            || long(bytes, 12) != registry.hash
        {
            return Err(bad);
        }
        let n = word(bytes, 16) as usize;
        let groups = 32 + 24 * n;
        let fields = groups + 4 * n;
        if n > 65534
            || long(bytes, 20) != 32
            || long(bytes, 24) as usize != groups
            || long(bytes, 28) as usize != fields
            || bytes.len() != fields + 12 * word(bytes, 18) as usize
        {
            return Err(bad);
        }
        let s = Self {
            records: &bytes[32..groups],
            groups: &bytes[groups..fields],
            fields: &bytes[fields..],
        };
        for (i, r) in s.records.chunks_exact(24).enumerate() {
            let id = word(r, 0) as usize;
            let parent = word(r, 2) as usize;
            let flags = word(r, 4);
            let group = s.group(i);
            let template = word(s.groups, 4 * i + 2);
            if (id != 0 && id != i + 1)
                || (id == 0 && (parent != 0 || group != 0))
                || parent > i
                || (parent != 0
                    && (word(s.records, (parent - 1) * 24) == 0 || s.group(parent - 1) != group))
                || (group == 0) != (template == 0)
                || group > i + 1
                || (group != 0
                    && ((group == i + 1) != (parent == 0)
                        || s.group(group - 1) != group
                        || word(s.groups, 4 * (group - 1) + 2) != template))
                || flags & !3 != 0
                || (flags & 1 == 0 && r[10..14] != [0; 4])
                || (flags & 2 == 0 && r[14..24] != [0; 10])
            {
                return Err(bad);
            }
            if flags & 2 != 0 {
                for (o, limit) in [(14, atlas.0), (16, atlas.1)] {
                    let (start, size) = (word(r, o), word(r, o + 4));
                    if start > 1023
                        || size == 0
                        || size > 1024
                        || u32::from(start) + u32::from(size) > u32::from(limit)
                    {
                        return Err(bad);
                    }
                }
            }
        }
        // A zero-field marker starts each attachment. Require every persistent
        // field exactly once in ID order, including values equal to defaults.
        let mut records = s.fields.chunks_exact(12);
        let mut last = (0, 0);
        while let Some(marker) = records.next() {
            let row = word(marker, 0) as usize;
            let id = long(marker, 4);
            if row == 0 || row > n || (row, id) <= last || long(marker, 8) != 0 {
                return Err(bad);
            }
            last = (row, id);
            let c = registry.component(id)?;
            if c.version != word(marker, 2) {
                return Err(bad);
            }
            for f in c.fields.iter().filter(|f| !f.transient) {
                let field = records.next().ok_or(bad)?;
                if field[..8] != marker[..8] || word(field, 8) != f.id {
                    return Err(bad);
                }
                f.validate(f.decode(word(field, 10)))?;
            }
        }
        Ok(s)
    }
    fn group(&self, i: usize) -> usize {
        word(self.groups, 4 * i) as usize
    }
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
    pub fn load_scene(&mut self, bytes: &[u8], atlas: (u16, u16)) -> Result<(), Error> {
        if self.world.len != 0 {
            return Err(Error::NotEmpty);
        }
        self.instantiate(bytes, atlas, 0).map(|_| ())
    }
    /// Zero selects the whole scene. Otherwise use the local root from the
    /// build report. All fallible checks precede publication under &mut self.
    pub fn instantiate(
        &mut self,
        bytes: &[u8],
        atlas: (u16, u16),
        root: u16,
    ) -> Result<Option<Entity>, Error> {
        let scene = Scene::parse(bytes, self.registry, atlas)?;
        let root = root as usize;
        let n = scene.records.len() / 24;
        if root > n || (root != 0 && scene.group(root - 1) != root) {
            return Err(Error::InvalidId);
        }
        let selected = |i| root == 0 || scene.group(i) == root;
        let (mut count, mut nodes, mut moving, mut sprites) = (0, 0, 0, 0);
        for (i, r) in scene.records.chunks_exact(24).enumerate() {
            if !selected(i) {
                continue;
            }
            count += 1;
            nodes += usize::from(word(r, 0) != 0);
            moving += usize::from(word(r, 4) & 1 != 0);
            sprites += usize::from(word(r, 4) & 2 != 0);
        }
        capacity(0, count, N - self.world.retired - self.world.len)?;
        capacity(1, nodes, H - self.world.links.len)?;
        capacity(2, moving, V - self.world.velocities.len)?;
        capacity(3, sprites, S - self.world.sprites.len)?;
        capacity(u32::MAX, n, N)?;
        for c in self.registry.components {
            let need = scene
                .fields
                .chunks_exact(12)
                .filter(|r| {
                    word(r, 8) == 0 && long(r, 4) == c.id && selected(word(r, 0) as usize - 1)
                })
                .count();
            capacity(c.id, need, c.capacity - self.pool(c.id)?.0)?;
        }
        // Node IDs are slot+1, so existing nodes cannot collide with new ones.
        let mut map = [Entity(0); N];
        for (i, r) in scene.records.chunks_exact(24).enumerate() {
            if !selected(i) {
                continue;
            }
            let e = self.spawn(Transform2D {
                x: word(r, 6) as i16,
                y: word(r, 8) as i16,
            })?;
            map[i] = e;
            let group = scene.group(i);
            if group != 0 {
                *self.world.data_mut(e)? = map[group - 1].raw()
            }
            if word(r, 0) != 0 {
                let parent = (word(r, 2) as usize).checked_sub(1).map(|j| Node(map[j]));
                self.world.attach(e, e.index() as u16 + 1, parent)?;
            }
            if word(r, 4) & 1 != 0 {
                self.world.set_velocity(
                    e,
                    Some(Velocity {
                        dx: word(r, 10) as i16,
                        dy: word(r, 12) as i16,
                    }),
                )?;
            }
            if word(r, 4) & 2 != 0 {
                self.world.set_sprite(
                    e,
                    Some(Sprite2D {
                        src: Rect::new(
                            word(r, 14) as i16,
                            word(r, 16) as i16,
                            word(r, 18),
                            word(r, 20),
                        ),
                        layer: word(r, 22) as i16,
                    }),
                )?;
            }
        }
        for r in scene.fields.chunks_exact(12) {
            let i = word(r, 0) as usize - 1;
            if !selected(i) {
                continue;
            }
            let (id, key) = (long(r, 4), word(r, 8));
            if key == 0 {
                self.attach(map[i], id)?
            } else {
                let f = self
                    .registry
                    .component(id)?
                    .fields
                    .iter()
                    .find(|f| f.id == key)
                    .ok_or(Error::InvalidId)?;
                self.set(map[i], id, key, f.decode(word(r, 10)))?;
            }
        }
        Ok(if count == 0 {
            None
        } else {
            Some(map[root.saturating_sub(1)])
        })
    }
}
