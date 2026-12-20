//! 角色增益、异常状态及剩余时间。暂停时保留剩余毫秒，重发 AddBuff 时覆盖旧值。
use super::*;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Condition {
    pub poison: u16,
    pub shield: bool,
}

impl Condition {
    pub fn ailments(self) -> impl Iterator<Item = &'static str> {
        [
            (1, "绿毒"),
            (2, "红毒"),
            (4, "减速"),
            (8, "冰冻"),
            (16, "眩晕"),
            (32 | 256, "麻痹"),
            (128, "流血"),
            (512, "失明"),
            (1024, "昏迷"),
        ]
        .into_iter()
        .filter_map(move |(mask, name)| (self.poison & mask != 0).then_some(name))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Buff {
    pub label: &'static str,
    pub paused: bool,
    pub(super) stats: crystal_game_model::stats::Stats,
    remaining: Option<u64>,
    at: u64,
}

impl Buff {
    pub fn remaining_ms(&self, now: u64) -> Option<u64> {
        self.remaining.map(|ms| {
            if self.paused {
                ms
            } else {
                ms.saturating_sub(now.saturating_sub(self.at))
            }
        })
    }

    fn pause(&mut self, state: bool, now: u64) {
        self.remaining = self.remaining_ms(now);
        self.paused = state;
        self.at = now;
    }
}

impl Play {
    pub fn condition_of(&self, id: u32) -> Condition {
        if self.is_me(id) {
            self.condition
        } else {
            self.nearby
                .get(&id)
                .map_or_else(Condition::default, |o| o.condition)
        }
    }

    pub(super) fn apply_status(&mut self, id: Id, b: &[u8], now: u64) -> io::Result<bool> {
        match id {
            Id::AddBuff => {
                let data = ClientBuff::decode(b)?;
                if !self.is_me(data.owner) {
                    return Ok(true);
                }
                let label = match data.kind {
                    1 => "瞬移消耗增加",
                    2 => "隐身术",
                    6 => "幽灵盾",
                    7 => "神圣战甲术",
                    24 => "魔法盾",
                    114 => "隐身戒指",
                    105 => "负重提升",
                    200 => "攻击提升",
                    201 => "魔法提升",
                    202 => "道术提升",
                    203 => "攻速提升",
                    204 => "生命提升",
                    205 => "魔力提升",
                    206 => "防御提升",
                    207 => "魔御提升",
                    _ => return Ok(true),
                };
                if data.kind == 24 {
                    self.condition.shield = true;
                }
                self.buffs.insert(
                    data.kind,
                    Buff {
                        label,
                        paused: data.paused,
                        stats: crystal_game_model::stats::Stats::from_entries(&data.stats.entries),
                        remaining: (!data.infinite).then_some(data.remaining_ms.max(0) as u64),
                        at: now,
                    },
                );
            }
            Id::RemoveBuff => {
                let m = SRemoveBuff::decode(b)?;
                if self.is_me(m.object_id) {
                    self.buffs.remove(&m.buff_type);
                    if m.buff_type == 24 {
                        self.condition.shield = false;
                    }
                }
            }
            Id::PauseBuff => {
                let m = SPauseBuff::decode(b)?;
                if self.is_me(m.object_id) {
                    if let Some(buff) = self.buffs.get_mut(&m.buff_type) {
                        buff.pause(m.paused, now);
                    }
                }
            }
            Id::Poisoned => self.condition.poison = SPoisoned::decode(b)?.poison,
            Id::ObjectPoisoned => {
                let m = scene_object::SObjectPoisoned::decode(b)?;
                if self.is_me(m.object_id) {
                    self.condition.poison = m.poison;
                } else if let Some(o) = self.nearby.get_mut(&m.object_id) {
                    o.condition.poison = m.poison;
                }
            }
            Id::ObjectEffect => {
                let m = SObjectEffect::decode(b)?;
                if m.effect == 4 {
                    self.red_moon(m.object_id, now);
                } else if matches!(m.effect, 6 | 7) {
                    if self.is_me(m.object_id) {
                        self.condition.shield = m.effect == 6;
                    } else if let Some(o) = self.nearby.get_mut(&m.object_id) {
                        o.condition.shield = m.effect == 6;
                    }
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pausing_twice_never_extends_or_consumes_the_frozen_interval() {
        let mut buff = Buff {
            label: "魔法盾",
            stats: Default::default(),
            remaining: Some(2_000),
            paused: false,
            at: 1_000,
        };
        buff.pause(true, 1_300);
        buff.pause(true, 1_400);
        assert_eq!(buff.remaining_ms(5_000), Some(1_700));
        buff.pause(false, 5_000);
        assert_eq!(buff.remaining_ms(5_100), Some(1_600));
        assert_eq!(buff.remaining_ms(6_700), Some(0));
        let condition = Condition {
            poison: 1 | 2 | 32,
            shield: false,
        };
        assert_eq!(
            condition.ailments().collect::<Vec<_>>(),
            ["绿毒", "红毒", "麻痹"]
        );
    }
}
