//! 经典客户端的动作图帧表。演出和真实图库检查使用相同的映射。
mod monsters;
use crate::classic::Library;
use bevy::prelude::Component;
use crystal_game_model::{Cast, Position};
pub use monsters::plan_monster;

#[derive(Clone, Copy, Debug)]
pub enum Location {
    Owner,
    Target,
    Tile(Position),
    Missile,
    Retract,
}

#[derive(Component, Debug)]
pub struct Animation {
    pub epoch: u64,
    pub cast: Cast,
    pub location: Location,
    pub library: Library,
    pub start: usize,
    pub count: usize,
    pub at: u64,
    pub duration: u64,
}

impl Animation {
    /// 返回本帧和预读帧在原始图库中的相对位置。收回动作从最后一帧倒放。
    pub fn step(&self, elapsed: u64) -> usize {
        if self.count == 0 || self.duration == 0 {
            return 0;
        }
        if matches!(self.location, Location::Missile) {
            return (elapsed / 30) as usize % self.count;
        }
        let step = (elapsed.min(self.duration - 1) * self.count as u64 / self.duration) as usize;
        if matches!(self.location, Location::Retract) {
            self.count - 1 - step
        } else {
            step
        }
    }
}

fn direction16(from: Position, to: Position) -> usize {
    if from == to {
        return 0;
    }
    let angle = (to.x as f32 - from.x as f32).atan2(from.y as f32 - to.y as f32);
    (angle * (8. / std::f32::consts::PI)).round() as i32 as usize & 15
}

pub fn plan(
    cast: Cast,
    epoch: u64,
    walkable: impl Fn(Position) -> bool,
    mut send: impl FnMut(Animation),
) {
    use Location::*;
    // MapEffect.Mine 对应 Effect.Lib 每方向八帧中的前三帧。
    if cast.spell == 201 {
        send(Animation {
            epoch,
            cast,
            location: Tile(cast.from),
            library: Library::Effect,
            start: 8 * usize::from(cast.direction & 7),
            count: 3,
            at: cast.at,
            duration: 240,
        });
        return;
    }
    let mut clip = |location, lib, start, count, delay, duration| {
        send(Animation {
            epoch,
            cast,
            location,
            library: Library::SpellGlow(lib),
            start,
            count,
            at: cast.at.saturating_add(delay),
            duration,
        });
    };
    // PlayerObject.Spell 和 Missile 的编号是 Magic.Lib/Magic2.Lib 的图帧索引。
    if matches!(cast.spell, 2 | 3 | 4 | 8) {
        let base = match cast.spell {
            2 => 1820,
            3 => 2190,
            4 => 2560,
            _ => 3480,
        };
        let level = if cast.spell == 8 {
            0
        } else {
            usize::from(cast.level.min(3))
        };
        clip(
            Owner,
            1,
            base + level * 90 + usize::from(cast.direction) * 10,
            6,
            0,
            600,
        );
        return;
    }
    let startup = match cast.spell {
        31 => (1, 0, 10),
        32 => (1, 900, 6),
        33 => (1, 1560, 10),
        34 => (1, 400, 10),
        35 => (1, 920, 10),
        36 => (2, 20, 3),
        37 => (1, 1590, 10),
        38 => (1, 1650, 10),
        39 => (1, 1620, 10),
        40 => (1, 970 + 20 * usize::from(cast.direction), 6),
        42 => (1, 1680, 10),
        43 => (1, 3880, 10),
        44 => (1, 3920, 10),
        46 => (1, 3840, 10),
        61 => (1, 200, 10),
        63 => (1, 600, 10),
        65 => (1, 1500, 10),
        67 => (1, 1520, 10),
        70 => (1, 3960, 20),
        73 => (1, 1380, 10),
        75 => (1, 1790, 10),
        78 => (2, 0, 10),
        _ => (1, 0, 0),
    };
    let windup = if cast.spell == 36 { 300 } else { 500 };
    if startup.2 != 0 {
        clip(
            Owner,
            startup.0,
            startup.1,
            startup.2,
            0,
            if cast.spell == 70 { 1200 } else { windup },
        )
    }
    let mut impact = windup;
    if matches!(cast.spell, 31 | 34 | 64 | 68 | 69 | 71) {
        let (base, count) = match cast.spell {
            31 => (10, 6),
            34 => (410, 6),
            _ => (1160, 3),
        };
        let travel = u64::from(cast.from.distance(cast.to).min(16)) * 50;
        if travel > 0 {
            clip(
                Missile,
                1,
                base + 10 * direction16(cast.from, cast.to),
                count,
                windup,
                travel,
            );
            impact += travel;
        }
    }
    match cast.spell {
        31 => clip(Target, 1, 170, 10, impact, 600),
        33 => clip(Target, 1, 1570, 10, impact, 1000),
        34 => clip(Target, 1, 570, 10, impact, 600),
        35 => crystal_game_model::classic::hell_fire(
            cast.from,
            cast.direction,
            cast.level,
            walkable,
            |pos, delay| {
                clip(Tile(pos), 1, 930, 6, u64::from(delay), 500);
            },
        ),
        36 => clip(Target, 2, 10, 5, impact, 400),
        38 => clip(Tile(cast.to), 1, 1660, 10, impact, 1000),
        44 => clip(Target, 1, 3930, 15, impact, 1000),
        46 => clip(Tile(cast.to), 1, 3850, 20, impact, 1300),
        61 => clip(Target, 1, 370, 10, impact, 800),
        63 => clip(Target, 1, 770, 10, impact, 1000),
        64 => clip(Target, 1, 1360, 10, impact, 600),
        68 => clip(Tile(cast.to), 1, 1540, 10, impact, 800),
        69 => clip(Tile(cast.to), 1, 1320, 15, impact, 1200),
        70 => clip(Target, 1, 3990, 10, impact, 1000),
        71 => clip(Tile(cast.to), 1, 1340, 15, impact, 1200),
        75 => clip(Tile(cast.to), 1, 1800, 10, impact, 1000),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fireball() -> Cast {
        Cast {
            at: 100,
            owner: 1,
            spell: 31,
            level: 3,
            direction: 2,
            from: Position { x: 2, y: 5 },
            target_id: 2,
            to: Position { x: 8, y: 5 },
        }
    }
    #[test]
    fn missile_honours_direction_lifetime_and_impact() {
        let mut fx = vec![];
        let cast = fireball();
        plan(cast, 7, |_| true, |p| fx.push(p));
        let seq = fx
            .iter()
            .map(|a| (a.start, a.count, a.at, a.duration))
            .collect::<Vec<_>>();
        assert_eq!(
            seq,
            [(0, 10, 100, 500), (50, 6, 600, 300), (170, 10, 900, 600)]
        );
        for dir in 0..8 {
            assert_eq!(
                direction16(cast.from, cast.from.step(dir).unwrap()),
                2 * dir as usize
            );
        }
    }

    #[test]
    fn hell_fire_respects_level_blockers_and_exact_hit_times() {
        for (level, expected) in [(2, 2), (3, 10)] {
            let mut fx = vec![];
            plan(
                Cast {
                    spell: 35,
                    level,
                    ..fireball()
                },
                1,
                |p| p != (Position { x: 5, y: 5 }),
                |a| {
                    if let Location::Tile(pos) = a.location {
                        fx.push((pos, a.at));
                    }
                },
            );
            assert_eq!(fx.len(), expected);
            assert_eq!(fx[0], (Position { x: 3, y: 5 }, 600));
            assert_eq!(fx[1], (Position { x: 4, y: 5 }, 700));
            assert!(!fx.iter().any(|(p, _)| p.y == 5 && p.x >= 5));
            if level == 3 {
                assert_eq!(fx.last(), Some(&(Position { x: 6, y: 1 }, 900)));
            }
        }
    }

    #[test]
    fn warrior_magic_frames_and_revelation_follow_caster_and_target() {
        for (spell, start) in [(2, 2110), (3, 2480), (4, 2850), (8, 3500)] {
            let mut clips = Vec::new();
            plan(
                Cast {
                    spell,
                    ..fireball()
                },
                1,
                |_| true,
                |a| clips.push(a),
            );
            assert_eq!(clips.len(), 1);
            assert_eq!(clips[0].start, start);
            assert!(matches!(clips[0].location, Location::Owner));
        }
        let mut clips = Vec::new();
        plan(
            Cast {
                spell: 70,
                ..fireball()
            },
            1,
            |_| true,
            |a| clips.push((a.start, a.at)),
        );
        assert_eq!(clips, [(3960, 100), (3990, 600)]);
    }

    #[test]
    fn summons_use_second_archive_and_block_expansion_effects() {
        let mut fx = Vec::new();
        plan(
            Cast {
                spell: 78,
                ..fireball()
            },
            9,
            |_| true,
            |p| fx.push(p),
        );
        assert_eq!(fx.len(), 1);
        assert_eq!(fx[0].library.filename().unwrap(), "Magic2.Lib");
        assert_eq!(fx[0].epoch, 9);
        plan(
            Cast {
                spell: 121,
                ..fireball()
            },
            10,
            |_| true,
            |_| panic!("扩展技能不能播放"),
        );
    }
}
