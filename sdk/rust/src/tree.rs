//! Optional scene tree. Children move, fade and disappear with their parent.
//!
//! The tree lives entirely in the guest: `draw` flattens it into ordinary
//! draws that carry a node id, and tells a debug kernel who each node's parent
//! is. The host never learns about it otherwise.
use crate::graphics::{Font, Frame, Matrix, Rect, Style, TextureId, ONE};

const NONE: u16 = u16::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// No free node.
    Full,
    /// The node was removed, or never belonged to this tree.
    Stale,
    /// A node cannot become its own descendant.
    Cycle,
    /// Text longer than the tree's per-node capacity.
    TooLong,
}
impl From<Error> for i32 {
    fn from(e: Error) -> i32 {
        match e {
            Error::Full => -28,
            Error::Stale => -13,
            Error::Cycle => -40,
            Error::TooLong => -36,
        }
    }
}
type Result<T> = core::result::Result<T, Error>;

/// Becomes stale when its node is removed, even if the slot is reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeId(u32);
impl NodeId {
    /// The id draws carry and the debug kernel shows. Never zero.
    pub fn raw(self) -> u32 {
        self.0
    }
}

/// Placement relative to the parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Local {
    pub x: i32,
    pub y: i32,
    /// Size of the content and of the touch area. Children are not clipped.
    pub w: u16,
    pub h: u16,
    /// 16.16 fixed point, `ONE` is unscaled.
    pub scale_x: i32,
    pub scale_y: i32,
    /// Clockwise, 1/65536 turns. See `graphics::degrees`.
    pub rotation: i32,
    /// The point scale and rotation keep in place, from the top left corner.
    pub pivot: (i32, i32),
    /// Multiplies into everything beneath this node.
    pub alpha: u8,
    /// Hides this node and everything beneath it.
    pub visible: bool,
    /// `hit_test` can return this node. Set it on whatever should stop a touch.
    pub touch: bool,
}
impl Local {
    pub const fn new(x: i32, y: i32, w: u16, h: u16) -> Self {
        Self {
            x,
            y,
            w,
            h,
            scale_x: ONE,
            scale_y: ONE,
            rotation: 0,
            pivot: (0, 0),
            alpha: 255,
            visible: true,
            touch: false,
        }
    }
    pub const fn touchable(mut self) -> Self {
        self.touch = true;
        self
    }
    fn matrix(&self) -> Matrix {
        if self.rotation == 0 && self.scale_x == ONE && self.scale_y == ONE {
            return Matrix::translate(self.x, self.y);
        }
        let (px, py) = self.pivot;
        Matrix::translate(self.x + px, self.y + py)
            .then(&Matrix::scale_rotate(self.scale_x, self.scale_y, self.rotation))
            .then(&Matrix::translate(-px, -py))
    }
}

#[derive(Clone, Copy)]
enum Content<const T: usize> {
    None,
    /// Color, corner radius.
    Fill(u32, u16),
    Image(TextureId, Rect, u32),
    Text(Font, u8, [u8; T]),
}

#[derive(Clone, Copy)]
struct Node<const T: usize> {
    generation: u16,
    live: bool,
    /// The debug table is behind this node.
    announce: bool,
    /// The debug table has an entry for this node.
    known: bool,
    parent: u16,
    child: u16,
    /// Next sibling in paint order, or next free slot.
    next: u16,
    z: i16,
    name: &'static str,
    local: Local,
    content: Content<T>,
    // Derived by refresh().
    world: Matrix,
    alpha: u8,
    shown: bool,
}

/// N nodes, each with room for T bytes of text. Keep it in a static: 64 nodes
/// take about 10 KiB, more than the guest stack.
pub struct Tree<const N: usize, const T: usize = 32> {
    nodes: [Node<T>; N],
    free: u16,
    /// First root in paint order.
    root: u16,
    len: usize,
    dirty: bool,
    announce: bool,
}
impl<const N: usize, const T: usize> Default for Tree<N, T> {
    fn default() -> Self {
        Self::new()
    }
}
impl<const N: usize, const T: usize> Tree<N, T> {
    pub const fn new() -> Self {
        const {
            assert!(N > 0 && N < NONE as usize && T <= 255);
        }
        let mut nodes = [Node {
            generation: 0,
            live: false,
            announce: false,
            known: false,
            parent: NONE,
            child: NONE,
            next: NONE,
            z: 0,
            name: "",
            local: Local::new(0, 0, 0, 0),
            content: Content::None,
            world: Matrix::IDENTITY,
            alpha: 255,
            shown: true,
        }; N];
        let mut i = 0;
        while i + 1 < N {
            nodes[i].next = (i + 1) as u16;
            i += 1;
        }
        Self {
            nodes,
            free: 0,
            root: NONE,
            len: 0,
            dirty: true,
            announce: false,
        }
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    fn id(&self, i: usize) -> NodeId {
        NodeId((self.nodes[i].generation as u32) << 16 | (i as u32 + 1))
    }
    fn check(&self, id: NodeId) -> Result<usize> {
        let i = (id.0 as u16 as usize).wrapping_sub(1);
        match self.nodes.get(i) {
            Some(n) if n.live && self.id(i) == id => Ok(i),
            _ => Err(Error::Stale),
        }
    }

    /// Add a node above its existing siblings. `None` makes it a root.
    pub fn add(
        &mut self,
        parent: Option<NodeId>,
        name: &'static str,
        local: Local,
    ) -> Result<NodeId> {
        let parent = match parent {
            Some(p) => self.check(p)? as u16,
            None => NONE,
        };
        if self.free == NONE {
            return Err(Error::Full);
        }
        let i = self.free as usize;
        let node = &mut self.nodes[i];
        self.free = node.next;
        *node = Node {
            generation: node.generation,
            live: true,
            announce: true,
            known: false,
            parent,
            child: NONE,
            next: NONE,
            z: 0,
            name: if name.is_empty() { "node" } else { name },
            local,
            content: Content::None,
            ..*node
        };
        self.len += 1;
        self.announce = true;
        self.link(i);
        Ok(self.id(i))
    }
    pub fn fill(&mut self, id: NodeId, color: u32) -> Result<()> {
        self.set_content(id, Content::Fill(color, 0))
    }
    /// A fill with round corners. The touch area stays rectangular.
    pub fn round(&mut self, id: NodeId, color: u32, radius: u16) -> Result<()> {
        self.set_content(id, Content::Fill(color, radius))
    }
    /// `src` is scaled to the node's size. The tint only affects A8 textures.
    pub fn image(&mut self, id: NodeId, texture: TextureId, src: Rect, tint: u32) -> Result<()> {
        self.set_content(id, Content::Image(texture, src, tint))
    }
    pub fn text(&mut self, id: NodeId, text: &str, font: Font) -> Result<()> {
        let mut bytes = [0; T];
        bytes
            .get_mut(..text.len())
            .ok_or(Error::TooLong)?
            .copy_from_slice(text.as_bytes());
        self.set_content(id, Content::Text(font, text.len() as u8, bytes))
    }
    pub fn clear(&mut self, id: NodeId) -> Result<()> {
        self.set_content(id, Content::None)
    }
    fn set_content(&mut self, id: NodeId, content: Content<T>) -> Result<()> {
        let i = self.check(id)?;
        self.nodes[i].content = content;
        Ok(())
    }

    pub fn local(&self, id: NodeId) -> Result<&Local> {
        Ok(&self.nodes[self.check(id)?].local)
    }
    pub fn local_mut(&mut self, id: NodeId) -> Result<&mut Local> {
        let i = self.check(id)?;
        self.dirty = true;
        Ok(&mut self.nodes[i].local)
    }
    /// Hides or shows this node together with everything beneath it. The
    /// descendants keep their own setting.
    pub fn set_visible(&mut self, id: NodeId, visible: bool) -> Result<()> {
        self.local_mut(id)?.visible = visible;
        Ok(())
    }
    /// Whether the node and all of its ancestors are visible.
    pub fn is_shown(&mut self, id: NodeId) -> Result<bool> {
        let i = self.check(id)?;
        self.refresh();
        Ok(self.nodes[i].shown)
    }
    pub fn world(&mut self, id: NodeId) -> Result<Matrix> {
        let i = self.check(id)?;
        self.refresh();
        Ok(self.nodes[i].world)
    }
    pub fn name(&self, id: NodeId) -> Result<&'static str> {
        Ok(self.nodes[self.check(id)?].name)
    }
    pub fn rename(&mut self, id: NodeId, name: &'static str) -> Result<()> {
        let i = self.check(id)?;
        self.nodes[i].name = if name.is_empty() { "node" } else { name };
        self.touch_table(i);
        Ok(())
    }
    /// The live node behind an id that came back from the debug kernel.
    pub fn by_raw(&self, raw: u32) -> Option<NodeId> {
        self.check(NodeId(raw)).ok().map(|_| NodeId(raw))
    }
    /// The first node with this name, in paint order.
    pub fn find(&self, name: &str) -> Option<NodeId> {
        let mut at = self.root;
        while at != NONE {
            if self.nodes[at as usize].name == name {
                return Some(self.id(at as usize));
            }
            at = self.after(at, true);
        }
        None
    }
    pub fn parent(&self, id: NodeId) -> Result<Option<NodeId>> {
        let p = self.nodes[self.check(id)?].parent;
        Ok((p != NONE).then(|| self.id(p as usize)))
    }
    /// Paint order among siblings: higher is in front, ties keep the order in
    /// which they were added or moved.
    pub fn set_z(&mut self, id: NodeId, z: i16) -> Result<()> {
        let i = self.check(id)?;
        if self.nodes[i].z != z {
            self.unlink(i);
            self.nodes[i].z = z;
            self.link(i);
        }
        Ok(())
    }
    /// Move a node and everything beneath it. Its `Local` is kept, so it is
    /// now relative to the new parent.
    pub fn reparent(&mut self, id: NodeId, parent: Option<NodeId>) -> Result<()> {
        let i = self.check(id)?;
        let parent = match parent {
            Some(p) => self.check(p)? as u16,
            None => NONE,
        };
        let mut at = parent;
        while at != NONE {
            if at as usize == i {
                return Err(Error::Cycle);
            }
            at = self.nodes[at as usize].parent;
        }
        self.unlink(i);
        self.nodes[i].parent = parent;
        self.link(i);
        self.touch_table(i);
        Ok(())
    }
    /// Remove a node and everything beneath it.
    pub fn remove(&mut self, id: NodeId) -> Result<()> {
        let top = self.check(id)?;
        self.unlink(top);
        // Free leaves first, climbing back up until the top is gone.
        let mut i = top;
        loop {
            while self.nodes[i].child != NONE {
                i = self.nodes[i].child as usize;
            }
            if self.nodes[i].known {
                let _ = crate::debug::remove(self.id(i).raw());
            }
            let node = &mut self.nodes[i];
            let (parent, next) = (node.parent, node.next);
            node.live = false;
            node.announce = false;
            node.next = NONE;
            self.len -= 1;
            // A slot whose generations ran out is retired, never revived.
            if node.generation < u16::MAX {
                node.generation += 1;
                node.next = self.free;
                self.free = i as u16;
            }
            if i == top {
                return Ok(());
            }
            self.nodes[parent as usize].child = next;
            i = parent as usize;
        }
    }

    fn touch_table(&mut self, i: usize) {
        self.nodes[i].announce = true;
        self.announce = true;
    }
    fn head(&mut self, parent: u16) -> &mut u16 {
        if parent == NONE {
            &mut self.root
        } else {
            &mut self.nodes[parent as usize].child
        }
    }
    fn link(&mut self, i: usize) {
        self.dirty = true;
        let (parent, z) = (self.nodes[i].parent, self.nodes[i].z);
        let (mut before, mut at) = (NONE, *self.head(parent));
        while at != NONE && self.nodes[at as usize].z <= z {
            before = at;
            at = self.nodes[at as usize].next;
        }
        self.nodes[i].next = at;
        if before == NONE {
            *self.head(parent) = i as u16;
        } else {
            self.nodes[before as usize].next = i as u16;
        }
    }
    fn unlink(&mut self, i: usize) {
        self.dirty = true;
        let (parent, next) = (self.nodes[i].parent, self.nodes[i].next);
        let mut at = *self.head(parent);
        if at as usize == i {
            *self.head(parent) = next;
        } else {
            while self.nodes[at as usize].next as usize != i {
                at = self.nodes[at as usize].next;
            }
            self.nodes[at as usize].next = next;
        }
        self.nodes[i].next = NONE;
    }
    /// The next node in paint order: parents before children, siblings by z.
    fn after(&self, at: u16, descend: bool) -> u16 {
        let mut node = &self.nodes[at as usize];
        if descend && node.child != NONE {
            return node.child;
        }
        while node.next == NONE {
            if node.parent == NONE {
                return NONE;
            }
            node = &self.nodes[node.parent as usize];
        }
        node.next
    }
    fn refresh(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let mut at = self.root;
        while at != NONE {
            let node = self.nodes[at as usize];
            let (world, alpha, shown) = if node.parent == NONE {
                (Matrix::IDENTITY, 255, true)
            } else {
                let p = &self.nodes[node.parent as usize];
                (p.world, p.alpha, p.shown)
            };
            let out = &mut self.nodes[at as usize];
            out.world = world.then(&node.local.matrix());
            out.alpha = ((alpha as u32 * node.local.alpha as u32 + 127) / 255) as u8;
            out.shown = shown && node.local.visible;
            at = self.after(at, true);
        }
    }

    /// The frontmost shown node with `touch` set that contains the point.
    pub fn hit_test(&mut self, x: i32, y: i32) -> Option<NodeId> {
        self.refresh();
        let mut found = None;
        let mut at = self.root;
        while at != NONE {
            let node = &self.nodes[at as usize];
            if node.shown && node.local.touch && contains(node, x, y) {
                found = Some(at as usize);
            }
            at = self.after(at, node.shown);
        }
        found.map(|i| self.id(i))
    }

    /// Append every shown node to the frame. Returns the number of draws.
    pub fn draw(&mut self, frame: &mut Frame) -> crate::Result<usize> {
        self.refresh();
        if self.announce {
            self.announce_nodes()?;
        }
        let mut count = 0;
        let mut at = self.root;
        while at != NONE {
            let node = &self.nodes[at as usize];
            if node.shown && node.alpha > 0 && node.local.w > 0 && node.local.h > 0 {
                count += self.paint(at as usize, frame)? as usize;
            }
            at = self.after(at, node.shown);
        }
        Ok(count)
    }
    fn announce_nodes(&mut self) -> crate::Result<()> {
        let mut at = self.root;
        while at != NONE {
            let i = at as usize;
            let node = self.nodes[i];
            if node.announce {
                let parent = if node.parent == NONE {
                    0
                } else {
                    self.id(node.parent as usize).raw()
                };
                crate::debug::node(self.id(i).raw(), parent, node.name)?;
                self.nodes[i].announce = false;
                self.nodes[i].known = true;
            }
            at = self.after(at, true);
        }
        self.announce = false;
        Ok(())
    }
    fn paint(&self, i: usize, frame: &mut Frame) -> crate::Result<bool> {
        let node = &self.nodes[i];
        if matches!(node.content, Content::None) {
            return Ok(false);
        }
        let mut style = Style {
            alpha: node.alpha,
            node: self.id(i).raw(),
            ..Style::default()
        };
        let m = &node.world;
        let upright = m.b == 0 && m.c == 0;
        // Plain moves and scales need no transform record. Scaled text and
        // round corners do: glyphs and radii have to grow with the box.
        let stretches = !matches!(node.content, Content::Text(..) | Content::Fill(_, 1..));
        let dst = if upright && m.a > 0 && m.d > 0 && (stretches || (m.a == ONE && m.d == ONE)) {
            match place(m, node.local.w, node.local.h) {
                Some(dst) => dst,
                None => return Ok(false),
            }
        } else {
            style.transform = Some(frame.transform(m)?);
            Rect::new(0, 0, node.local.w, node.local.h)
        };
        match &node.content {
            Content::None => {}
            Content::Fill(color, radius) => frame.fill_with(dst, *color, *radius, &style)?,
            Content::Image(texture, src, tint) => {
                frame.image_with(*texture, *src, dst, *tint, &style)?
            }
            Content::Text(font, len, bytes) => {
                let text = core::str::from_utf8(&bytes[..*len as usize]).map_err(|_| -22)?;
                if text.is_empty() {
                    return Ok(false);
                }
                frame.text_with(dst, text, *font, &style)?
            }
        }
        Ok(true)
    }
}

/// Round both edges, not the size, so neighbours never leave a gap.
/// None when nothing is left or the box is out of the coordinate range.
fn place(m: &Matrix, w: u16, h: u16) -> Option<Rect> {
    let edge = |t: i32, s: i32, v: u16| (t as i64 + s as i64 * v as i64 + 0x8000) >> 16;
    let (x, y) = (edge(m.tx, m.a, 0), edge(m.ty, m.d, 0));
    let (w, h) = (edge(m.tx, m.a, w) - x, edge(m.ty, m.d, h) - y);
    if w <= 0 || h <= 0 {
        return None;
    }
    Some(Rect::new(
        x.try_into().ok()?,
        y.try_into().ok()?,
        w.try_into().ok()?,
        h.try_into().ok()?,
    ))
}
/// Test the pixel centre in the node's own space, without dividing.
fn contains<const T: usize>(node: &Node<T>, x: i32, y: i32) -> bool {
    let m = &node.world;
    let mul = |p: i32, q: i64| (p as i64).saturating_mul(q);
    let (dx, dy) = (
        ((x as i64) << 16) + 0x8000 - m.tx as i64,
        ((y as i64) << 16) + 0x8000 - m.ty as i64,
    );
    let det = (mul(m.a, m.d as i64) - mul(m.b, m.c as i64)) >> 16;
    let inside = |v: i64, size: u16| {
        let (v, det) = if det < 0 { (-(v >> 16), -det) } else { (v >> 16, det) };
        // v is size * det when the point is on the far edge.
        det > 0 && v >= 0 && v < det * size as i64
    };
    inside(mul(m.d, dx).saturating_sub(mul(m.c, dy)), node.local.w)
        && inside(mul(m.a, dy).saturating_sub(mul(m.b, dx)), node.local.h)
}
