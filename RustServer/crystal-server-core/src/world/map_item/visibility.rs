use super::*;

/// 每个连接保留已发出的对象编号。位置、范围和地图掉落均未变时直接跳过。
#[derive(Default)]
pub struct LootView {
    last: Option<(i32, i32, i32, u32, u64)>,
    known: HashMap<u64, (i32, i32)>,
    next: HashMap<u64, (i32, i32)>,
}
impl LootView {
    pub fn reset(&mut self) {
        self.last = None;
        self.known.clear();
        self.next.clear();
    }
    pub fn changes<P: WorldProvider>(
        &mut self,
        world: &World<P>,
        sid: SessionId,
        range: u32,
    ) -> Vec<WorldEvent> {
        let Some(p) = world.players.get(&sid) else {
            return Vec::new();
        };
        let map = p.map_index;
        let loot = world.map_items.get(&map);
        let stamp = (map, p.x, p.y, range, loot.map_or(0, |s| s.revision));
        if self.last == Some(stamp) {
            return Vec::new();
        }
        if self.last.is_some_and(|(old, ..)| old != map) {
            self.reset();
        }
        self.last = Some(stamp);
        let mut out = Vec::new();
        self.next.clear();
        if let Some(loot) = loot {
            let mut visit = |x: i32, y: i32, cell: &[MapItem]| {
                for m in cell {
                    self.next.insert(m.id, (x, y));
                    if !self.known.contains_key(&m.id) {
                        out.push(m.event(map, x, y));
                    }
                }
            };
            // 稀疏地图遍历有物品的格子，密集地图只查视野内的格子。
            let side = u64::from(range) * 2 + 1;
            if (loot.cells.len() as u64) <= side.saturating_mul(side) {
                for (&(x, y), cell) in &loot.cells {
                    if p.x.abs_diff(x) <= range && p.y.abs_diff(y) <= range {
                        visit(x, y, cell);
                    }
                }
            } else {
                let r = range as i32;
                for y in p.y.saturating_sub(r)..=p.y.saturating_add(r) {
                    for x in p.x.saturating_sub(r)..=p.x.saturating_add(r) {
                        if let Some(cell) = loot.cells.get(&(x, y)) {
                            visit(x, y, cell);
                        }
                    }
                }
            }
        }
        // 不让哈希表的遍历顺序影响同一批掉落的出包。
        out.sort_unstable_by_key(|e| match e {
            WorldEvent::ItemDropped { object_id, .. }
            | WorldEvent::GoldDropped { object_id, .. } => *object_id,
            _ => 0,
        });
        for (&object_id, &(x, y)) in &self.known {
            if !self.next.contains_key(&object_id) {
                out.push(WorldEvent::MapItemRemoved {
                    object_id,
                    map_index: map,
                    x,
                    y,
                });
            }
        }
        std::mem::swap(&mut self.next, &mut self.known);
        out
    }
}
