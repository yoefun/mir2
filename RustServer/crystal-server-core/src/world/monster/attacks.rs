//! 对照 Server/MirObjects/Monsters 中的 InAttackRange、Attack 和 ProcessTarget。
//! AI 在世界更新阶段只选择动作与目标，伤害走 combat::monsters 的定时队列。
use super::{MonsterAiState, MonsterInstance};
use crate::{
    stats::Stat,
    world::{
        combat::{
            impact::Defense,
            monsters::{Aim, Source},
        },
        SessionId, World, WorldEvent, WorldProvider,
    },
};
use crystal_game_model::Position;
use rand::Rng;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Area {
    Target,
    Line(u32),
    RedMoon,
    Centipede,
    DarkDevil,
}

#[derive(Clone, Copy, Debug)]
struct Attack {
    defense: Defense,
    area: Area,
    delay: i64,
    projectile: bool,
    extra_cooldown: i64,
}

impl Attack {
    fn choose(ai: u8, from: Position, to: Position, view: u8) -> Option<Self> {
        use Defense::{Magic, MagicAgility, Melee};
        let distance = from.distance(to);
        if distance == 0 {
            return None;
        }
        let dx = from.x.abs_diff(to.x);
        let dy = from.y.abs_diff(to.y);
        let aligned = dx == 0 || dy == 0 || dx == dy;
        let mut a = Self {
            defense: Melee,
            area: Area::Target,
            delay: 300,
            projectile: false,
            extra_cooldown: 0,
        };
        match ai {
            1..=3 | 12 | 39 | 56 => return None,
            37 if distance == 1 => {}
            4 | 19 | 26 | 29 | 35 | 37 => {
                let reach = match ai {
                    26 => 6,
                    37 => 3,
                    _ => 2,
                };
                if !aligned || distance > reach {
                    return None;
                }
                a.area = Area::Line(reach);
                a.projectile = ai == 26;
                if matches!(ai, 26 | 37) {
                    a.defense = MagicAgility
                }
                if ai == 29 {
                    a.delay = 250;
                }
            }
            8 if distance <= 6 => {
                a.projectile = true;
                a.delay = 500 + 50 * i64::from(distance);
            }
            13 if distance <= u32::from(view) => {
                a.area = Area::RedMoon;
            }
            14 if distance <= 7 => {
                a.area = Area::Centipede;
                a.defense = Magic;
                a.delay = 500;
            }
            20 if distance <= 3 => {
                a.projectile = true;
                a.defense = MagicAgility;
                a.area = Area::DarkDevil;
                a.delay = 500;
            }
            16 | 30..=34 => {
                let reach = match ai {
                    16 => 9,
                    30 => 7,
                    31 | 32 => 8,
                    33 | 34 => 6,
                    _ => unreachable!(),
                };
                if distance > reach {
                    return None;
                }
                if distance == 1 {
                    if !matches!(ai, 30 | 34) {
                        a.defense = MagicAgility;
                    }
                } else {
                    a.projectile = true;
                    a.extra_cooldown = if ai == 30 { 0 } else { 500 };
                    a.defense = if ai == 30 { MagicAgility } else { Magic };
                    a.delay = 500
                        + if matches!(ai, 30 | 32 | 34) {
                            50 * i64::from(distance)
                        } else {
                            0
                        };
                }
            }
            _ if distance > 1 => return None,
            7 | 10 | 17 | 22 | 28 => a.defense = MagicAgility,
            _ => {}
        }
        Some(a)
    }
}

pub(crate) fn rooted(ai: u8) -> bool {
    matches!(ai, 3 | 5 | 12 | 13 | 14 | 39 | 56)
}

impl<P: WorldProvider> World<P> {
    /// 返回下一步移动方向。攻击中、冷却中或不能移动时返回 None。
    pub(crate) fn monster_action(
        &mut self,
        m: &mut MonsterInstance,
        sid: SessionId,
        target: Position,
        events: &mut Vec<WorldEvent>,
    ) -> Option<u8> {
        let info = self.provider.get_monster_info(m.monster_index)?;
        let ai = info.ai;
        let view = info.view_range;
        let now = self.time_ms;
        let from = Position { x: m.x, y: m.y };
        let dir = from.towards(target)?;
        let distance = from.distance(target);
        if distance > 16 {
            m.target_session_id = None;
            m.ai_state = MonsterAiState::Idle;
            return None;
        }
        if now < m.next_attack_time_ms {
            return None;
        }
        // 掷斧骷髅每五秒尝试拉开距离，随后才在六格内投斧。
        if ai == 8 && (now >= m.fear_until_ms || distance > 6) {
            m.fear_until_ms = now.saturating_add(5000);
            m.next_attack_time_ms = now.saturating_add(300);
            return Some(if distance >= 6 { dir } else { (dir + 4) & 7 });
        }
        // 触发范围攻击后的冷却期内，DarkDevil 回到普通近战。
        let style = if ai == 20 && now < m.special_mode_until_ms {
            0
        } else {
            ai
        };
        let Some(mut a) = Attack::choose(style, from, target, view) else {
            return (!rooted(ai)).then_some(dir);
        };
        if matches!(a.area, Area::DarkDevil) {
            m.special_mode_until_ms = now.saturating_add(1000 * self.skill_rng.gen_range(2..=4));
        }
        let (lo, hi) = if ai == 19
            && (from
                .step(dir)
                .and_then(|p| p.step(dir))
                .and_then(|p| self.line_target(m.map_index, p))
                .is_some()
                || self.skill_rng.gen_ratio(1, 5))
        {
            a.projectile = true;
            a.defense = Defense::MagicAgility;
            (Stat::MinMC, Stat::MaxMC)
        } else {
            (Stat::MinDC, Stat::MaxDC)
        };
        let min = info
            .stats
            .get(lo)
            .saturating_add(m.buff_stats.get(lo))
            .max(0);
        let max = info
            .stats
            .get(hi)
            .saturating_add(m.buff_stats.get(hi))
            .max(min);
        let cooldown = Self::compute_monster_attack_delay_ms(info.attack_speed) + a.extra_cooldown;
        m.next_attack_time_ms = now.saturating_add(cooldown);
        m.next_move_time_ms = m.next_move_time_ms.max(now.saturating_add(300));
        m.ai_state = MonsterAiState::Attack;
        if !matches!(a.area, Area::Centipede | Area::RedMoon) {
            m.direction = dir;
        }
        let source = Source::from(&*m);
        let map = m.map_index;
        let event = if a.projectile {
            WorldEvent::ObjectRangeAttack {
                object_id: m.id,
                map_index: map,
                x: m.x,
                y: m.y,
                direction: m.direction,
                target_id: if matches!(ai, 19 | 20 | 26) {
                    0
                } else {
                    u64::from(sid)
                },
                target_x: 0,
                target_y: 0,
                spell: 0,
                level: 0,
                attack_type: 0,
            }
        } else {
            WorldEvent::ObjectAttack {
                session_id: m.id as u32,
                map_index: map,
                x: m.x,
                y: m.y,
                direction: m.direction,
                spell: 0,
                level: 0,
                attack_type: u8::from(ai == 37 && distance > 1),
            }
        };
        events.push(event);
        match a.area {
            Area::Target => {
                let power = self.skill_rng.gen_range(min..=max);
                let aim = if ai == 33 && a.projectile {
                    Aim::Minotaur(sid)
                } else {
                    Aim::Player(sid)
                };
                self.schedule_monster_hit(source, aim, power, a.defense, a.delay);
            }
            Area::DarkDevil => {
                self.schedule_monster_hit(source, Aim::DarkDevil, 0, a.defense, a.delay)
            }
            Area::Line(reach) => {
                let power = self.skill_rng.gen_range(min..=max);
                let mut pos = from;
                for step in 1..=reach {
                    pos = pos.step(dir)?;
                    if let Some(id) = self.line_target(map, pos) {
                        self.schedule_monster_hit(
                            source,
                            Aim::Player(id),
                            power,
                            a.defense,
                            a.delay + 50 * i64::from(step),
                        );
                    }
                }
            }
            Area::RedMoon => {
                for id in self.monster_targets(map, from, u32::from(view), false) {
                    let power = self.skill_rng.gen_range(min..=max);
                    if power > 0 {
                        events.push(WorldEvent::ObjectEffect {
                            session_id: id,
                            effect: 4,
                        });
                        self.schedule_monster_hit(
                            source,
                            Aim::Player(id),
                            power,
                            a.defense,
                            a.delay,
                        );
                    }
                }
            }
            Area::Centipede => {
                self.schedule_monster_hit(source, Aim::Centipede(from), 0, a.defense, a.delay)
            }
        }
        None
    }

    fn line_target(&self, map: i32, pos: Position) -> Option<SessionId> {
        self.occupancy
            .get(&map)?
            .get(&(pos.x, pos.y))?
            .players
            .iter()
            .copied()
            .find(|id| self.players.get(id).is_some_and(|p| !p.dead && p.hp > 0))
    }
}

#[test]
fn ranges_line_angles_and_damage_types_follow_monster_classes() {
    let at = |ai, x, y| Attack::choose(ai, Position { x: 0, y: 0 }, Position { x, y }, 9);
    for ai in [1, 2, 3, 56] {
        assert!(at(ai, 1, 0).is_none());
    }
    for (ai, max) in [
        (0, 1),
        (4, 2),
        (8, 6),
        (13, 9),
        (14, 7),
        (16, 9),
        (19, 2),
        (20, 3),
        (26, 6),
        (29, 2),
        (30, 7),
        (31, 8),
        (32, 8),
        (33, 6),
        (34, 6),
        (35, 2),
        (37, 3),
    ] {
        assert!(at(ai, 0, 0).is_none());
        assert!(at(ai, max, max).is_some(), "{ai}");
        assert!(at(ai, max + 1, 0).is_none(), "{ai}");
    }
    for ai in [4, 19, 26, 29, 35, 37] {
        assert!(at(ai, 2, 1).is_none());
        assert!(at(ai, 1, 0).is_some());
    }
    assert_eq!(at(37, 1, 1).unwrap().area, Area::Target);
    assert_eq!(at(37, 2, 2).unwrap().area, Area::Line(3));
    assert_eq!(at(30, 1, 1).unwrap().defense, Defense::Melee);
    assert_eq!(at(31, 1, 1).unwrap().defense, Defense::MagicAgility);
    assert_eq!(at(31, 2, 1).unwrap().defense, Defense::Magic);
    assert_eq!(at(32, 2, 1).unwrap().delay, 600);
    assert_eq!(at(8, 4, 2).unwrap().delay, 700);
}
