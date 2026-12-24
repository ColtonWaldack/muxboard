//! Turns a tab's split tree into rectangles. All numbers are parts of the tab's area.

use crate::model::{Dir, Id, Node};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Where a split is. `path` leads to it from the root: 0 is the first child, 1 the second.
#[derive(Debug, Clone, PartialEq)]
pub struct Split {
    pub path: Vec<u8>,
    pub dir: Dir,
    pub ratio: f32,
    pub area: Rect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Up,
    Down,
}

/// Every pane in reading order, and every split.
pub fn places(root: &Node) -> (Vec<(Id, Rect)>, Vec<Split>) {
    fn walk(node: &Node, path: &[u8], area: Rect, panes: &mut Vec<(Id, Rect)>, splits: &mut Vec<Split>) {
        let Rect { x, y, w, h } = area;
        let (dir, ratio, a, b) = match node {
            Node::Leaf { pane } => return panes.push((*pane, area)),
            Node::Split { dir, ratio, a, b } => (*dir, *ratio, a, b),
        };
        splits.push(Split { path: path.to_vec(), dir, ratio, area });
        let (first, second) = match dir {
            Dir::Right => (Rect { w: w * ratio, ..area }, Rect { x: x + w * ratio, w: w * (1.0 - ratio), ..area }),
            Dir::Down => (Rect { h: h * ratio, ..area }, Rect { y: y + h * ratio, h: h * (1.0 - ratio), ..area }),
        };
        walk(a, &[path, &[0]].concat(), first, panes, splits);
        walk(b, &[path, &[1]].concat(), second, panes, splits);
    }
    let (mut panes, mut splits) = (vec![], vec![]);
    walk(root, &[], Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 }, &mut panes, &mut splits);
    (panes, splits)
}

/// The pane that touches `pane` on a side. Of several the top-most or left-most.
pub fn neighbour(root: &Node, pane: Id, side: Side) -> Option<Id> {
    const NEAR: f32 = 1e-4;
    let (panes, _) = places(root);
    let (_, from) = *panes.iter().find(|(id, _)| *id == pane)?;
    let across = matches!(side, Side::Left | Side::Right);
    let touches = |to: &Rect| {
        let gap = match side {
            Side::Right => to.x - (from.x + from.w),
            Side::Left => from.x - (to.x + to.w),
            Side::Down => to.y - (from.y + from.h),
            Side::Up => from.y - (to.y + to.h),
        };
        let beside = if across {
            to.y < from.y + from.h - NEAR && to.y + to.h > from.y + NEAR
        } else {
            to.x < from.x + from.w - NEAR && to.x + to.w > from.x + NEAR
        };
        beside && gap.abs() < NEAR
    };
    let touching = panes.iter().filter(|(id, area)| *id != pane && touches(area));
    let start = |area: &Rect| if across { area.y } else { area.x };
    touching.min_by(|(_, a), (_, b)| start(a).total_cmp(&start(b))).map(|(id, _)| *id)
}

impl Split {
    /// The ratio that puts the line at a place, given as parts of the tab's area.
    pub fn ratio_at(&self, x: f32, y: f32) -> f32 {
        let Rect { x: left, y: top, w, h } = self.area;
        let ratio = if self.dir == Dir::Right { (x - left) / w } else { (y - top) / h };
        ratio.clamp(0.1, 0.9)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(pane: Id) -> Box<Node> {
        Box::new(Node::Leaf { pane })
    }

    /// Pane 1 at the left, 2 over 3 at the right.
    fn tree() -> Node {
        let right = Node::Split { dir: Dir::Down, ratio: 0.25, a: leaf(2), b: leaf(3) };
        Node::Split { dir: Dir::Right, ratio: 0.5, a: leaf(1), b: Box::new(right) }
    }

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn splits_share_the_room() {
        let (panes, splits) = places(&tree());
        assert_eq!(panes, [(1, rect(0.0, 0.0, 0.5, 1.0)), (2, rect(0.5, 0.0, 0.5, 0.25)), (3, rect(0.5, 0.25, 0.5, 0.75))]);
        assert_eq!(splits[0], Split { path: vec![], dir: Dir::Right, ratio: 0.5, area: rect(0.0, 0.0, 1.0, 1.0) });
        assert_eq!(splits[1], Split { path: vec![1], dir: Dir::Down, ratio: 0.25, area: rect(0.5, 0.0, 0.5, 1.0) });
        assert_eq!(places(&leaf(7)), (vec![(7, rect(0.0, 0.0, 1.0, 1.0))], vec![]));
    }

    #[test]
    fn neighbours_are_found_by_direction() {
        let next = |pane, side| neighbour(&tree(), pane, side);
        assert_eq!(next(1, Side::Right), Some(2), "the top-most of several");
        assert_eq!((next(2, Side::Left), next(3, Side::Left)), (Some(1), Some(1)));
        assert_eq!((next(2, Side::Down), next(3, Side::Up)), (Some(3), Some(2)));
        assert_eq!((next(1, Side::Left), next(1, Side::Up), next(9, Side::Up)), (None, None, None));
    }

    #[test]
    fn a_line_is_put_where_it_is_dragged_but_leaves_room_on_both_sides() {
        let (_, splits) = places(&tree());
        assert_eq!(splits[0].ratio_at(0.7, 0.2), 0.7);
        assert_eq!(splits[1].ratio_at(0.7, 0.5), 0.5);
        assert_eq!((splits[1].ratio_at(0.7, 2.0), splits[0].ratio_at(-1.0, 0.0)), (0.9, 0.1));
    }
}
