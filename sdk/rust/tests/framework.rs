use core::mem::size_of;
use kern::framework::*;
mod support;
#[test]
fn culling_and_layer_order() {
    use kern::graphics::{Frame, Rect, Texture};
    let texture = Texture::rgb565(1, 1, &[42]).unwrap();
    let clip = Rect::new(0, 0, 50, 50);
    let mut words = [0; 2 + 3 * 12];
    let mut frame = Frame::new(&mut words, 0);
    let mut w = World::<4, 0, 0>::new();
    let mut ids = vec![];
    for (x, y, layer) in [(0, 1, 5), (50, 0, 0), (0, 2, -1), (0, 3, 5)] {
        let e = w.spawn(p(x, y)).unwrap();
        let src = Rect::new(0, 0, 1, 1);
        w.set_sprite(e, Some(Sprite2D { src, layer })).unwrap();
        ids.push(e);
    }
    assert_eq!(w.draw(&mut frame, texture.id(), clip), Ok(3));
    frame.submit(kern::View(1)).unwrap();
    let rows: Vec<_> = support::draws().iter().map(|d| d.dst[1]).collect();
    assert_eq!(rows, [2, 1, 3]);
    // One more visible sprite does not fit, and the frame refuses to be shown.
    w.position_mut(ids[1]).unwrap().x = 0;
    frame.begin(0);
    assert_eq!(w.draw(&mut frame, texture.id(), clip), Err(-28));
    assert_eq!(frame.submit(kern::View(1)), Err(-28));
    frame.begin(0);
    assert_eq!(frame.submit(kern::View(1)), Ok(()));
    drop(texture);
    assert!(support::host(|h| h.live_textures.is_empty()));
}

fn p(x: i16, y: i16) -> Transform2D {
    Transform2D { x, y }
}

#[test]
fn shared_storage_and_joins() {
    assert_eq!(size_of::<Node>(), 4);
    let mut w = World::<3, 1, 2, 0, u32>::new();
    let e = w.spawn(p(2, 3)).unwrap();
    let node = w.attach(e, 42, None).unwrap();
    let other = w.spawn(p(0, 0)).unwrap();
    node.set_position(&mut w, p(10, 20)).unwrap();
    for id in [e, other] {
        w.set_velocity(id, Some(Velocity { dx: -2, dy: 5 }))
            .unwrap();
    }
    w.step();
    assert_eq!(node.position(&w), Ok(p(8, 25)));
    assert_eq!(w.position(other), Ok(&p(-2, 5)));
    w.for_each_moving(|_, t, _, health| {
        *health = 10;
        t.x += 1;
    });
    assert_eq!(w.data(node.entity()), Ok(&10));
    w.despawn(e).unwrap();
    assert_eq!(w.find(42), None);
    assert_eq!(node.set_position(&mut w, p(0, 0)), Err(Error::Stale));
    w.step();
    assert_eq!(w.position(other), Ok(&p(-3, 10)));
    w.set_velocity(other, None).unwrap();
    assert_eq!(w.stats().moving, 0);
    w.spawn(p(1, 1)).unwrap();
    let reused = w.spawn(p(2, 2)).unwrap();
    assert_ne!(e, reused);
    assert_eq!(w.data(reused), Ok(&0));
    assert_eq!(w.despawn(e), Err(Error::Stale));
    assert_eq!(w.spawn(p(0, 0)), Err(Error::Full));
}

#[test]
fn hierarchy_and_pool_limits() {
    let mut w = World::<4, 3, 1, 0>::new();
    let mut make = |id, parent| {
        let e = w.spawn(p(10, 20)).unwrap();
        w.attach(e, id, parent).unwrap()
    };
    let a = make(1, None);
    let b = make(2, Some(a));
    let c = make(3, Some(b));
    assert_eq!(w.world_position(c.entity()), Ok((30, 60)));
    assert_eq!(w.reparent(a, Some(c)), Err(Error::Cycle));
    assert_eq!(w.parent(a), Ok(None));
    let spare = w.spawn(p(1, 1)).unwrap();
    assert_eq!(w.attach(spare, 1, None), Err(Error::DuplicateId));
    assert_eq!(w.attach(spare, 4, None), Err(Error::Full));
    w.set_velocity(spare, Some(Velocity::default())).unwrap();
    assert_eq!(
        w.set_velocity(a.entity(), Some(Velocity::default())),
        Err(Error::Full)
    );
    assert_eq!(
        w.set_sprite(spare, Some(Sprite2D::default())),
        Err(Error::Full)
    );
    w.despawn(b.entity()).unwrap();
    assert_eq!(w.parent(c), Ok(None));
    assert_eq!(w.reparent(c, Some(b)), Err(Error::Stale));
    w.reparent(c, Some(a)).unwrap();
    assert_eq!(w.world_position(c.entity()), Ok((20, 40)));
}

#[test]
fn generation_never_wraps() {
    let mut w = World::<1, 0, 0, 0>::new();
    for _ in 0..u16::MAX {
        let e = w.spawn(p(0, 0)).unwrap();
        w.despawn(e).unwrap();
    }
    assert_eq!(w.stats().retired, 1);
    assert_eq!(w.spawn(p(0, 0)), Err(Error::Full));
}

const FIELD: Field = Field {
    id: 1,
    min: 0,
    max: 100,
    default: 100,
    signed: false,
    transient: false,
    access: 2,
};
const SPARSE: Component = Component {
    id: 1001,
    version: 1,
    dense: false,
    capacity: 1,
    fields: &[
        FIELD,
        Field {
            id: 2,
            default: 0,
            transient: true,
            access: 1,
            ..FIELD
        },
    ],
    offset: 0,
    revision: 0,
};
const REG: Registry = Registry {
    version: 1,
    hash: 7,
    components: &[
        SPARSE,
        Component {
            id: 1002,
            dense: true,
            capacity: 3,
            fields: &[FIELD],
            offset: 8,
            revision: 2,
            ..SPARSE
        },
    ],
};
type Space = SceneWorld<3, 3, 1, 1, 16, 5>;
fn sample() -> [u8; 112] {
    let mut b = [0; 112];
    b[..8].copy_from_slice(b"KNS2\x02\0\x20\0");
    for (i, v) in [
        (8, 1),
        (12, 7),
        (16, 2),
        (18, 2),
        (20, 32),
        (24, 80),
        (28, 88),
        (32, 1),
        (56, 2),
        (58, 1),
        (60, 3),
        (66, 5),
        (74, 4),
        (76, 4),
        (80, 1),
        (82, 1),
        (84, 1),
        (86, 1),
        (88, 1),
        (90, 1),
        (100, 1),
        (102, 1),
        (108, 1),
        (110, 60),
    ] {
        b[i] = v
    }
    for i in [92, 104] {
        b[i..i + 4].copy_from_slice(&1001u32.to_le_bytes())
    }
    b
}
#[test]
fn transactional_loader() {
    let bytes = sample();
    let mut w = Space::new(REG);
    for i in 0..bytes.len() {
        assert!(w.load_scene(&bytes[..i], (4, 4)).is_err())
    }
    for (i, v) in [
        (56, 1),
        (58, 2),
        (60, 4),
        (70, 1),
        (74, 0),
        (6, 1),
        (12, 0),
        (24, 81),
        (84, 0),
        (92, 0),
        (108, 2),
        (110, 101),
    ] {
        let mut bad = bytes;
        bad[i] = v;
        assert!(w.load_scene(&bad, (4, 4)).is_err());
        assert_eq!(w.world().stats().peak_entities, 0);
    }
    w.load_scene(&bytes, (4, 4)).unwrap();
    let mut commands = Commands::<2>::default();
    assert_eq!(
        w.query(&[1, 2, 3], &mut commands, |s, e, _| {
            assert_eq!(s.node(e), s.world().find(2));
        }),
        Ok(1)
    );
    assert_eq!(
        w.query(&[3, 1001], &mut commands, |_, _, _| unreachable!()),
        Ok(0)
    );
    assert_eq!(w.load_scene(&bytes, (4, 4)), Err(Error::NotEmpty));
    w.step();
    assert_eq!(w.world().find(2).unwrap().position(w.world()), Ok(p(5, 0)));
    let root = w.at(0).unwrap();
    let before = w.world().stats();
    assert_eq!(
        w.instantiate(&bytes, (4, 4), 1),
        Err(Error::Capacity {
            pool: 0,
            needed: 2,
            available: 1
        })
    );
    assert_eq!(w.world().stats(), before);
    let rev = w.get(root, 1001, 1).unwrap().1;
    w.set(root, 1001, 1, 30).unwrap();
    assert_eq!(w.debug_set(root, 1001, 1, 2, rev), Err(Error::Conflict));
    w.set(root, 1001, 2, 7).unwrap();
    w.destroy_instance(root).unwrap();
    let new = w.instantiate(&bytes, (4, 4), 1).unwrap().unwrap();
    assert_eq!(w.get(root, 1001, 1), Err(Error::Stale));
    assert_eq!(w.get(new, 1001, 1).unwrap().0, 60);
    assert_eq!(w.get(new, 1001, 2).unwrap().0, 0);
    assert_eq!(
        w.world()
            .parent(w.world().find(1).unwrap())
            .unwrap()
            .unwrap()
            .entity(),
        new
    );
}
#[test]
fn joined_components() {
    let mut w = Space::new(REG);
    let a = w.spawn(p(0, 0)).unwrap();
    let b = w.spawn(p(0, 0)).unwrap();
    w.attach(a, 1001).unwrap();
    w.attach(a, 1002).unwrap();
    w.attach(b, 1002).unwrap();
    assert_eq!(w.attach(b, 1001), Err(Error::Full));
    let mut queue = Commands::<1>::default();
    assert_eq!(
        w.query(&[1002, 1001], &mut queue, |world, e, q| {
            assert_eq!(e, a);
            q.push(Change::Remove(e, 1001)).unwrap();
            assert_eq!(q.push(Change::Despawn(b)), Err(Error::QueueFull));
            assert!(world.has(e, 1001));
        }),
        Ok(1)
    );
    assert_eq!(queue.overflows, 1);
    assert!(!w.has(a, 1001) && w.has(a, 1002) && w.has(b, 1002));
    w.attach(b, 1001).unwrap();
    assert_eq!(w.pool(1001), Ok((1, 1)));
}
