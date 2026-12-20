//! 两个在线角色的短期交易。背包格先移入各自的交易栏，金币只冻结。
//! 双方同意后先构造完整结果，持久化成功才置换内存状态。
use super::{PlayerState, SessionId, World, WorldEvent, WorldProvider};
use crate::account::{CharacterAssets, CharacterStats, StoreError};
use crystal_game_model::Position;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Receipt {
    Exchanged { balance: i64, received: u32 },
    Returned { released: u32 },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Waiting,
    Committed,
    Rejected(&'static str),
    Closed,
}

fn facing(a: &PlayerState, b: &PlayerState) -> bool {
    let p = Position { x: a.x, y: a.y };
    let q = Position { x: b.x, y: b.y };
    !a.dead
        && !b.dead
        && a.map_index == b.map_index
        && p.step(a.direction) == Some(q)
        && q.step(b.direction) == Some(p)
}

impl<P: WorldProvider> World<P> {
    pub fn valid_trade_pair(&self, a: SessionId, b: SessionId) -> bool {
        let (Some(a), Some(b)) = (self.players.get(&a), self.players.get(&b)) else {
            return false;
        };
        facing(a, b)
            && a.trade_partner == Some(b.session_id)
            && b.trade_partner == Some(a.session_id)
    }

    pub fn can_trade_with(&self, a: SessionId, b: SessionId) -> bool {
        let (Some(a), Some(b)) = (self.players.get(&a), self.players.get(&b)) else {
            return false;
        };
        facing(a, b)
            && b.allow_trade
            && [a, b]
                .iter()
                .all(|p| p.trade_partner.is_none() && p.trade_receipt.is_none())
    }

    pub fn set_trade_partner_pair(&mut self, a: SessionId, b: SessionId) -> bool {
        if !self.can_trade_with(a, b) {
            return false;
        }
        for (sid, partner) in [(a, b), (b, a)] {
            let p = self.players.get_mut(&sid).unwrap();
            p.pending_trade_invite_from = None;
            p.trade_partner = Some(partner);
            p.trade_gold = 0;
            p.trade_locked = false;
            p.trade_owner = None;
        }
        true
    }

    pub fn trade_unlock(&mut self, sid: SessionId) {
        let Some(other) = self.trade_partner_for(sid) else {
            return;
        };
        for id in [sid, other] {
            if let Some(p) = self.players.get_mut(&id) {
                p.trade_locked = false;
                p.trade_owner = None;
            }
        }
    }

    pub fn offer_gold(
        &mut self,
        sid: SessionId,
        amount: u32,
        wallet: i64,
    ) -> Option<(SessionId, u32)> {
        let other = self.trade_partner_for(sid)?;
        if amount == 0 || !self.valid_trade_pair(sid, other) {
            return None;
        }
        let p = self.players.get_mut(&sid)?;
        let total = p.trade_gold.checked_add(amount)?;
        if i64::from(total) > wallet {
            return None;
        }
        p.trade_gold = total;
        self.trade_unlock(sid);
        Some((other, total))
    }

    fn exchanged_assets(
        &self,
        dst: SessionId,
        src: SessionId,
    ) -> Result<CharacterAssets, &'static str> {
        let (me, other) = (&self.players[&dst], &self.players[&src]);
        let (account, mut stats) = me.trade_owner.clone().ok_or("请重新确认交易")?;
        let Some(balance) = u32::try_from(stats.gold)
            .ok()
            .and_then(|money| money.checked_sub(me.trade_gold))
            .and_then(|money| money.checked_add(other.trade_gold))
        else {
            return Err("金币超过上限或余额不足");
        };
        stats.gold = i64::from(balance);
        let mut result = CharacterAssets::snapshot(account, stats, me);
        let inventory = &mut result.inventory;
        for incoming in other.trade.iter().flatten() {
            let info = self
                .provider
                .get_item_info(incoming.item_index)
                .ok_or("该物品未开放")?;
            if inventory
                .slots
                .iter()
                .chain(&me.equipment.slots)
                .flatten()
                .any(|item| item.unique_id == incoming.unique_id)
            {
                return Err("物品编号冲突，无法交易");
            }
            let slot = Self::pickup_slot_for_inventory(inventory, info)
                .ok_or("背包空间不足，请腾出空位")?;
            inventory.slots[slot] = Some(incoming.clone());
        }
        Ok(result)
    }

    pub fn confirm_trade(
        &mut self,
        sid: SessionId,
        account: String,
        stats: CharacterStats,
        persist: impl FnOnce(&[CharacterAssets; 2]) -> Result<(), StoreError>,
    ) -> Result<Decision, StoreError> {
        let Some(other) = self.trade_partner_for(sid) else {
            return Ok(Decision::Closed);
        };
        if !self.valid_trade_pair(sid, other) {
            self.cancel_trade(sid);
            return Ok(Decision::Closed);
        }
        let p = self.players.get_mut(&sid).unwrap();
        p.trade_locked = true;
        p.trade_owner = Some((account, stats));
        if !self.players[&other].trade_locked {
            return Ok(Decision::Waiting);
        }
        let changes = match (
            self.exchanged_assets(sid, other),
            self.exchanged_assets(other, sid),
        ) {
            (Ok(a), Ok(b)) => [a, b],
            (Err(reason), _) | (_, Err(reason)) => {
                self.trade_unlock(sid);
                return Ok(Decision::Rejected(reason));
            }
        };
        if let Err(error) = persist(&changes) {
            self.trade_unlock(sid);
            return Err(error);
        }
        let amounts = [
            self.players[&other].trade_gold,
            self.players[&sid].trade_gold,
        ];
        for ((id, change), received) in [sid, other].into_iter().zip(changes).zip(amounts) {
            let p = self.players.get_mut(&id).unwrap();
            p.inventory = change.inventory;
            p.trade.fill(None);
            p.end_trade(Receipt::Exchanged {
                balance: change.stats.gold,
                received,
            });
        }
        Ok(Decision::Committed)
    }

    pub fn cancel_trade(&mut self, id: SessionId) -> Vec<WorldEvent> {
        let mut events = Vec::new();
        let Some(other) = self.trade_partner_for(id) else {
            return events;
        };
        for (sid, peer) in [(id, other), (other, id)] {
            if self.trade_partner_for(sid) != Some(peer) {
                continue;
            }
            self.rollback_trade_items_for_player(sid, &mut events);
            if let Some(p) = self.players.get_mut(&sid) {
                p.end_trade(Receipt::Returned {
                    released: p.trade_gold,
                });
            }
        }
        events
    }

    pub fn take_trade_receipt(&mut self, id: SessionId) -> Option<Receipt> {
        self.players.get_mut(&id)?.trade_receipt.take()
    }

    pub fn withdraw_invitations(&mut self, id: SessionId) {
        for p in self.players.values_mut() {
            if p.pending_trade_invite_from == Some(id) {
                p.pending_trade_invite_from = None;
            }
            if p.pending_group_invite_from == Some(id) {
                p.pending_group_invite_from = None;
            }
        }
    }
}

impl PlayerState {
    fn end_trade(&mut self, receipt: Receipt) {
        self.trade_partner = None;
        self.trade_gold = 0;
        self.trade_locked = false;
        self.trade_owner = None;
        self.trade_receipt = Some(receipt);
    }
}
