//! NPC 买卖和修理。先生成待提交的物品和余额，只有存档成功才替换背包及回购清单。
use super::{npc::NpcInfo, npc_script::Book, SessionId, World, WorldProvider};
use crate::{
    account::{CharacterAssets, CharacterStats, StoreError},
    item::{create_fresh_user_item, next_item_id, Inventory},
    quest::QuestJournal,
};
use crystal_game_model::price::Price;
use crystal_shared_proto::item_types::{ItemInfoData, UserItemData};

#[derive(Clone, Copy)]
pub enum Order {
    Buy(u64, u16),
    Repurchase(u64, u16),
    Sell(u64, u16),
    Repair(u64, bool),
}

pub struct Receipt {
    pub balance: u32,
    pub amount: u32,
    pub repaired: Option<(u16, u16)>,
}

fn price(info: &ItemInfoData, item: &UserItemData) -> Price {
    Price {
        base: info.price,
        durability: info.durability,
        maximum: item.max_dura,
        current: item.current_dura,
        additions: item.added_stats.entries.len(),
    }
}

fn accepts(book: &Book, info: &ItemInfoData) -> bool {
    book.types.is_empty() || book.types.contains(&info.item_type)
}

fn bag_slot(inv: &mut Inventory, id: u64) -> Result<&mut Option<UserItemData>, &'static str> {
    inv.slots
        .iter_mut()
        .find(|slot| slot.as_ref().is_some_and(|item| item.unique_id == id))
        .ok_or("找不到物品")
}

impl<P: WorldProvider> World<P> {
    pub(crate) fn insert_goods(
        inv: &mut Inventory,
        info: &ItemInfoData,
        mut incoming: UserItemData,
    ) -> Result<(), &'static str> {
        let max = info.stack_size.max(1);
        if incoming.count == 0 || incoming.count > max {
            return Err("物品数量无效");
        }
        for slot in inv.slots.iter_mut().flatten() {
            if slot.unique_id == incoming.unique_id {
                return Err("物品编号重复");
            }
            if slot.item_index != incoming.item_index
                || slot.count >= max
                || slot.soul_bound_id != incoming.soul_bound_id
                || slot.expire_info != incoming.expire_info
                || slot.rental_information != incoming.rental_information
                || slot.added_stats != incoming.added_stats
            {
                continue;
            }
            let n = incoming.count.min(max - slot.count);
            slot.count += n;
            incoming.count -= n;
            if incoming.count == 0 {
                return Ok(());
            }
        }
        let i = Self::pickup_slot_for_inventory(inv, info).ok_or("背包已满")?;
        inv.slots[i] = Some(incoming);
        Ok(())
    }

    pub fn merchant_order(
        &mut self,
        sid: SessionId,
        npc: &NpcInfo,
        book: &Book,
        order: Order,
        account: String,
        stats: CharacterStats,
        commit: impl FnOnce(
            &CharacterAssets,
            u16,
            &QuestJournal,
            Option<&super::siege::SiegeState>,
        ) -> Result<(), StoreError>,
    ) -> Result<Receipt, &'static str> {
        let p = self.players.get(&sid).ok_or("角色不在线")?;
        if p.dead || p.trade_partner.is_some() || !self.can_see_npc(sid, npc, 16) {
            return Err("当前无法交易");
        }
        let gold = u32::try_from(stats.gold).map_err(|_| "角色金币异常")?;
        let base = f32::from(npc.rate) / 100.;
        let rate = self.merchant_rate(sid, npc);
        let mut tax = 0;
        // C# 按两次价格取整的差额入库，不对已取整的总价反推税额。
        let mut charge = |price: &dyn Fn(f32) -> Option<u32>| {
            let total = price(rate)?;
            if rate != base {
                tax = total.checked_sub(price(base)?)?;
            }
            Some(total)
        };
        let mut assets = CharacterAssets::snapshot(account, stats, p);
        let inv = &mut assets.inventory;
        let mut sold = None;
        let mut repaired = None;
        let amount = match order {
            Order::Sell(uid, count) => {
                let slot = bag_slot(inv, uid)?;
                let item = slot.as_mut().unwrap();
                let info = self
                    .provider
                    .get_item_info(item.item_index)
                    .ok_or("此物品未开放")?;
                if !accepts(book, info) {
                    return Err("此处不收购这类物品");
                }
                if count == 0
                    || count > item.count
                    || info.bind & 4 != 0
                    || item
                        .rental_information
                        .as_ref()
                        .is_some_and(|r| r.binding_flags & 4 != 0)
                {
                    return Err("无法出售此物品");
                }
                let amount = price(info, item).value(count).ok_or("价格超出范围")? / 2;
                sold = if count == item.count {
                    slot.take()
                } else {
                    // 拆售后原堆和回购堆必须有不同的全局编号。
                    let mut part = item.clone();
                    part.unique_id = next_item_id();
                    part.count = count;
                    item.count -= count;
                    Some(part)
                };
                amount
            }
            Order::Buy(uid, count) => {
                let n = (uid as u32).checked_sub(1).ok_or("商品编号无效")? as usize;
                if (uid >> 32) as i32 != npc.index {
                    return Err("商品不属于此商店");
                }
                let (name, _) = book.goods.get(n).ok_or("此商品已下架")?;
                let info = self
                    .provider
                    .get_item_info_by_name(name)
                    .ok_or("此商品未开放")?;
                let item = create_fresh_user_item(info, next_item_id(), count);
                let cost = charge(&|r| price(info, &item).buy(count, r)).ok_or("价格超出范围")?;
                Self::insert_goods(inv, info, item)?;
                cost
            }
            Order::Repurchase(uid, count) => {
                let mut item = self
                    .buyback_items_for(sid, npc.map_index, npc.index)
                    .into_iter()
                    .find(|i| i.unique_id == uid)
                    .ok_or("已过回购期限或物品已取回")?;
                if count > item.count || count == 0 {
                    return Err("回购数量无效");
                }
                let info = self
                    .provider
                    .get_item_info(item.item_index)
                    .ok_or("此物品未开放")?;
                let cost = charge(&|r| price(info, &item).buy(count, r)).ok_or("价格超出范围")?;
                if count < item.count {
                    item.unique_id = next_item_id();
                    item.count = count;
                }
                Self::insert_goods(inv, info, item)?;
                cost
            }
            Order::Repair(uid, special) => {
                let item = bag_slot(inv, uid)?.as_mut().unwrap();
                let info = self
                    .provider
                    .get_item_info(item.item_index)
                    .ok_or("此物品未开放")?;
                if !accepts(book, info) {
                    return Err("此处不能修理这类物品");
                }
                if info.bind & 32 != 0 || (special && info.bind & 1024 != 0) {
                    return Err("此物品无法修理");
                }
                let cost = charge(&|r| {
                    price(info, item).repair(
                        item.count,
                        r,
                        special,
                        item.rental_information.is_some(),
                    )
                })
                .ok_or("此物品无需修理")?;
                if !special {
                    item.max_dura -= (item.max_dura - item.current_dura) / 30
                }
                item.current_dura = item.max_dura;
                repaired = Some((item.max_dura, item.current_dura));
                cost
            }
        };
        let balance = if sold.is_some() {
            gold.checked_add(amount).ok_or("持有金币将超过上限")?
        } else {
            gold.checked_sub(amount).ok_or("金币不足")?
        };
        assets.stats.gold = i64::from(balance);
        let journal = self.quest_journal(sid).map_err(|_| "无法读取存档")?;
        let updated = if tax > 0 {
            let mut state = self.siege_state().cloned().ok_or("城务数据不存在")?;
            state.treasury = state.treasury.checked_add(tax).ok_or("沙巴克金库已满")?;
            Some(state)
        } else {
            None
        };
        commit(&assets, p.level, &journal, updated.as_ref()).map_err(|err| {
            tracing::warn!(?err, sid, "商店结算失败，未改变背包与回购列表");
            "保存失败，未扣除金币或物品"
        })?;
        if let Some(state) = updated {
            self.sabuk.as_mut().unwrap().state = state;
        }
        self.players.get_mut(&sid).unwrap().inventory = assets.inventory;
        if let Some(item) = sold {
            self.add_buyback_item(sid, npc.map_index, npc.index, item);
        }
        if let Order::Repurchase(uid, count) = order {
            // 只取回一部分时，保留余量和原来的过期时间。
            if let Some(entries) = self.buyback.get_mut(&(sid, npc.map_index, npc.index)) {
                entries.retain_mut(|entry| {
                    if entry.item.unique_id == uid {
                        entry.item.count = entry.item.count.saturating_sub(count)
                    }
                    entry.item.count != 0
                });
            }
        }
        Ok(Receipt {
            balance,
            amount,
            repaired,
        })
    }
}
