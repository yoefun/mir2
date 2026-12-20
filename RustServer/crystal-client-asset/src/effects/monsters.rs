//! 对应 Client/MirObjects/MonsterObject.cs 的远攻帧与 GameScene.ObjectEffect 的地刺。
use super::{direction16, Animation, Library, Location};
use crystal_game_model::{Cast, MonsterEffect};

pub fn plan_monster(kind: MonsterEffect, cast: Cast, epoch: u64, mut send: impl FnMut(Animation)) {
    use Library::{DragonGlow, Monster, MonsterGlow, SpellGlow};
    use Location::{Missile, Owner, Retract, Target};
    use MonsterEffect::{Hide, Ranged, RedMoon};
    let mut clip = |location, library, start, count, delay, duration| {
        send(Animation {
            epoch,
            cast,
            location,
            library,
            start,
            count,
            at: cast.at.saturating_add(delay),
            duration,
        });
    };
    let dir = usize::from(cast.direction & 7);
    let angle = direction16(cast.from, cast.to);
    let travel = 50 * u64::from(cast.from.distance(cast.to).clamp(1, 16));
    match kind {
        // 出手 500 ms 后离手，每格飞行 50 ms。骨魔洞弓箭手共用祖玛箭矢。
        Ranged(image @ (24 | 28)) => clip(Missile, Monster(image), 224 + angle * 3, 3, 500, travel),
        Ranged(64 | 92) => clip(Missile, Monster(64), 224 + angle, 1, 500, travel),
        // ArcherGuard，每方向三帧，再跳过六帧。动画延迟与服务端 ProjectileAttack 一致。
        Ranged(139) => clip(Missile, Monster(139), 38 + angle * 9, 3, 500, travel),
        Ranged(67) => clip(
            Target,
            DragonGlow,
            400 + (cast.owner as usize % 3) * 10,
            5,
            300,
            300,
        ),
        Ranged(73) => {
            clip(Owner, MonsterGlow(73), 232 + dir * 12, 6, 0, 600);
            clip(Owner, MonsterGlow(73), 328, 12, 0, 600);
        }
        Ranged(75) => clip(Owner, MonsterGlow(75), 544 + dir * 8, 8, 0, 600),
        Ranged(77) => clip(Owner, MonsterGlow(77), 272 + dir * 8, 8, 0, 600),
        Ranged(93) => clip(Missile, MonsterGlow(93), 784 + dir * 6, 6, 500, travel),
        Ranged(99) => clip(Target, SpellGlow(2), 10, 5, 300, 300),
        Ranged(100) => clip(Missile, SpellGlow(1), 10 + angle * 10, 6, 500, travel),
        Ranged(101) => clip(Target, MonsterGlow(101), 320, 20, 300, 1000),
        Ranged(102) => clip(Missile, SpellGlow(2), 410 + angle * 10, 4, 500, travel),
        RedMoon => clip(Target, Monster(62), 32, 6, 0, 400),
        // 反向的 Hide 动作从 .Lib 指定的最后一帧起向前走。
        Hide(10) => clip(Retract, Monster(10), 5, 8, 0, 1600),
        Hide(41) => clip(Retract, Monster(41), 22, 10, 0, 1500),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crystal_game_model::Position;

    fn effects(kind: MonsterEffect) -> Vec<Animation> {
        let cast = Cast {
            owner: 101,
            target_id: 1,
            from: Position { x: 8, y: 9 },
            to: Position { x: 12, y: 9 },
            direction: 2,
            at: 120,
            level: 0,
            spell: 0,
        };
        let mut result = Vec::new();
        plan_monster(kind, cast, 12, |v| result.push(v));
        result
    }

    #[test]
    fn axes_arrows_and_lightning_use_monster_libraries_at_impact_time() {
        let axe = &effects(MonsterEffect::Ranged(24))[0];
        assert_eq!(axe.epoch, 12);
        assert_eq!(
            (axe.start, axe.count, axe.library),
            (236, 3, Library::Monster(24))
        );
        assert_eq!((axe.at, axe.at + axe.duration), (620, 820));
        assert_eq!(axe.step(89), 2);
        assert_eq!(axe.step(90), 0);
        let arrow = &effects(MonsterEffect::Ranged(92))[0];
        assert_eq!((arrow.start, arrow.library), (228, Library::Monster(64)));
        let sentry = &effects(MonsterEffect::Ranged(139))[0];
        assert_eq!(
            (sentry.start, sentry.count, sentry.library),
            (74, 3, Library::Monster(139))
        );
        assert_eq!((sentry.at, sentry.duration), (620, 200));
        assert_eq!(sentry.step(90), 0);
        let bolt = effects(MonsterEffect::Ranged(73));
        assert_eq!([bolt[0].start, bolt[1].start], [256, 328]);
        assert!(effects(MonsterEffect::Ranged(500)).is_empty());
        let spikes = &effects(MonsterEffect::RedMoon)[0];
        assert_eq!(
            (spikes.start, spikes.count, spikes.at, spikes.duration),
            (32, 6, 120, 400)
        );
        assert!(matches!(spikes.location, Location::Target));
    }

    #[test]
    fn burrowing_displays_frames_in_reverse_and_stays_on_its_tile() {
        for (id, first, last) in [(10, 12, 5), (41, 31, 22)] {
            let a = &effects(MonsterEffect::Hide(id))[0];
            assert!(matches!(a.location, Location::Retract));
            assert_eq!(a.start + a.step(0), first);
            assert_eq!(a.start + a.step(a.duration - 1), last);
            assert_eq!(a.start + a.step(u64::MAX), last);
        }
    }
}
