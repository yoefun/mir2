//! 怪物出手时确定攻击力，到达目标后再校验地图、对象和防御。
//! 时间与伤害分离，避免在同一帧发送投射物和受击包。
use super::impact::{roll_damage, Defense};
use crate::{
    stats::{Stat, Stats},
    world::{
        configs::setup_config, monster::MonsterInstance, PoisonInstance, PoisonType, SessionId,
        World, WorldEvent, WorldProvider,
    },
};
use crystal_game_model::Position;
use rand::Rng;
use std::collections::BTreeMap;

#[derive(Default, Clone, Debug)]
pub(crate) struct MonsterHits(BTreeMap<i64, Vec<Hit>>);

#[derive(Clone, Copy, Debug)]
pub(crate) struct Source {
    pub id: u64,
    pub map: i32,
    pub index: i32,
}

impl From<&MonsterInstance> for Source {
    fn from(m: &MonsterInstance) -> Self {
        Self {
            id: m.id,
            map: m.map_index,
            index: m.monster_index,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Aim {
    Player(SessionId),
    GuardMonster(u64),
    Minotaur(SessionId),
    DarkDevil,
    // 邪恶蜈蚣在抬头半秒后按当时的位置查找目标，包含后来走入的人物。
    Centipede(Position),
}

#[derive(Clone, Copy, Debug)]
struct Hit {
    source: Source,
    aim: Aim,
    power: i32,
    defense: Defense,
}

impl MonsterHits {
    pub(crate) fn forget(&mut self, sid: SessionId) {
        self.0.retain(|_, hits| {
            hits.retain(|h| !matches!(h.aim,Aim::Player(id) | Aim::Minotaur(id) if id==sid));
            !hits.is_empty()
        });
    }
}

impl<P: WorldProvider> World<P> {
    pub(crate) fn schedule_monster_hit(
        &mut self,
        source: Source,
        aim: Aim,
        power: i32,
        defense: Defense,
        delay: i64,
    ) {
        if power <= 0 && matches!(aim, Aim::Player(_) | Aim::Minotaur(_)) {
            return;
        }
        let at = self.time_ms.saturating_add(delay);
        self.monster_hits.0.entry(at).or_default().push(Hit {
            source,
            aim,
            power,
            defense,
        });
    }

    pub(crate) fn schedule_guard_hit(
        &mut self,
        source: Source,
        aim: Aim,
        defense: Defense,
        delay: i64,
    ) {
        let Some(info) = self.provider.get_monster_info(source.index) else {
            return;
        };
        let power = if matches!(aim, Aim::GuardMonster(_)) {
            i32::MAX
        } else {
            let lo = info.stats.get(Stat::MinDC).max(0);
            self.skill_rng
                .gen_range(lo..=info.stats.get(Stat::MaxDC).max(lo))
        };
        self.schedule_monster_hit(source, aim, power, defense, delay);
    }

    pub(crate) fn process_monster_hits(&mut self, now: i64, events: &mut Vec<WorldEvent>) {
        while self
            .monster_hits
            .0
            .first_key_value()
            .is_some_and(|(&at, _)| at <= now)
        {
            let (_, batch) = self.monster_hits.0.pop_first().unwrap();
            for hit in batch {
                let Source { id, map, index } = hit.source;
                let Some(m) = self.monsters.get(&map).and_then(|s| {
                    s.iter()
                        .find(|m| m.id == id && m.monster_index == index && !m.is_pet)
                }) else {
                    continue;
                };
                let Some(info) = self.provider.get_monster_info(index) else {
                    continue;
                };
                let mut stats = info.stats.clone();
                stats.add(&m.buff_stats);
                let ai = info.ai;
                match hit.aim {
                    Aim::GuardMonster(id) => self.guard_kill(hit.source, ai, id, events),
                    Aim::Player(sid) => self.monster_hit(hit, sid, ai, &stats, events),
                    Aim::Minotaur(sid) => {
                        let Some(p) = self
                            .players
                            .get(&sid)
                            .filter(|p| p.map_index == map && !p.dead && p.hp > 0)
                        else {
                            continue;
                        };
                        let center = Position { x: p.x, y: p.y };
                        for id in self.monster_targets(map, center, 3, false) {
                            self.monster_hit(hit, id, ai, &stats, events);
                        }
                    }
                    Aim::DarkDevil => {
                        let start = Position { x: m.x, y: m.y };
                        let Some(center) =
                            start.step(m.direction).and_then(|p| p.step(m.direction))
                        else {
                            continue;
                        };
                        let lo = stats.get(Stat::MinDC).max(0);
                        let hi = stats.get(Stat::MaxDC).max(lo);
                        let power = self.skill_rng.gen_range(lo..=hi).saturating_mul(3);
                        if power > 0 {
                            for id in self.monster_targets(map, center, 1, false) {
                                self.monster_hit(Hit { power, ..hit }, id, ai, &stats, events);
                            }
                        }
                    }
                    Aim::Centipede(center) => {
                        let targets = self.monster_targets(map, center, 7, true);
                        let lo = stats.get(Stat::MinDC).max(0);
                        let hi = stats.get(Stat::MaxDC).max(lo);
                        for sid in targets {
                            let power = self.skill_rng.gen_range(lo..=hi);
                            if power > 0 {
                                self.monster_hit(Hit { power, ..hit }, sid, ai, &stats, events);
                            }
                        }
                    }
                }
            }
        }
    }

    pub(crate) fn monster_targets(
        &self,
        map: i32,
        center: Position,
        radius: u32,
        hidden: bool,
    ) -> Vec<SessionId> {
        let mut ids: Vec<_> = self
            .players
            .iter()
            .filter_map(|(&sid, p)| {
                (p.map_index == map
                    && p.hp > 0
                    && !p.dead
                    && (hidden || !p.hidden)
                    && center.distance(Position { x: p.x, y: p.y }) <= radius)
                    .then_some(sid)
            })
            .collect();
        ids.sort_unstable();
        ids
    }

    fn monster_hit(
        &mut self,
        hit: Hit,
        sid: SessionId,
        ai: u8,
        atk: &Stats,
        events: &mut Vec<WorldEvent>,
    ) {
        let Source {
            id: monster_id,
            map,
            ..
        } = hit.source;
        let Some(p) = self
            .players
            .get(&sid)
            .filter(|p| !p.dead && p.hp > 0 && p.map_index == map)
        else {
            return;
        };
        // 守卫只打红名，命中时再检查一次。已经离开视野但仍在同图的投射物仍锁定原目标。
        // PlayerObject.IsAttackTarget 对刀卫复核红名。城镇弓箭手在选敌时判断，
        // 已射出的箭按同图在场的普通远攻结算。
        if crate::world::monster::guards::sentry(ai) && p.pk_points < 200 {
            return;
        }
        let red = p.current_poison_mask & PoisonType::Red as u16 != 0;
        let blocked = matches!(hit.defense, Defense::Magic | Defense::MagicAgility)
            && self
                .skill_rng
                .gen_range(0..i32::from(setup_config().items.magic_resist_weight.max(1)))
                < p.stats.total.get(Stat::MagicResist);
        let (damage, damage_type) = if blocked {
            (0, 1)
        } else {
            roll_damage(
                &mut self.skill_rng,
                hit.power.saturating_add(atk.get(Stat::AttackBonus).max(0)),
                hit.defense,
                atk,
                &p.stats.total,
                if red { 90 } else { 100 },
            )
        };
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
        } else if damage > 0 {
            self.monster_venom(ai, sid, atk);
        }
    }

    fn monster_venom(&mut self, ai: u8, sid: SessionId, atk: &Stats) {
        use PoisonType::{Green, Paralysis};
        let effects: &[(u32, PoisonType, i64, i64)] = match ai {
            4 | 28 | 37 => &[(8, Green, 5, 2000)],
            7 => &[(20, Paralysis, 5, 1000)],
            22 => &[(12, Paralysis, 5, 1000)],
            14 => &[(5, Green, 15, 2000), (15, Paralysis, 5, 2000)],
            _ => return,
        };
        let lo = atk.get(Stat::MinSC).max(0);
        let hi = atk.get(Stat::MaxSC).max(lo);
        for &(one_in, kind, duration, tick) in effects {
            if self.skill_rng.gen_ratio(1, one_in) {
                let value = self.skill_rng.gen_range(lo..=hi);
                self.poison_player(sid, PoisonInstance::new(None, kind, value, duration, tick));
            }
        }
    }
}
