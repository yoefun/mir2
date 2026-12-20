//! 双端共用物品规则，格号对应 Shared/Enums.cs。

use crate::stats::{Stat, Stats};

/// Shared.RequiredType。上限条件比较人物的属性上限，下限条件只看保底值。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Requirement {
    Level,
    MaxLevel,
    Attribute(Stat),
}

impl Requirement {
    pub fn from_id(id: u8) -> Option<Self> {
        use Stat::*;
        Some(match id {
            0 => Self::Level,
            6 => Self::MaxLevel,
            1..=5 => Self::Attribute([MaxAC, MaxMAC, MaxDC, MaxMC, MaxSC][usize::from(id - 1)]),
            7..=11 => Self::Attribute([MinAC, MinMAC, MinDC, MinMC, MinSC][usize::from(id - 7)]),
            // 与 HumanObject 的两个 switch 一致，缺少定义的条件不追加限制。
            _ => return None,
        })
    }

    pub fn value(self, level: u16, stats: &Stats) -> i32 {
        match self {
            Self::Level | Self::MaxLevel => i32::from(level),
            Self::Attribute(stat) => stats.get(stat),
        }
    }

    pub fn met(self, amount: u8, level: u16, stats: &Stats) -> bool {
        let current = self.value(level, stats);
        if self == Self::MaxLevel {
            current <= i32::from(amount)
        } else {
            current >= i32::from(amount)
        }
    }
}

/// 经典版不开放腰带、靴子、宝石和坐骑。右手镯格也可以放护身符。
pub fn wear_slots(kind: u8) -> &'static [usize] {
    match kind {
        1 => &[0],
        2 => &[1],
        4 => &[2],
        12 => &[3],
        5 => &[4],
        6 => &[5, 6],
        7 => &[7, 8],
        8 => &[9, 6],
        _ => &[],
    }
}

/// 双戒、双镯优先空格，两个格子都满时换下右侧。护身符默认放专用格。
pub fn default_wear_slot<T>(slots: &[Option<T>], kind: u8) -> Option<usize> {
    let possible = wear_slots(kind);
    let first = *possible.first()?;
    let slot = if matches!(kind, 6 | 7) && slots.get(first)?.is_some() {
        possible[1]
    } else {
        first
    };
    slots.get(slot).map(|_| slot)
}

/// Shared/Data/ItemData.cs 的 UserItem.Weight。整叠护身符只计算一次重量。
pub fn item_weight(kind: u8, weight: u8, count: u16) -> i32 {
    i32::from(weight)
        * if matches!(kind, 8 | 30) {
            1
        } else {
            i32::from(count)
        }
}

/// 拆分时两端必须选中相同的第一个空格。参照 PlayerObject.SplitItem。
/// 药瓶与卷轴优先使用 1–4，护身符优先使用 5–6，其次为普通格和剩余快捷格。
pub fn split_slot<T>(slots: &[Option<T>], inventory: bool, kind: u8, effect: u8) -> Option<usize> {
    let belt = 6.min(slots.len());
    let priority = match (inventory, kind, effect) {
        (true, 13 | 17, _) | (true, 21, 1) => 0..4.min(belt),
        (true, 8, _) => 4..belt,
        _ => 0..0,
    };
    priority
        .chain(belt..slots.len())
        .chain(0..belt)
        .find(|&i| slots[i].is_none())
}

#[test]
fn split_prefers_the_correct_quick_slots_before_bag_fallback() {
    let mut slots = [None; 10];
    for (kind, effect, target) in [
        (13, 0, 0),
        (17, 0, 0),
        (21, 1, 0),
        (8, 0, 4),
        (14, 0, 6),
        (21, 2, 6),
    ] {
        assert_eq!(split_slot(&slots, true, kind, effect), Some(target));
        assert_eq!(split_slot(&slots, false, kind, effect), Some(6));
    }
    slots[..4].fill(Some(()));
    assert_eq!(split_slot(&slots, true, 13, 0), Some(6));
    slots[6..].fill(Some(()));
    assert_eq!(split_slot(&slots, true, 13, 0), Some(4));
    assert_eq!(split_slot(&slots[..2], true, 8, 0), None);
    assert_eq!(split_slot::<()>(&[], true, 13, 0), None);
}

#[test]
fn classic_wear_slots_and_stack_weight_follow_item_types() {
    let mut slots = [None; 14];
    for (kind, slot) in [
        (1, 0),
        (2, 1),
        (4, 2),
        (12, 3),
        (5, 4),
        (6, 5),
        (7, 7),
        (8, 9),
    ] {
        assert_eq!(default_wear_slot(&slots, kind), Some(slot));
        assert!(wear_slots(kind).contains(&slot));
    }
    slots[5] = Some(1);
    slots[7] = Some(1);
    assert_eq!(default_wear_slot(&slots, 6), Some(6));
    assert_eq!(default_wear_slot(&slots, 7), Some(8));
    assert!(wear_slots(8).contains(&6));
    assert!(default_wear_slot(&slots[..8], 7).is_none());
    for kind in [3, 9, 10, 11, 13, 19, 20, 34, 255] {
        assert_eq!(default_wear_slot(&slots, kind), None);
        assert!(wear_slots(kind).is_empty());
    }
    assert_eq!(item_weight(8, 3, 100), 3);
    assert_eq!(item_weight(13, 3, 100), 300);
    assert_eq!(item_weight(1, 255, u16::MAX), 16_711_425);
}

#[test]
fn shared_requirements_distinguish_attribute_bounds_and_max_level() {
    use Stat::*;
    let mut values = Stats::default();
    for (k, stat) in [
        MaxAC, MaxMAC, MaxDC, MaxMC, MaxSC, MinAC, MinMAC, MinDC, MinMC, MinSC,
    ]
    .into_iter()
    .enumerate()
    {
        let id = k as u8 + if k < 5 { 1 } else { 2 };
        let amount = 10 + id;
        let req = Requirement::from_id(id).unwrap();
        assert_eq!(req, Requirement::Attribute(stat));
        values.set(stat, i32::from(amount));
        assert_eq!(req.value(40, &values), i32::from(amount));
        assert!(req.met(amount, 40, &values));
        assert!(!req.met(amount + 1, 40, &values));
    }
    for (id, lower, upper) in [(0, false, true), (6, true, false)] {
        let req = Requirement::from_id(id).unwrap();
        assert_eq!(req.met(40, 39, &values), lower);
        assert!(req.met(40, 40, &values));
        assert_eq!(req.met(40, 41, &values), upper);
    }
    assert_eq!(Requirement::from_id(12), None);
    assert_eq!(Requirement::from_id(255), None);
}
