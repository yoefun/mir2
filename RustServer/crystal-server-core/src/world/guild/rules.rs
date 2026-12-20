//! 会长权限、职务和公告。客户端的职务编号只用于选择目标，发起者权限由当前名单决定。
use super::{Edit, GuildInfo, GuildMember};
use crate::{
    account::CharacterAssets,
    guild::GuildRank,
    world::{configs::guild_settings, PlayerState, WorldProvider},
};

pub(super) const RANK: u8 = 1;
pub(super) const RECRUIT: u8 = 2;
pub(super) const KICK: u8 = 4;
pub(super) const NOTICE: u8 = 64;

pub(super) fn valid_label(text: &str) -> bool {
    (3..=20).contains(&text.encode_utf16().count()) && text.chars().all(|c| c.is_alphanumeric())
}

pub(super) fn add(guild: &mut GuildInfo, player: &PlayerState, first: bool, now: i64) {
    guild.ensure_ranks();
    let index = if first { 0 } else { guild.ranks.len() - 1 };
    guild.ranks[index].members.push(GuildMember {
        name: player.name.clone(),
        id: player.character_index,
        level: player.level,
        class: player.job,
        last_login_ticks: now
            .saturating_mul(10_000)
            .saturating_add(621355968000000000),
        online: true,
    });
    guild.member_count += 1;
}

pub(super) fn charge_creation(
    provider: &impl WorldProvider,
    assets: &mut CharacterAssets,
) -> Result<(), &'static str> {
    for cost in guild_settings()
        .creation_cost
        .iter()
        .filter(|c| c.amount > 0)
    {
        if cost.item_name.is_empty() {
            if assets.stats.gold < i64::from(cost.amount) {
                return Err("建会金币不足。");
            }
            assets.stats.gold -= i64::from(cost.amount);
            continue;
        }
        let info = provider
            .get_item_info_by_name(&cost.item_name)
            .ok_or("建会材料未启用。")?;
        let mut required = cost.amount;
        for slot in &mut assets.inventory.slots {
            let Some(item) = slot.as_mut().filter(|item| item.item_index == info.index) else {
                continue;
            };
            let n = if info.item_type == 14 {
                if u32::from(item.current_dura) / 1000 <= required {
                    continue;
                }
                required = 0;
                1
            } else {
                let take = required.min(u32::from(item.count));
                required -= take;
                take as u16
            };
            item.count -= n;
            if item.count == 0 {
                *slot = None
            }
            if required == 0 {
                break;
            }
        }
        if required > 0 {
            return Err(if info.name.eq_ignore_ascii_case("WoomaHorn") {
                "请先准备沃玛号角。"
            } else {
                "建会材料不足。"
            });
        }
    }
    Ok(())
}

fn reindex(ranks: &mut [GuildRank]) {
    for (i, r) in ranks.iter_mut().enumerate() {
        r.index = i as u8;
    }
}

pub(super) fn edit(
    guild: &mut GuildInfo,
    actor: &str,
    op: Edit,
    at_war: bool,
) -> Result<(), &'static str> {
    let rank = guild.rank_of(actor).ok_or("尚未加入行会。")?;
    let (me, options) = (rank.index, rank.options);
    const DENIED: &str = "行会权限不足。";
    if !matches!(op, Edit::Remove(_)) && options & RANK == 0 {
        return Err(DENIED);
    }
    match op {
        Edit::Remove(name) => {
            let own = name.eq_ignore_ascii_case(actor);
            if at_war {
                return Err("交战期间不能退会或移除成员。");
            }
            let target = guild.rank_of(&name).ok_or("该成员不在行会中。")?;
            if !own && (options & KICK == 0 || me >= target.index) {
                return Err(DENIED);
            }
            if target.index == 0 && target.members.len() == 1 {
                if guild.member_count > 1 {
                    return Err("请先任命其他会长。");
                }
                if guild.gold > 0 || guild.stored_items.iter().any(Option::is_some) {
                    return Err("请先清空行会财物。");
                }
            }
            guild
                .remove_member_by_name(&name)
                .ok_or("该成员不在行会中。")?;
        }
        Edit::Transfer(name, index) => {
            let target = guild.rank_of(&name).ok_or("该成员不在行会中。")?;
            if usize::from(index) >= guild.ranks.len() || target.index == index {
                return Err("目标职务无效。");
            }
            if me != 0 && (me >= target.index || me >= index) {
                return Err(DENIED);
            }
            if target.index == 0 && (target.members.len() == 1 || !name.eq_ignore_ascii_case(actor))
            {
                return Err("不能移除唯一会长或更改其他会长的职务。");
            }
            let (_, member) = guild.remove_member_by_name(&name).ok_or("成员不存在。")?;
            if index == 0 && member.level < u16::from(guild_settings().required_level) {
                return Err("该成员等级不足以担任会长。");
            }
            guild.ranks[usize::from(index)].members.push(member);
            guild.member_count += 1;
        }
        Edit::Rename(index, title) => {
            if (me != 0 && me >= index) || !valid_label(&title) {
                return Err("职务名称或权限无效。");
            }
            let rank = guild
                .ranks
                .get_mut(usize::from(index))
                .ok_or("职务不存在。")?;
            rank.name = title;
        }
        Edit::NewRank => {
            if guild.ranks.len() >= 255 {
                return Err("行会职务数量已满。");
            }
            let index = guild.ranks.len() - 1;
            if usize::from(me) >= index {
                return Err(DENIED);
            }
            guild.ranks.insert(
                index,
                GuildRank {
                    index: index as u8,
                    name: format!("堂主{index}"),
                    members: vec![],
                    options: 0,
                },
            );
            reindex(&mut guild.ranks);
        }
        Edit::Permission(index, bit, enabled) => {
            if me >= index || !matches!(bit, 0 | 1 | 2 | 6) || options & (1 << bit) == 0 {
                return Err(DENIED);
            }
            let rank = guild
                .ranks
                .get_mut(usize::from(index))
                .ok_or("职务不存在。")?;
            if enabled {
                rank.options |= 1 << bit
            } else {
                rank.options &= !(1 << bit)
            }
        }
    }
    Ok(())
}
