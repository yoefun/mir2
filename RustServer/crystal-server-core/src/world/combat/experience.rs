//! PlayerObject.WinExp。队伍计数与任务共用同图、存活、可视范围内的成员。
use crate::{
    stats::Stat,
    world::{configs::setup_config, SessionId, World, WorldEvent, WorldProvider},
};

fn reduced(amount: u32, level: u16, target: u16) -> u32 {
    let gap = u32::from(level.saturating_sub(target.saturating_add(10)));
    amount
        .saturating_sub((amount / 15).max(1).saturating_mul(gap))
        .max(1)
}

fn share(base: u32, count: usize, level: u16, sum: u32) -> u32 {
    const RATE: [f32; 11] = [1.0, 1.3, 1.4, 1.5, 1.6, 1.7, 1.8, 1.9, 2.0, 2.1, 2.2];
    if count < 2 {
        return base;
    }
    (base as f32 * RATE[count.min(RATE.len()) - 1] * f32::from(level) / sum.max(1) as f32) as u32
}

impl<P: WorldProvider> World<P> {
    pub(crate) fn nearby_party_members(&self, sid: SessionId) -> Vec<SessionId> {
        let Some(me) = self.players.get(&sid) else {
            return Vec::new();
        };
        let mut members = vec![sid];
        if let Some(id) = me.party_id {
            members.extend(
                self.players
                    .values()
                    .filter(|p| {
                        p.session_id != sid
                            && !p.dead
                            && p.party_id == Some(id)
                            && p.map_index == me.map_index
                            && p.x.abs_diff(me.x) <= 16
                            && p.y.abs_diff(me.y) <= 16
                    })
                    .map(|p| p.session_id),
            );
            members[1..].sort_unstable();
        }
        members
    }

    pub(crate) fn reward_monster_experience(
        &mut self,
        sid: SessionId,
        index: i32,
        amount: u32,
        events: &mut Vec<WorldEvent>,
    ) {
        if amount == 0 {
            return;
        }
        let Some(me) = self.players.get(&sid).filter(|p| !p.dead) else {
            return;
        };
        let Some(info) = self.provider.get_monster_info(index) else {
            return;
        };
        let config = setup_config();
        let amount = if config.optional.exp_mob_level_difference {
            reduced(amount, me.level, info.level)
        } else {
            amount
        };
        let amount = (amount as f32 * config.game.exp_rate) as u32;
        let members = self.nearby_party_members(sid);
        let sum = members
            .iter()
            .map(|m| u32::from(self.players[m].level))
            .sum::<u32>();
        for &member in &members {
            let p = &self.players[&member];
            let rate = p.stats.total.get(Stat::ExpRatePercent).max(0) as u64;
            let part = u64::from(share(amount, members.len(), p.level, sum));
            let amount = (part + part * rate / 100).min(u64::from(u32::MAX)) as u32;
            if amount == 0 {
                continue;
            }
            // 先累计本次经验，再用升级包中的余量覆盖，避免客户端重复加上本次击杀。
            events.push(WorldEvent::GainExperience {
                session_id: member,
                amount,
            });
            if self.gain_experience_for_session(member, amount, events) {
                if let Some((hp, mp)) = self.player_current_hp_mp(member) {
                    events.push(WorldEvent::PlayerVitalsChanged {
                        session_id: member,
                        hp,
                        mp,
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn level_difference_and_party_split() {
        assert_eq!(reduced(150, 20, 10), 150);
        assert_eq!(reduced(150, 21, 10), 140);
        assert_eq!(reduced(150, 50, 10), 1);
        assert_eq!(reduced(10, 23, 10), 7);
        assert_eq!(share(100, 1, 30, 30), 100);
        assert_eq!((share(100, 2, 30, 50), share(100, 2, 20, 50)), (78, 52));
    }
}
