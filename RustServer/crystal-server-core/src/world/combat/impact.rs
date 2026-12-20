//! 延时攻击只保存目标身份和起始位置。生效时再次校验地图、阵营和存活状态。
use crate::{
    stats::{Stat, Stats},
    world::{
        skills::compute_pure_magic_attack_damage, types::PetMode, PendingMagicHit, PoisonType,
        SessionId, Spell, World, WorldEvent, WorldProvider,
    },
};
use crystal_game_model::Position;
use rand::Rng;
use std::collections::BTreeMap;

#[derive(Default, Clone, Debug)]
pub(crate) struct Strikes(BTreeMap<i64, Vec<Strike>>);

#[derive(Clone, Copy, Debug)]
pub(super) struct Target {
    pub id: u64,
    pub pos: Position,
    pub monster_index: Option<i32>,
    pub undead: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Defense {
    Melee,
    Armour,
    Agility,
    Magic,
    None,
}

#[derive(Clone, Debug)]
pub(super) struct Strike {
    pub session_id: SessionId,
    pub map_index: i32,
    pub target: Target,
    pub spell: u8,
    pub power: i32,
    pub defense: Defense,
}

impl Strikes {
    pub(crate) fn forget(&mut self, sid: SessionId) {
        self.0.retain(|_, batch| {
            batch.retain(|strike| {
                strike.session_id != sid
                    && (strike.target.monster_index.is_some() || strike.target.id != u64::from(sid))
            });
            !batch.is_empty()
        });
    }

    pub(super) fn schedule(&mut self, at: i64, strike: Strike) {
        self.0.entry(at).or_default().push(strike);
    }
}

impl<P: WorldProvider> World<P> {
    pub(super) fn combat_target_at(
        &self,
        sid: SessionId,
        map: i32,
        pos: Position,
        id: Option<u32>,
    ) -> Option<Target> {
        let cell = self.occupancy.get(&map)?.get(&(pos.x, pos.y))?;
        if let Some(&other) = cell
            .players
            .iter()
            .find(|&&other| id.is_none_or(|v| v == other) && self.can_attack_player(sid, other))
        {
            return Some(Target {
                id: u64::from(other),
                pos,
                monster_index: None,
                undead: false,
            });
        }
        let m = cell.monsters.iter().find_map(|&mid| {
            if id.is_some_and(|v| u64::from(v) != mid) {
                return None;
            }
            self.monsters.get(&map)?.iter().find(|m| {
                m.id == mid && (m.x, m.y) == (pos.x, pos.y) && self.can_hit_monster(sid, map, m)
            })
        })?;
        Some(Target {
            id: m.id,
            pos,
            monster_index: Some(m.monster_index),
            undead: self.provider.get_monster_info(m.monster_index)?.undead,
        })
    }

    /// 对应 MapObject.CanFly。墙后的指定目标不会被同方向的其他目标替换。
    fn can_fly(&self, map: i32, mut from: Position, to: Position) -> bool {
        let Some(grid) = self.get_or_load_map(map) else {
            return false;
        };
        for _ in 0..from.distance(to) {
            let Some(point) = from.towards(to).and_then(|d| from.step(d)) else {
                return false;
            };
            if !grid.valid_point(point.x, point.y) {
                return false;
            }
            from = point;
        }
        from == to
    }

    /// 返回协议中的目标号和 Cast 标记。灵魂火符只有在锁定有效目标后才花符。
    pub(crate) fn cast_projectile(
        &mut self,
        session_id: SessionId,
        spell: u8,
        level: u8,
        id: u32,
        pos: Position,
    ) -> (u32, bool) {
        let Some(p) = self.players.get(&session_id) else {
            return (0, false);
        };
        let map_index = p.map_index;
        let origin = Position { x: p.x, y: p.y };
        let thunder = spell == Spell::ThunderBolt as u8;
        let talisman = spell == Spell::SoulFireBall as u8;
        if talisman && !self.has_amulet(session_id, 1) {
            return (0, false);
        }
        let Some(target) =
            self.combat_target_at(session_id, map_index, pos, (id != 0).then_some(id))
        else {
            return (if thunder { id } else { 0 }, true);
        };
        if !thunder && !self.can_fly(map_index, origin, pos) {
            return (0, true);
        }
        let mut power =
            compute_pure_magic_attack_damage(&self.provider, &p.stats.total, spell, level);
        if thunder && target.undead {
            power = power.saturating_add(power / 2);
        }
        if talisman && !self.consume_amulet(session_id, 1) {
            return (0, false);
        }
        let delay = if thunder {
            500
        } else {
            500 + i64::from(origin.distance(pos)) * 50
        };
        self.strikes.schedule(
            self.time_ms.saturating_add(delay),
            Strike {
                session_id,
                map_index,
                target,
                spell,
                power,
                defense: Defense::Magic,
            },
        );
        (target.id as u32, true)
    }

    pub(crate) fn process_strikes(&mut self, now: i64, events: &mut Vec<WorldEvent>) {
        while self
            .strikes
            .0
            .first_key_value()
            .is_some_and(|(&at, _)| at <= now)
        {
            let (_, batch) = self.strikes.0.pop_first().unwrap();
            for strike in batch {
                self.resolve_strike(strike, events);
            }
        }
    }

    pub(crate) fn hit_area(
        &mut self,
        sid: SessionId,
        map: i32,
        cells: &[(i32, i32)],
        spell: Spell,
        power: i32,
        events: &mut Vec<WorldEvent>,
    ) {
        let Some(occupied) = self.occupancy.get(&map) else {
            return;
        };
        // 只查询法术落点处的占位，避免为每个空格遍历全图怪物。
        let mut targets = Vec::new();
        for &(x, y) in cells {
            let Some(cell) = occupied.get(&(x, y)) else {
                continue;
            };
            for id in cell
                .players
                .iter()
                .copied()
                .chain(cell.monsters.iter().map(|&id| id as u32))
            {
                if let Some(target) = self.combat_target_at(sid, map, Position { x, y }, Some(id)) {
                    targets.push(target);
                }
            }
        }
        for target in targets {
            let value = if spell == Spell::ThunderStorm && !target.undead {
                power / 10
            } else {
                power
            };
            self.resolve_strike(
                Strike {
                    session_id: sid,
                    map_index: map,
                    target,
                    spell: spell as u8,
                    power: value,
                    defense: Defense::Magic,
                },
                events,
            );
        }
    }

    pub(super) fn resolve_strike(&mut self, strike: Strike, events: &mut Vec<WorldEvent>) {
        let Strike {
            session_id: sid,
            map_index: map,
            target,
            spell,
            power,
            defense,
        } = strike;
        let Some(attacker) = self
            .players
            .get(&sid)
            .filter(|p| !p.dead && p.map_index == map)
        else {
            return;
        };
        let id = target.id;
        let (x, y, dir, hp, max_hp, stats, poison, owner) =
            if let Some(index) = target.monster_index {
                let Some(m) = self.monsters.get(&map).and_then(|list| {
                    list.iter().find(|m| {
                        m.id == id && m.monster_index == index && self.can_hit_monster(sid, map, m)
                    })
                }) else {
                    return;
                };
                let Some(info) = self.provider.get_monster_info(index) else {
                    return;
                };
                let mut s = info.stats.clone();
                s.add(&m.buff_stats);
                (
                    m.x,
                    m.y,
                    m.direction,
                    m.hp,
                    m.max_hp(info),
                    s,
                    m.current_poison_mask,
                    m.owner_session_id,
                )
            } else {
                if !self.can_attack_player(sid, id as u32) {
                    return;
                }
                let p = &self.players[&(id as u32)];
                (
                    p.x,
                    p.y,
                    p.direction,
                    p.hp,
                    p.stats.total.get(Stat::HP),
                    p.stats.total.clone(),
                    p.current_poison_mask,
                    None,
                )
            };
        if defense == Defense::Magic && target.pos.distance(Position { x, y }) > 2 {
            return;
        }
        let red = poison & PoisonType::Red.as_u16() != 0;
        let (damage, damage_type) = roll_damage(
            power,
            defense,
            &attacker.stats.total,
            &stats,
            if !red {
                100
            } else if target.monster_index.is_some() {
                50
            } else {
                90
            },
        );
        if matches!(defense, Defense::Melee | Defense::Armour) {
            let focus = attacker.pet_mode;
            self.wear_equipment(sid, true, events);
            if target.monster_index.is_some() {
                if PetMode::from_u8(focus) == PetMode::FocusMasterTarget {
                    self.set_player_pet_focus_target_monster(sid, Some(id));
                }
            }
        }
        if let Some(monster_index) = target.monster_index {
            if damage == 0 {
                events.push(WorldEvent::ObjectStruck {
                    attacker_id: sid,
                    target_id: id,
                    map_index: map,
                    x,
                    y,
                    direction: dir,
                    damage,
                    damage_type,
                    health_percent: (i64::from(hp) * 100 / i64::from(max_hp.max(1))).clamp(0, 100)
                        as u8,
                    show_struck: false,
                });
                return;
            }
            if let Some(owner) = owner {
                self.mark_aggressor(sid, owner);
            }
            self.apply_pending_magic_hit(
                PendingMagicHit {
                    due_time_ms: self.time_ms,
                    attacker_session_id: sid,
                    map_index: map,
                    target_monster_id: id,
                    monster_index,
                    spell_id: spell,
                    damage,
                    damage_type,
                },
                events,
            );
        } else {
            if damage > 0 {
                self.wear_shield(id as u32, damage, events);
                self.wear_equipment(id as u32, false, events);
            }
            self.hit_player(Some(sid), id as u32, damage, damage_type, true, events);
        }
        if damage > 0 {
            if defense == Defense::Magic && spell != Spell::FireWall as u8 {
                self.level_up_magic_for_player(sid, spell, events);
            } else if matches!(defense, Defense::Melee | Defense::Armour) {
                // 与 HumanObject.CompleteAttack 一致，主目标确实受到伤害后才训练被动剑术。
                if let Some(passive) = self.players.get(&sid).and_then(|p| {
                    p.magics
                        .iter()
                        .find(|m| matches!(m.spell, 1 | 62) && m.level < 3)
                        .map(|m| m.spell)
                }) {
                    self.level_up_magic_for_player(sid, passive, events);
                }
            }
        }
    }
}

impl<P: WorldProvider> World<P> {
    /// 守卫与普通怪共用一次命中、防御、死亡判定。最后的生命百分比与个人血量来自同一结果。
    pub(crate) fn resolve_monster_attack(
        &mut self,
        monster_id: u64,
        map: i32,
        sid: SessionId,
        index: i32,
        events: &mut Vec<WorldEvent>,
    ) {
        let Some(p) = self
            .players
            .get(&sid)
            .filter(|p| !p.dead && p.hp > 0 && p.map_index == map)
        else {
            return;
        };
        let Some(m) = self
            .monsters
            .get(&map)
            .and_then(|ms| ms.iter().find(|m| m.id == monster_id && m.hp > 0))
        else {
            return;
        };
        let Some(info) = self.provider.get_monster_info(index) else {
            return;
        };
        let mut atk = info.stats.clone();
        atk.add(&m.buff_stats);
        let lo = atk.get(Stat::MinDC).max(0);
        let hi = atk.get(Stat::MaxDC).max(lo);
        let power = rand::thread_rng()
            .gen_range(lo..=hi)
            .saturating_add(atk.get(Stat::AttackBonus).max(0));
        let red = p.current_poison_mask & PoisonType::Red as u16 != 0;
        let (damage, damage_type) = roll_damage(
            power,
            Defense::Melee,
            &atk,
            &p.stats.total,
            if red { 90 } else { 100 },
        );
        if damage > 0 {
            self.wear_equipment(sid, false, events);
            self.wear_shield(sid, damage, events);
        }
        let p = self.players.get_mut(&sid).unwrap();
        let show_struck = damage > 0 && self.time_ms >= p.next_struck_time_ms;
        if show_struck {
            p.next_struck_time_ms = self.time_ms.saturating_add(500);
        }
        if damage > 0 {
            p.next_regen_time_ms = self.time_ms.saturating_add(10_000);
            p.hp = p.hp.saturating_sub(damage).max(0);
            p.dead = p.hp == 0;
        }
        let health_percent = (i64::from(p.hp) * 100 / i64::from(p.stats.total.get(Stat::HP).max(1)))
            .clamp(0, 100) as u8;
        events.push(WorldEvent::MonsterHitPlayer {
            attacker_monster_id: monster_id,
            session_id: sid,
            map_index: map,
            x: p.x,
            y: p.y,
            direction: p.direction,
            damage,
            damage_type,
            health_percent,
            show_struck,
        });
        if p.dead {
            self.finish_player_death(sid, map, events);
        }
    }

    pub(crate) fn finish_player_death(
        &mut self,
        sid: SessionId,
        map: i32,
        events: &mut Vec<WorldEvent>,
    ) -> bool {
        if self.try_revive_with_revival_ring(sid, events) {
            return false;
        }
        self.remove_all_pets_for_session(sid);
        if let Some(p) = self.players.get_mut(&sid) {
            p.poisons.clear();
            if p.current_poison_mask != 0 {
                p.current_poison_mask = 0;
                events.push(WorldEvent::Poisoned {
                    session_id: sid,
                    poison: 0,
                });
            }
        }
        self.clear_player_buffs_on_death(sid, events);
        self.apply_player_death_drops(sid, map, events);
        events.push(WorldEvent::PlayerDied { session_id: sid });
        true
    }
}

fn roll_damage(
    power: i32,
    defense: Defense,
    attacker: &Stats,
    target: &Stats,
    armour_percent: i32,
) -> (i32, u8) {
    let mut rng = rand::thread_rng();
    if matches!(defense, Defense::Melee | Defense::Agility)
        && rng.gen_range(0..=target.get(Stat::Agility).max(0)) > attacker.get(Stat::Accuracy).max(0)
    {
        return (0, 1);
    }
    let (lo, hi) = match defense {
        Defense::Magic => (Stat::MinMAC, Stat::MaxMAC),
        _ => (Stat::MinAC, Stat::MaxAC),
    };
    let lo = target.get(lo).max(0);
    let hi = target.get(hi).max(lo);
    let armour = if matches!(defense, Defense::Agility | Defense::None) {
        0
    } else {
        (i64::from(rng.gen_range(lo..=hi)) * i64::from(armour_percent) / 100) as i32
    };
    let reduction = target.get(Stat::DamageReductionPercent).clamp(0, 95);
    let power = power.max(0);
    let reduced = power - (i64::from(power) * i64::from(reduction) / 100) as i32;
    if reduced <= armour {
        return (0, 1);
    }
    let critical = attacker.get(Stat::CriticalDamage).max(0);
    if critical > 0 && rng.gen_range(0..100) < attacker.get(Stat::CriticalRate).saturating_mul(5) {
        return (
            reduced.saturating_add(reduced.saturating_mul(critical) / 5) - armour,
            2,
        );
    }
    (reduced - armour, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn armour_magic_and_thrusting_use_distinct_defenses() {
        let mut stats = Stats::default();
        stats.set(Stat::MinAC, 8);
        stats.set(Stat::MaxAC, 8);
        stats.set(Stat::MinMAC, 3);
        stats.set(Stat::MaxMAC, 3);
        let hit = |d, p| roll_damage(10, d, &Stats::default(), &stats, p);
        assert_eq!(hit(Defense::Armour, 100), (2, 0));
        assert_eq!(hit(Defense::Melee, 50), (6, 0));
        assert_eq!(hit(Defense::Agility, 100), (10, 0));
        assert_eq!(hit(Defense::Magic, 100), (7, 0));
        stats.set(Stat::DamageReductionPercent, 50);
        assert_eq!(
            roll_damage(21, Defense::Armour, &Stats::default(), &stats, 100),
            (3, 0)
        );
    }
}
