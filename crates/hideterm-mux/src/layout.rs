//! How a tab's panes share its area: a tree of splits.
//!
//! The tree is plain data with no GUI types, so it can be tested here and,
//! later, live in a separate process with the panes.

use std::fmt;

/// Identifies a pane within a [`Layout`]. The UI hands these out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PaneId(pub u64);

impl fmt::Display for PaneId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "pane {}", self.0)
    }
}

/// Which way a split divides its area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Side by side, with a vertical divider.
    Horizontal,
    /// One above the other, with a horizontal divider.
    Vertical,
}

/// A direction to move focus or a divider in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl Direction {
    fn axis(self) -> Axis {
        match self {
            Self::Left | Self::Right => Axis::Horizontal,
            Self::Up | Self::Down => Axis::Vertical,
        }
    }

    fn sign(self) -> f32 {
        match self {
            Self::Left | Self::Up => -1.,
            Self::Right | Self::Down => 1.,
        }
    }
}

/// An area in the UI's units (pixels, usually).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    fn start(&self, axis: Axis) -> f32 {
        match axis {
            Axis::Horizontal => self.x,
            Axis::Vertical => self.y,
        }
    }

    fn len(&self, axis: Axis) -> f32 {
        match axis {
            Axis::Horizontal => self.width,
            Axis::Vertical => self.height,
        }
    }

    fn end(&self, axis: Axis) -> f32 {
        self.start(axis) + self.len(axis)
    }

    /// The part of this rect from `start` to `start + len` along `axis`.
    fn slice(&self, axis: Axis, start: f32, len: f32) -> Self {
        match axis {
            Axis::Horizontal => Self::new(start, self.y, len, self.height),
            Axis::Vertical => Self::new(self.x, start, self.width, len),
        }
    }

    /// Whether `point` (x, y) is inside.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
}

/// The smallest share of a split a pane can be resized down to.
const MIN_RATIO: f32 = 0.05;

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Pane(PaneId),
    Split {
        axis: Axis,
        /// Each child with its share of the split; the shares add up to 1.
        children: Vec<(Node, f32)>,
    },
}

impl Node {
    fn tree(&self) -> LayoutTree {
        match self {
            Self::Pane(id) => LayoutTree::Pane(*id),
            Self::Split { axis, children } => LayoutTree::Split(
                *axis,
                children
                    .iter()
                    .map(|(child, share)| (child.tree(), *share))
                    .collect(),
            ),
        }
    }

    fn contains(&self, pane: PaneId) -> bool {
        match self {
            Self::Pane(id) => *id == pane,
            Self::Split { children, .. } => children.iter().any(|(child, _)| child.contains(pane)),
        }
    }

    fn panes(&self, out: &mut Vec<PaneId>) {
        match self {
            Self::Pane(id) => out.push(*id),
            Self::Split { children, .. } => {
                for (child, _) in children {
                    child.panes(out);
                }
            }
        }
    }

    fn layout(&self, rect: Rect, gap: f32, out: &mut Vec<(PaneId, Rect)>) {
        match self {
            Self::Pane(id) => out.push((*id, rect)),
            Self::Split { axis, children } => {
                for (child, child_rect) in split_rects(*axis, children, rect, gap) {
                    child.layout(child_rect, gap, out);
                }
            }
        }
    }

    fn dividers(&self, rect: Rect, gap: f32, path: &mut Vec<usize>, out: &mut Vec<Divider>) {
        let Self::Split { axis, children } = self else {
            return;
        };
        let rects: Vec<_> = split_rects(*axis, children, rect, gap).collect();
        for (i, (child, child_rect)) in rects.iter().enumerate() {
            if i + 1 < rects.len() {
                let start = child_rect.end(*axis);
                out.push(Divider {
                    axis: *axis,
                    rect: rect.slice(*axis, start, gap),
                    split: SplitPath(path.clone()),
                    index: i,
                    parent: rect,
                });
            }
            path.push(i);
            child.dividers(*child_rect, gap, path, out);
            path.pop();
        }
    }

    /// Removes `pane`. Returns whether this node is now empty.
    fn remove(&mut self, pane: PaneId) -> bool {
        match self {
            Self::Pane(id) => *id == pane,
            Self::Split { children, .. } => {
                let Some(i) = children.iter().position(|(child, _)| child.contains(pane)) else {
                    return false;
                };
                if children[i].0.remove(pane) {
                    let (_, share) = children.remove(i);
                    // The freed share goes to the neighbor that grew into it.
                    let neighbor = i.saturating_sub(1).min(children.len().saturating_sub(1));
                    if let Some((_, neighbor_share)) = children.get_mut(neighbor) {
                        *neighbor_share += share;
                    }
                }
                match children.len() {
                    0 => true,
                    1 => {
                        *self = children.pop().expect("one child").0;
                        false
                    }
                    _ => false,
                }
            }
        }
    }

    /// Splits `target` along `axis`, putting `new` after it.
    fn split(&mut self, target: PaneId, axis: Axis, new: PaneId) -> bool {
        match self {
            Self::Pane(id) if *id == target => {
                *self = Self::Split {
                    axis,
                    children: vec![(Self::Pane(target), 0.5), (Self::Pane(new), 0.5)],
                };
                true
            }
            Self::Pane(_) => false,
            Self::Split {
                axis: split_axis,
                children,
            } => {
                let Some(i) = children
                    .iter()
                    .position(|(child, _)| child.contains(target))
                else {
                    return false;
                };
                if *split_axis == axis && children[i].0 == Self::Pane(target) {
                    // Same direction: a new sibling sharing the target's space.
                    let half = children[i].1 / 2.;
                    children[i].1 = half;
                    children.insert(i + 1, (Self::Pane(new), half));
                    true
                } else {
                    children[i].0.split(target, axis, new)
                }
            }
        }
    }

    fn node_at_mut(&mut self, path: &[usize]) -> Option<&mut Self> {
        match path.split_first() {
            None => Some(self),
            Some((&i, rest)) => match self {
                Self::Split { children, .. } => children.get_mut(i)?.0.node_at_mut(rest),
                Self::Pane(_) => None,
            },
        }
    }

    /// The path to the innermost split along `axis` that holds `pane`, with
    /// the index of the child holding it.
    fn enclosing_split(&self, pane: PaneId, axis: Axis, path: &mut Vec<usize>) -> Option<usize> {
        let Self::Split {
            axis: split_axis,
            children,
        } = self
        else {
            return None;
        };
        let i = children
            .iter()
            .position(|(child, _)| child.contains(pane))?;
        path.push(i);
        if let Some(found) = children[i].0.enclosing_split(pane, axis, path) {
            return Some(found);
        }
        path.pop();
        (*split_axis == axis).then_some(i)
    }

    fn equalize(&mut self) {
        if let Self::Split { children, .. } = self {
            let share = 1. / children.len() as f32;
            for (child, child_share) in children {
                *child_share = share;
                child.equalize();
            }
        }
    }
}

/// Lays the children of a split out in `rect`, `gap` apart.
fn split_rects(
    axis: Axis,
    children: &[(Node, f32)],
    rect: Rect,
    gap: f32,
) -> impl Iterator<Item = (&Node, Rect)> {
    let gaps = gap * children.len().saturating_sub(1) as f32;
    let space = (rect.len(axis) - gaps).max(0.);
    let mut start = rect.start(axis);
    let last = children.len().saturating_sub(1);
    children.iter().enumerate().map(move |(i, (child, share))| {
        // The last child takes what is left, so rounding leaves no gap.
        let len = if i == last {
            (rect.end(axis) - start).max(0.)
        } else {
            (space * share).round()
        };
        let child_rect = rect.slice(axis, start, len);
        start += len + gap;
        (child, child_rect)
    })
}

/// Which split a [`Divider`] belongs to: child indices from the root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitPath(Vec<usize>);

/// The line between two panes of a split, which the user can drag.
#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    /// The axis of the split: [`Axis::Horizontal`] dividers are vertical lines.
    pub axis: Axis,
    pub rect: Rect,
    split: SplitPath,
    /// The divider sits after this child.
    index: usize,
    /// The area of the whole split.
    parent: Rect,
}

/// A split tree to build a [`Layout`] from: a pane, or children with their
/// shares of the space.
#[derive(Clone, Debug, PartialEq)]
pub enum LayoutTree {
    Pane(PaneId),
    Split(Axis, Vec<(LayoutTree, f32)>),
}

impl LayoutTree {
    fn into_node(self) -> Node {
        match self {
            Self::Pane(id) => Node::Pane(id),
            Self::Split(axis, children) => {
                let total: f32 = children.iter().map(|(_, share)| share.max(0.)).sum();
                let count = children.len().max(1) as f32;
                let mut children: Vec<(Node, f32)> = children
                    .into_iter()
                    .map(|(child, share)| {
                        let share = if total > 0. {
                            share.max(0.) / total
                        } else {
                            1. / count
                        };
                        (child.into_node(), share)
                    })
                    .collect();
                if children.len() == 1 {
                    return children.pop().expect("one child").0;
                }
                Node::Split { axis, children }
            }
        }
    }
}

/// The panes of a tab, how they are split, and which one has focus.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    root: Node,
    focused: PaneId,
    /// A pane temporarily filling the whole tab.
    zoomed: Option<PaneId>,
}

impl Layout {
    /// A layout with a single pane.
    pub fn new(pane: PaneId) -> Self {
        Self {
            root: Node::Pane(pane),
            focused: pane,
            zoomed: None,
        }
    }

    /// A layout split as `tree` is, with `focused` having focus (the first
    /// pane, if it is not in the tree).
    pub fn from_tree(tree: LayoutTree, focused: PaneId) -> Self {
        let root = tree.into_node();
        let mut panes = Vec::new();
        root.panes(&mut panes);
        let focused = if panes.contains(&focused) {
            focused
        } else {
            panes[0]
        };
        Self {
            root,
            focused,
            zoomed: None,
        }
    }

    /// How the panes are split, to keep the layout and build it again with
    /// [`from_tree`](Self::from_tree).
    pub fn tree(&self) -> LayoutTree {
        self.root.tree()
    }

    /// The panes, in reading order (left to right, top to bottom).
    pub fn panes(&self) -> Vec<PaneId> {
        let mut panes = Vec::new();
        self.root.panes(&mut panes);
        panes
    }

    pub fn len(&self) -> usize {
        self.panes().len()
    }

    /// Always `false`: a layout keeps at least one pane.
    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn contains(&self, pane: PaneId) -> bool {
        self.root.contains(pane)
    }

    pub fn focused(&self) -> PaneId {
        self.focused
    }

    /// Gives `pane` focus, if it is in this layout.
    pub fn focus(&mut self, pane: PaneId) {
        if self.contains(pane) {
            self.focused = pane;
            if self.zoomed.is_some_and(|zoomed| zoomed != pane) {
                self.zoomed = None;
            }
        }
    }

    /// Splits `target` in two along `axis`; `new` takes the right or bottom
    /// half and gets focus.
    pub fn split(&mut self, target: PaneId, axis: Axis, new: PaneId) {
        if self.root.split(target, axis, new) {
            self.focused = new;
            self.zoomed = None;
        }
    }

    /// Removes `pane`, giving its space to a neighbor. Returns `false`, and
    /// changes nothing, if it is the last pane: close the tab instead.
    pub fn remove(&mut self, pane: PaneId) -> bool {
        if !self.contains(pane) || self.root == Node::Pane(pane) {
            return false;
        }
        // Focus moves to the pane before it in reading order, or the one after.
        let panes = self.panes();
        let i = panes.iter().position(|&p| p == pane).expect("pane is here");
        let next = if i > 0 { panes[i - 1] } else { panes[1] };
        self.root.remove(pane);
        if self.focused == pane {
            self.focused = next;
        }
        if self.zoomed == Some(pane) {
            self.zoomed = None;
        }
        true
    }

    /// Where each pane goes in `area`, with `gap` between panes for the
    /// dividers. A zoomed pane takes the whole area.
    pub fn rects(&self, area: Rect, gap: f32) -> Vec<(PaneId, Rect)> {
        if let Some(zoomed) = self.zoomed {
            return vec![(zoomed, area)];
        }
        let mut out = Vec::new();
        self.root.layout(area, gap, &mut out);
        out
    }

    /// The dividers between panes in `area`, as laid out by [`Layout::rects`].
    pub fn dividers(&self, area: Rect, gap: f32) -> Vec<Divider> {
        let mut out = Vec::new();
        if self.zoomed.is_none() {
            self.root.dividers(area, gap, &mut Vec::new(), &mut out);
        }
        out
    }

    /// Moves `divider` so it starts at `position` (an x for side-by-side
    /// panes, a y for stacked ones), keeping every pane at least a sliver.
    pub fn drag_divider(&mut self, divider: &Divider, position: f32) {
        let Some(Node::Split { axis, children }) = self.root.node_at_mut(&divider.split.0) else {
            return;
        };
        let (i, axis) = (divider.index, *axis);
        if i + 1 >= children.len() {
            return;
        }
        let gaps = divider.rect.len(axis) * (children.len() - 1) as f32;
        let space = (divider.parent.len(axis) - gaps).max(1.);
        // Where the pair of children around the divider starts, in shares.
        let before: f32 = children[..i].iter().map(|(_, share)| share).sum();
        let pair = children[i].1 + children[i + 1].1;
        let offset = position - divider.parent.start(axis) - divider.rect.len(axis) * i as f32;
        let share = (offset / space - before).clamp(MIN_RATIO, pair - MIN_RATIO);
        children[i].1 = share;
        children[i + 1].1 = pair - share;
    }

    /// Grows (or shrinks) `pane` toward `direction` by `amount`, a share of
    /// the split it is in.
    pub fn resize(&mut self, pane: PaneId, direction: Direction, amount: f32) {
        let mut path = Vec::new();
        let axis = direction.axis();
        let Some(i) = self.root.enclosing_split(pane, axis, &mut path) else {
            return;
        };
        let Some(Node::Split { children, .. }) = self.root.node_at_mut(&path) else {
            return;
        };
        // Moving the divider on the side of `direction`, or the other one if
        // the pane is at that edge.
        let (a, b) = if direction.sign() > 0. && i + 1 < children.len() {
            (i, i + 1)
        } else if direction.sign() < 0. && i > 0 {
            (i - 1, i)
        } else if i + 1 < children.len() {
            (i, i + 1)
        } else {
            (i - 1, i)
        };
        let delta = amount * direction.sign();
        let pair = children[a].1 + children[b].1;
        let share = (children[a].1 + delta).clamp(MIN_RATIO, pair - MIN_RATIO);
        children[a].1 = share;
        children[b].1 = pair - share;
    }

    /// Gives every pane of each split the same share.
    pub fn equalize(&mut self) {
        self.root.equalize();
    }

    /// Makes the focused pane fill the tab, or puts it back.
    pub fn toggle_zoom(&mut self) {
        self.zoomed = match self.zoomed {
            Some(_) => None,
            None if self.len() > 1 => Some(self.focused),
            None => None,
        };
    }

    pub fn zoomed(&self) -> Option<PaneId> {
        self.zoomed
    }

    /// The pane next to `from` in `direction`, as laid out in `area`: the one
    /// across the nearest edge that overlaps it most.
    pub fn neighbor(&self, from: PaneId, direction: Direction, area: Rect) -> Option<PaneId> {
        let rects = {
            let mut out = Vec::new();
            self.root.layout(area, 0., &mut out);
            out
        };
        let (_, from_rect) = rects.iter().find(|(id, _)| *id == from)?;
        let axis = direction.axis();
        let cross = match axis {
            Axis::Horizontal => Axis::Vertical,
            Axis::Vertical => Axis::Horizontal,
        };
        let edge = if direction.sign() > 0. {
            from_rect.end(axis)
        } else {
            from_rect.start(axis)
        };
        rects
            .iter()
            .filter(|(id, _)| *id != from)
            .filter_map(|(id, rect)| {
                let facing = if direction.sign() > 0. {
                    rect.start(axis)
                } else {
                    rect.end(axis)
                };
                let distance = (facing - edge) * direction.sign();
                let overlap = rect.end(cross).min(from_rect.end(cross))
                    - rect.start(cross).max(from_rect.start(cross));
                (distance >= -0.5 && overlap > 0.).then_some((*id, distance, overlap))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then(b.2.total_cmp(&a.2)))
            .map(|(id, _, _)| id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::new(0., 0., 100., 100.);

    fn id(n: u64) -> PaneId {
        PaneId(n)
    }

    /// 1 | 2
    ///   | -
    ///   | 3
    fn three() -> Layout {
        let mut layout = Layout::new(id(1));
        layout.split(id(1), Axis::Horizontal, id(2));
        layout.split(id(2), Axis::Vertical, id(3));
        layout
    }

    #[test]
    fn splitting_shares_the_space_and_focuses_the_new_pane() {
        let layout = three();
        assert_eq!(layout.panes(), [id(1), id(2), id(3)]);
        assert_eq!(layout.focused(), id(3));
        assert_eq!(
            layout.rects(AREA, 0.),
            [
                (id(1), Rect::new(0., 0., 50., 100.)),
                (id(2), Rect::new(50., 0., 50., 50.)),
                (id(3), Rect::new(50., 50., 50., 50.)),
            ]
        );
    }

    #[test]
    fn splitting_the_same_way_adds_a_sibling() {
        let mut layout = Layout::new(id(1));
        layout.split(id(1), Axis::Horizontal, id(2));
        layout.split(id(2), Axis::Horizontal, id(3));
        let widths: Vec<f32> = layout
            .rects(AREA, 0.)
            .iter()
            .map(|(_, r)| r.width)
            .collect();
        assert_eq!(widths, [50., 25., 25.]);
        layout.equalize();
        let widths: Vec<f32> = layout
            .rects(Rect::new(0., 0., 90., 10.), 0.)
            .iter()
            .map(|(_, r)| r.width)
            .collect();
        assert_eq!(widths, [30., 30., 30.]);
    }

    #[test]
    fn gaps_leave_room_for_dividers() {
        let mut layout = Layout::new(id(1));
        layout.split(id(1), Axis::Horizontal, id(2));
        let rects = layout.rects(Rect::new(0., 0., 101., 10.), 1.);
        assert_eq!(rects[0].1, Rect::new(0., 0., 50., 10.));
        assert_eq!(rects[1].1, Rect::new(51., 0., 50., 10.));
        let dividers = layout.dividers(Rect::new(0., 0., 101., 10.), 1.);
        assert_eq!(dividers.len(), 1);
        assert_eq!(dividers[0].rect, Rect::new(50., 0., 1., 10.));
    }

    #[test]
    fn removing_a_pane_gives_its_space_back_and_moves_focus() {
        let mut layout = three();
        assert!(layout.remove(id(3)));
        assert_eq!(layout.focused(), id(2));
        assert_eq!(
            layout.rects(AREA, 0.)[1],
            (id(2), Rect::new(50., 0., 50., 100.))
        );
        assert!(layout.remove(id(1)));
        assert_eq!(layout.rects(AREA, 0.), [(id(2), AREA)]);
        assert!(!layout.remove(id(2)), "the last pane stays");
        assert!(!layout.remove(id(9)));
    }

    #[test]
    fn neighbors_are_found_by_position() {
        let layout = three();
        let n = |from, dir| layout.neighbor(id(from), dir, AREA);
        assert_eq!(n(1, Direction::Right), Some(id(2)));
        assert_eq!(n(3, Direction::Left), Some(id(1)));
        assert_eq!(n(2, Direction::Down), Some(id(3)));
        assert_eq!(n(3, Direction::Up), Some(id(2)));
        assert_eq!(n(1, Direction::Left), None);
        assert_eq!(n(2, Direction::Up), None);
    }

    #[test]
    fn resizing_moves_the_nearest_divider() {
        let mut layout = three();
        layout.resize(id(1), Direction::Right, 0.1);
        assert_eq!(layout.rects(AREA, 0.)[0].1.width, 60.);
        // The rightmost pane growing right moves the divider on its left.
        layout.resize(id(2), Direction::Right, 0.2);
        assert_eq!(layout.rects(AREA, 0.)[0].1.width, 80.);
        layout.resize(id(3), Direction::Up, 0.25);
        assert_eq!(layout.rects(AREA, 0.)[1].1.height, 25.);
        // Panes never vanish.
        layout.resize(id(1), Direction::Right, 5.);
        assert_eq!(layout.rects(AREA, 0.)[0].1.width, 95.);
    }

    #[test]
    fn dragging_a_divider_moves_it() {
        let mut layout = three();
        let dividers = layout.dividers(AREA, 0.);
        assert_eq!(dividers.len(), 2);
        layout.drag_divider(&dividers[0], 30.);
        assert_eq!(layout.rects(AREA, 0.)[0].1.width, 30.);
        let dividers = layout.dividers(AREA, 0.);
        layout.drag_divider(&dividers[1], 80.);
        assert_eq!(layout.rects(AREA, 0.)[1].1.height, 80.);
        layout.drag_divider(&dividers[1], 1000.);
        assert_eq!(layout.rects(AREA, 0.)[1].1.height, 95.);
    }

    #[test]
    fn zooming_shows_one_pane_until_focus_moves() {
        let mut layout = three();
        layout.focus(id(1));
        layout.toggle_zoom();
        assert_eq!(layout.rects(AREA, 0.), [(id(1), AREA)]);
        assert!(layout.dividers(AREA, 0.).is_empty());
        layout.focus(id(2));
        assert_eq!(layout.rects(AREA, 0.).len(), 3);

        let mut single = Layout::new(id(1));
        single.toggle_zoom();
        assert_eq!(single.zoomed(), None);
    }
}
