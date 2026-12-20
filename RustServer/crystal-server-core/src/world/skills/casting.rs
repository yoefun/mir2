//! 1.76 主动技能入口。只允许三职业表内技能，所有有效施法统一确认和广播。
use super::{compute_magic_mana_cost, job_owns_spell};
use crate::world::{PoisonType, SessionId, Spell, World, WorldEvent, WorldProvider};

impl<P: WorldProvider> World<P> {
    pub(crate) fn handle_magic_command(
        &mut self,
        sid: SessionId,
        spell: u8,
        direction: u8,
        mut target_id: u32,
        mut x: i32,
        mut y: i32,
        spell_target_lock: bool,
        events: &mut Vec<WorldEvent>,
    ) {
        let now = self.time_ms;
        let Some(p) = self.players.get(&sid) else {
            return;
        };
        let Some(skill) = Spell::from_u8(spell) else {
            return;
        };
        if direction >= 8 || !job_owns_spell(p.job, spell) || matches!(spell, 1..=4 | 8 | 62) {
            return;
        }
        let Some(magic) = p.magics.iter().find(|m| m.spell == spell) else {
            return;
        };
        let Some(info) = self.provider.get_magic_info(spell) else {
            return;
        };
        let (map, cx, cy, level) = (p.map_index, p.x, p.y, magic.level);
        let busy = PoisonType::Stun as u16
            | PoisonType::Dazed as u16
            | PoisonType::Paralysis as u16
            | PoisonType::Frozen as u16;
        if p.dead
            || (skill == Spell::ShoulderDash
                && (p.in_trap_rock || p.current_poison_mask & PoisonType::LRParalysis as u16 != 0))
            || p.next_action_time_ms > now
            || p.next_spell_time_ms > now
            || p.current_poison_mask & busy != 0
            || p.level < u16::from(info.level1)
        {
            return;
        }
        if skill == Spell::Healing && target_id == 0 {
            target_id = sid;
            (x, y) = (cx, cy);
        }
        let range = u32::from(info.range);
        let valid = |x: i32, y: i32| {
            x >= 0
                && y >= 0
                && cx.abs_diff(x).max(cy.abs_diff(y)) <= if range == 0 { 16 } else { range }
        };
        if (x, y) != (0, 0) && !valid(x, y) {
            return;
        }
        if target_id != 0 {
            let target = self
                .players
                .get(&target_id)
                .filter(|v| v.map_index == map && !v.dead)
                .map(|v| (v.x, v.y))
                .or_else(|| {
                    self.monsters
                        .get(&map)?
                        .iter()
                        .find(|m| m.id == u64::from(target_id) && m.hp > 0)
                        .map(|m| (m.x, m.y))
                });
            let Some((tx, ty)) = target else { return };
            if !valid(tx, ty) || cx.abs_diff(tx).max(cy.abs_diff(ty)) > 10 {
                return;
            }
            // 面积技能未锁定时保持鼠标落点。单体技能总是追踪指定对象。
            let area = matches!(
                skill,
                Spell::FireBang
                    | Spell::IceStorm
                    | Spell::MassHiding
                    | Spell::SoulShield
                    | Spell::BlessedArmour
                    | Spell::FireWall
                    | Spell::MassHealing
                    | Spell::TrapHexagon
            );
            if !area || spell_target_lock {
                (x, y) = (tx, ty);
            }
        } else if x == 0 && y == 0 {
            (x, y) = (cx, cy)
        }
        if self
            .get_or_load_map(map)
            .is_none_or(|grid| x >= i32::from(grid.width) || y >= i32::from(grid.height))
        {
            return;
        }
        let Some(cost) = compute_magic_mana_cost(&self.provider, &p.stats.total, spell, level)
        else {
            return;
        };
        let mp = p.mp;
        let slow = p.current_poison_mask & PoisonType::Slow as u16 != 0;
        let materials = |p: &crate::world::PlayerState| {
            p.equipment
                .slots
                .iter()
                .flatten()
                .map(|item| u64::from(item.count))
                .sum::<u64>()
        };
        let before = materials(p);
        let p = self.players.get_mut(&sid).unwrap();
        p.next_attack_time_ms = p.next_attack_time_ms.max(now.saturating_add(600));
        p.next_spell_time_ms = now.saturating_add(1800);
        if skill != Spell::ShoulderDash {
            p.next_action_time_ms = now.saturating_add(if slow { 1200 } else { 600 });
        }
        if mp < cost || !self.check_and_update_magic_cooldown(sid, spell) {
            return;
        }
        let p = self.players.get_mut(&sid).unwrap();
        p.mp -= cost;
        p.direction = direction;
        p.next_regen_time_ms = now.saturating_add(10_000);
        p.log_time_ms = now.saturating_add(10_000);
        if skill != Spell::ShoulderDash {
            events.push(WorldEvent::UserLocation {
                session_id: sid,
                map_index: map,
                x: cx,
                y: cy,
                direction,
            });
        }
        let mut result = Vec::new();
        let mut cast = true;
        use Spell::*;
        match skill {
            ShoulderDash => {
                self.shoulder_dash(sid, direction, level, events);
                self.record_magic_cast_time(sid, spell);
                events.push(WorldEvent::MagicCast {
                    session_id: sid,
                    spell_id: spell,
                });
                return;
            }
            FireBall | GreatFireBall | ThunderBolt | SoulFireBall => {
                (target_id, cast) = self.cast_projectile(
                    sid,
                    spell,
                    level,
                    target_id,
                    crystal_game_model::Position { x, y },
                );
            }
            Repulsion => self.repulse(sid, level, &mut result),
            ElectricShock => self.schedule_shock(sid, map, target_id, level),
            Teleport | HellFire | FireBang | IceStorm | FireWall | ThunderStorm | Lightning
            | MagicShield => {
                self.queue_area(sid, skill, level, crystal_game_model::Position { x, y })
            }
            TurnUndead => self.turn_undead(sid, target_id, level),
            Healing | Poisoning | SummonSkeleton | SummonShinsu | Hiding | MassHiding
            | SoulShield | BlessedArmour | MassHealing => {
                cast = self.queue_aid(
                    sid,
                    skill,
                    level,
                    target_id,
                    crystal_game_model::Position { x, y },
                    &mut result,
                );
            }
            Revelation => cast = self.reveal(sid, target_id, level),
            TrapHexagon => cast = self.queue_trap(sid, map, x, y, level, &mut result),
            _ => return, // 扩展技能保留原枚举和历史存档，不再分发。
        }

        let Some(p) = self.players.get_mut(&sid) else {
            return;
        };
        let changed = materials(p) != before;
        if changed {
            self.recalc_player_equipment_stats(sid);
            events.push(WorldEvent::SpellMaterialsChanged { session_id: sid });
        }
        if cast {
            self.record_magic_cast_time(sid, spell);
        }
        // 去重原处理器的表现包，保留法术产生的其他世界事件及其先后顺序。
        for e in result {
            match &e {
                WorldEvent::ObjectMagic { session_id, .. }
                | WorldEvent::Magic { session_id, .. }
                | WorldEvent::ObjectAttack { session_id, .. }
                    if *session_id == sid =>
                {
                    continue
                }
                _ => events.push(e),
            }
        }
        events.push(WorldEvent::Magic {
            session_id: sid,
            spell_id: spell,
            target_id,
            x,
            y,
            cast,
            level,
            secondary_target_ids: vec![],
        });
        events.push(WorldEvent::ObjectMagic {
            session_id: sid,
            map_index: map,
            x: cx,
            y: cy,
            direction,
            spell,
            level,
            target_id,
            target_x: x,
            target_y: y,
            cast,
        });
    }
}
