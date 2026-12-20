//! 怪物动作使用服务器给出的起点与目标。客户端只规划表现，不据此扣血。
use super::*;

impl Play {
    fn actor_position(&self, id: u32) -> Option<Position> {
        if self.is_me(id) {
            Some(self.motion.pos)
        } else {
            self.nearby.get(&id).map(|o| o.motion.pos)
        }
    }

    fn monster_effect(&mut self, kind: MonsterEffect, cast: Cast) {
        if self.monster_effects.len() >= 64 {
            self.monster_effects.pop_front();
        }
        self.monster_effects.push_back((kind, cast));
    }

    pub(super) fn ranged_attack(&mut self, msg: SObjectRangeAttack, now: u64) {
        let Some(actor) = self.nearby.get_mut(&msg.object_id) else {
            return;
        };
        let ObjectKind::Monster(image) = actor.kind else {
            return;
        };
        if actor.motion.pose.is_corpse() || msg.direction > 7 || actor.hidden {
            return;
        }
        let from = pos(msg.location_x, msg.location_y);
        actor.motion.set(from, msg.direction, Pose::Shoot, now);
        // 雷电僵尸等沿朝向释放，不带目标号。目标走出视野后不朝 (0, 0) 发射。
        let to = if matches!(image, 73 | 75 | 77) {
            from
        } else if let Some(to) = self.actor_position(msg.target_id) {
            to
        } else {
            return;
        };
        self.monster_effect(
            MonsterEffect::Ranged(image),
            Cast {
                owner: msg.object_id,
                from,
                target_id: msg.target_id,
                to,
                at: now,
                direction: msg.direction,
                level: msg.level,
                spell: msg.spell,
            },
        );
    }

    pub(super) fn red_moon(&mut self, id: u32, now: u64) {
        let Some(pos) = self.actor_position(id) else {
            return;
        };
        self.monster_effect(
            MonsterEffect::RedMoon,
            Cast {
                owner: 0,
                from: pos,
                target_id: id,
                to: pos,
                at: now,
                direction: 0,
                level: 0,
                spell: 0,
            },
        );
    }

    pub(super) fn show_or_hide(&mut self, id: Id, oid: u32, hidden: bool, now: u64) {
        let Some(actor) = self.nearby.get_mut(&oid) else {
            return;
        };
        if let ObjectKind::Monster(image @ (10 | 41 | 69)) = actor.kind {
            let m = &mut actor.motion;
            match id {
                Id::ObjectShow => {
                    m.set(m.pos, m.dir, Pose::Rise, now);
                    m.duration = match image {
                        10 => 1000,
                        69 => 2000,
                        _ => 1500,
                    };
                }
                Id::ObjectHide => {
                    let cast = Cast {
                        at: now,
                        owner: oid,
                        direction: m.dir,
                        from: m.pos,
                        to: m.pos,
                        target_id: 0,
                        spell: 0,
                        level: 0,
                    };
                    self.nearby.remove(&oid);
                    if self.target == Some(oid) {
                        self.target = None;
                        self.stop();
                    }
                    // 隐藏时立即释放碰撞与选中状态，收回动作独立播放。
                    self.monster_effect(MonsterEffect::Hide(image), cast);
                    return;
                }
                _ => {}
            }
        }
        actor.hidden = hidden;
    }
}
