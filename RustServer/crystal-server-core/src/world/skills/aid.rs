//! 道士的延时治疗、保护、隐身、毒与召唤。结算时重新选取范围内的友方目标。
use crate::{
    stats::{Stat, Stats},
    world::{
        configs::pet_template,
        magic::magic_damage,
        types::{AttackMode, PetKind},
        BuffType, PoisonInstance, PoisonType, SessionId, Spell, World, WorldEvent, WorldProvider,
    },
};
use crystal_game_model::Position;
use rand::Rng;

#[derive(Clone, Debug)]
pub(super) enum Aid {
    Summon {
        kind: PetKind,
        recall: bool,
    },
    Poison {
        target: u32,
        kind: PoisonType,
        value: i32,
        ticks: i64,
    },
    Heal {
        target: u32,
        value: u16,
    },
    Area {
        spell: Spell,
        center: Position,
        power: i32,
    },
}

impl<P: WorldProvider> World<P> {
    fn friendly(&self, sid: SessionId, other: SessionId, pet: bool) -> bool {
        if other == sid {
            return true;
        }
        let (Some(me), Some(p)) = (self.players.get(&sid), self.players.get(&other)) else {
            return false;
        };
        match AttackMode::from_u8(me.attack_mode) {
            AttackMode::Peace => true,
            AttackMode::Group => me.party_id.is_some() && me.party_id == p.party_id,
            AttackMode::Guild => !pet && !me.guild_name.is_empty() && me.guild_name == p.guild_name,
            AttackMode::EnemyGuild => {
                pet || (!p.guild_name.is_empty() && !self.can_attack_player(sid, other))
            }
            AttackMode::RedBrown => p.pk_points < 200 && self.time_ms > p.brown_time_ms,
            AttackMode::All => pet,
        }
    }

    fn allies(&self, sid: SessionId, map: i32, center: Position, radius: u32) -> Vec<u32> {
        let within = |x: i32, y: i32| center.x.abs_diff(x).max(center.y.abs_diff(y)) <= radius;
        let mut ids = self
            .players
            .iter()
            .filter_map(|(&id, p)| {
                (p.map_index == map && !p.dead && within(p.x, p.y) && self.friendly(sid, id, false))
                    .then_some(id)
            })
            .collect::<Vec<_>>();
        for m in self.monsters.get(&map).into_iter().flatten() {
            if m.hp > 0
                && within(m.x, m.y)
                && m.owner_session_id
                    .is_some_and(|owner| self.friendly(sid, owner, true))
            {
                ids.push(m.id as u32);
            }
        }
        ids.sort_unstable();
        ids
    }

    fn take_poison(&mut self, sid: SessionId) -> Option<PoisonType> {
        for slot in &mut self.players.get_mut(&sid)?.equipment.slots {
            let Some(item) = slot.as_mut().filter(|v| v.count > 0) else {
                continue;
            };
            let Some(info) = self
                .provider
                .get_item_info(item.item_index)
                .filter(|info| info.item_type == 8)
            else {
                continue;
            };
            let kind = match info.shape {
                1 => PoisonType::Green,
                2 => PoisonType::Red,
                _ => continue,
            };
            item.count -= 1;
            if item.count == 0 {
                *slot = None;
            }
            return Some(kind);
        }
        None
    }

    pub(super) fn queue_aid(
        &mut self,
        sid: SessionId,
        spell: Spell,
        level: u8,
        target: u32,
        center: Position,
        events: &mut Vec<WorldEvent>,
    ) -> bool {
        let Some(p) = self.players.get(&sid) else {
            return false;
        };
        let map = p.map_index;
        let at = Position { x: p.x, y: p.y };
        let Some(info) = self.provider.get_magic_info(spell as u8) else {
            return false;
        };
        let lo = p.stats.total.get(Stat::MinSC).max(0);
        let hi = p.stats.total.get(Stat::MaxSC).max(lo);
        let luck = p.stats.total.get(Stat::Luck);
        let mut rng = rand::thread_rng();
        let r = rng.gen_range(0..10);
        let sc = if r < luck {
            hi
        } else if r < luck.saturating_neg() {
            lo
        } else {
            rng.gen_range(lo..=hi)
        };
        let rank = i32::from(level) + 1;
        let mut delay = 500;
        use Spell::*;
        let effect = match spell {
            SummonSkeleton | SummonShinsu => {
                let (kind, n) = if spell == SummonSkeleton {
                    (PetKind::TaoistSkeleton, 1)
                } else {
                    (PetKind::TaoistShinsu, 5)
                };
                let Some(template) = pet_template(kind) else {
                    return false;
                };
                if self
                    .provider
                    .get_monster_info(template.monster_index)
                    .is_none()
                    && self
                        .provider
                        .get_monster_info_by_name(template.monster_name)
                        .is_none()
                {
                    return false;
                }
                let mut count = 0;
                let mut recall = false;
                for m in self
                    .monsters
                    .values()
                    .flatten()
                    .filter(|m| m.owner_session_id == Some(sid) && m.hp > 0)
                {
                    count += 1;
                    recall |= m.pet_kind == Some(kind);
                }
                if !recall {
                    if count >= 2 || !self.consume_amulet(sid, n) {
                        return false;
                    }
                    self.level_up_magic_for_player(sid, spell as u8, events);
                }
                Aid::Summon { kind, recall }
            }
            Poisoning => {
                if target == 0
                    || !(self.can_attack_player(sid, target)
                        || self.can_attack_monster(sid, map, u64::from(target)))
                {
                    return false;
                }
                let power = magic_damage(info, level, sc, &mut rng).max(0);
                let bonus = rng.gen_range(0..p.stats.total.get(Stat::PoisonAttack).max(1));
                let Some(kind) = self.take_poison(sid) else {
                    return false;
                };
                let value = if kind == PoisonType::Green {
                    (power / 15 + rank).saturating_add(bonus)
                } else {
                    0
                };
                Aid::Poison {
                    target,
                    kind,
                    value,
                    ticks: i64::from(power) * 2 + i64::from(rank) * 7,
                }
            }
            Healing => {
                if !self.allies(sid, map, center, 0).contains(&target) {
                    return false;
                }
                let value = magic_damage(info, level, sc.saturating_mul(2), &mut rng)
                    .saturating_add(i32::from(p.level))
                    .clamp(0, 65535) as u16;
                Aid::Heal { target, value }
            }
            Hiding | MassHiding | SoulShield | BlessedArmour | MassHealing => {
                let power = match spell {
                    Hiding => sc.saturating_add(rank * 5),
                    MassHiding => sc / 2 + rank * 2,
                    MassHealing => magic_damage(info, level, sc, &mut rng),
                    _ => sc.saturating_mul(4).saturating_add(rank * 50),
                };
                if spell != MassHealing && !self.consume_amulet(sid, 1) {
                    return false;
                }
                if !matches!(spell, Hiding | MassHealing) {
                    delay += i64::from(at.distance(center)) * 50;
                }
                Aid::Area {
                    spell,
                    center,
                    power,
                }
            }
            _ => return false,
        };
        self.schedule_aid(sid, map, delay, effect);
        true
    }

    fn heal_target(&mut self, sid: SessionId, map: i32, id: u32, amount: u16) -> bool {
        if amount == 0 {
            return false;
        }
        if let Some(p) = self.players.get(&id) {
            if p.dead
                || p.map_index != map
                || !self.friendly(sid, id, false)
                || p.hp >= p.stats.total.get(Stat::HP)
            {
                return false;
            }
            let p = self.players.get_mut(&id).unwrap();
            p.heal_amount = p.heal_amount.saturating_add(amount);
            p.operate_time_ms = 0;
            return true;
        }
        let Some(m) = self
            .monsters
            .get(&map)
            .and_then(|list| list.iter().find(|m| m.id == u64::from(id) && m.hp > 0))
        else {
            return false;
        };
        if !m
            .owner_session_id
            .is_some_and(|owner| self.friendly(sid, owner, true))
            || !self
                .provider
                .get_monster_info(m.monster_index)
                .is_some_and(|info| m.hp < m.max_hp(info))
        {
            return false;
        }
        let pool = self.support.pet_heals.entry((map, m.id)).or_default();
        pool.0 = pool.0.saturating_add(amount);
        true
    }

    fn shield(
        &mut self,
        map: i32,
        id: u32,
        spell: Spell,
        power: i32,
        events: &mut Vec<WorldEvent>,
    ) -> bool {
        let m = self
            .monsters
            .get(&map)
            .and_then(|list| list.iter().find(|m| m.id == u64::from(id)));
        let level = if let Some(p) = self.players.get(&id) {
            p.level
        } else if let Some(info) = m.and_then(|m| self.provider.get_monster_info(m.monster_index)) {
            info.level
        } else {
            return false;
        };
        let mut stats = Stats::default();
        let bonus = i32::from(level) / 7 + 4;
        let ty = match spell {
            Spell::SoulShield => {
                stats.set(Stat::MaxMAC, bonus);
                BuffType::SoulShield
            }
            Spell::BlessedArmour => {
                stats.set(Stat::MaxAC, bonus);
                BuffType::BlessedArmour
            }
            _ => BuffType::Hiding,
        };
        if self.provider.get_buff_info(ty).is_none() {
            return false;
        }
        let duration = i64::from(power) * 1000;
        if m.is_some() {
            self.add_monster_buff(map, u64::from(id), ty, duration, stats);
        } else {
            self.add_player_buff(id, ty, duration, stats, Vec::new(), events);
        }
        true
    }

    pub(super) fn complete_aid(
        &mut self,
        sid: SessionId,
        map: i32,
        job: Aid,
        events: &mut Vec<WorldEvent>,
    ) {
        let spell = match job {
            Aid::Summon { kind, recall } => {
                if recall {
                    self.recall_pet_for_player(sid, kind, events);
                } else {
                    self.spawn_pet_for_player(sid, kind);
                }
                return;
            }
            Aid::Poison {
                target,
                kind,
                value,
                ticks,
            } => {
                let effect = PoisonInstance::new(Some(sid), kind, value, ticks, 2000);
                if self.can_attack_player(sid, target) {
                    self.poison_player(target, effect);
                } else if self.can_attack_monster(sid, map, u64::from(target)) {
                    self.poison_monster(map, u64::from(target), effect);
                } else {
                    return;
                }
                Spell::Poisoning
            }
            Aid::Heal { target, value } => {
                if !self.heal_target(sid, map, target, value) {
                    return;
                }
                Spell::Healing
            }
            Aid::Area {
                spell,
                center,
                power,
            } => {
                let targets = match spell {
                    Spell::Hiding => vec![sid],
                    Spell::SoulShield | Spell::BlessedArmour => self.allies(sid, map, center, 3),
                    _ => self.allies(sid, map, center, 1),
                };
                let mut used = false;
                for id in targets {
                    used |= if spell == Spell::MassHealing {
                        self.heal_target(sid, map, id, power.clamp(0, 65535) as u16)
                    } else {
                        self.shield(map, id, spell, power, events)
                    }
                }
                if !used {
                    return;
                }
                spell
            }
        };
        self.level_up_magic_for_player(sid, spell as u8, events);
    }

    pub(super) fn tick_pet_heals(&mut self, now: i64, events: &mut Vec<WorldEvent>) {
        self.support
            .pet_heals
            .retain(|&(map, id), (remaining, next)| {
                if now < *next {
                    return true;
                }
                let Some(m) = self
                    .monsters
                    .get_mut(&map)
                    .and_then(|list| list.iter_mut().find(|m| m.id == id && m.hp > 0 && m.is_pet))
                else {
                    return false;
                };
                let Some(info) = self.provider.get_monster_info(m.monster_index) else {
                    return false;
                };
                let max = m.max_hp(info);
                let amount = i32::from((*remaining).min(5)).min(max - m.hp);
                if amount <= 0 {
                    return false;
                }
                m.hp += amount;
                *remaining -= amount as u16;
                *next = now.saturating_add(600);
                events.push(WorldEvent::MonsterHealed {
                    map_index: map,
                    monster_id: id,
                    x: m.x,
                    y: m.y,
                    amount,
                    new_hp: m.hp,
                    health_percent: (i64::from(m.hp) * 100 / i64::from(max)) as u8,
                    show_healing_effect: true,
                });
                m.hp < max && *remaining > 0
            });
    }
}
