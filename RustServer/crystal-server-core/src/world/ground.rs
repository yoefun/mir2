//! 地面法术与掘地僵尸。洞口依赖地面对象的生命周期，僵尸死亡不会立刻关门。
use super::{monster::MonsterInstance, SessionId, Spell, World, WorldEvent, WorldProvider};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Copy, Debug)]
pub struct GroundEffect {
    pub id: u32,
    pub spell: u8,
    pub x: i32,
    pub y: i32,
    pub direction: u8,
    pub param: bool,
}

#[derive(Default, Clone, Debug)]
pub(crate) struct Ground {
    next_id: u32,
    effects: HashMap<i32, HashMap<(i32, i32), Vec<GroundEffect>>>,
    buried: HashMap<i32, Vec<MonsterInstance>>,
    check_ms: i64,
    holes: BTreeMap<i64, Vec<Hole>>,
}

#[derive(Clone, Debug)]
struct Hole {
    map: i32,
    x: i32,
    y: i32,
    direction: u8,
    opened: bool,
}

impl<P: WorldProvider> World<P> {
    pub(crate) fn cell_has_hole_spell(&self, map: i32, x: i32, y: i32) -> bool {
        self.cell_has_spell(map, x, y, Spell::DigOutZombie as u8)
            || self.cell_has_spell(map, x, y, Spell::DigOutArmadillo as u8)
    }

    pub(crate) fn cell_has_spell(&self, map: i32, x: i32, y: i32, spell: u8) -> bool {
        self.ground
            .effects
            .get(&map)
            .and_then(|cells| cells.get(&(x, y)))
            .is_some_and(|effects| effects.iter().any(|v| v.spell == spell))
    }

    pub(crate) fn add_map_spell(
        &mut self,
        map: i32,
        x: i32,
        y: i32,
        spell: u8,
        direction: u8,
        param: bool,
    ) {
        let cells = self.ground.effects.entry(map).or_default();
        let effects = cells.entry((x, y)).or_default();
        if effects.iter().any(|v| v.spell == spell) {
            return;
        }
        // 真实地面对象独立分配编号，火墙和洞口叠在同格时能分别出现和消失。
        self.ground.next_id = (self.ground.next_id + 1) & 0x0FFF_FFFF;
        effects.push(GroundEffect {
            id: 0x5000_0000 | self.ground.next_id,
            spell,
            x,
            y,
            direction,
            param,
        });
    }

    pub(super) fn grow_rubble(&mut self, map: i32, x: i32, y: i32) -> Option<GroundEffect> {
        let rock = self
            .ground
            .effects
            .get_mut(&map)?
            .get_mut(&(x, y))?
            .iter_mut()
            .find(|effect| effect.spell == Spell::Rubble as u8)?;
        rock.direction = (rock.direction + 1).min(6);
        Some(*rock)
    }

    pub(crate) fn remove_map_spell(&mut self, map: i32, x: i32, y: i32, spell: u8) {
        let Some(cells) = self.ground.effects.get_mut(&map) else {
            return;
        };
        if let Some(effects) = cells.get_mut(&(x, y)) {
            effects.retain(|v| v.spell != spell);
            if effects.is_empty() {
                cells.remove(&(x, y));
            }
        }
        if cells.is_empty() {
            self.ground.effects.remove(&map);
        }
    }

    pub fn ground_in_view(&self, sid: SessionId, range: u32) -> Vec<GroundEffect> {
        let Some(p) = self.players.get(&sid) else {
            return Vec::new();
        };
        self.ground
            .effects
            .get(&p.map_index)
            .into_iter()
            .flat_map(|cells| cells.values())
            .flatten()
            .filter(|v| p.x.abs_diff(v.x) <= range && p.y.abs_diff(v.y) <= range)
            .copied()
            .collect()
    }

    /// 地下阶段不占格、不返回给旁观者，物理、魔法和宠物也不能选中。
    pub(super) fn register_spawns(&mut self, map: i32, spawned: Vec<MonsterInstance>) {
        let digging = spawned
            .first()
            .and_then(|m| self.provider.get_monster_info(m.monster_index))
            .is_some_and(|info| info.ai == 24);
        if digging {
            self.ground.buried.entry(map).or_default().extend(spawned);
        } else {
            self.monsters.entry(map).or_default().extend(spawned);
        }
    }

    pub(super) fn process_burrows(&mut self, now: i64, events: &mut Vec<WorldEvent>) {
        if now >= self.ground.check_ms && !self.ground.buried.is_empty() {
            self.ground.check_ms = now.saturating_add(2_000);
            let mut buried = std::mem::take(&mut self.ground.buried);
            buried.retain(|&map, list| {
                let nearby = self
                    .players
                    .values()
                    .filter(|p| p.map_index == map && !p.dead && !p.hidden)
                    .map(|p| (p.x, p.y))
                    .collect::<Vec<_>>();
                if nearby.is_empty() {
                    return true;
                }
                let mut i = 0;
                while i < list.len() {
                    let (x, y) = (list[i].x, list[i].y);
                    if !nearby
                        .iter()
                        .any(|&(px, py)| px.abs_diff(x) <= 3 && py.abs_diff(y) <= 3)
                    {
                        i += 1;
                        continue;
                    }
                    let mut m = list.swap_remove(i);
                    let direction = m.direction;
                    m.next_attack_time_ms = now.saturating_add(2_000);
                    m.next_move_time_ms = m.next_attack_time_ms;
                    self.add_monster_to_occupancy(m.id, map, x, y);
                    events.push(WorldEvent::ObjectShow {
                        object_id: m.id,
                        map_index: map,
                        x,
                        y,
                    });
                    self.monsters.entry(map).or_default().push(m);
                    self.ground
                        .holes
                        .entry(now.saturating_add(1_000))
                        .or_default()
                        .push(Hole {
                            map,
                            x,
                            y,
                            direction,
                            opened: false,
                        });
                }
                !list.is_empty()
            });
            self.ground.buried = buried;
        }
        while self
            .ground
            .holes
            .first_key_value()
            .is_some_and(|(&due, _)| due <= now)
        {
            let (due, holes) = self.ground.holes.pop_first().unwrap();
            for mut hole in holes {
                let Hole {
                    map,
                    x,
                    y,
                    direction,
                    opened,
                } = hole;
                let spell = Spell::DigOutZombie as u8;
                if opened {
                    self.remove_map_spell(map, x, y, spell);
                    events.push(WorldEvent::MapSpellRemoved {
                        map_index: map,
                        x,
                        y,
                        spell,
                    });
                } else if !self.cell_has_hole_spell(map, x, y) {
                    self.add_map_spell(map, x, y, spell, direction, false);
                    events.push(WorldEvent::MapSpellAdded {
                        map_index: map,
                        x,
                        y,
                        spell,
                        direction,
                        param: false,
                    });
                    hole.opened = true;
                    self.ground
                        .holes
                        .entry(due.saturating_add(300_000))
                        .or_default()
                        .push(hole);
                }
            }
        }
    }
}
