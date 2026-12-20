//! 拆分时两端必须选中相同的第一个空格。参照 PlayerObject.SplitItem。
//! 药瓶与卷轴优先使用 1–4，护身符优先使用 5–6，其次为普通格和剩余快捷格。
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
