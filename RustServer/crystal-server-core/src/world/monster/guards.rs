//! 对照 Guard、TownArcher。只启用随库经典版的守卫 AI 6、58 和城镇弓箭手 57。
//! 冰宫、元素、恶魔、国王与高级弓箭守卫（102..105、113）属于扩展，不参与选敌和攻击。
use super::{MonsterInfo, MonsterInstance};
use crate::world::{
    combat::{
        impact::Defense,
        monsters::{Aim, Source},
    },
    types::AttackMode,
    SessionId, World, WorldEvent, WorldProvider,
};
use crystal_game_model::Position;

pub(crate) fn sentry(ai: u8) -> bool {
    matches!(ai, 6 | 58)
}

pub(crate) fn guard(ai: u8) -> bool {
    sentry(ai) || ai == 57
}

#[derive(Clone, Copy)]
struct Target {
    aim: Aim,
    at: Position,
    direction: u8,
}

impl<P: WorldProvider> World<P> {
    fn guard_can_hit(&self, ai: u8, t: &MonsterInstance) -> bool {
        if !sentry(ai) || t.hp <= 0 || t.dead {
            return false;
        }
        let Some(info) = self.provider.get_monster_info(t.monster_index) else {
            return false;
        };
        // 鸡、鹿、树和守卫不受守卫攻击。道士守卫另看宠物主人的攻击模式。
        if matches!(info.ai, 1..=3 | 102..=105 | 113) || guard(info.ai) {
            return false;
        }
        match t.owner_session_id {
            None => true,
            Some(id) => self.players.get(&id).is_some_and(|owner| match ai {
                6 => owner.pk_points >= 200,
                58 => AttackMode::from_u8(owner.attack_mode) != AttackMode::Peace,
                _ => false,
            }),
        }
    }

    fn guard_target(
        &self,
        m: &MonsterInstance,
        info: &MonsterInfo,
        reds: &[SessionId],
    ) -> Option<Target> {
        let origin = Position { x: m.x, y: m.y };
        let range = u32::from(info.view_range);
        let archer = info.ai == 57;
        let mut best = None;
        let mut closest = u32::MAX;
        // TownArcher.FindTarget 只搜索红名，射程上限十格。
        for &sid in reds {
            let p = &self.players[&sid];
            if p.map_index != m.map_index
                || (p.hidden && (info.cool_eye == 0 || info.level < p.level))
            {
                continue;
            }
            let at = Position { x: p.x, y: p.y };
            let d = origin.distance(at);
            if d == 0 || d > range || d >= closest || (archer && d > 10) {
                continue;
            }
            closest = d;
            best = Some(Target {
                aim: Aim::Player(sid),
                at,
                direction: p.direction,
            });
        }
        if archer {
            return best;
        }
        let mut previous = 0;
        self.monsters[&m.map_index].nearby(m.x, m.y, range, None, |i, t| {
            let at = Position { x: t.x, y: t.y };
            let d = origin.distance(at);
            // 等距时玩家优先，怪物按刷出顺序取首位。空间索引不决定战斗结果。
            if d == 0
                || d > closest
                || (d == closest && i >= previous)
                || !self.guard_can_hit(info.ai, t)
            {
                return;
            }
            previous = i;
            closest = d;
            best = Some(Target {
                aim: Aim::GuardMonster(t.id),
                at,
                direction: t.direction,
            });
        });
        best
    }

    pub(in crate::world) fn process_guard_ai(&mut self, now: i64, events: &mut Vec<WorldEvent>) {
        let mut reds: Vec<_> = self
            .players
            .iter()
            .filter(|(_, p)| !p.dead && p.hp > 0 && p.pk_points >= 200)
            .map(|(&id, _)| id)
            .collect();
        reds.sort_unstable();
        let mut actions = Vec::new();
        // 先只读选敌，复用同图索引。巡逻与攻击在第二阶段执行，不移动怪物列表的下标。
        for (&map, list) in &self.monsters {
            for (i, m) in list.iter().enumerate() {
                if m.hp <= 0
                    || m.dead
                    || m.is_pet
                    || now < m.next_attack_time_ms
                    || now < m.shock_time_ms
                {
                    continue;
                }
                let Some(info) = self
                    .provider
                    .get_monster_info(m.monster_index)
                    .filter(|info| guard(info.ai))
                else {
                    continue;
                };
                if let Some(target) = self.guard_target(m, info, &reds) {
                    actions.push((map, i, Some(target)));
                } else if now >= m.next_move_time_ms && now >= m.route_wait_until_ms {
                    actions.push((map, i, None));
                }
            }
        }
        for (map, i, order) in actions {
            let Some(target) = order else {
                self.guard_patrol(map, i, now, events);
                continue;
            };
            let m = &mut self.monsters.get_mut(&map).unwrap()[i];
            let info = self.provider.get_monster_info(m.monster_index).unwrap();
            let origin = Position { x: m.x, y: m.y };
            let archer = info.ai == 57;
            if archer && now >= m.fear_until_ms {
                // TownArcher.FearTime，第一次发现目标后在下一次 AI 更新出箭。
                m.fear_until_ms = now.saturating_add(2000);
                continue;
            }
            m.next_attack_time_ms =
                now.saturating_add(Self::compute_monster_attack_delay_ms(info.attack_speed));
            let source = Source::from(&*m);
            if archer {
                let Aim::Player(id) = target.aim else {
                    continue;
                };
                m.direction = origin.towards(target.at).unwrap_or(m.direction);
                events.push(WorldEvent::ObjectRangeAttack {
                    object_id: m.id,
                    map_index: map,
                    x: m.x,
                    y: m.y,
                    direction: m.direction,
                    target_id: u64::from(id),
                    target_x: target.at.x,
                    target_y: target.at.y,
                    spell: 0,
                    level: 0,
                    attack_type: 0,
                });
            } else {
                // Guard.Attack 在目标背后出刀并回到原地，不改变占位和巡逻朝向。
                let direction = target.direction & 7;
                let strike = target.at.step((direction + 4) & 7).unwrap_or(target.at);
                events.push(WorldEvent::GuardAttack {
                    object_id: m.id,
                    map_index: map,
                    origin,
                    facing: m.direction,
                    strike,
                    direction,
                });
            }
            let (defense, delay) = if archer {
                (
                    Defense::Melee,
                    500 + 50 * i64::from(origin.distance(target.at)),
                )
            } else {
                (Defense::Armour, 300)
            };
            self.schedule_guard_hit(source, target.aim, defense, delay);
        }
    }

    fn guard_patrol(&mut self, map: i32, slot: usize, now: i64, events: &mut Vec<WorldEvent>) {
        let m = &self.monsters[&map][slot];
        let Some(points) = self
            .respawns
            .get(&map)
            .and_then(|list| list.get(m.spawn_slot?))
            .and_then(|rt| rt.route_points.as_deref())
            .filter(|p| !p.is_empty())
        else {
            return;
        };
        let mut idx = (m.route_index.max(0) as usize) % points.len();
        let from = Position { x: m.x, y: m.y };
        let id = m.id;
        let point = &points[idx];
        if (point.x, point.y) == (from.x, from.y) {
            idx = (idx + 1) % points.len();
            let guard = &mut self.monsters.get_mut(&map).unwrap()[slot];
            guard.route_index = idx as i32;
            if point.delay_ms > 0 {
                // ProcessRoute 额外等待 RoamDelay，按毫秒读取路线的第三列。
                guard.route_wait_until_ms = now.saturating_add(1000).saturating_add(point.delay_ms);
                return;
            }
        }
        let goal = Position {
            x: points[idx].x,
            y: points[idx].y,
        };
        self.monsters.get_mut(&map).unwrap()[slot].route_wait_until_ms = now.saturating_add(500);
        let Some(direction) = from.towards(goal) else {
            return;
        };
        let Some(terrain) = self.get_or_load_map(map) else {
            return;
        };
        if !terrain.valid_point(goal.x, goal.y) {
            return;
        }
        // 相邻终点被占时等待。远处路点有障碍时按 C# MoveTo 顺/逆时针逐方向试走。
        let attempts = if from.distance(goal) == 1 { 1 } else { 8 };
        let side = if rand::random::<bool>() { 1 } else { 7 };
        let Some((direction, to)) = (0..attempts).find_map(|i| {
            let d = (direction + i * side) & 7;
            let to = from.step(d)?;
            (terrain.valid_point(to.x, to.y)
                && terrain.can_move(from.x as u16, from.y as u16, to.x as u16, to.y as u16)
                && !self.is_cell_blocked(map, to.x, to.y))
            .then_some((d, to))
        }) else {
            return;
        };
        let m = &self.monsters[&map][slot];
        let speed = self
            .provider
            .get_monster_info(m.monster_index)
            .unwrap()
            .move_speed;
        let m = &mut self.monsters.get_mut(&map).unwrap()[slot];
        m.x = to.x;
        m.y = to.y;
        m.direction = direction;
        m.next_move_time_ms = now.saturating_add(Self::compute_monster_move_delay_ms(speed));
        self.remove_monster_from_occupancy(id, map, from.x, from.y);
        self.add_monster_to_occupancy(id, map, to.x, to.y);
        events.push(WorldEvent::ObjectLocation {
            object_id: id,
            map_index: map,
            x: to.x,
            y: to.y,
            direction,
        });
    }

    pub(in crate::world) fn guard_kill(
        &mut self,
        source: Source,
        ai: u8,
        id: u64,
        events: &mut Vec<WorldEvent>,
    ) {
        let map_index = source.map;
        let Some(target) = self
            .monsters
            .get(&map_index)
            .and_then(|list| list.iter().find(|m| m.id == id))
            .filter(|m| self.guard_can_hit(ai, m))
        else {
            return;
        };
        let (x, y, direction, damage) = (target.x, target.y, target.direction, target.hp);
        self.mark_monster_dead(map_index, id);
        // 守卫没有玩家经验归属，不分配任务进度、经验或玩家专属掉落。
        events.push(WorldEvent::ObjectStruck {
            attacker_id: source.id as u32,
            target_id: id,
            map_index,
            x,
            y,
            direction,
            damage,
            damage_type: 0,
            health_percent: 0,
            show_struck: true,
        });
        events.push(WorldEvent::MonsterDied {
            object_id: id,
            map_index,
            x,
            y,
            direction,
        });
    }
}
