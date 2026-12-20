//! C# PlayerObject.TradeRequest / TradeReply / TradeConfirm / TradeCancel。
//! 合作双方在各自连接消费结算回执，收包、轮询、断线都检查同一个待办。
use super::{LoginConnection, Stage};
use crystal_server_core::world::{
    self,
    trade::{Decision, Receipt},
};
use crystal_shared_proto::{
    io::{write_bool, write_i32_le},
    item_types::UserItemData,
    login::{
        CDepositTradeItem, CRetrieveTradeItem, CTradeConfirm, CTradeGold, CTradeReply,
        CTradeRequest, ClientPacketId,
    },
    packet::RawPacket,
    social::{STradeAccept, STradeCancel, STradeConfirm, STradeGold, STradeItem, STradeRequest},
    user::{SGainedGold, SLoseGold, SUserSlotsRefresh},
};
use std::io;

impl LoginConnection {
    fn send_trade_to(&self, sid: world::SessionId, packet: RawPacket) {
        self.outboxes
            .lock()
            .unwrap()
            .entry(sid)
            .or_default()
            .push(Self::encode_raw(packet));
    }

    pub(crate) fn handle_trade_request(&mut self, _msg: CTradeRequest, out: &mut Vec<Vec<u8>>) {
        if self.stage != Stage::InGame {
            return;
        }
        let target = {
            let mut world = self.world.lock().unwrap();
            let sid = self.session_id;
            let players = world.players_in_view_for_map(
                self.current_map_index,
                self.current_x,
                self.current_y,
                1,
                Some(sid),
            );
            players
                .into_iter()
                .map(|v| v.0)
                .find(|&id| {
                    world.can_trade_with(sid, id) && world.pending_trade_invite_from(id).is_none()
                })
                .and_then(|id| {
                    let name = world.player_name(sid)?;
                    world.set_pending_trade_invite(id, sid);
                    Some((id, name))
                })
        };
        let Some((id, name)) = target else {
            self.send_system_chat("请与可交易的玩家面对面站立。", out);
            return;
        };
        if let Ok(raw) = (STradeRequest { name }).encode() {
            self.send_trade_to(id, raw);
        }
    }

    pub(crate) fn handle_trade_reply(&mut self, msg: CTradeReply, out: &mut Vec<Vec<u8>>) {
        if self.stage != Stage::InGame {
            return;
        }
        let sid = self.session_id;
        let (id, other, me, accepted) = {
            let mut world = self.world.lock().unwrap();
            let Some(id) = world.take_pending_trade_invite(sid) else {
                if msg.accept {
                    self.send_system_chat("邀请已失效。", out);
                }
                return;
            };
            let Some(other) = world.player_name(id) else {
                return;
            };
            let Some(me) = world.player_name(sid) else {
                return;
            };
            (
                id,
                other,
                me,
                msg.accept && world.set_trade_partner_pair(sid, id),
            )
        };
        if !accepted {
            if msg.accept {
                self.send_system_chat("交易条件已改变，请重新发起。", out);
            }
            self.trade_message(
                id,
                if msg.accept {
                    "交易条件已改变，请重新发起。".into()
                } else {
                    format!("{me} 拒绝了交易。")
                },
                out,
            );
            return;
        }
        if let Ok(packet) = (STradeAccept { name: other }).encode() {
            out.push(Self::encode_raw(packet));
        }
        if let Ok(packet) = (STradeAccept { name: me }).encode() {
            self.send_trade_to(id, packet);
        }
    }

    fn trade_message(&mut self, id: world::SessionId, message: String, out: &mut Vec<Vec<u8>>) {
        let _ = self.handle_world_events(
            vec![world::WorldEvent::PartySystemMessage {
                session_id: id,
                message,
            }],
            out,
        );
    }

    pub(crate) fn handle_trade_gold(&mut self, msg: CTradeGold, out: &mut Vec<Vec<u8>>) {
        let Some(stats) = &self.current_stats else {
            return;
        };
        let offer = self
            .world
            .lock()
            .unwrap()
            .offer_gold(self.session_id, msg.amount, stats.gold);
        let Some((id, total)) = offer else {
            self.send_system_chat("可交易金币不足或交易已结束。", out);
            return;
        };
        // 客户端先从可用余额扣减，服务器仅冻结，直到双方确认才一次写入两份新余额。
        if let Ok(p) = (SLoseGold { gold: msg.amount }).encode() {
            out.push(Self::encode_raw(p));
        }
        if let Ok(p) = (STradeGold { amount: total }).encode() {
            self.send_trade_to(id, p);
        }
    }

    pub(crate) fn handle_trade_confirm(&mut self, msg: CTradeConfirm, out: &mut Vec<Vec<u8>>) {
        let (Some(account), Some(stats)) = (self.account_id.clone(), self.current_stats.clone())
        else {
            return;
        };
        let sid = self.session_id;
        let (other, result) = {
            let mut world = self.world.lock().unwrap();
            let Some(other) = world.trade_partner_for(sid) else {
                return;
            };
            if !msg.locked {
                world.trade_unlock(sid);
                return;
            }
            let result = world.confirm_trade(sid, account, stats, |changes| {
                self.store.save_trade(changes)
            });
            let result = result.unwrap_or_else(|err| {
                tracing::error!(?err, "交易存档失败，双方交易栏保持不变");
                Decision::Rejected("交易存档失败，请稍后重试。")
            });
            (other, result)
        };
        match result {
            Decision::Waiting => self.trade_message(other, "对方已确认交易。".into(), out),
            Decision::Committed | Decision::Closed => self.finish_trade(out),
            Decision::Rejected(reason) => {
                self.send_system_chat(reason, out);
                self.trade_message(other, reason.to_owned(), out);
                if let Ok(p) = (STradeCancel { unlock: true }).encode() {
                    self.send_trade_to(other, p.clone());
                    out.push(Self::encode_raw(p));
                }
            }
        }
    }

    pub(super) fn handle_trade_cancel(&mut self, out: &mut Vec<Vec<u8>>) {
        let events = self.world.lock().unwrap().cancel_trade(self.session_id);
        if !events.is_empty() {
            let _ = self.handle_world_events(events, out);
        }
        self.finish_trade(out);
    }

    /// 返回选角/掉线前先清除邀请，并在同一世界锁下撤回交易。交易刚成功时仍需消费本人回执。
    pub(super) fn close_trade(&mut self, out: &mut Vec<Vec<u8>>) {
        {
            let mut world = self.world.lock().unwrap();
            world.withdraw_invitations(self.session_id);
            world.clear_pending_trade_invite(self.session_id);
        }
        self.handle_trade_cancel(out);
    }

    pub(super) fn check_trade(&mut self, pid: Option<ClientPacketId>, out: &mut Vec<Vec<u8>>) {
        use ClientPacketId::*;
        if self.stage != Stage::InGame {
            return;
        }
        let cancel = {
            let world = self.world.lock().unwrap();
            world
                .trade_partner_for(self.session_id)
                .is_some_and(|other| {
                    !world.valid_trade_pair(self.session_id, other)
                        || !matches!(
                            pid,
                            None | Some(
                                KeepAlive
                                    | DepositTradeItem
                                    | RetrieveTradeItem
                                    | TradeConfirm
                                    | TradeGold
                                    | TradeCancel
                                    | TradeReply
                                    | TradeRequest
                                    | Inspect
                            )
                        )
                })
        };
        if cancel {
            self.handle_trade_cancel(out)
        } else {
            self.finish_trade(out);
        }
    }

    fn finish_trade(&mut self, out: &mut Vec<Vec<u8>>) {
        let (receipt, items) = {
            let mut world = self.world.lock().unwrap();
            let Some(receipt) = world.take_trade_receipt(self.session_id) else {
                return;
            };
            (receipt, world.player_items(self.session_id))
        };
        // 排在结算之前的邀请、出价和物品变化先送达，避免客户端重新弹出已结束的交易。
        self.drain_outbox(out);
        let (gain, end) = match receipt {
            Receipt::Exchanged { balance, received } => {
                if let Some(stats) = &mut self.current_stats {
                    stats.gold = balance;
                }
                (received, Some(STradeConfirm.encode()))
            }
            Receipt::Returned { released } => {
                (released, STradeCancel { unlock: false }.encode().ok())
            }
        };
        if gain > 0 {
            if let Ok(packet) = (SGainedGold { gold: gain }).encode() {
                out.push(Self::encode_raw(packet));
            }
        }
        if let Some((inv, eq)) = items {
            let refresh = SUserSlotsRefresh {
                inventory: inv.slots,
                equipment: eq.slots,
            };
            if let Ok(packet) = refresh.encode() {
                out.push(Self::encode_raw(packet));
            }
        }
        if let Some(packet) = end {
            out.push(Self::encode_raw(packet));
        }
    }

    fn encode_trade_items_bytes(slots: &[Option<UserItemData>]) -> io::Result<Vec<u8>> {
        let mut buf = Vec::new();
        write_i32_le(&mut buf, slots.len() as i32)?;
        for slot in slots {
            write_bool(&mut buf, slot.is_some())?;
            if let Some(item) = slot {
                item.encode(&mut buf)?;
            }
        }
        Ok(buf)
    }

    fn change_trade_items(&mut self, from: i32, to: i32, deposit: bool, out: &mut Vec<Vec<u8>>) {
        let sid = self.session_id;
        let (success, partner, slots, items) = {
            let mut world = self.world.lock().unwrap();
            let Some(partner) = world.trade_partner_for(sid) else {
                return;
            };
            let ok = if deposit {
                world.deposit_trade_item_for_player(sid, from, to)
            } else {
                world.retrieve_trade_item_for_player(sid, from, to)
            };
            if ok {
                world.trade_unlock(sid);
            }
            (
                ok,
                partner,
                world.player_trade_items(sid),
                world.player_items(sid),
            )
        };
        if let Some((inv, eq)) = items {
            let refresh = SUserSlotsRefresh {
                inventory: inv.slots,
                equipment: eq.slots,
            };
            if let Ok(packet) = refresh.encode() {
                out.push(Self::encode_raw(packet));
            }
        }
        if !success {
            self.send_system_chat("物品无法移入该位置。", out);
            return;
        }
        if let Ok(items_bytes) = Self::encode_trade_items_bytes(&slots) {
            self.send_trade_to(partner, STradeItem { items_bytes }.encode());
        }
    }

    pub(crate) fn handle_deposit_trade_item(
        &mut self,
        msg: CDepositTradeItem,
        out: &mut Vec<Vec<u8>>,
    ) {
        self.change_trade_items(msg.from, msg.to, true, out);
    }
    pub(crate) fn handle_retrieve_trade_item(
        &mut self,
        msg: CRetrieveTradeItem,
        out: &mut Vec<Vec<u8>>,
    ) {
        self.change_trade_items(msg.from, msg.to, false, out);
    }
}
