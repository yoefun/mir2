//! PlayerObject.RefineItem 的材料计分与 CheckRefine 的成功、暴击判定。
use crate::{
    stats::Stat,
    world::{configs::RefineConfig, WorldProvider},
};
use crystal_shared_proto::item_types::{ItemInfoData, StatsMap, UserItemData};

const ATTRIBUTES: [(Stat, Stat, &str); 3] = [
    (Stat::MinDC, Stat::MaxDC, "攻击"),
    (Stat::MinMC, Stat::MaxMC, "魔法"),
    (Stat::MinSC, Stat::MaxSC, "道术"),
];

fn read(stats: &StatsMap, key: Stat) -> i64 {
    stats
        .entries
        .iter()
        .find(|(id, _)| *id == key as u8)
        .map_or(0, |(_, v)| i64::from(*v))
}

fn ore(cfg: &RefineConfig, info: &ItemInfoData) -> bool {
    info.item_type == 14 && info.name.eq_ignore_ascii_case(&cfg.ore.ore_name)
}

pub(super) fn material(cfg: &RefineConfig, info: &ItemInfoData) -> bool {
    ore(cfg, info)
        || (matches!(info.item_type, 5..=7)
            && ATTRIBUTES
                .iter()
                .any(|&(_, max, _)| read(&info.stats, max) > 0))
}

pub(super) fn prepare(
    db: &impl WorldProvider,
    cfg: &RefineConfig,
    slots: &[Option<UserItemData>],
    weapon: &mut UserItemData,
    info: &ItemInfoData,
) -> Result<(), &'static str> {
    let (mut purity, mut ores, mut jewels, mut levels) = (0_i64, 0_i64, 0_i64, 0_i64);
    let (mut full, mut pristine) = (true, true);
    let mut scores = [0_i64; 3];
    for item in slots.iter().flatten() {
        let mat = db.get_item_info(item.item_index).ok_or("升级材料未开放")?;
        if !material(cfg, mat) || item.count != 1 || item.unique_id == weapon.unique_id {
            return Err("请取回无效的升级材料");
        }
        if ore(cfg, mat) {
            purity += i64::from(item.current_dura / 1000);
            ores += 1;
        } else {
            for (i, &(min, max, _)) in ATTRIBUTES.iter().enumerate() {
                scores[i] +=
                    read(&mat.stats, min) + read(&mat.stats, max) + read(&item.added_stats, max);
            }
            levels += i64::from(mat.required_amount);
            pristine &= item.max_dura / 1000 == mat.durability / 1000;
            full &= item.current_dura / 1000 == item.max_dura / 1000;
            jewels += 1;
        }
    }
    // C# 对零材料或最高属性并列会扣费且必碎。经典界面在扣款之前明确拒绝。
    if ores == 0 || jewels == 0 {
        return Err("请先放入黑铁矿石和带攻击、魔法或道术的首饰");
    }
    let best = *scores.iter().max().unwrap();
    if best <= 0 || scores.iter().filter(|&&v| v == best).count() != 1 {
        return Err("请让一种属性高于另外两种属性");
    }
    let stat = scores.iter().position(|&v| v == best).unwrap();
    let required = i64::from(info.required_amount);
    let mut chance = (best * 5 - required + 5).clamp(0, 10);
    if levels / jewels > required - 5 {
        chance += 10;
    }
    if pristine {
        chance += 10;
    }
    if full {
        chance += 5;
    }
    if ores >= jewels {
        chance += 15;
    }
    if purity / ores >= best / jewels {
        chance += 15;
    }
    if purity == best {
        chance += 5;
    }
    chance += (read(&weapon.added_stats, Stat::Luck) + 5).clamp(0, 10);
    let cfg = &cfg.settings;
    chance += i64::from(cfg.base_chance);
    let added = ATTRIBUTES
        .iter()
        .map(|&(_, max, _)| read(&weapon.added_stats, max))
        .sum::<i64>();
    chance -= (added * i64::from(cfg.weapon_stat_reduced_chance)).clamp(0, 50);
    weapon.refined_value = stat as u8 + 1;
    weapon.refine_success_chance = chance.clamp(0, 100) as i32;
    weapon.refine_added = cfg.stat_increase.max(1);
    Ok(())
}

pub(super) fn identify(
    cfg: &RefineConfig,
    item: &mut UserItemData,
    roll: i32,
    crit: u8,
) -> Option<String> {
    let i = item.refined_value.checked_sub(1)?;
    let &(_, key, name) = ATTRIBUTES.get(usize::from(i))?;
    if roll > item.refine_success_chance {
        return None;
    }
    let multiplier = if crit < cfg.settings.crit_chance {
        cfg.settings.crit_increase.max(1)
    } else {
        1
    };
    let increase = i32::from(item.refine_added) * i32::from(multiplier);
    if let Some((_, value)) = item
        .added_stats
        .entries
        .iter_mut()
        .find(|(id, _)| *id == key as u8)
    {
        *value = value.saturating_add(increase);
    } else {
        item.added_stats.entries.push((key as u8, increase));
    }
    item.refined_value = 0;
    item.refine_added = 0;
    item.refine_success_chance = 0;
    Some(format!("武器升级成功，{name}增加了{increase}点。"))
}
