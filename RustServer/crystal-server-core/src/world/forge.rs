//! 武器升级。一笔操作只修改候选快照，存档成功后才切换到新背包。
mod chance;
use super::{npc::NpcInfo, SessionId, World, WorldProvider};
use crate::{
    account::{CharacterAssets, CharacterStats, Refinement, StoreError},
    quest::QuestJournal,
};
use crystal_shared_proto::item_types::UserItemData;
use rand::Rng;

#[derive(Clone, Copy, Debug)]
pub enum Forge {
    Deposit(i32, i32),
    Retrieve(i32, i32),
    Cancel,
    Start(u64),
    Collect,
    Check(u64),
}

#[derive(Default, Debug)]
pub struct Receipt {
    pub balance: i64,
    pub fee: u32,
    pub returned: Vec<(i32, i32)>,
    pub collected: Option<UserItemData>,
    pub upgraded: Option<UserItemData>,
    pub broken: bool,
    pub message: String,
}

fn move_item(
    src: &mut [Option<UserItemData>],
    from: i32,
    dst: &mut [Option<UserItemData>],
    to: i32,
) -> Result<(), &'static str> {
    let source = src
        .get_mut(from as usize)
        .filter(|s| s.is_some())
        .ok_or("找不到物品")?;
    let target = dst
        .get_mut(to as usize)
        .filter(|s| s.is_none())
        .ok_or("目标格不可用")?;
    *target = source.take();
    Ok(())
}

fn bag_weapon(
    bag: &mut [Option<UserItemData>],
    uid: u64,
) -> Result<&mut Option<UserItemData>, &'static str> {
    bag.iter_mut()
        .find(|s| {
            s.as_ref()
                .is_some_and(|i| i.unique_id == uid && i.count == 1)
        })
        .ok_or("请在背包中选择武器")
}

/// 关闭窗口、退出或恢复中断的升级操作时，无法取回的材料仍留在原槽位。
fn refund(
    bag: &mut [Option<UserItemData>],
    slots: &mut [Option<UserItemData>],
    receipt: &mut Receipt,
) {
    let mut free = bag
        .iter_mut()
        .enumerate()
        .filter(|(_, slot)| slot.is_none());
    for (from, item) in slots
        .iter_mut()
        .enumerate()
        .filter(|(_, item)| item.is_some())
    {
        let Some((to, target)) = free.next() else {
            receipt.message = "背包空间不足，剩余材料由铁匠保管。腾出空位后再来取回。".to_owned();
            break;
        };
        *target = item.take();
        receipt.returned.push((from as i32, to as i32));
    }
}

fn collect(a: &mut CharacterAssets, now: i64, receipt: &mut Receipt) -> Result<(), String> {
    let order = a.refining.as_ref().ok_or("你没有正在升级的武器。")?;
    if order.ready_at_ms > now {
        let wait = order.ready_at_ms.saturating_sub(now).saturating_add(59999) / 60000;
        return Err(format!("武器尚未升级完成，请在{wait}分钟后再来。"));
    }
    let slot = a
        .inventory
        .slots
        .iter_mut()
        .find(|s| s.is_none())
        .ok_or("请先腾出一个背包空位。")?;
    let weapon = a.refining.take().unwrap().weapon;
    receipt.collected = Some(weapon.clone());
    *slot = Some(weapon);
    receipt.message = "武器已取回，请找铁匠鉴定升级结果。".to_owned();
    Ok(())
}

impl<P: WorldProvider> World<P> {
    pub fn has_refine_materials(&self, sid: SessionId) -> bool {
        self.players
            .get(&sid)
            .is_some_and(|p| p.refine_slots.iter().any(Option::is_some))
    }

    pub fn refine_cost_multiplier(&self) -> i64 {
        i64::from(self.refine_config.settings.refine_cost.max(0)) * 10
    }

    pub fn forge(
        &mut self,
        sid: SessionId,
        npc: Option<&NpcInfo>,
        op: Forge,
        account: String,
        stats: CharacterStats,
        commit: impl FnOnce(&CharacterAssets, u16, &QuestJournal) -> Result<(), StoreError>,
    ) -> Result<Receipt, String> {
        let p = self.players.get(&sid).ok_or("角色不在线")?;
        if !matches!(op, Forge::Cancel)
            && (p.dead
                || p.trade_partner.is_some()
                || !npc.is_some_and(|n| self.can_see_npc(sid, n, 16)))
        {
            return Err("请先与附近的铁匠交谈。".into());
        }
        let mut a = CharacterAssets::snapshot(account, stats, p);
        let bag = &mut a.inventory.slots;
        let mut result = Receipt::default();
        let now = self.started_at_ms.saturating_add(self.time_ms);
        let cfg = &self.refine_config;
        match op {
            Forge::Deposit(from, to) => {
                if a.refining.is_some() {
                    return Err("请先领取上次升级的武器。".into());
                }
                let item = bag
                    .get(from as usize)
                    .and_then(Option::as_ref)
                    .ok_or("材料不存在")?;
                let info = self
                    .provider
                    .get_item_info(item.item_index)
                    .ok_or("材料未开放")?;
                if !chance::material(cfg, info)
                    || item.count != 1
                    || item.refine_added != 0
                    || item.rental_information.is_some()
                {
                    return Err("只能放入单件黑铁矿石或带攻击、魔法、道术属性的首饰。".into());
                }
                move_item(bag, from, &mut a.refine, to)?;
            }
            Forge::Retrieve(from, to) => move_item(&mut a.refine, from, bag, to)?,
            Forge::Cancel => refund(bag, &mut a.refine, &mut result),
            Forge::Start(uid) => {
                if a.refining.is_some() {
                    return Err("上一次升级的武器尚未领取。".into());
                }
                let slot = bag_weapon(bag, uid)?;
                let mut weapon = slot.take().unwrap();
                let info = self
                    .provider
                    .get_item_info(weapon.item_index)
                    .ok_or("武器未开放")?;
                if info.item_type != 1
                    || info.bind & 64 != 0
                    || weapon
                        .rental_information
                        .as_ref()
                        .is_some_and(|r| r.binding_flags & 64 != 0)
                {
                    return Err("此物品无法升级。".into());
                }
                if weapon.refine_added != 0 {
                    return Err("请先鉴定上一次的升级结果。".into());
                }
                let fee =
                    u32::try_from(i64::from(info.required_amount) * self.refine_cost_multiplier())
                        .map_err(|_| "升级费用超出范围")?;
                if a.stats.gold < i64::from(fee) {
                    return Err(format!("升级需要{fee}金币，携带的金币不足。"));
                }
                chance::prepare(&self.provider, cfg, &a.refine, &mut weapon, info)?;
                a.refine.fill(None);
                result.fee = fee;
                a.stats.gold -= i64::from(fee);
                let minutes = i64::from(cfg.settings.time.max(0));
                a.refining = Some(Refinement {
                    weapon,
                    ready_at_ms: now.saturating_add(minutes * 60000),
                });
                if minutes == 0 {
                    collect(&mut a, now, &mut result)?;
                } else {
                    result.message = format!("武器正在升级，请在{minutes}分钟后回来领取。");
                }
            }
            Forge::Collect => collect(&mut a, now, &mut result)?,
            Forge::Check(uid) => {
                let slot = bag_weapon(bag, uid)?;
                let item = slot.as_mut().unwrap();
                if item.refine_added == 0
                    || !self
                        .provider
                        .get_item_info(item.item_index)
                        .is_some_and(|info| info.item_type == 1)
                {
                    return Err("此武器无需鉴定。".into());
                }
                let roll = self.skill_rng.gen_range(1..100);
                let crit = self.skill_rng.gen_range(1..100);
                if let Some(message) = chance::identify(cfg, item, roll, crit) {
                    result.upgraded = Some(item.clone());
                    result.message = message;
                } else {
                    *slot = None;
                    result.broken = true;
                    result.message = "升级失败，武器破碎了。".into();
                }
            }
        }
        result.balance = a.stats.gold;
        let journal = self
            .quest_journal(sid)
            .map_err(|_| "无法读取角色任务状态")?;
        commit(&a, p.level, &journal).map_err(|error| {
            tracing::warn!(?error, sid, "武器升级保存失败，保留原有物品");
            "保存失败，没有扣除金币或物品。"
        })?;
        let p = self.players.get_mut(&sid).unwrap();
        p.inventory = a.inventory;
        p.refine_slots = a.refine;
        p.refining = a.refining;
        Ok(result)
    }
}
