use super::*;
use crate::{
    account::{CharacterAssets, CharacterStats, StoreError},
    item::{create_fresh_user_item, next_item_id},
    quest::QuestJournal,
};

#[derive(Clone, Copy)]
pub enum Order {
    Drop(u64, u16),
    Gold(u32),
    PickUp,
}

#[derive(Default)]
pub struct Receipt {
    pub event: Option<WorldEvent>,
    pub gained: Option<UserItemData>,
    pub gold_delta: i64,
}

enum Change {
    Take(usize),
    Place((i32, i32), Contents),
    Destroy,
}

impl<P: WorldProvider> World<P> {
    fn take_loot(
        &self,
        sid: SessionId,
        a: &mut CharacterAssets,
        receipt: &mut Receipt,
    ) -> Result<Change, &'static str> {
        let p = &self.players[&sid];
        let cell = self
            .map_items
            .get(&p.map_index)
            .and_then(|s| s.cells.get(&(p.x, p.y)))
            .ok_or("")?;
        let mut reason = "";
        for (i, m) in cell.iter().enumerate() {
            if m.expires < self.time_ms {
                continue;
            }
            if let Some((owner, until)) = m.owner {
                if sid != owner
                    && self.time_ms <= until
                    && !self
                        .players
                        .get(&owner)
                        .is_some_and(|other| p.party_id.is_some() && other.party_id == p.party_id)
                {
                    reason = "该物品暂时属于其他玩家。";
                    continue;
                }
            }
            let item = match &m.contents {
                Contents::Gold(gold) => {
                    let Some(balance) = u32::try_from(a.stats.gold)
                        .ok()
                        .and_then(|v| v.checked_add(*gold))
                    else {
                        reason = "携带金币已达上限。";
                        continue;
                    };
                    a.stats.gold = i64::from(balance);
                    receipt.gold_delta = i64::from(*gold);
                    return Ok(Change::Take(i));
                }
                Contents::Fresh(id) => {
                    let Some(info) = self.provider.get_item_info(*id) else {
                        continue;
                    };
                    create_fresh_user_item(info, next_item_id(), 1)
                }
                Contents::Item(item) => item.as_ref().clone(),
            };
            let Some(info) = self.provider.get_item_info(item.item_index) else {
                continue;
            };
            // 任务携带物由击杀和采集阶段直接发给有任务的成员，不进入普通背包。
            if info.item_type == 34 {
                continue;
            }
            if let Err(e) = Self::insert_goods(&mut a.inventory, info, item.clone()) {
                // 合并有可能只进行到一半。后面若还有金币，不能把失败的候选道具一起保存。
                a.inventory = p.inventory.clone();
                reason = e;
                continue;
            }
            receipt.gained = Some(item);
            return Ok(Change::Take(i));
        }
        Err(reason)
    }

    /// 地面与角色共享世界独占访问权。先找合法落点或可拾取的一堆，再保存角色，最后发布变化。
    pub fn loot_order(
        &mut self,
        sid: SessionId,
        order: Order,
        account: String,
        stats: CharacterStats,
        commit: impl FnOnce(&CharacterAssets, u16, &QuestJournal) -> Result<(), StoreError>,
    ) -> Result<Receipt, &'static str> {
        let p = self.players.get(&sid).ok_or("")?;
        if p.dead || p.hp <= 0 || p.trade_partner.is_some() {
            return Err("");
        }
        let (map, x, y) = (p.map_index, p.x, p.y);
        if matches!(order, Order::PickUp)
            && !self
                .map_items
                .get(&map)
                .is_some_and(|s| s.count_at(x, y) > 0)
        {
            return Err("");
        }
        let mut a = CharacterAssets::snapshot(account, stats, p);
        let mut receipt = Receipt::default();
        let change = match order {
            Order::PickUp => self.take_loot(sid, &mut a, &mut receipt)?,
            Order::Gold(amount) => {
                if amount == 0 || a.stats.gold < i64::from(amount) {
                    return Err("金币不足或数量无效。");
                }
                let at = self
                    .find_drop_location(map, x, y, 5)
                    .ok_or("附近没有可放置金币的地方。")?;
                a.stats.gold -= i64::from(amount);
                receipt.gold_delta = -i64::from(amount);
                Change::Place(at, Contents::Gold(amount))
            }
            Order::Drop(id, count) => {
                const DONT_DROP: i16 = 2;
                const DESTROY: i16 = 128;
                if self
                    .provider
                    .get_map_info(map)
                    .is_none_or(|m| m.no_throw_item)
                {
                    return Err("此处禁止丢弃物品。");
                }
                let slot = a
                    .inventory
                    .slots
                    .iter_mut()
                    .find(|s| s.as_ref().is_some_and(|it| it.unique_id == id))
                    .ok_or("")?;
                let item = slot.as_mut().ok_or("")?;
                let info = self.provider.get_item_info(item.item_index).ok_or("")?;
                let flags = info.bind
                    | item
                        .rental_information
                        .as_ref()
                        .map_or(0, |r| r.binding_flags);
                if count == 0
                    || count > item.count
                    || flags & DONT_DROP != 0
                    || info.item_type == 34
                {
                    return Err("");
                }
                let taken = if count == item.count {
                    slot.take().ok_or("")?
                } else {
                    if info.stack_size <= 1 || item.slots.iter().any(Option::is_some) {
                        return Err("");
                    }
                    let mut taken = item.clone();
                    taken.unique_id = next_item_id();
                    taken.count = count;
                    item.count -= count;
                    taken
                };
                if flags & DESTROY != 0 {
                    Change::Destroy
                } else {
                    let at = self
                        .find_drop_location(map, x, y, 4)
                        .ok_or("附近没有可放置物品的地方。")?;
                    Change::Place(at, Contents::Item(Box::new(taken)))
                }
            }
        };
        let journal = self.quest_journal(sid).map_err(|_| "读取任务记录失败。")?;
        commit(&a, p.level, &journal).map_err(|error| {
            tracing::warn!(?error, sid, "地面物品操作保存失败");
            "存档失败，金币与物品未变动。"
        })?;
        self.players.get_mut(&sid).unwrap().inventory = a.inventory;
        receipt.event = match change {
            Change::Place(at, contents) => {
                Some(self.place_loot(map, at, contents, None, self.loot_config.ordinary_ms))
            }
            Change::Take(i) => Some(
                self.map_items
                    .get_mut(&map)
                    .unwrap()
                    .remove(x, y, i)
                    .removed(map, x, y),
            ),
            Change::Destroy => None,
        };
        Ok(receipt)
    }
}
