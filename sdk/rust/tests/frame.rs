//! The bytes on the wire, against sdk/include/kern_abi2.h.
use kern::graphics::{Align, Font, Frame, Matrix, Rect, Style, Texture};
use kern::input::{self, Click, Event, Phase, Press, Touch};
use kern::space::{Draw, Fog, Mesh, Pose, Scene, Vertex};
use kern::View;
mod support;
use support::{host, records};

#[test]
fn records_match_the_header() {
    let mut words = [0; 128];
    let mut f = Frame::new(&mut words, 0x102030);
    let t = f.transform(&Matrix::translate(3, -4)).unwrap();
    let layer = f.layer(Rect::new(1, 2, 3, 4), 128, None, 77).unwrap();
    let inner = f.layer(Rect::new(0, 0, 1, 1), 255, Some(layer), 0).unwrap();
    let style = Style {
        alpha: 9,
        clip: Rect::new(-1, 5, 6, 7),
        layer: Some(inner),
        transform: Some(t),
        node: 0xabcd,
    };
    f.fill_with(Rect::new(-2, 8, 9, 10), 0xff00aa, 13, &style).unwrap();
    let texture = Texture::rgb565(1, 1, &[0]).unwrap();
    f.image(texture.id(), Rect::new(1, 2, 3, 4), Rect::new(5, 6, 7, 8)).unwrap();
    let font = Font { size: 24, color: 0xffd561, align: Align::Right };
    f.text(Rect::new(0, 0, 100, 30), "深a", font).unwrap();
    assert_eq!(f.bytes(), 8 + 32 + 24 * 2 + 40 + 48 + 48);
    f.submit(View(1)).unwrap();
    host(|h| {
        let r = records(&h.frame);
        assert_eq!(r[0], [1 | 8 << 16, 0x102030]);
        assert_eq!(r[1][..2], [2 | 32 << 16, 1]);
        assert_eq!(r[1][2..], [65536, 0, 0, 65536, 3 << 16, (-4i32 << 16) as u32]);
        assert_eq!(r[2], [3 | 24 << 16, 1, 1 | 2 << 16, 3 | 4 << 16, 128, 77]);
        assert_eq!(r[3][1], 2 | 1 << 16);
        assert_eq!(
            r[4],
            [4 | 40 << 16, 2 | 1 << 16, 0xffff | 5 << 16, 6 | 7 << 16, 0xabcd, 0xff00aa, 9,
             0xfffe | 8 << 16, 9 | 10 << 16, 13]
        );
        assert_eq!(r[5][0], 5 | 48 << 16);
        assert_eq!(r[5][7..], [5 | 6 << 16, 7 | 8 << 16, 1 | 2 << 16, 3 | 4 << 16, 1]);
        assert_eq!(r[6][0], 6 | 48 << 16);
        assert_eq!(r[6][9..], [24 | 4 << 16, 2, 0x61b1b7e6]);
    });
}

#[test]
fn scenes_match_the_header() {
    let mesh = Mesh::new(&[Vertex::default(); 3], &[0, 1, 2]).unwrap();
    let mut words = [0; 128];
    let mut f = Frame::new(&mut words, 0);
    let clear = Scene { sky: Some((1, 2)), ..Scene::new(40, 30) };
    let fog = Some(Fog { color: 0x8090a0, start: 2.0, end: 9.0 });
    for scene in [clear, Scene { fog, sky: None, ..clear }] {
        f.scene(Rect::new(1, 2, 3, 4), &scene, &Style::default()).unwrap();
        for color in [5, 6] {
            f.mesh(&Draw { color, ..Draw::new(mesh.id(), Pose::at(7.0, 0.0, 0.0)) }).unwrap();
        }
    }
    f.submit(View(1)).unwrap();
    host(|h| {
        let r = records(&h.frame);
        let one = 1f32.to_bits();
        for (r, flags, fog) in [(r[1], 0, [0; 3]), (r[2], 3, [0x8090a0, 2f32.to_bits(), 9f32.to_bits()])] {
            assert_eq!(r[0], 8 | (88 + 2 * 64) << 16);
            assert_eq!(r[7..11], [1 | 2 << 16, 3 | 4 << 16, 40 | 30 << 16, 2 | flags << 16]);
            assert_eq!([r[5], r[11]], if flags == 0 { [2, 1] } else { [0, 0] });
            assert_eq!(r[12..15], [40f32.to_bits(), 40f32.to_bits(), 0.1f32.to_bits()]);
            assert_eq!(r[18], 0.35f32.to_bits());
            assert_eq!(r[19..22], fog);
            assert_eq!(r[24], 5);
            assert_eq!(r[40], 6);
            assert_eq!(r[26..30], [one, 0, 0, 7f32.to_bits()]);
        }
    });
}

/// On its side a frame has x running up the view and y to the right.
#[test]
fn a_frame_on_its_side() {
    use kern::graphics::turned;
    const W: i32 = 480;
    let whole = |v: f32| v.to_bits();
    let mesh = Mesh::new(&[Vertex::default(); 3], &[0, 1, 2]).unwrap();
    let texture = Texture::rgb565(1, 1, &[0]).unwrap();
    let mut words = [0; 200];
    let mut f = Frame::new(&mut words, 0);
    f.sideways(W as u16).unwrap();
    f.fill(Rect::new(10, 20, 30, 40), 1).unwrap();
    f.image(texture.id(), Rect::new(0, 0, 1, 1), Rect::new(5, 6, 7, 8)).unwrap();
    let t = Some(f.transform(&Matrix::translate(3, 4)).unwrap());
    f.fill_with(Rect::new(0, 0, 1, 2), 1, 0, &Style { transform: t, clip: Rect::new(10, 20, 30, 40), ..Style::default() }).unwrap();
    let scene = Scene { light: [0.1, 0.2, 0.3], tall: 2.0, focal: 5.0, ..Scene::new(40, 30) };
    f.scene(Rect::new(0, 0, 80, 60), &Scene { sky: None, ..scene }, &Style::default()).unwrap();
    let pose = Pose([1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0]);
    f.mesh(&Draw::new(mesh.id(), pose)).unwrap();
    f.scene(Rect::new(0, 0, 80, 60), &Scene { sky: Some((1, 2)), ..scene }, &Style::default()).unwrap();
    f.image_lying(texture.id(), Rect::new(0, 0, 1, 1), Rect::new(10, 20, 30, 40), 0, &Style::default()).unwrap();
    f.submit(View(1)).unwrap();
    // The first pixel of the box, and where a finger on it is reported.
    assert_eq!(turned(W, 20, W - 1 - 10), (10, 20));
    host(|h| {
        let r = records(&h.frame);
        let one = 65536u32;
        assert_eq!(r[1][2..], [0, one.wrapping_neg(), one, 0, 0, 480 << 16]);
        assert_eq!(r[2][1], 0);
        assert_eq!(r[2][7..9], [20 | 440 << 16, 40 | 30 << 16]);
        assert_eq!((r[3][1], r[3][7]), (1 << 16, 5 | 6 << 16));
        assert_eq!(r[4][2..], [0, one.wrapping_neg(), one, 0, 4 << 16, 477 << 16]);
        assert_eq!(r[5][1..4], [2 << 16, 20 | 440 << 16, 40 | 30 << 16]);
        let s = &r[6];
        assert_eq!((s[1], s[7], s[8], s[9]), (0, 400 << 16, 60 | 80 << 16, 30 | 40 << 16));
        assert_eq!(s[12..14], [whole(10.0), whole(5.0)]);
        assert_eq!(s[15..18], [whole(-0.2), whole(0.1), whole(0.3)]);
        assert_eq!(s[26..34], [-5.0f32, -6.0, -7.0, -8.0, 1.0, 2.0, 3.0, 4.0].map(whole));
        assert_eq!((r[8][1], r[8][7], r[8][8]), (0, 20 | 440 << 16, 40 | 30 << 16));
        // A sky only goes down the picture, so that one is turned as a picture.
        assert_eq!((r[7][1], r[7][9]), (1 << 16, 40 | 30 << 16));
    });
}

#[test]
fn textures_check_sizes_and_free_themselves() {
    assert_eq!(Texture::rgb565(2, 2, &[0; 3]), Err(-22));
    assert_eq!(Texture::rgb565_a8(2, 2, &[0; 8]), Err(-22));
    assert_eq!(Texture::index8(2, 2, &[0; 4]), Err(-22));
    assert_eq!(Texture::a8(0, 2, &[]), Err(-22));
    let mut t = Texture::index8(2, 2, &[0; 1028]).unwrap();
    assert_eq!(t.update(Rect::new(1, 1, 1, 1), &[3; 1025]), Ok(()));
    assert_eq!(t.update(Rect::new(1, 1, 1, 1), &[3]), Err(-22));
    assert_eq!(t.update(Rect::new(1, 1, 2, 1), &[3; 1026]), Err(-22));
    assert_eq!(t.update(Rect::new(-1, 1, 1, 1), &[3; 1025]), Err(-22));
    assert_eq!(host(|h| h.live_textures.len()), 1);
    drop(t);
    assert_eq!(host(|h| h.live_textures.len()), 0);
}

#[test]
fn events_drain_in_order() {
    host(|h| {
        h.events = (0..20).map(|i| [i, 2 | 3 << 16, i, -i, 1]).collect();
        h.events.push([5, 5, 1, 2, 9810]);
        h.events.push([5, 99, 0, 0, 0]);
        h.events.push([5, 6, 4, 0, 0]);
    });
    let mut seen = vec![];
    input::drain(|e| seen.push(e)).unwrap();
    assert_eq!(seen.len(), 22);
    assert!(matches!(seen[19], Event::Touch(Touch {
        at: 19, view: View(3), finger: 1, phase: Phase::Move, x: 19, y: -19 })));
    assert_eq!(seen[20], Event::Accel { at: 5, x: 1, y: 2, z: 9810 });
    assert_eq!(seen[21], Event::Lost(4));
}

#[test]
fn press_release_and_drag() {
    let hit = |x: i32, _| (0..100).contains(&x).then_some(x / 50);
    let mut p = Press::new();
    let mut go = |phase, finger, x| {
        p.touch(&Touch { at: 0, view: View(1), finger, phase, x, y: 0 }, hit)
    };
    assert_eq!(go(Phase::Down, 0, 200), Click::Pass);
    assert_eq!(go(Phase::Down, 0, 45), Click::Held);
    assert_eq!(go(Phase::Move, 0, 48), Click::Held);
    assert_eq!(go(Phase::Up, 1, 45), Click::Pass);
    assert_eq!(go(Phase::Up, 0, 44), Click::Clicked(0));
    assert_eq!(go(Phase::Up, 0, 44), Click::Pass);
    // Released on the neighbour, and dragged away and back.
    go(Phase::Down, 0, 45);
    assert_eq!(go(Phase::Up, 0, 55), Click::Held);
    go(Phase::Down, 0, 45);
    go(Phase::Move, 0, 90);
    assert_eq!(go(Phase::Up, 0, 45), Click::Held);
    go(Phase::Down, 0, 45);
    go(Phase::Cancel, 0, 45);
    assert_eq!(go(Phase::Up, 0, 45), Click::Pass);
}

/// At any scale a point lands where the view's own size would put it, and an
/// enlarged picture reaches at least one of its pixels beyond the view.
#[test]
fn scenes_fit_a_view_at_any_scale() {
    for (w, h) in [(336u16, 480u16), (212, 520)] {
        for step in 1..=20 {
            let scale = step as f32 / 10.0;
            let focal = h as f32 * 0.8;
            let (scene, at) = Scene::fit(w, h, scale, focal);
            assert_eq!((scene.near, at.w as i32 + 2 * at.x as i32), (0.1, w as i32));
            assert_eq!(at.h as i32 + 2 * at.y as i32, h as i32);
            assert!(scene.size.0 <= 1024 && scene.size.1 <= 1024);
            assert!((scene.size.0 as f32 / at.w as f32 - scale).abs() < 0.01);
            assert_eq!(scene.smooth, step != 10);
            assert!(step == 10 || -at.x as f32 * scale >= 0.999);
            let p = scene.project([1.5, -2.0, 6.0], at.w, at.h).unwrap();
            let x = p[0] as f32 / 65536.0 + at.x as f32 - (w as f32 / 2.0 + focal * 0.25);
            let y = p[1] as f32 / 65536.0 + at.y as f32 - (h as f32 / 2.0 + focal / 3.0);
            assert!(x.abs() < 0.01 && y.abs() < 0.01, "{w} {h} {scale}: {x} {y}");
        }
    }
    assert_eq!(Scene::fit(336, 480, 0.5, 1.0).0.size, (170, 242));
    assert_eq!(Scene::fit(212, 520, 0.0, 1.0).0.size, Scene::fit(212, 520, 0.1, 1.0).0.size);
}
