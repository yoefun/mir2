//! 八方向移动和有限搜索。只计划动作，位置以服务端 UserLocation 为准。
use crate::Position;
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap, VecDeque},
};

pub const MOVE_DELAY_MS: u64 = 600;
pub const TURN_DELAY_MS: u64 = 350;
pub const DIRECTIONS: [(i32, i32); 8] = [
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
];

impl Position {
    pub fn step(self, direction: u8) -> Option<Self> {
        let &(dx, dy) = DIRECTIONS.get(direction as usize)?;
        Some(Self {
            x: self.x.checked_add(dx)?,
            y: self.y.checked_add(dy)?,
        })
    }

    pub fn distance(self, other: Self) -> u32 {
        self.x.abs_diff(other.x).max(self.y.abs_diff(other.y))
    }

    pub fn towards(self, other: Self) -> Option<u8> {
        let delta = (
            other.x.saturating_sub(self.x).signum(),
            other.y.saturating_sub(self.y).signum(),
        );
        DIRECTIONS.iter().position(|&d| d == delta).map(|i| i as u8)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Step {
    pub direction: u8,
    pub run: bool,
    pub end: Position,
}

/// A* 使用切比雪夫距离。与服务端相同，斜行只检查落点，八个方向的耗时相等。
/// occupied 由调用方合并静态墙体和实时对象。近敌/对话用 radius=1 停在邻格。
pub fn path_to(
    from: Position,
    goal: Position,
    radius: u32,
    mut passable: impl FnMut(Position) -> bool,
) -> Option<VecDeque<u8>> {
    const MAX_VISITS: usize = 4096;
    if from.distance(goal) <= radius {
        return Some(VecDeque::new());
    }
    if radius == 0 && !passable(goal) {
        return None;
    }
    let mut heap = BinaryHeap::new();
    let mut nodes = HashMap::new();
    nodes.insert(from, (0u32, from, 0u8));
    heap.push(Reverse((from.distance(goal), 0, 0, from)));
    let mut visits = 0;
    let mut order = 0usize;
    while let Some(Reverse((_, neg_cost, _, pos))) = heap.pop() {
        let cost = nodes[&pos].0;
        if -(cost as i32) != neg_cost {
            continue;
        }
        visits += 1;
        if visits > MAX_VISITS {
            return None;
        }
        if pos.distance(goal) <= radius {
            let mut path = VecDeque::with_capacity(cost as usize);
            let mut cur = pos;
            while cur != from {
                let (_, prev, d) = nodes[&cur];
                path.push_front(d);
                cur = prev;
            }
            return Some(path);
        }
        // 同等代价时优先走直线，减少不必要的转向与单步。
        let preferred = pos.towards(goal)?;
        for offset in [0, 1, 7, 2, 6, 3, 5, 4] {
            let dir = (preferred + offset) % 8;
            let Some(next) = pos.step(dir) else { continue };
            let g = cost + 1;
            if nodes.get(&next).is_some_and(|&(known, _, _)| known <= g) || !passable(next) {
                continue;
            }
            nodes.insert(next, (g, pos, dir));
            order += 1;
            heap.push(Reverse((
                next.distance(goal).saturating_add(g),
                -(g as i32),
                order,
                next,
            )));
        }
    }
    None
}

pub fn next_step(from: Position, path: &mut VecDeque<u8>, running: bool) -> Option<Step> {
    let direction = path.pop_front()?;
    let mut end = from.step(direction)?;
    let run = running && path.front() == Some(&direction);
    if run {
        path.pop_front();
        end = end.step(direction)?;
    }
    Some(Step {
        direction,
        run,
        end,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(x: i32, y: i32) -> Position {
        Position { x, y }
    }

    #[test]
    fn eight_directions_and_invalid_inputs() {
        let origin = p(4, 5);
        for d in 0..8 {
            let n = origin.step(d).unwrap();
            assert_eq!(origin.towards(n), Some(d));
            assert_eq!(n.step((d + 4) % 8), Some(origin));
        }
        assert_eq!(origin.step(8), None);
        assert_eq!(origin.towards(origin), None);
        assert_eq!(p(i32::MAX, 0).step(2), None);
    }

    #[test]
    fn route_avoids_occupied_cells_and_does_not_run_past_a_turn() {
        let mut pos = p(1, 2);
        let goal = p(8, 2);
        let free = |v: Position| {
            (0..=8).contains(&v.x) && (0..=4).contains(&v.y) && (v.x != 4 || v.y == 0)
        };
        let mut path = path_to(pos, goal, 0, free).unwrap();
        assert_eq!(path.len(), 7);
        while let Some(step) = next_step(pos, &mut path, true) {
            assert!(free(pos.step(step.direction).unwrap()) && free(step.end));
            pos = step.end;
        }
        assert_eq!(pos, goal);
        let mut path = VecDeque::from([2, 2, 2, 0, 1]);
        assert!(next_step(pos, &mut path, true).unwrap().run);
        assert!(!next_step(pos, &mut path, true).unwrap().run);
    }

    #[test]
    fn stop_next_to_npc_and_bound_unreachable_searches() {
        let goal = p(4, 1);
        let passable = |v| v != goal;
        assert_eq!(path_to(p(0, 1), goal, 1, passable).unwrap().len(), 3);
        assert_eq!(path_to(p(0, 1), goal, 0, passable), None);
        assert_eq!(path_to(p(1, 1), goal, 0, |v| v.distance(goal) != 1), None);
    }
}
