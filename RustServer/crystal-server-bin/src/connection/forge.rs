//! 沙巴克铁匠。仅连接层解释 NPC 页和协议，世界层负责金额、材料、计时与存档。
use super::{LoginConnection, Stage};
use crystal_server_core::world::forge::{Forge, Receipt};
use crystal_shared_proto::{
    item::{SDepositRefineItem, SItemUpgraded, SRefineItem, SRepairItem, SRetrieveRefineItem},
    npc::{CCheckRefine, CDepositRefineItem, CRefineItem, CRetrieveRefineItem, SNpcCollectRefine},
    packet::RawPacket,
    user::{SGainedItem, SLoseGold},
};
use std::io;

fn send(out: &mut Vec<Vec<u8>>, raw: io::Result<RawPacket>) {
    if let Ok(pkt) = raw {
        out.push(pkt.encode());
    }
}

impl LoginConnection {
    fn forge_order(&mut self, op: Forge, out: &mut Vec<Vec<u8>>) -> Option<Receipt> {
        if self.stage != Stage::InGame {
            return None;
        }
        let npc = match op {
            Forge::Cancel => None,
            Forge::Collect => Some(self.serving(&["@REFINECOLLECT"])?),
            Forge::Check(_) => Some(self.serving(&["@REFINECHECK"])?),
            _ => Some(self.serving(&["@REFINE"])?),
        };
        let index = self.current_char_index?;
        let (account, stats) = (self.account_id.clone()?, self.current_stats.clone()?);
        let result = self.world.lock().unwrap().forge(
            self.session_id,
            npc,
            op,
            account,
            stats,
            |assets, level, journal| {
                if assets.index != index {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "角色已切换").into());
                }
                self.store.save_progress(assets, level, journal)
            },
        );
        match result {
            Ok(receipt) => {
                self.current_stats.as_mut()?.gold = receipt.balance;
                Some(receipt)
            }
            Err(reason) => {
                self.send_system_chat(&reason, out);
                None
            }
        }
    }

    pub(super) fn handle_deposit_refine_item(
        &mut self,
        msg: CDepositRefineItem,
        out: &mut Vec<Vec<u8>>,
    ) {
        let (from, to) = (msg.from, msg.to);
        let success = self.forge_order(Forge::Deposit(from, to), out).is_some();
        send(out, SDepositRefineItem { from, to, success }.encode());
    }
    pub(super) fn handle_retrieve_refine_item(
        &mut self,
        msg: CRetrieveRefineItem,
        out: &mut Vec<Vec<u8>>,
    ) {
        let (from, to) = (msg.from, msg.to);
        let success = self.forge_order(Forge::Retrieve(from, to), out).is_some();
        send(out, SRetrieveRefineItem { from, to, success }.encode());
    }

    pub(super) fn handle_refine_cancel(&mut self, out: &mut Vec<Vec<u8>>) {
        if !self
            .world
            .lock()
            .unwrap()
            .has_refine_materials(self.session_id)
        {
            return;
        }
        let Some(r) = self.forge_order(Forge::Cancel, out) else {
            return;
        };
        for (from, to) in r.returned {
            send(
                out,
                SRetrieveRefineItem {
                    from,
                    to,
                    success: true,
                }
                .encode(),
            );
        }
        if !r.message.is_empty() {
            self.send_system_chat(&r.message, out);
        }
        self.refresh_bag(out);
    }

    pub(super) fn close_forge_page(&mut self, out: &mut Vec<Vec<u8>>) {
        if self
            .open_npc
            .as_ref()
            .is_some_and(|(_, key)| key == "@REFINE")
        {
            self.handle_refine_cancel(out);
        }
    }

    pub(super) fn handle_refine_item(&mut self, msg: CRefineItem, out: &mut Vec<Vec<u8>>) {
        let unique_id = msg.unique_id;
        // C# 先解锁选择框。正式的 RefineItem 仅在提交成功时发送。
        send(out, SRepairItem { unique_id }.encode());
        let Some(r) = self.forge_order(Forge::Start(unique_id), out) else {
            return;
        };
        send(out, SLoseGold { gold: r.fee }.encode());
        send(out, SRefineItem { unique_id }.encode());
        self.send_system_chat(&r.message, out);
        if r.collected.is_some() {
            self.send_collected(Some(r), out);
        }
    }

    pub(super) fn collect_refine(&mut self, out: &mut Vec<Vec<u8>>) {
        let result = self.forge_order(Forge::Collect, out);
        if let Some(r) = &result {
            self.send_system_chat(&r.message, out);
        }
        self.send_collected(result, out);
    }

    fn send_collected(&self, receipt: Option<Receipt>, out: &mut Vec<Vec<u8>>) {
        let item = receipt.and_then(|r| r.collected);
        if let Some(item) = &item {
            send(
                out,
                SGainedItem::from_user_item(item).and_then(|p| p.encode()),
            );
        }
        send(
            out,
            SNpcCollectRefine {
                success: item.is_some(),
            }
            .encode(),
        );
        if item.is_some() {
            self.refresh_bag(out);
        }
    }

    pub(super) fn handle_check_refine(&mut self, msg: CCheckRefine, out: &mut Vec<Vec<u8>>) {
        let unique_id = msg.unique_id;
        let Some(r) = self.forge_order(Forge::Check(unique_id), out) else {
            return;
        };
        self.send_system_chat(&r.message, out);
        if r.broken {
            send(out, SRefineItem { unique_id }.encode());
        } else if let Some(item) = r.upgraded {
            send(
                out,
                item.encode_to_bytes()
                    .and_then(|item_bytes| SItemUpgraded { item_bytes }.encode()),
            );
        }
        self.refresh_bag(out);
    }
}
