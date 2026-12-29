//! Bodies, joints, materials and water behave as they should to the eye.
use kern::physics::{water::Liquid, Kind, Link, Material, Water, World, STEP};

type Small = World<24, 32, 96>;
fn world() -> Box<Small> {
    Box::new(World::new([0.0, 600.0]))
}
fn rough(friction: f32) -> Material {
    Material { friction, ..Material::default() }
}
/// Ground whose top is at y = 300.
fn ground(w: &mut Small, material: Material) {
    let g = w.body(Kind::Fixed, [0.0, 310.0], 0).unwrap();
    w.block(g, [0.0, 0.0], [2000.0, 20.0], 0, material).unwrap();
}

#[test]
fn boxes_stay_stacked() {
    let mut w = world();
    ground(&mut w, Material::default());
    let boxes: Vec<_> = (0..6)
        .map(|i| {
            let b = w.body(Kind::Moving, [100.0 + (i % 2) as f32, 288.0 - i as f32 * 22.0], 0).unwrap();
            w.block(b, [0.0, 0.0], [20.0, 20.0], 0, Material::default()).unwrap();
            b
        })
        .collect();
    for _ in 0..1200 {
        w.step();
    }
    for (i, b) in boxes.iter().enumerate() {
        let [x, y] = w.at(*b).unwrap();
        assert!((x - 100.0).abs() < 3.0 && (y - (290.0 - i as f32 * 20.0)).abs() < 2.5, "{i}: {x} {y}");
        assert!(w.turns(*b).unwrap().abs() < 400);
        assert!(w.speed(*b).unwrap().0[0].abs() < 1.0);
    }
}

#[test]
fn materials_decide_who_slides_and_who_bounces() {
    // 20 degrees: tan is 0.36.
    let slid = |friction: f32| {
        let mut w = world();
        let g = w.body(Kind::Fixed, [0.0, 0.0], 65536 * 20 / 360).unwrap();
        w.block(g, [0.0, 0.0], [900.0, 20.0], 0, rough(friction)).unwrap();
        let b = w.body(Kind::Moving, [6.8, -19.0], 65536 * 20 / 360).unwrap();
        w.block(b, [0.0, 0.0], [20.0, 20.0], 0, rough(friction)).unwrap();
        for _ in 0..90 {
            w.step();
        }
        w.at(b).unwrap()[0] - 6.8
    };
    assert!(slid(0.5) < 2.0, "{}", slid(0.5));
    // Without friction: g sin t²/2 down the slope, 231 pixels in 1.5 s, times cos.
    assert!((slid(0.0) - 217.0).abs() < 12.0, "{}", slid(0.0));
    let rises = |bounce: f32| {
        let mut w = world();
        ground(&mut w, Material { bounce: 0.0, ..Material::default() });
        let b = w.body(Kind::Moving, [0.0, 90.0], 0).unwrap();
        w.ball(b, [0.0, 0.0], 10.0, Material { bounce, ..Material::default() }).unwrap();
        let (mut down, mut top) = (false, 0.0f32);
        for _ in 0..200 {
            w.step();
            down |= w.touching().next().is_some();
            if down {
                top = top.max(290.0 - w.at(b).unwrap()[1]);
            }
        }
        top
    };
    // Height goes with the square of the speed kept.
    assert!(rises(0.0) < 1.0, "{}", rises(0.0));
    assert!((rises(0.7) - 98.0).abs() < 20.0, "{}", rises(0.7));
    assert!((rises(1.0) - 200.0).abs() < 25.0, "{}", rises(1.0));
}

#[test]
fn a_fast_ball_does_not_pass_a_thin_wall() {
    let mut w = world();
    let g = w.body(Kind::Fixed, [0.0, 0.0], 0).unwrap();
    w.wall(g, [100.0, -200.0], [100.0, 200.0], 6.0, Material::default()).unwrap();
    let b = w.body(Kind::Moving, [0.0, 0.0], 0).unwrap();
    w.ball(b, [0.0, 0.0], 6.0, Material::default()).unwrap();
    w.set_speed(b, [1200.0, -100.0], 0).unwrap();
    for _ in 0..20 {
        w.step();
    }
    assert!(w.at(b).unwrap()[0] < 92.0);
}

#[test]
fn ropes_hold_until_cut_rods_and_hinges_too() {
    let mut w = world();
    let pin = w.body(Kind::Fixed, [100.0, 0.0], 0).unwrap();
    let b = w.body(Kind::Moving, [160.0, 0.0], 0).unwrap();
    w.ball(b, [0.0, 0.0], 10.0, Material::default()).unwrap();
    let rope = w.join(Link::Rope, pin, b, [[0.0; 2]; 2]).unwrap();
    let far = |w: &Small, b| {
        let [x, y] = w.at(b).unwrap();
        ((x - 100.0).powi(2) + y * y).sqrt()
    };
    let mut lowest = 0.0f32;
    for _ in 0..600 {
        w.step();
        assert!(far(&w, b) < 61.0, "{}", far(&w, b));
        lowest = lowest.max(w.at(b).unwrap()[1]);
    }
    assert!(lowest > 59.0);
    // A stroke beside it does nothing.
    assert_eq!(w.cut([-50.0, 20.0], [-20.0, 20.0]), 0);
    let [x, y] = w.at(b).unwrap();
    let mid = [(x + 100.0) / 2.0, y / 2.0];
    assert_eq!(w.cut([mid[0] - 40.0, mid[1] - 3.0], [mid[0] + 40.0, mid[1] + 3.0]), 1);
    assert_eq!(w.part(rope), Err(-13));
    for _ in 0..60 {
        w.step();
    }
    assert!(w.at(b).unwrap()[1] > 200.0);

    // Two hinged planks and a rod to the lower end.
    let mut w = world();
    let pin = w.body(Kind::Fixed, [0.0, 0.0], 0).unwrap();
    let planks = [0.0, 40.0].map(|x| {
        let p = w.body(Kind::Moving, [x, 0.0], 0).unwrap();
        w.block(p, [20.0, 0.0], [40.0, 6.0], 0, Material::default()).unwrap();
        p
    });
    w.join(Link::Hinge, pin, planks[0], [[0.0; 2]; 2]).unwrap();
    w.join(Link::Hinge, planks[0], planks[1], [[40.0, 0.0], [0.0; 2]]).unwrap();
    let ball = w.body(Kind::Moving, [100.0, 0.0], 0).unwrap();
    w.ball(ball, [0.0, 0.0], 8.0, Material::default()).unwrap();
    w.join(Link::Rod, planks[1], ball, [[40.0, 0.0], [0.0; 2]]).unwrap();
    for i in 0..1800 {
        w.step();
        // It whips about at first.
        let most = if i < 1500 { 3.0 } else { 0.5 };
        for (_, _, [p, q], length) in w.joints() {
            let gap = ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
            assert!((gap - length).abs() < most, "{gap} {length}");
        }
    }
    assert_eq!(w.joints().count(), 3);
    w.remove(planks[1]).unwrap();
    assert_eq!((w.joints().count(), w.at(planks[1])), (1, Err(-13)));
}

#[test]
fn a_body_turns_about_its_centre_of_mass() {
    // A bucket of three planks: the origin is where it was put, not the centre.
    let mut w = world();
    w.gravity = [0.0; 2];
    let b = w.body(Kind::Moving, [100.0, 100.0], 0).unwrap();
    for (at, size) in [([-20.0, 0.0], [4.0, 40.0]), ([20.0, 0.0], [4.0, 40.0]), ([0.0, 20.0], [44.0, 4.0])] {
        w.block(b, at, size, 0, Material::default()).unwrap();
    }
    assert_eq!(w.at(b).unwrap().map(f32::round), [100.0, 100.0]);
    w.set_speed(b, [0.0; 2], 32768).unwrap();
    for _ in 0..60 {
        w.step();
    }
    // Half a turn about a point 7.1 below its origin (less a little drag).
    let turned = w.turns(b).unwrap();
    assert!(turned.unsigned_abs() > 24000, "{turned}");
    let [x, y] = w.at(b).unwrap();
    let (cx, cy) = (100.0, 100.0 + 20.0 * 176.0 / 496.0);
    let far = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
    assert!((far - (cy - 100.0)).abs() < 0.2, "{far}");
    // What moves by itself pushes, and is not pushed.
    let mut w = world();
    let lift = w.body(Kind::Driven, [0.0, 0.0], 0).unwrap();
    w.block(lift, [0.0, 0.0], [100.0, 10.0], 0, Material::default()).unwrap();
    let load = w.body(Kind::Moving, [0.0, -15.0], 0).unwrap();
    w.block(load, [0.0, 0.0], [20.0, 20.0], 0, Material::default()).unwrap();
    w.set_speed(lift, [30.0, -60.0], 0).unwrap();
    for _ in 0..120 {
        w.step();
    }
    let ([x, y], [u, v]) = (w.at(lift).unwrap(), w.at(load).unwrap());
    assert!((x - 60.0).abs() < 0.1 && (y + 120.0).abs() < 0.1);
    assert!((u - x).abs() < 6.0 && (v - y + 15.0).abs() < 1.0, "{u} {v}");
}

#[test]
fn handles_and_room_are_checked() {
    let mut w = World::<2, 2, 4>::new([0.0; 2]);
    let a = w.body(Kind::Moving, [0.0; 2], 0).unwrap();
    let b = w.body(Kind::Moving, [0.0; 2], 0).unwrap();
    assert_eq!(w.body(Kind::Moving, [0.0; 2], 0), Err(-28));
    assert_eq!(w.join(Link::Rope, a, a, [[0.0; 2]; 2]), Err(-22));
    w.remove(a).unwrap();
    assert_eq!(w.ball(a, [0.0; 2], 1.0, Material::default()), Err(-13));
    let c = w.body(Kind::Fixed, [0.0; 2], 0).unwrap();
    assert_ne!(a, c);
    assert_eq!(w.ball(c, [0.0; 2], -1.0, Material::default()), Err(-22));
    assert_eq!(w.ball(c, [0.0; 2], 1.0, Material { density: 0.0, ..Material::default() }), Err(-22));
    // A body without a shape, and two on one spot, do no harm.
    w.ball(c, [0.0; 2], 5.0, Material::default()).unwrap();
    w.step();
    w.ball(b, [0.0; 2], 5.0, Material::default()).unwrap();
    for _ in 0..60 {
        w.step();
    }
    assert!(w.at(b).unwrap().iter().all(|v| v.is_finite()));
    w.clear();
    assert_eq!(w.at(b), Err(-13));
}

type Pool = Water<300, 3000, 1024>;
/// An open box 100 wide inside, 200 high, and `n` drops above its floor.
fn pool(liquid: Liquid, n: usize) -> (Box<Small>, Box<Pool>) {
    let mut w = world();
    let g = w.body(Kind::Fixed, [100.0, 200.0], 0).unwrap();
    for (from, to) in [([-53.0, -200.0], [-53.0, 3.0]), ([53.0, -200.0], [53.0, 3.0]), ([-56.0, 3.0], [56.0, 3.0])] {
        w.wall(g, from, to, 6.0, Material::default()).unwrap();
    }
    let mut water: Box<Pool> = Box::default();
    water.begin(liquid, [200.0, 220.0], 5.0).unwrap();
    for i in 0..n {
        water.pour([60.0 + (i % 10) as f32 * 5.0, 190.0 - (i / 10) as f32 * 5.0], [0.0; 2]).unwrap();
    }
    (w, water)
}
fn levels(water: &Pool) -> [f32; 4] {
    [0, 1, 2, 3].map(|k| {
        let x = 50.0 + k as f32 * 25.0;
        water.drops().iter().filter(|p| p[0] >= x && p[0] < x + 25.0).map(|p| 200.0 - p[1]).fold(0.0, f32::max)
    })
}

#[test]
fn water_finds_its_level_and_does_not_leak() {
    for n in [100, 200, 300] {
        let (mut w, mut water) = pool(Liquid::WATER, n);
        for _ in 0..600 {
            w.step();
            water.step(&mut w);
        }
        assert_eq!(water.within([49.0, 0.0], [151.0, 201.0]), n);
        let level = levels(&water);
        println!("{n}: {level:?}");
        // As much room as the drops stand for, level to about two drops.
        let full = n as f32 * 25.0 / 100.0;
        for h in level {
            assert!((h - full).abs() < 6.0, "{n}: {level:?} {full}");
        }
    }
}

#[test]
fn honey_is_slower_than_water() {
    // How far a heap in the corner has run along the floor.
    let run = |liquid| {
        let mut w = world();
        ground(&mut w, Material::default());
        let g = w.body(Kind::Fixed, [0.0, 0.0], 0).unwrap();
        w.wall(g, [7.0, 0.0], [7.0, 310.0], 6.0, Material::default()).unwrap();
        let mut water: Box<Pool> = Box::default();
        water.begin(liquid, [400.0, 310.0], 5.0).unwrap();
        for i in 0..200 {
            water.pour([13.0 + (i % 10) as f32 * 5.0, 297.0 - (i / 10) as f32 * 5.0], [0.0; 2]).unwrap();
        }
        [30, 60, 120].map(|n| {
            for _ in 0..n / 2 {
                w.step();
                water.step(&mut w);
            }
            let mut x: Vec<f32> = water.drops().iter().map(|p| p[0]).collect();
            x.sort_by(f32::total_cmp);
            x[x.len() * 9 / 10]
        })
    };
    let (water, honey) = (run(Liquid::WATER), run(Liquid::HONEY));
    println!("{water:?} {honey:?}");
    assert!(water[2] > honey[2] * 1.5);
}

#[test]
fn wood_floats_and_stone_sinks() {
    let rests = |density| {
        let (mut w, mut water) = pool(Liquid::WATER, 300);
        for _ in 0..200 {
            w.step();
            water.step(&mut w);
        }
        let b = w.body(Kind::Moving, [100.0, 80.0], 0).unwrap();
        w.ball(b, [0.0, 0.0], 12.0, Material { density, ..Material::default() }).unwrap();
        for _ in 0..600 {
            w.step();
            water.step(&mut w);
        }
        assert_eq!(water.drops().len(), 300);
        200.0 - w.at(b).unwrap()[1]
    };
    let (wood, stone) = (rests(0.4), rests(3.0));
    println!("{wood} {stone}");
    assert!(wood > 55.0 && stone < 16.0);
}

#[test]
fn the_same_again_every_time() {
    let run = || {
        let (mut w, mut water) = pool(Liquid::WATER, 150);
        let b = w.body(Kind::Moving, [90.0, 20.0], 3000).unwrap();
        w.block(b, [0.0, 0.0], [20.0, 12.0], 0, Material::default()).unwrap();
        for _ in 0..300 {
            w.step();
            water.step(&mut w);
        }
        (w.at(b).unwrap(), water.drops().to_vec())
    };
    assert!(run() == run() && STEP > 0.0);
}
