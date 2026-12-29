use kern::graphics::{degrees, Align, Font, Frame, Matrix, Rect, Texture, ONE};
use kern::tree::{Error, Local, NodeId, Tree};
use kern::View;
mod support;
use support::{draws, host, Draw};

const FONT: Font = Font {
    size: 16,
    color: 0xffffff,
    align: Align::Center,
};
fn paint<const N: usize>(tree: &mut Tree<N>) -> Vec<Draw> {
    let mut words = [0; 1024];
    let mut frame = Frame::new(&mut words, 0);
    let count = tree.draw(&mut frame).unwrap();
    frame.submit(View(1)).unwrap();
    let out = draws();
    assert_eq!(out.len(), count);
    out
}
fn fill<const N: usize>(
    tree: &mut Tree<N>,
    parent: Option<NodeId>,
    name: &'static str,
    local: Local,
) -> NodeId {
    let id = tree.add(parent, name, local).unwrap();
    tree.fill(id, 0x112233).unwrap();
    id
}

#[test]
fn hiding_a_node_hides_everything_beneath_it() {
    let mut t = Tree::<8>::new();
    let ui = t.add(None, "ui", Local::new(0, 0, 100, 100)).unwrap();
    let panel = fill(&mut t, Some(ui), "panel", Local::new(10, 10, 80, 80));
    let button = fill(&mut t, Some(panel), "button", Local::new(5, 5, 20, 10).touchable());
    t.local_mut(button).unwrap().alpha = 255;
    let other = fill(&mut t, None, "other", Local::new(0, 0, 5, 5));
    assert_eq!(paint(&mut t).len(), 3);
    assert_eq!(t.hit_test(16, 16), Some(button));

    let found = t.find("ui").unwrap();
    t.set_visible(found, false).unwrap();
    let left = paint(&mut t);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].node, other.raw());
    assert_eq!(t.hit_test(16, 16), None);
    assert!(!t.is_shown(button).unwrap() && t.local(button).unwrap().visible);

    // A child's own setting survives its parent being toggled.
    t.set_visible(button, false).unwrap();
    t.set_visible(ui, true).unwrap();
    assert_eq!(paint(&mut t).len(), 2);
}

#[test]
fn position_and_alpha_are_inherited() {
    let mut t = Tree::<8>::new();
    let a = fill(&mut t, None, "a", Local::new(10, 20, 4, 4));
    let b = fill(&mut t, Some(a), "b", Local::new(1, 2, 4, 4));
    let c = fill(&mut t, Some(b), "c", Local::new(100, 0, 6, 7));
    t.local_mut(a).unwrap().alpha = 128;
    t.local_mut(b).unwrap().alpha = 128;
    let out = paint(&mut t);
    assert_eq!(out[2].dst, [111, 22, 6, 7]);
    assert_eq!([out[0].alpha, out[1].alpha, out[2].alpha], [128, 64, 64]);
    t.local_mut(a).unwrap().x = -50;
    assert_eq!(paint(&mut t)[2].dst[0], 51);
    // Entirely transparent subtrees cost nothing.
    t.local_mut(b).unwrap().alpha = 0;
    assert_eq!(paint(&mut t).len(), 1);
    let _ = c;
}

#[test]
fn scale_and_rotation_are_inherited() {
    let mut t = Tree::<4>::new();
    let a = t.add(None, "a", Local::new(100, 100, 0, 0)).unwrap();
    let b = fill(&mut t, Some(a), "b", Local::new(10, 0, 20, 10).touchable());
    let l = t.local_mut(a).unwrap();
    (l.scale_x, l.scale_y) = (2 * ONE, 3 * ONE);
    let out = paint(&mut t);
    // An upright scale folds into the box, without a transform record.
    assert_eq!((out[0].dst, out[0].transform), ([120, 100, 40, 30], 0));

    let l = t.local_mut(a).unwrap();
    (l.scale_x, l.scale_y, l.rotation) = (ONE, ONE, degrees(90));
    let out = paint(&mut t);
    assert_eq!((out[0].dst, out[0].transform), ([0, 0, 20, 10], 1));
    // Clockwise quarter turn: +x points down, so b covers x 90..100, y 110..130.
    let m = t.world(b).unwrap();
    assert_eq!((m.tx, m.ty), (100 * ONE, 110 * ONE));
    assert_eq!((m.a, m.b, m.c, m.d), (0, ONE, -ONE, 0));
    assert_eq!(t.hit_test(95, 115), Some(b));
    assert_eq!(t.hit_test(105, 115), None);
    assert_eq!(t.hit_test(95, 131), None);
    // Round corners scale through a transform, and do not affect touches.
    t.round(b, 1, 5).unwrap();
    t.local_mut(a).unwrap().rotation = 0;
    assert_eq!(paint(&mut t)[0].transform, 0);
    assert_eq!(t.hit_test(110, 100), Some(b));
    t.local_mut(a).unwrap().scale_y = 2 * ONE;
    let out = paint(&mut t);
    assert_eq!((out[0].dst, out[0].transform), ([0, 0, 20, 10], 1));
    t.local_mut(a).unwrap().scale_y = ONE;
    // Mirrored and collapsed boxes.
    let l = t.local_mut(a).unwrap();
    (l.rotation, l.scale_x) = (0, -ONE);
    assert_eq!(t.hit_test(80, 105), Some(b));
    t.local_mut(a).unwrap().scale_x = 0;
    assert_eq!(t.hit_test(100, 105), None);
}

#[test]
fn pivot_stays_in_place() {
    let mut t = Tree::<2>::new();
    let a = fill(&mut t, None, "a", Local::new(50, 60, 20, 20));
    let l = t.local_mut(a).unwrap();
    l.pivot = (10, 10);
    l.rotation = degrees(37);
    l.scale_x = ONE / 2;
    let m = t.world(a).unwrap();
    let x = (m.a as i64 * 10 + m.c as i64 * 10 + m.tx as i64) as f64 / 65536.0;
    let y = (m.b as i64 * 10 + m.d as i64 * 10 + m.ty as i64) as f64 / 65536.0;
    assert!((x - 60.0).abs() < 0.01 && (y - 70.0).abs() < 0.01, "{x} {y}");
}

#[test]
fn siblings_sort_by_z_and_hits_are_front_to_back() {
    let mut t = Tree::<8>::new();
    let at = Local::new(0, 0, 10, 10).touchable();
    let a = fill(&mut t, None, "a", at);
    let child = fill(&mut t, Some(a), "child", at);
    let b = fill(&mut t, None, "b", at);
    let order = |t: &mut Tree<8>| paint(t).iter().map(|d| d.node).collect::<Vec<_>>();
    assert_eq!(order(&mut t), [a.raw(), child.raw(), b.raw()]);
    assert_eq!(t.hit_test(5, 5), Some(b));
    t.set_z(a, 1).unwrap();
    assert_eq!(order(&mut t), [b.raw(), a.raw(), child.raw()]);
    assert_eq!(t.hit_test(5, 5), Some(child));
    // A decoration in front does not swallow the touch.
    t.local_mut(child).unwrap().touch = false;
    assert_eq!(t.hit_test(5, 5), Some(a));
    // A high z only competes with siblings, never with the parent's level.
    t.set_z(child, i16::MIN).unwrap();
    assert_eq!(order(&mut t), [b.raw(), a.raw(), child.raw()]);
    assert_eq!(t.hit_test(10, 10), None);
    assert_eq!(t.hit_test(-1, 5), None);
}

#[test]
fn reparent_moves_the_subtree_and_refuses_cycles() {
    let mut t = Tree::<8>::new();
    let a = fill(&mut t, None, "a", Local::new(100, 0, 1, 1));
    let b = fill(&mut t, None, "b", Local::new(7, 0, 1, 1));
    let c = fill(&mut t, Some(b), "c", Local::new(1, 0, 1, 1));
    t.reparent(b, Some(a)).unwrap();
    assert_eq!(t.parent(b), Ok(Some(a)));
    assert_eq!(paint(&mut t)[2].dst[0], 108);
    assert_eq!(t.reparent(a, Some(c)), Err(Error::Cycle));
    assert_eq!(t.reparent(a, Some(a)), Err(Error::Cycle));
    assert_eq!(t.parent(a), Ok(None));
    assert_eq!(paint(&mut t).len(), 3);
    t.reparent(c, None).unwrap();
    assert_eq!(paint(&mut t)[2].dst[0], 1);
}

#[test]
fn removal_takes_the_subtree_and_leaves_stale_handles() {
    let mut t = Tree::<4>::new();
    let a = fill(&mut t, None, "a", Local::new(0, 0, 1, 1));
    let b = fill(&mut t, Some(a), "b", Local::new(0, 0, 1, 1));
    let c = fill(&mut t, Some(b), "c", Local::new(0, 0, 1, 1));
    let keep = fill(&mut t, Some(a), "keep", Local::new(0, 0, 1, 1));
    assert_eq!(t.add(None, "x", Local::new(0, 0, 1, 1)), Err(Error::Full));
    t.remove(b).unwrap();
    assert_eq!(t.len(), 2);
    let new = fill(&mut t, None, "new", Local::new(0, 0, 1, 1));
    for old in [b, c] {
        assert_ne!(old, new);
        assert_eq!(t.set_visible(old, true), Err(Error::Stale));
        assert_eq!(t.remove(old), Err(Error::Stale));
        assert_eq!(t.reparent(keep, Some(old)), Err(Error::Stale));
        assert_eq!(t.add(Some(old), "x", Local::new(0, 0, 1, 1)), Err(Error::Stale));
    }
    assert_eq!(t.find("c"), None);
    let nodes: Vec<_> = paint(&mut t).iter().map(|d| d.node).collect();
    assert_eq!(nodes, [a.raw(), keep.raw(), new.raw()]);
    t.remove(a).unwrap();
    t.remove(new).unwrap();
    assert!(t.is_empty() && paint(&mut t).is_empty());
    for _ in 0..4 {
        t.add(None, "x", Local::new(0, 0, 1, 1)).unwrap();
    }
}

#[test]
fn the_debug_table_follows_structure_only() {
    let table = || host(|h| std::mem::take(&mut h.nodes));
    let mut t = Tree::<4>::new();
    let a = fill(&mut t, None, "a", Local::new(0, 0, 1, 1));
    let b = fill(&mut t, Some(a), "b", Local::new(0, 0, 1, 1));
    // Hidden nodes are part of the table too.
    t.set_visible(a, false).unwrap();
    paint(&mut t);
    assert_eq!(
        table(),
        [(a.raw(), 0, "a".into()), (b.raw(), a.raw(), "b".into())]
    );
    t.set_visible(a, true).unwrap();
    t.local_mut(b).unwrap().x = 9;
    paint(&mut t);
    assert_eq!(table(), []);
    t.rename(b, "bb").unwrap();
    paint(&mut t);
    assert_eq!(table(), [(b.raw(), a.raw(), "bb".into())]);
    // Renamed but not yet redrawn: the kernel still has to forget it.
    t.rename(b, "c").unwrap();
    t.remove(a).unwrap();
    assert_eq!(table(), [(b.raw(), 0, "".into()), (a.raw(), 0, "".into())]);
    let never = t.add(None, "never", Local::new(0, 0, 1, 1)).unwrap();
    t.remove(never).unwrap();
    assert_eq!(table(), []);
}

#[test]
fn text_images_and_bad_boxes() {
    let mut t = Tree::<4, 8>::new();
    let texture = Texture::a8(2, 1, &[0, 255]).unwrap();
    let a = t.add(None, "a", Local::new(1, 2, 30, 40)).unwrap();
    assert_eq!(t.text(a, "123456789", FONT), Err(Error::TooLong));
    t.text(a, "深海12", FONT).unwrap();
    let b = t.add(None, "b", Local::new(0, 0, 4, 2)).unwrap();
    t.image(b, texture.id(), Rect::new(0, 0, 2, 1), 0xff0000).unwrap();
    let far = t.add(None, "far", Local::new(40000, 0, 4, 2)).unwrap();
    t.fill(far, 0).unwrap();
    let empty = t.add(None, "empty", Local::new(0, 0, 0, 2)).unwrap();
    t.fill(empty, 0).unwrap();
    let mut words = [0; 256];
    let mut frame = Frame::new(&mut words, 0);
    assert_eq!(t.draw(&mut frame), Ok(2));
    frame.submit(View(1)).unwrap();
    let out = draws();
    assert_eq!((out[0].op, out[0].text.as_str()), (6, "深海12"));
    assert_eq!((out[1].op, out[1].color), (5, 0xff0000));
    // A frame that is too small fails the draw rather than dropping nodes.
    let mut small = [0; 20];
    assert_eq!(t.draw(&mut Frame::new(&mut small, 0)), Err(-28));
}

#[test]
fn sine_is_accurate() {
    for i in 0..65536 {
        let m = Matrix::scale_rotate(ONE, ONE, i);
        let angle = i as f64 / 65536.0 * std::f64::consts::TAU;
        assert!((m.b as f64 / 65536.0 - angle.sin()).abs() < 1.5e-4, "{i}");
        assert!((m.a as f64 / 65536.0 - angle.cos()).abs() < 1.5e-4, "{i}");
    }
}
