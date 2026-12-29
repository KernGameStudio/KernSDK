//! Desktop microbenchmark. All three paths use the same saturating motion.
use kern::framework::{Transform2D, Velocity, World};
use std::{hint::black_box, mem::size_of, time::Instant};
#[path = "../tests/support/mod.rs"]
mod support;

const V: Velocity = Velocity { dx: 1, dy: -1 };
type Body = (Transform2D, Velocity);
fn step((t, v): &mut Body) {
    t.x = t.x.saturating_add(v.dx);
    t.y = t.y.saturating_add(v.dy);
}
struct Object {
    body: Body,
    _id: u16,
    _parent: Option<u16>,
}
fn samples(mut run: impl FnMut(), batch: u32) -> (u128, u128) {
    let mut times = [0; 101];
    for t in &mut times {
        let start = Instant::now();
        for _ in 0..batch {
            run();
        }
        *t = start.elapsed().as_nanos() / batch as u128;
    }
    times.sort_unstable();
    (times[50], times[95])
}
fn report(n: usize, mode: &str, bytes: usize, update: (u128, u128), churn: (u128, u128)) {
    println!(
        "{n},{mode},{bytes},{},{},{},{}",
        update.0, update.1, churn.0, churn.1
    )
}
fn bench<const N: usize>() {
    let body = (Transform2D::default(), V);
    let mut a = [body; N];
    let updates = samples(|| black_box(&mut a).iter_mut().for_each(step), 100);
    let churn = samples(
        || {
            black_box([black_box(body); N]);
        },
        10,
    );
    report(N, "array", size_of::<[Body; N]>(), updates, churn);

    let objects = || {
        (0..N)
            .map(|i| {
                Box::new(Object {
                    body,
                    _id: i as u16 + 1,
                    _parent: None,
                })
            })
            .collect::<Vec<_>>()
    };
    let mut b = objects();
    let updates = samples(
        || black_box(&mut b).iter_mut().for_each(|o| step(&mut o.body)),
        100,
    );
    let churn = samples(
        || {
            black_box(objects());
        },
        10,
    );
    report(
        N,
        "boxed",
        size_of::<Vec<Box<Object>>>() + N * (size_of::<Box<Object>>() + size_of::<Object>()),
        updates,
        churn,
    );

    let mut w = World::<N, 8, N, 0>::new();
    let mut ids = Vec::with_capacity(N);
    let churn = samples(
        || {
            for i in 0..N {
                let e = w.spawn(body.0).unwrap();
                if i < 8 {
                    w.attach(e, i as u16 + 1, None).unwrap();
                }
                w.set_velocity(e, Some(V)).unwrap();
                ids.push(e);
            }
            black_box(&mut w);
            for e in ids.drain(..) {
                w.despawn(e).unwrap();
            }
        },
        10,
    );
    for i in 0..N {
        let e = w.spawn(body.0).unwrap();
        if i < 8 {
            w.attach(e, i as u16 + 1, None).unwrap();
        }
        w.set_velocity(e, Some(V)).unwrap();
    }
    let updates = samples(|| black_box(&mut w).step(), 100);
    assert_eq!(w.find(1).unwrap().position(&w).unwrap(), a[0].0);
    assert_eq!(a[0], b[0].body);
    report(N, "hybrid", w.stats().reserved_bytes, updates, churn);
}
fn main() {
    println!("count,mode,storage_bytes,step_p50_ns,step_p95_ns,cycle_p50_ns,cycle_p95_ns");
    bench::<100>();
    bench::<500>();
    bench::<1000>();
    bench::<2000>();
}
