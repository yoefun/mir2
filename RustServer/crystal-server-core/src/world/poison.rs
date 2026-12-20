//! 经典施毒、叠加与定时扣血。技能生效与扣血均由世界时间驱动。
use crate::{
    stats::Stat,
    world::{
        configs::setup_config, PendingMagicHit, PoisonType, SessionId, Spell, World, WorldEvent,
        WorldProvider,
    },
};
use rand::Rng;

#[derive(Clone, Debug)]
pub struct PoisonInstance {
    pub owner_session_id: Option<SessionId>,
    pub poison_type: PoisonType,
    pub value: i32,
    pub duration: i64,
    pub time: i64,
    pub tick_time_ms: i64,
    pub tick_speed_ms: i64,
}

impl PoisonInstance {
    pub(crate) fn new(
        owner_session_id: Option<SessionId>,
        poison_type: PoisonType,
        value: i32,
        duration: i64,
        tick_speed_ms: i64,
    ) -> Self {
        Self {
            owner_session_id,
            poison_type,
            value,
            duration,
            time: 0,
            tick_time_ms: 0,
            tick_speed_ms,
        }
    }

    fn apply(self, list: &mut Vec<Self>) -> bool {
        use PoisonType::*;
        if self.duration <= 0 || self.tick_speed_ms <= 0 {
            return false;
        }
        if let Some(old) = list.iter_mut().find(|p| p.poison_type == self.poison_type) {
            let reject = match self.poison_type {
                Green => old.value > self.value,
                Frozen | Slow | Paralysis | LRParalysis | DelayedExplosion => true,
                _ => old.duration.saturating_sub(old.time) > self.duration,
            };
            if reject {
                return false;
            }
            *old = self;
        } else {
            list.push(self);
        }
        true
    }

    /// 对照 HumanObject.ProcessPoison 与 MonsterObject.ProcessPoison。
    /// 首次生效即结算，后续严格超过 TickTime 才结算，不因长帧重复补扣。
    /// 玩家最后一跳仍扣血，怪物到期先清除。红毒在攻击结算时降低防御。
    fn advance(
        list: &mut Vec<Self>,
        now: i64,
        player: bool,
        mut hit: impl FnMut(Option<SessionId>, i32),
    ) -> u16 {
        let mut mask = 0;
        list.retain_mut(|p| {
            if now > p.tick_time_ms {
                p.time = p.time.saturating_add(1);
                p.tick_time_ms = now.saturating_add(p.tick_speed_ms);
                let expired = p.time >= p.duration;
                if (!expired || player)
                    && p.value > 0
                    && matches!(p.poison_type, PoisonType::Green | PoisonType::Bleeding)
                {
                    hit(p.owner_session_id, p.value);
                }
                if expired {
                    return false;
                }
            }
            mask |= p.poison_type.as_u16();
            true
        });
        mask
    }
}

impl<P: WorldProvider> World<P> {
    pub(crate) fn poison_player(&mut self, target: SessionId, mut effect: PoisonInstance) -> bool {
        let Some(p) = self
            .players
            .get_mut(&target)
            .filter(|p| !p.dead && p.hp > 0)
        else {
            return false;
        };
        let cfg = setup_config();
        let caster = effect.owner_session_id;
        if (caster.is_none() || cfg.items.pvp_can_resist_poison)
            && rand::thread_rng().gen_range(0..i32::from(cfg.items.poison_resist_weight).max(1))
                < p.stats.total.get(Stat::PoisonResist)
        {
            return false;
        }
        // 施毒术调用 ApplyPoison 默认 ignoreDefence=true。
        if matches!(effect.poison_type, PoisonType::Green | PoisonType::Red) {
            effect.duration = effect
                .duration
                .saturating_sub(i64::from(p.stats.total.get(Stat::PoisonRecovery).max(0)));
        }
        let applied = effect.apply(&mut p.poisons);
        if applied {
            p.operate_time_ms = 0;
            if let Some(sid) = caster {
                self.mark_aggressor(sid, target);
            }
        }
        applied
    }

    pub(crate) fn poison_monster(&mut self, map: i32, id: u64, effect: PoisonInstance) -> bool {
        let Some(m) = self
            .monsters
            .get_mut(&map)
            .and_then(|ms| ms.iter_mut().find(|m| m.id == id && m.hp > 0))
        else {
            return false;
        };
        let caster = effect.owner_session_id;
        if !effect.apply(&mut m.poisons) {
            return false;
        }
        if let Some(sid) = caster {
            m.target_session_id.get_or_insert(sid);
            if let Some(owner) = m.owner_session_id {
                self.mark_aggressor(sid, owner);
            }
        }
        true
    }

    /// 同一连接切回选角后可复用 SessionId，不能把旧角色的伤害归到新角色。
    pub(crate) fn forget_poison_owner(&mut self, sid: SessionId) {
        for p in self.players.values_mut() {
            p.poisons
                .retain(|effect| effect.owner_session_id != Some(sid));
        }
        for m in self.monsters.values_mut().flatten() {
            m.poisons
                .retain(|effect| effect.owner_session_id != Some(sid));
        }
    }

    pub fn process_player_poison(&mut self, now_ms: i64, events: &mut Vec<WorldEvent>) {
        let mut hits = Vec::new();
        for p in self.players.values_mut() {
            if p.poisons.is_empty() && p.current_poison_mask == 0 {
                continue;
            }
            if p.dead {
                p.poisons.clear();
            }
            let target = p.session_id;
            let mask = PoisonInstance::advance(&mut p.poisons, now_ms, true, |owner, value| {
                hits.push((owner, target, value))
            });
            if mask != p.current_poison_mask {
                p.current_poison_mask = mask;
                events.push(WorldEvent::Poisoned {
                    session_id: target,
                    poison: mask,
                });
            }
        }
        for (owner, target, damage) in hits {
            self.hit_player(owner, target, damage, 0, false, events);
        }
    }

    pub(crate) fn process_monster_poison(&mut self, now: i64, events: &mut Vec<WorldEvent>) {
        for m in self.monsters.values_mut().flatten() {
            if m.hp <= 0 || (m.poisons.is_empty() && m.current_poison_mask == 0) {
                continue;
            }
            let mask = PoisonInstance::advance(&mut m.poisons, now, false, |owner, damage| {
                if let Some(attacker_session_id) = owner {
                    self.pending_magic_hits.push(PendingMagicHit {
                        due_time_ms: now,
                        attacker_session_id,
                        map_index: m.map_index,
                        target_monster_id: m.id,
                        monster_index: m.monster_index,
                        spell_id: Spell::Poisoning as u8,
                        damage,
                        damage_type: 0,
                    });
                }
            });
            if mask != m.current_poison_mask {
                m.current_poison_mask = mask;
                events.push(WorldEvent::ObjectPoisoned {
                    object_id: m.id,
                    map_index: m.map_index,
                    x: m.x,
                    y: m.y,
                    poison: mask,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poison_tick_edges_and_stronger_effect_replacement() {
        for player in [false, true] {
            let mut active = vec![];
            let poison =
                |kind, power, ticks| PoisonInstance::new(Some(7), kind, power, ticks, 2000);
            assert!(poison(PoisonType::Green, 7, 2).apply(&mut active));
            assert!(!poison(PoisonType::Green, 6, 4).apply(&mut active));
            assert!(poison(PoisonType::Red, 50, 3).apply(&mut active));
            assert!(!poison(PoisonType::Red, 50, 2).apply(&mut active));
            let mut advance = |time| {
                let mut total = 0;
                let mask = PoisonInstance::advance(&mut active, time, player, |owner, d| {
                    assert_eq!(owner, Some(7));
                    total += d;
                });
                (mask, total)
            };
            assert_eq!(advance(100), (3, 7));
            assert_eq!(advance(2100), (3, 0));
            assert_eq!(advance(2101), (2, if player { 7 } else { 0 }));
            assert_eq!(advance(10000), (0, 0));
        }
    }
}
