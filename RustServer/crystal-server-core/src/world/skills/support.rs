//! 法师和道士的延时技能。人物施法只排队，不在同一时刻结算目标。
use super::{aid::Aid, area::Area};
use crate::{
    stats::Stat,
    world::{
        magic::magic_power, monster::MonsterAiState, SessionId, Spell, World, WorldEvent,
        WorldProvider,
    },
};
use rand::Rng;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Default)]
pub(crate) struct Support {
    pending: BTreeMap<i64, Vec<(SessionId, i32, Pending)>>,
    revealed: HashMap<u32, i64>,
    traps: Vec<Trap>,
    pub(super) pet_heals: HashMap<(i32, u64), (u16, i64)>,
}

impl Support {
    pub(crate) fn forget(&mut self, sid: SessionId) {
        self.revealed.remove(&sid);
        self.pending.retain(|_, batch| {
            batch.retain(|(caster, _, job)| {
                *caster != sid
                    && !matches!(job, Pending::Reveal { target, .. }
                    | Pending::Aid(Aid::Heal { target, .. } | Aid::Poison { target, .. })
                    if *target == sid)
            });
            !batch.is_empty()
        });
    }
}

#[derive(Debug, Clone)]
enum Pending {
    Shock {
        target: u32,
        level: u8,
    },
    Aid(Aid),
    Area(Area),
    Reveal {
        target: u32,
        seconds: i32,
        level: u8,
    },
    Trap {
        x: i32,
        y: i32,
        level: u8,
    },
}

#[derive(Debug, Clone)]
struct Trap {
    map: i32,
    center: u64,
    until: i64,
    points: Vec<(i32, i32)>,
}

impl<P: WorldProvider> World<P> {
    pub(in crate::world) fn health_at(&self, map: i32, id: u32) -> Option<(i32, i32, u8)> {
        let (x, y, hp, max) = if let Some(p) = self.players.get(&id).filter(|p| p.map_index == map)
        {
            (p.x, p.y, p.hp, p.stats.total.get(Stat::HP))
        } else {
            let m = self
                .monsters
                .get(&map)?
                .iter()
                .find(|m| m.id == u64::from(id))?;
            let info = self.provider.get_monster_info(m.monster_index)?;
            (m.x, m.y, m.hp, m.max_hp(info))
        };
        let percent = (i64::from(hp) * 100 / i64::from(max.max(1))).clamp(0, 100) as u8;
        Some((x, y, percent))
    }

    pub fn revealed_seconds(&self, id: u32) -> Option<u8> {
        let remaining = self.support.revealed.get(&id)?.saturating_sub(self.time_ms);
        (remaining > 0).then_some((remaining / 1000).clamp(5, 255) as u8)
    }

    pub(super) fn reveal(&mut self, sid: SessionId, id: u32, level: u8) -> bool {
        let Some(p) = self.players.get(&sid) else {
            return false;
        };
        let Some((x, y, _)) = self.health_at(p.map_index, id) else {
            return false;
        };
        if x.abs_diff(p.x) > 10 || y.abs_diff(p.y) > 10 {
            return false;
        }
        let Some(info) = self.provider.get_magic_info(Spell::Revelation as u8) else {
            return false;
        };
        let lo = p.stats.total.get(Stat::MinSC).max(0);
        let hi = p.stats.total.get(Stat::MaxSC).max(lo);
        let luck = p.stats.total.get(Stat::Luck);
        let mut rng = rand::thread_rng();
        let power = if rng.gen_range(0..10) < luck {
            hi
        } else if rng.gen_range(0..10) < luck.saturating_neg() {
            lo
        } else {
            rng.gen_range(lo..=hi)
        };
        let seconds = power
            .saturating_add(magic_power(info, level, &mut rng))
            .max(1);
        self.support
            .pending
            .entry(self.time_ms.saturating_add(500))
            .or_default()
            .push((
                sid,
                p.map_index,
                Pending::Reveal {
                    target: id,
                    seconds,
                    level,
                },
            ));
        true
    }

    fn trap_targets(&self, sid: SessionId, map: i32, x: i32, y: i32, initial: bool) -> Vec<u64> {
        let Some(player) = self.players.get(&sid) else {
            return Vec::new();
        };
        let mut targets = Vec::new();
        for m in self.monsters.get(&map).into_iter().flatten() {
            // HumanObject.TrapHexagon 初判为两行，Map.CompleteMagic 最终结算三行。
            if m.hp <= 0 || m.x.abs_diff(x) > 1 || m.y.abs_diff(y) > 1 || (initial && m.y > y) {
                continue;
            }
            let Some(info) = self.provider.get_monster_info(m.monster_index) else {
                continue;
            };
            if info.level > player.level.saturating_add(2)
                || !self.can_attack_monster(sid, map, m.id)
            {
                continue;
            }
            if initial {
                return vec![m.id];
            }
            targets.push(m.id);
            if (m.x, m.y) == (x, y) {
                let last = targets.len() - 1;
                targets.swap(0, last);
            }
        }
        targets
    }

    fn amulet_slot(&self, sid: SessionId, count: u16) -> Option<usize> {
        self.players
            .get(&sid)?
            .equipment
            .slots
            .iter()
            .position(|slot| {
                slot.as_ref().is_some_and(|item| {
                    item.count >= count
                        && self
                            .provider
                            .get_item_info(item.item_index)
                            .is_some_and(|i| i.item_type == 8 && i.shape == 0)
                })
            })
    }

    pub(crate) fn has_amulet(&self, sid: SessionId, count: u16) -> bool {
        self.amulet_slot(sid, count).is_some()
    }

    pub(crate) fn consume_amulet(&mut self, sid: SessionId, count: u16) -> bool {
        let Some(i) = self.amulet_slot(sid, count) else {
            return false;
        };
        let slot = &mut self.players.get_mut(&sid).unwrap().equipment.slots[i];
        let item = slot.as_mut().unwrap();
        item.count -= count;
        if item.count == 0 {
            *slot = None;
        }
        true
    }

    pub(super) fn queue_trap(
        &mut self,
        sid: SessionId,
        map: i32,
        x: i32,
        y: i32,
        level: u8,
        events: &mut Vec<WorldEvent>,
    ) -> bool {
        if self.trap_targets(sid, map, x, y, true).is_empty() || !self.consume_amulet(sid, 1) {
            return false;
        }
        self.level_up_magic_for_player(sid, Spell::TrapHexagon as u8, events);
        self.support
            .pending
            .entry(self.time_ms.saturating_add(500))
            .or_default()
            .push((sid, map, Pending::Trap { x, y, level }));
        true
    }

    fn activate_trap(
        &mut self,
        sid: SessionId,
        map: i32,
        x: i32,
        y: i32,
        level: u8,
        events: &mut Vec<WorldEvent>,
    ) {
        let targets = self.trap_targets(sid, map, x, y, false);
        let Some(&center) = targets.first() else {
            return;
        };
        let Some(grid) = self.get_or_load_map(map) else {
            return;
        };
        let until = self
            .time_ms
            .saturating_add((i64::from(level) * 5 + 10) * 1_000);
        for m in self.monsters.get_mut(&map).into_iter().flatten() {
            if targets.contains(&m.id) {
                m.shock_time_ms = until;
                m.target_session_id = None;
                m.ai_state = MonsterAiState::Idle;
            }
        }
        let spell = Spell::TrapHexagon as u8;
        let mut points = Vec::with_capacity(8);
        for (dx, dy) in [
            (-1, -2),
            (1, -2),
            (2, -1),
            (2, 1),
            (-1, 2),
            (1, 2),
            (-2, -1),
            (-2, 1),
        ] {
            let (x, y) = (x + dx, y + dy);
            if x <= 0 || y <= 0 || x >= i32::from(grid.width) || y >= i32::from(grid.height) {
                continue;
            }
            points.push((x, y));
            if self.cell_has_spell(map, x, y, spell) {
                continue;
            }
            self.add_map_spell(map, x, y, spell, 0, false);
            events.push(WorldEvent::MapSpellAdded {
                map_index: map,
                x,
                y,
                spell,
                direction: 0,
                param: false,
            });
        }
        self.support.traps.push(Trap {
            map,
            center,
            points,
            until,
        });
    }

    pub(super) fn schedule_shock(&mut self, sid: SessionId, map: i32, target: u32, level: u8) {
        self.support
            .pending
            .entry(self.time_ms.saturating_add(500))
            .or_default()
            .push((sid, map, Pending::Shock { target, level }));
    }

    pub(super) fn schedule_area(&mut self, sid: SessionId, map: i32, delay: i64, job: Area) {
        self.support
            .pending
            .entry(self.time_ms.saturating_add(delay))
            .or_default()
            .push((sid, map, Pending::Area(job)));
    }

    pub(super) fn schedule_aid(&mut self, sid: SessionId, map: i32, delay: i64, job: Aid) {
        self.support
            .pending
            .entry(self.time_ms.saturating_add(delay))
            .or_default()
            .push((sid, map, Pending::Aid(job)));
    }

    pub(crate) fn process_support(&mut self, now: i64, events: &mut Vec<WorldEvent>) {
        self.support.revealed.retain(|_, until| *until > now);
        while self
            .support
            .pending
            .first_key_value()
            .is_some_and(|(&at, _)| at <= now)
        {
            let (_, jobs) = self.support.pending.pop_first().unwrap();
            for (sid, map, job) in jobs {
                if !self
                    .players
                    .get(&sid)
                    .is_some_and(|p| p.map_index == map && !p.dead)
                {
                    continue;
                }
                match job {
                    Pending::Shock { target, level } => {
                        self.electric_shock(sid, target, level, events)
                    }
                    Pending::Area(area) => self.complete_area(sid, map, area, events),
                    Pending::Aid(aid) => self.complete_aid(sid, map, aid, events),
                    Pending::Reveal {
                        target,
                        seconds,
                        level,
                    } => {
                        if self.support.revealed.contains_key(&target)
                            || rand::thread_rng().gen_range(0..4) > level
                        {
                            continue;
                        }
                        let Some((x, y, percent)) = self.health_at(map, target) else {
                            continue;
                        };
                        self.support
                            .revealed
                            .insert(target, now.saturating_add(i64::from(seconds) * 1_000));
                        events.push(WorldEvent::HealthRevealed {
                            object_id: target,
                            map_index: map,
                            x,
                            y,
                            percent,
                            expire: seconds.clamp(5, 255) as u8,
                        });
                        self.level_up_magic_for_player(sid, Spell::Revelation as u8, events);
                    }
                    Pending::Trap { x, y, level } => {
                        self.activate_trap(sid, map, x, y, level, events)
                    }
                }
            }
        }
        self.tick_pet_heals(now, events);
        let mut i = 0;
        while i < self.support.traps.len() {
            let trap = &self.support.traps[i];
            if trap.until > now
                && self.monsters.get(&trap.map).is_some_and(|list| {
                    list.iter()
                        .any(|m| m.id == trap.center && m.hp > 0 && m.shock_time_ms > now)
                })
            {
                i += 1;
                continue;
            }
            let Trap { map, points, .. } = self.support.traps.swap_remove(i);
            let spell = Spell::TrapHexagon as u8;
            for (x, y) in points {
                if self
                    .support
                    .traps
                    .iter()
                    .any(|t| t.map == map && t.points.contains(&(x, y)))
                {
                    continue;
                }
                self.remove_map_spell(map, x, y, spell);
                events.push(WorldEvent::MapSpellRemoved {
                    map_index: map,
                    x,
                    y,
                    spell,
                });
            }
        }
    }
}
