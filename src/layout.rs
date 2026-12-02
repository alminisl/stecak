//! Split layout for a tab: a binary tree whose leaves are panes.

use crate::pane::PaneId;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dir {
    /// Children side by side (vertical divider).
    Horizontal,
    /// Children stacked (horizontal divider).
    Vertical,
}

#[derive(Debug)]
pub enum Node {
    Leaf(PaneId),
    Split { dir: Dir, ratio: f32, a: Box<Node>, b: Box<Node> },
}

/// A draggable divider: its rect, the rect of the split it divides, and the path
/// (false = first child, true = second child) from the root to that split node.
#[derive(Clone, Debug)]
pub struct Divider {
    pub rect: Rect,
    pub split: Rect,
    pub dir: Dir,
    pub path: Vec<bool>,
}

/// Width of the gap between split panes, in physical pixels per unit of scale.
pub const DIVIDER: f32 = 1.0;

impl Node {
    /// Pane rectangles plus dividers for this subtree within `r`.
    pub fn layout(&self, r: Rect, gap: f32, panes: &mut Vec<(PaneId, Rect)>, dividers: &mut Vec<Divider>) {
        self.layout_at(r, gap, panes, dividers, &mut Vec::new());
    }

    fn layout_at(&self, r: Rect, gap: f32, panes: &mut Vec<(PaneId, Rect)>, dividers: &mut Vec<Divider>, path: &mut Vec<bool>) {
        match self {
            Node::Leaf(id) => panes.push((*id, r)),
            Node::Split { dir, ratio, a, b } => {
                let (ra, rb, div) = split_rect(r, *dir, *ratio, gap);
                dividers.push(Divider { rect: div, split: r, dir: *dir, path: path.clone() });
                path.push(false);
                a.layout_at(ra, gap, panes, dividers, path);
                path.pop();
                path.push(true);
                b.layout_at(rb, gap, panes, dividers, path);
                path.pop();
            }
        }
    }

    /// Set the ratio of the split node at `path` (clamped so no pane collapses).
    pub fn set_ratio(&mut self, path: &[bool], value: f32) {
        match (self, path.split_first()) {
            (Node::Split { ratio, .. }, None) => *ratio = value.clamp(0.1, 0.9),
            (Node::Split { a, b, .. }, Some((&second, rest))) => (if second { b } else { a }).set_ratio(rest, value),
            (Node::Leaf(_), _) => {}
        }
    }

    /// Move the divider nearest `target` that runs across `dir` by `delta` (a fraction of
    /// its split): positive = right/down. False when no such split encloses `target`.
    pub fn nudge(&mut self, target: PaneId, dir: Dir, delta: f32) -> bool {
        let Node::Split { dir: d, ratio, a, b } = self else { return false };
        let child = if a.contains(target) {
            a
        } else if b.contains(target) {
            b
        } else {
            return false;
        };
        if child.nudge(target, dir, delta) {
            return true;
        }
        if *d != dir {
            return false;
        }
        *ratio = (*ratio + delta).clamp(0.1, 0.9);
        true
    }

    pub fn contains(&self, target: PaneId) -> bool {
        match self {
            Node::Leaf(id) => *id == target,
            Node::Split { a, b, .. } => a.contains(target) || b.contains(target),
        }
    }

    /// Replace leaf `target` with a split of (target, new).
    pub fn split(&mut self, target: PaneId, new: PaneId, dir: Dir) -> bool {
        match self {
            Node::Leaf(id) if *id == target => {
                *self = Node::Split { dir, ratio: 0.5, a: Box::new(Node::Leaf(target)), b: Box::new(Node::Leaf(new)) };
                true
            }
            Node::Leaf(_) => false,
            Node::Split { a, b, .. } => a.split(target, new, dir) || b.split(target, new, dir),
        }
    }

    /// Remove leaf `target`, collapsing its parent split. Returns false if this node *is*
    /// that leaf (the caller must drop the whole node).
    pub fn remove(&mut self, target: PaneId) -> bool {
        match self {
            Node::Leaf(id) => *id != target,
            Node::Split { a, b, .. } => {
                if matches!(**a, Node::Leaf(id) if id == target) {
                    *self = std::mem::replace(&mut **b, Node::Leaf(0));
                } else if matches!(**b, Node::Leaf(id) if id == target) {
                    *self = std::mem::replace(&mut **a, Node::Leaf(0));
                } else {
                    a.remove(target);
                    b.remove(target);
                }
                true
            }
        }
    }

    pub fn leaves(&self, out: &mut Vec<PaneId>) {
        match self {
            Node::Leaf(id) => out.push(*id),
            Node::Split { a, b, .. } => {
                a.leaves(out);
                b.leaves(out);
            }
        }
    }

    pub fn first_leaf(&self) -> PaneId {
        match self {
            Node::Leaf(id) => *id,
            Node::Split { a, .. } => a.first_leaf(),
        }
    }
}

fn split_rect(r: Rect, dir: Dir, ratio: f32, gap: f32) -> (Rect, Rect, Rect) {
    match dir {
        Dir::Horizontal => {
            let wa = ((r.w - gap) * ratio).round();
            let a = Rect { w: wa, ..r };
            let div = Rect { x: r.x + wa, w: gap, ..r };
            let b = Rect { x: r.x + wa + gap, w: r.w - wa - gap, ..r };
            (a, b, div)
        }
        Dir::Vertical => {
            let ha = ((r.h - gap) * ratio).round();
            let a = Rect { h: ha, ..r };
            let div = Rect { y: r.y + ha, h: gap, ..r };
            let b = Rect { y: r.y + ha + gap, h: r.h - ha - gap, ..r };
            (a, b, div)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_and_remove() {
        let mut root = Node::Leaf(1);
        assert!(root.split(1, 2, Dir::Horizontal));
        assert!(root.split(2, 3, Dir::Vertical));
        let mut ids = vec![];
        root.leaves(&mut ids);
        assert_eq!(ids, vec![1, 2, 3]);

        let (mut panes, mut divs) = (vec![], vec![]);
        root.layout(Rect { x: 0.0, y: 0.0, w: 201.0, h: 101.0 }, 1.0, &mut panes, &mut divs);
        assert_eq!(panes.len(), 3);
        assert_eq!(divs.len(), 2);
        assert_eq!(panes[0].1.w, 100.0);
        assert_eq!(divs[1].path, vec![true]);

        // Dragging the root divider to 25% shrinks the left pane.
        root.set_ratio(&[], 0.25);
        let (mut panes, mut divs) = (vec![], vec![]);
        root.layout(Rect { x: 0.0, y: 0.0, w: 201.0, h: 101.0 }, 1.0, &mut panes, &mut divs);
        assert_eq!(panes[0].1.w, 50.0);

        // Keyboard resize moves the nearest divider of that direction: pane 3 sits in the
        // vertical split, so a horizontal nudge falls through to the root.
        assert!(root.nudge(3, Dir::Horizontal, 0.05));
        assert!(root.nudge(3, Dir::Vertical, -0.05));
        let Node::Split { ratio, b, .. } = &root else { unreachable!() };
        assert!((ratio - 0.30).abs() < 1e-6);
        assert!(matches!(**b, Node::Split { ratio, .. } if (ratio - 0.45).abs() < 1e-6));
        assert!(!Node::Leaf(1).nudge(1, Dir::Vertical, 0.1));

        assert!(root.remove(2));
        ids.clear();
        root.leaves(&mut ids);
        assert_eq!(ids, vec![1, 3]);
        assert!(!Node::Leaf(7).remove(7));
    }
}
