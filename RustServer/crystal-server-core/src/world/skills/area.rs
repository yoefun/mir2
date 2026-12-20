//! 地图法术。落点、方向和威力在施法时确定，命中对象在生效时查询。
use crate::{
    stats::{Stat, Stats},
    world::{
        combat::player_has_buff, magic::magic_power_with_base,
        skills::compute_pure_magic_attack_damage, world::FireWallInstance, BuffType, SessionId,
        Spell, World, WorldCommand, WorldEvent, WorldProvider,
    },
};
use crystal_game_model::Position;
use rand::Rng;

#[derive(Clone, Debug)]
pub(super) enum Area {
    Teleport(u8),
    Shield {
        duration: i64,
        level: u8,
    },
    Wall {
        center: Position,
        power: i32,
        direction: u8,
    },
    Flame(Position, i32),
    Damage {
        cells: Vec<(i32, i32)>,
        power: i32,
        spell: Spell,
    },
}

impl<P: WorldProvider> World<P> {
    pub(super) fn queue_area(&mut self, sid: SessionId, spell: Spell, level: u8, point: Position) {
        use Spell::*;
        let Some(p) = self.players.get(&sid) else {
            return;
        };
        let map = p.map_index;
        let direction = p.direction;
        let pos = Position { x: p.x, y: p.y };
        if spell == Teleport {
            self.schedule_area(sid, map, 200, Area::Teleport(level));
            return;
        }
        if spell == MagicShield {
            let Some(info) = self.provider.get_magic_info(spell as u8) else {
                return;
            };
            let lo = p.stats.total.get(Stat::MinMC).max(0);
            let hi = p.stats.total.get(Stat::MaxMC).max(lo);
            let mut rng = rand::thread_rng();
            let base = rng.gen_range(lo..=hi).saturating_add(15);
            let duration =
                i64::from(magic_power_with_base(info, level, base, &mut rng).max(1)) * 1000;
            self.schedule_area(sid, map, 500, Area::Shield { duration, level });
            return;
        }
        let power =
            compute_pure_magic_attack_damage(&self.provider, &p.stats.total, spell as u8, level);
        if spell == FireWall {
            self.schedule_area(
                sid,
                map,
                500,
                Area::Wall {
                    center: point,
                    power,
                    direction,
                },
            );
            return;
        }
        let Some(grid) = self.get_or_load_map(map) else {
            return;
        };
        let mut cells = Vec::new();
        match spell {
            HellFire => {
                crystal_game_model::classic::hell_fire(
                    pos,
                    direction,
                    level,
                    |v| grid.valid_point(v.x, v.y),
                    |v, delay| {
                        self.schedule_area(sid, map, i64::from(delay), Area::Flame(v, power));
                    },
                );
                return;
            }
            Lightning => {
                let mut cell = pos;
                for _ in 0..6 {
                    let Some(next) = cell.step(direction) else {
                        break;
                    };
                    cell = next;
                    if grid.valid_point(cell.x, cell.y) {
                        cells.push((cell.x, cell.y));
                    }
                }
            }
            FireBang | IceStorm | ThunderStorm => {
                let (center, r) = if spell == ThunderStorm {
                    (pos, 2)
                } else {
                    (point, 1)
                };
                for y in center.y - r..=center.y + r {
                    for x in center.x - r..=center.x + r {
                        if grid.valid_point(x, y) {
                            cells.push((x, y));
                        }
                    }
                }
            }
            _ => return,
        }
        self.schedule_area(
            sid,
            map,
            500,
            Area::Damage {
                cells,
                power,
                spell,
            },
        );
    }

    pub(super) fn complete_area(
        &mut self,
        sid: SessionId,
        map: i32,
        effect: Area,
        events: &mut Vec<WorldEvent>,
    ) {
        match effect {
            Area::Teleport(level) => {
                if self
                    .provider
                    .get_map_info(map)
                    .is_some_and(|info| info.no_teleport)
                {
                    events.push(WorldEvent::PartySystemMessage {
                        session_id: sid,
                        message: "此处无法使用瞬息移动。".into(),
                    });
                } else {
                    events.push(WorldEvent::TeleportToBindRequested {
                        session_id: sid,
                        spell_id: Spell::Teleport as u8,
                        level,
                    });
                }
            }
            Area::Shield { duration, level } => {
                if player_has_buff(self, sid, BuffType::MagicShield) {
                    return;
                }
                let mut stats = Stats::default();
                stats.set(Stat::DamageReductionPercent, (i32::from(level) + 2) * 10);
                self.level_up_magic_for_player(sid, Spell::MagicShield as u8, events);
                self.add_player_buff(sid, BuffType::MagicShield, duration, stats, vec![], events);
            }
            Area::Wall {
                center,
                power,
                direction,
            } => {
                let Some(grid) = self.get_or_load_map(map) else {
                    return;
                };
                let spell = Spell::FireWall as u8;
                let mut cells = Vec::with_capacity(5);
                for Position { x, y } in std::iter::once(center)
                    .chain([0, 2, 4, 6].into_iter().filter_map(|d| center.step(d)))
                {
                    if !grid.valid_point(x, y) || self.cell_has_spell(map, x, y, spell) {
                        continue;
                    }
                    self.add_map_spell(map, x, y, spell, direction, false);
                    cells.push((x, y));
                    events.push(WorldEvent::MapSpellAdded {
                        map_index: map,
                        x,
                        y,
                        spell,
                        direction,
                        param: false,
                    });
                }
                if !cells.is_empty() {
                    self.fire_walls.push(FireWallInstance {
                        map_index: map,
                        caster_session_id: sid,
                        spell_id: spell,
                        value: power,
                        cells,
                        expire_time_ms: self
                            .time_ms
                            .saturating_add((10 + i64::from(power) / 2) * 1000),
                        next_tick_ms: self.time_ms,
                        tick_speed_ms: 2000,
                    });
                }
                self.level_up_magic_for_player(sid, spell, events);
            }
            Area::Flame(cell, power) => self.hit_area(
                sid,
                map,
                &[(cell.x, cell.y)],
                Spell::HellFire,
                power,
                events,
            ),
            Area::Damage {
                cells,
                power,
                spell,
            } => self.hit_area(sid, map, &cells, spell, power, events),
        }
    }

    pub(crate) fn process_fire_walls(&mut self, now: i64, events: &mut Vec<WorldEvent>) {
        let mut i = 0;
        while i < self.fire_walls.len() {
            let fw = &self.fire_walls[i];
            let sid = fw.caster_session_id;
            let map = fw.map_index;
            if now > fw.expire_time_ms || self.players.get(&sid).is_none_or(|p| p.map_index != map)
            {
                let expired = self.fire_walls.swap_remove(i);
                let spell = expired.spell_id;
                for (x, y) in expired.cells {
                    self.remove_map_spell(map, x, y, spell);
                    events.push(WorldEvent::MapSpellRemoved {
                        map_index: map,
                        x,
                        y,
                        spell,
                    });
                }
                continue;
            }
            if now >= fw.next_tick_ms {
                let value = fw.value;
                let fw = &mut self.fire_walls[i];
                fw.next_tick_ms = now.saturating_add(fw.tick_speed_ms);
                let cells = std::mem::take(&mut fw.cells);
                self.hit_area(sid, map, &cells, Spell::FireWall, value, events);
                self.fire_walls[i].cells = cells;
            }
            i += 1;
        }
    }

    /// 连接层只提供绑定地点。和 PlayerObject.MagicTeleport 一样在等级决定的矩形内尝试至多 200 次。
    pub fn teleport_near_bind(
        &mut self,
        sid: SessionId,
        map: i32,
        x: i32,
        y: i32,
        level: u8,
    ) -> Vec<WorldEvent> {
        let mut events = Vec::new();
        let Some(p) = self.players.get(&sid).filter(|p| !p.dead) else {
            return events;
        };
        if self
            .provider
            .get_map_info(p.map_index)
            .is_none_or(|i| i.no_teleport)
        {
            return events;
        }
        let Some(grid) = self.get_or_load_map(map) else {
            return events;
        };
        let dx = (i32::from(grid.width) / (i32::from(level) + 1)).max(1);
        let dy = (i32::from(grid.height) / (i32::from(level) + 1)).max(1);
        let mut rng = rand::thread_rng();
        for _ in 0..200 {
            let tx = x.saturating_add(rng.gen_range(-dx..dx));
            let ty = y.saturating_add(rng.gen_range(-dy..dy));
            if !grid.valid_point(tx, ty) || self.is_cell_blocked(map, tx, ty) {
                continue;
            }
            events = self.handle_command(WorldCommand::Teleport {
                session_id: sid,
                map_index: map,
                x: tx,
                y: ty,
            });
            if events
                .iter()
                .any(|e| matches!(e, WorldEvent::MapChanged { .. }))
            {
                self.apply_teleport_skill_outcome(sid, Spell::Teleport as u8, &mut events);
                return events;
            }
        }
        events.push(WorldEvent::PartySystemMessage {
            session_id: sid,
            message: "瞬息移动未能找到落脚处。".into(),
        });
        events
    }
}
