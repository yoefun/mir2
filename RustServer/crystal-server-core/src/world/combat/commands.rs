//! 经典版人形攻击。按键只切换刺杀、半月或为烈火蓄力，攻击包单独结算。
use super::impact::{Defense, Strike};
use crate::{
    stats::Stat,
    world::{
        skills::{apply_attack_spell_scaling, job_owns_spell},
        PoisonType, SessionId, Spell, World, WorldEvent, WorldProvider,
    },
};
use crystal_game_model::{classic::melee_delay_ms, Position};
use rand::Rng;

impl<P: WorldProvider> World<P> {
    pub(crate) fn toggle_melee(
        &mut self,
        sid: SessionId,
        spell: u8,
        state: i8,
        events: &mut Vec<WorldEvent>,
    ) {
        let Some(p) = self.players.get_mut(&sid) else {
            return;
        };
        if p.dead
            || !matches!(state, 0 | 1)
            || !matches!(spell, 3 | 4 | 8)
            || !job_owns_spell(p.job, spell)
        {
            return;
        }
        let Some(magic) = p.magics.iter().find(|m| m.spell == spell) else {
            return;
        };
        let Some(info) = self.provider.get_magic_info(spell) else {
            return;
        };
        if p.level < u16::from(info.level1) {
            return;
        }
        let enabled = state == 1;
        if spell == Spell::FlamingSword as u8 {
            let cost =
                i32::from(info.base_cost) + i32::from(magic.level) * i32::from(info.level_cost);
            // HumanObject.SpellToggle 在恰好够蓝时也拒绝。消费后仍需等待本轮十秒结束。
            if !enabled || p.mp <= cost || self.time_ms < p.flaming_sword_until_ms {
                return;
            }
            p.mp -= cost;
            p.flaming_sword_until_ms = self.time_ms.saturating_add(10_000);
            events.push(WorldEvent::PlayerVitalsChanged {
                session_id: sid,
                hp: p.hp,
                mp: p.mp,
            });
        }
        if enabled {
            p.spell_toggles.insert(spell);
        } else {
            p.spell_toggles.remove(&spell);
        }
        events.push(WorldEvent::SpellToggle {
            session_id: sid,
            spell_id: spell,
            enabled,
        });
    }

    pub(crate) fn handle_attack_command(
        &mut self,
        session_id: SessionId,
        direction: u8,
        mut spell: u8,
        events: &mut Vec<WorldEvent>,
    ) {
        let Some(p) = self.players.get_mut(&session_id) else {
            return;
        };
        let now = self.time_ms;
        let busy = PoisonType::Paralysis as u16
            | PoisonType::LRParalysis as u16
            | PoisonType::Frozen as u16
            | PoisonType::Dazed as u16
            | PoisonType::Stun as u16;
        if p.dead
            || p.hp <= 0
            || direction >= 8
            || now < p.next_attack_time_ms
            || now < p.next_action_time_ms
            || (p.current_poison_mask & busy) != 0
        {
            return;
        }
        let mut level = 0;
        if spell != 0 {
            // 只接受普攻和已经启用的近战招式。CMagic 和弓手技能不可经 CAttack 绕过消耗。
            if !matches!(spell, 2 | 3 | 4 | 8) || !job_owns_spell(p.job, spell) {
                return;
            }
            let Some(magic) = p.magics.iter().find(|v| v.spell == spell) else {
                return;
            };
            let Some(info) = self.provider.get_magic_info(spell) else {
                return;
            };
            if p.level < u16::from(info.level1)
                || (spell == 2 && !p.slaying_charged)
                || (spell != 2 && !p.spell_toggles.contains(&spell))
                || (spell == 8 && now >= p.flaming_sword_until_ms)
            {
                return;
            }
            level = magic.level;
            if spell == Spell::HalfMoon as u8 {
                let cost =
                    i32::from(info.base_cost) + i32::from(level) * i32::from(info.level_cost);
                if p.mp < cost {
                    spell = 0;
                    level = 0;
                } else {
                    p.mp -= cost;
                    events.push(WorldEvent::PlayerVitalsChanged {
                        session_id,
                        hp: p.hp,
                        mp: p.mp,
                    });
                }
            }
        }
        // 攻杀用掉后本次普攻仍可再次蓄力，C# 只在蓄力成功时发送开关包。
        if spell == Spell::Slaying as u8 {
            p.slaying_charged = false;
        }
        if !p.slaying_charged
            && p.magics
                .iter()
                .find(|m| m.spell == Spell::Slaying as u8)
                .is_some_and(|m| self.skill_rng.gen_range(0..12) <= m.level)
        {
            p.slaying_charged = true;
            events.push(WorldEvent::SpellToggle {
                session_id,
                spell_id: Spell::Slaying as u8,
                enabled: true,
            });
        }
        p.next_attack_time_ms = now.saturating_add(melee_delay_ms(
            p.level,
            p.stats.total.get(Stat::AttackSpeed),
        ));
        p.next_action_time_ms = now.saturating_add(550);
        p.next_regen_time_ms = now.saturating_add(10_000);
        p.log_time_ms = now.saturating_add(10_000);
        p.direction = direction;
        let (map_index, x, y) = (p.map_index, p.x, p.y);
        events.push(WorldEvent::UserLocation {
            session_id,
            map_index,
            x,
            y,
            direction,
        });
        events.push(WorldEvent::ObjectAttack {
            session_id,
            map_index,
            x,
            y,
            direction,
            spell,
            level,
            attack_type: 0,
        });

        let stats = &p.stats.total;
        let min = stats.get(Stat::MinDC).max(0);
        let max = stats.get(Stat::MaxDC).max(min);
        let luck = stats.get(Stat::Luck);
        let mut rng = rand::thread_rng();
        let roll = rng.gen_range(0..10);
        let base = if roll < luck {
            max
        } else if roll < luck.saturating_neg() {
            min
        } else {
            rng.gen_range(min..=max)
        }
        .saturating_add(stats.get(Stat::AttackBonus).max(0));
        let holy = stats.get(Stat::Holy).max(0);
        let origin = Position { x, y };
        let Some(front) = origin.step(direction) else {
            return;
        };
        // HumanObject.Attack 主目标延迟 300 毫秒。刺杀第二格和半月侧面立即结算。
        if let Some(target) = self.combat_target_at(session_id, map_index, front, None) {
            if spell == 8 {
                self.players
                    .get_mut(&session_id)
                    .unwrap()
                    .spell_toggles
                    .remove(&spell);
                events.push(WorldEvent::SpellToggle {
                    session_id,
                    spell_id: spell,
                    enabled: false,
                });
            }
            if spell != 0 {
                self.level_up_magic_for_player(session_id, spell, events);
            }
            let power = if target.undead {
                base.saturating_add(holy)
            } else {
                base
            };
            let power = if matches!(spell, 2 | 8) {
                apply_attack_spell_scaling(&self.provider, spell, level, power)
            } else {
                power
            };
            self.strikes.schedule(
                now.saturating_add(300),
                Strike {
                    session_id,
                    map_index,
                    target,
                    spell,
                    power,
                    defense: if spell == 8 {
                        Defense::Armour
                    } else {
                        Defense::Melee
                    },
                },
            );
        } else if spell == 0 {
            self.mine_wall(session_id, front, events);
        }
        if !matches!(spell, 3 | 4) {
            return;
        }
        let power = apply_attack_spell_scaling(&self.provider, spell, level, base);
        let sides = if spell == 3 {
            [front.step(direction), None, None]
        } else {
            [7, 1, 2].map(|offset| origin.step((direction + offset) % 8))
        };
        for point in sides.into_iter().flatten() {
            if let Some(target) = self.combat_target_at(session_id, map_index, point, None) {
                if spell == 3 {
                    self.level_up_magic_for_player(session_id, spell, events);
                }
                self.resolve_strike(
                    Strike {
                        session_id,
                        map_index,
                        target,
                        spell,
                        power,
                        defense: Defense::Agility,
                    },
                    events,
                );
            }
        }
    }
}
