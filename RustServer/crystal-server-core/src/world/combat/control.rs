//! 1.76 控制类法术。通过统一施法入口扣蓝、设置动作时间和广播。
use super::impact::{Defense, Strike, Target};
use crate::{
    stats::Stat,
    world::{
        magic::magic_damage, types::PetKind, PendingMagicHit, SessionId, Spell, World, WorldEvent,
        WorldProvider,
    },
};
use crystal_game_model::Position;
use rand::Rng;

impl<P: WorldProvider> World<P> {
    pub(crate) fn repulse(&mut self, sid: SessionId, level: u8, events: &mut Vec<WorldEvent>) {
        let Some(caster) = self.players.get(&sid) else {
            return;
        };
        let origin = Position {
            x: caster.x,
            y: caster.y,
        };
        let (map, lvl) = (caster.map_index, caster.level);
        let mut rng = rand::thread_rng();
        let mut trained = false;
        for dir in 0..8 {
            let Some(from) = origin.step(dir) else {
                continue;
            };
            let Some(mut target) = self.combat_target_at(sid, map, from, None) else {
                continue;
            };
            let other = if let Some(index) = target.monster_index {
                let Some(info) = self.provider.get_monster_info(index).filter(|i| i.can_push)
                else {
                    continue;
                };
                info.level
            } else {
                self.players[&(target.id as u32)].level
            };
            if other >= lvl
                || rng.gen_range(0..20) >= 6 + 3 * i32::from(level) + i32::from(lvl - other)
            {
                continue;
            }
            let distance = level.max(1) + rng.gen_range(0..2);
            if self.push_target(map, &mut target, dir, distance, events) == 0 {
                continue;
            }
            trained = true;
            let spell = Spell::Repulsion as u8;
            if let Some(info) = self.provider.get_magic_info(spell) {
                let power = magic_damage(info, level, 0, &mut rng);
                if power > 0 {
                    self.resolve_strike(
                        Strike {
                            session_id: sid,
                            map_index: map,
                            target,
                            spell,
                            power,
                            defense: Defense::None,
                        },
                        events,
                    );
                }
            }
        }
        if trained {
            self.level_up_magic_for_player(sid, Spell::Repulsion as u8, events);
        }
    }

    pub(crate) fn turn_undead(&mut self, sid: SessionId, id: u32, level: u8) {
        let Some(p) = self.players.get(&sid) else {
            return;
        };
        let map = p.map_index;
        let id = u64::from(id);
        if !self.can_attack_monster(sid, map, id) {
            return;
        }
        let Some(m) = self
            .monsters
            .get_mut(&map)
            .and_then(|ms| ms.iter_mut().find(|m| m.id == id))
        else {
            return;
        };
        let Some(info) = self
            .provider
            .get_monster_info(m.monster_index)
            .filter(|i| i.undead)
        else {
            return;
        };
        let mut rng = rand::thread_rng();
        let diff = i32::from(p.level) - i32::from(info.level);
        if rng.gen_range(0..2) + diff <= 1
            || rng.gen_range(0..100) >= (i32::from(level) + 1) * 8 + diff + 15
        {
            m.target_session_id = Some(sid);
            return;
        }
        self.pending_magic_hits.push(PendingMagicHit {
            due_time_ms: self.time_ms.saturating_add(500),
            attacker_session_id: sid,
            map_index: map,
            target_monster_id: id,
            monster_index: -3,
            spell_id: Spell::TurnUndead as u8,
            damage: 0,
            damage_type: 0,
        });
    }

    pub(crate) fn electric_shock(
        &mut self,
        sid: SessionId,
        target: u32,
        level: u8,
        events: &mut Vec<WorldEvent>,
    ) {
        let Some(caster) = self.players.get(&sid) else {
            return;
        };
        let (map, lvl) = (caster.map_index, caster.level);
        let id = u64::from(target);
        let Some(m) = self
            .monsters
            .get(&map)
            .and_then(|list| list.iter().find(|m| m.id == id && m.hp > 0))
        else {
            return;
        };
        let own = m.owner_session_id == Some(sid);
        if !own && !self.can_attack_monster(sid, map, id) {
            return;
        }
        let rng = &mut self.skill_rng;
        let spell = Spell::ElectricShock as u8;
        if rng.gen_range(0..4_u8.saturating_sub(level).max(1)) > 0 {
            if rng.gen_bool(0.5) {
                self.level_up_magic_for_player(sid, spell, events);
            }
            return;
        }
        self.level_up_magic_for_player(sid, spell, events);
        let rng = &mut self.skill_rng;
        let count = self
            .monsters
            .values()
            .flatten()
            .filter(|m| m.owner_session_id == Some(sid) && m.hp > 0)
            .count();
        let m = self
            .monsters
            .get_mut(&map)
            .unwrap()
            .iter_mut()
            .find(|m| m.id == id)
            .unwrap();
        if own || rng.gen_bool(0.5) {
            m.shock_time_ms = self
                .time_ms
                .saturating_add((i64::from(level) * 5 + 10) * 1000);
            m.target_session_id = None;
            return;
        }
        let Some(info) = self.provider.get_monster_info(m.monster_index) else {
            return;
        };
        if !info.can_tame || info.level > lvl.saturating_add(2) {
            return;
        }
        if rng.gen_range(0..i32::from(lvl) + 20 + i32::from(level) * 5)
            <= i32::from(info.level) + 10
        {
            if m.owner_session_id.is_none() && rng.gen_range(0..5) > 0 {
                m.rage_time_ms = self.time_ms.saturating_add(rng.gen_range(10..30) * 1000);
                m.target_session_id = None;
            }
            return;
        }
        let rate = info.stats.get(Stat::HP) / 100;
        if count >= usize::from(level) + 2
            || rng.gen_range(0..if rate <= 2 { 2 } else { rate * 2 }) != 0
        {
            return;
        }
        if let Some(old) = m.owner_session_id {
            m.hp = (info.stats.get(Stat::HP) / 10).max(1);
            if let Some(old) = self
                .players
                .get_mut(&old)
                .filter(|p| p.main_pet_id == Some(id))
            {
                old.main_pet_id = None;
            }
        } else if let Some(spawn) = self.respawns.get_mut(&map).and_then(|list| {
            list.iter_mut()
                .find(|r| r.info.respawn_index == m.respawn_index)
        }) {
            spawn.current_count = spawn.current_count.saturating_sub(1);
        }
        m.respawn_index = 0;
        m.is_pet = true;
        m.pet_kind = Some(PetKind::WizardTamed);
        m.owner_session_id = Some(sid);
        m.max_pet_level = 1 + level.min(3) * 2;
        m.target_session_id = None;
        m.rage_time_ms = 0;
        m.shock_time_ms = 0;
        m.tame_until_ms = self.time_ms.saturating_add(3_600_000);
        let name = format!("{}({})", info.name, self.players[&sid].name);
        events.push(WorldEvent::ObjectName {
            object_id: id,
            map_index: map,
            x: m.x,
            y: m.y,
            name,
        });
        events.push(WorldEvent::HealthRevealed {
            object_id: target,
            map_index: map,
            x: m.x,
            y: m.y,
            percent: (i64::from(m.hp) * 100 / i64::from(m.max_hp(info))).clamp(0, 100) as u8,
            expire: 5,
        });
    }
}

impl<P: WorldProvider> World<P> {
    // 两种击退都按格移动，被推对象面向来向。被墙、NPC 或其他活物阻挡时保留已完成的位移。
    fn push_target(
        &mut self,
        map: i32,
        target: &mut Target,
        dir: u8,
        distance: u8,
        events: &mut Vec<WorldEvent>,
    ) -> u8 {
        let Some(grid) = self.get_or_load_map(map) else {
            return 0;
        };
        let id = target.id;
        let direction = (dir + 4) % 8;
        let mut moved = 0;
        for _ in 0..distance {
            let old = target.pos;
            let Some(dest) = old.step(dir) else { break };
            let Position { x, y } = dest;
            if !grid.valid_point(x, y) || self.is_cell_blocked(map, x, y) {
                break;
            }
            if let Some(index) = target.monster_index {
                if !self
                    .provider
                    .get_monster_info(index)
                    .is_some_and(|i| i.can_push)
                {
                    break;
                }
                let Some(m) = self
                    .monsters
                    .get_mut(&map)
                    .and_then(|list| list.iter_mut().find(|m| m.id == id && m.hp > 0))
                else {
                    break;
                };
                (m.x, m.y, m.direction) = (x, y, direction);
                let steps = i64::from(moved) + 1;
                m.next_move_time_ms = m
                    .next_move_time_ms
                    .max(self.time_ms.saturating_add(500 * steps));
                m.next_attack_time_ms = m
                    .next_attack_time_ms
                    .max(self.time_ms.saturating_add(300 * steps));
                self.remove_monster_from_occupancy(id, map, old.x, old.y);
                self.add_monster_to_occupancy(id, map, x, y);
                events.push(WorldEvent::ObjectPushed {
                    map_index: map,
                    object_id: id,
                    x,
                    y,
                    direction,
                });
            } else {
                let other = id as u32;
                let Some(p) = self.players.get_mut(&other).filter(|p| !p.dead) else {
                    break;
                };
                (p.x, p.y, p.direction) = (x, y, direction);
                p.next_action_time_ms = p.next_action_time_ms.max(self.time_ms.saturating_add(600));
                self.remove_player_from_occupancy(other, map, old.x, old.y);
                self.add_player_to_occupancy(other, map, x, y);
                self.remove_invisibility_buffs_on_move(other, events);
                events.push(WorldEvent::PlayerPushed {
                    map_index: map,
                    session_id: other,
                    x,
                    y,
                    direction,
                });
            }
            target.pos = dest;
            moved += 1;
        }
        if moved > 0 {
            self.on_fire_wall_step(map, *target, events);
        }
        moved
    }

    pub(crate) fn shoulder_dash(
        &mut self,
        sid: SessionId,
        direction: u8,
        level: u8,
        events: &mut Vec<WorldEvent>,
    ) {
        let Some(p) = self.players.get_mut(&sid) else {
            return;
        };
        let mut pos = Position { x: p.x, y: p.y };
        let (map, lvl) = (p.map_index, p.level);
        p.next_action_time_ms = self.time_ms.saturating_add(600);
        let Some(grid) = self.get_or_load_map(map) else {
            return;
        };
        let mut target = None;
        let mut rng = rand::thread_rng();
        let mut moved = false;
        for i in 0..level.saturating_add(2 + rng.gen_range(0..2)) {
            let Some(next) = pos.step(direction) else {
                break;
            };
            let Position { x, y } = next;
            if !grid.valid_point(x, y) || Self::point_in_safe_zone(&grid.info, x, y) {
                break;
            }
            if i == 0 {
                target = self.combat_target_at(sid, map, next, None).filter(|t| {
                    if let Some(index) = t.monster_index {
                        self.provider
                            .get_monster_info(index)
                            .is_some_and(|m| m.level < lvl && m.can_push)
                    } else {
                        self.players[&(t.id as u32)].level < lvl
                    }
                });
            }
            if let Some(t) = &mut target {
                if self.push_target(map, t, direction, 1, events) == 0 {
                    break;
                }
            } else if self.is_cell_blocked(map, x, y) {
                break;
            }
            let p = self.players.get_mut(&sid).unwrap();
            (p.x, p.y) = (x, y);
            self.remove_player_from_occupancy(sid, map, pos.x, pos.y);
            self.add_player_to_occupancy(sid, map, x, y);
            if !moved {
                self.remove_invisibility_buffs_on_move(sid, events);
            }
            pos = next;
            moved = true;
            events.push(WorldEvent::UserDash {
                session_id: sid,
                map_index: map,
                x,
                y,
                direction,
            });
            if self.player_steps_on_wall(sid, map, pos, events) {
                break;
            }
        }
        if !moved {
            events.push(WorldEvent::UserDashFail {
                session_id: sid,
                map_index: map,
                x: pos.x,
                y: pos.y,
                direction,
            });
            let msg = if Self::point_in_safe_zone(&grid.info, pos.x, pos.y) {
                "安全区内不能冲撞。"
            } else {
                "冲撞力量不足。"
            };
            events.push(WorldEvent::PartySystemMessage {
                session_id: sid,
                message: msg.into(),
            });
            return;
        }
        let spell = Spell::ShoulderDash as u8;
        if let Some(target) = target {
            if let Some(info) = self.provider.get_magic_info(spell) {
                let power = magic_damage(info, level, 0, &mut rng);
                if power > 0 {
                    self.resolve_strike(
                        Strike {
                            session_id: sid,
                            map_index: map,
                            target,
                            spell,
                            power,
                            defense: Defense::None,
                        },
                        events,
                    );
                }
            }
        }
        self.level_up_magic_for_player(sid, spell, events);
    }

    pub(crate) fn player_steps_on_wall(
        &mut self,
        sid: SessionId,
        map: i32,
        pos: Position,
        events: &mut Vec<WorldEvent>,
    ) -> bool {
        if self.fire_walls.is_empty() {
            return false;
        }
        self.on_fire_wall_step(
            map,
            Target {
                id: sid.into(),
                pos,
                monster_index: None,
                undead: false,
            },
            events,
        )
    }

    fn on_fire_wall_step(
        &mut self,
        map: i32,
        target: Target,
        events: &mut Vec<WorldEvent>,
    ) -> bool {
        let Some(wall) = self.fire_walls.iter().find(|w| {
            w.map_index == map
                && w.expire_time_ms >= self.time_ms
                && w.cells.contains(&(target.pos.x, target.pos.y))
        }) else {
            return false;
        };
        let start = events.len();
        self.resolve_strike(
            Strike {
                session_id: wall.caster_session_id,
                map_index: map,
                target,
                spell: wall.spell_id,
                power: wall.value,
                defense: Defense::Magic,
            },
            events,
        );
        events[start..].iter().any(|e|matches!(e,WorldEvent::ObjectStruck{target_id,damage,..} if *target_id==target.id && *damage>0))
    }
}
