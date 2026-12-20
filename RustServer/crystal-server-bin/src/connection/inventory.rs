//! 仓库对话、物品栏协议及持久化边界。
use super::{LoginConnection, Stage};
use crystal_server_core::{
    account::{AccountStorage, StoreError},
    world::inventory::{Order, Receipt},
};
use crystal_shared_proto::{item::*, packet::RawPacket};
use ItemGrid as Grid;

enum Request {
    Move(CMoveItem),
    Store(CStoreItem),
    Take(CTakeBackItem),
    Merge(CMergeItem),
    Split(CSplitItem),
    Equip(CEquipItem),
    Remove(CRemoveItem),
}

impl Request {
    fn order(&self) -> Option<Order> {
        Some(match self {
            Self::Equip(m) => Order::Equip(Grid::from_byte(m.grid)?, m.unique_id, m.to),
            Self::Remove(m) => Order::Remove(Grid::from_byte(m.grid)?, m.unique_id, m.to),
            Self::Move(m) => Order::Move(Grid::from_byte(m.grid)?, m.from, m.to),
            Self::Store(m) => Order::Store(m.from, m.to),
            Self::Take(m) => Order::Take(m.from, m.to),
            Self::Merge(m) => Order::Merge(
                Grid::from_byte(m.grid_from)?,
                Grid::from_byte(m.grid_to)?,
                m.id_from,
                m.id_to,
            ),
            Self::Split(m) => Order::Split(Grid::from_byte(m.grid)?, m.unique_id, m.count),
        })
    }

    fn response(&self, success: bool) -> std::io::Result<RawPacket> {
        match self {
            Self::Equip(m) => SEquipItem {
                grid: m.grid,
                unique_id: m.unique_id,
                to: m.to,
                success,
            }
            .encode(),
            Self::Remove(m) => SRemoveItem {
                grid: m.grid,
                unique_id: m.unique_id,
                to: m.to,
                success,
            }
            .encode(),
            Self::Move(m) => SMoveItem {
                grid: m.grid,
                from: m.from,
                to: m.to,
                success,
            }
            .encode(),
            Self::Store(m) => SStoreItem {
                from: m.from,
                to: m.to,
                success,
            }
            .encode(),
            Self::Take(m) => STakeBackItem {
                from: m.from,
                to: m.to,
                success,
            }
            .encode(),
            Self::Merge(m) => SMergeItem {
                grid_from: m.grid_from,
                grid_to: m.grid_to,
                id_from: m.id_from,
                id_to: m.id_to,
                success,
            }
            .encode(),
            Self::Split(m) => SSplitItem1 {
                grid: m.grid,
                unique_id: m.unique_id,
                count: m.count,
                success,
            }
            .encode(),
        }
    }
}

impl LoginConnection {
    fn arrange(&self, req: &Request) -> Result<Option<Receipt>, StoreError> {
        let (Some(order), Some(account), Some(index), Some(stats)) = (
            req.order(),
            &self.account_id,
            self.current_char_index,
            &self.current_stats,
        ) else {
            return Ok(None);
        };
        let npc = if order.needs_storage() {
            let Some(npc) = self.serving(&["@STORAGE"]) else {
                return Ok(None);
            };
            if self.current_storage_npc_id != Some(npc.index as u32) {
                return Ok(None);
            }
            Some(npc)
        } else {
            None
        };
        let mut world = self.world.lock().unwrap();
        // 串行化同区的读取、调拨和落库。靠近其他 NPC 或保留旧窗口都不能操作仓库。
        let storage = if let Some(npc) = npc {
            if !world.can_see_npc(self.session_id, npc, Self::DATA_RANGE as u32) {
                return Ok(None);
            }
            Some(
                self.store
                    .load_account_storage(account)?
                    .unwrap_or_else(AccountStorage::classic),
            )
        } else {
            None
        };
        world.inventory_order(
            self.session_id,
            order,
            account.clone(),
            stats.clone(),
            storage,
            |a, level, journal, storage| {
                if a.index != index {
                    return Err(
                        std::io::Error::new(std::io::ErrorKind::InvalidData, "角色已切换").into(),
                    );
                }
                if let Some(s) = storage {
                    self.store.save_storage_progress(a, level, journal, s)
                } else {
                    self.store.save_progress(a, level, journal)
                }
            },
        )
    }

    fn inventory_request(&mut self, req: Request, out: &mut Vec<Vec<u8>>) {
        if self.stage != Stage::InGame {
            return;
        }
        let receipt = match self.arrange(&req) {
            Ok(r) => r,
            Err(error) => {
                tracing::warn!(?error, sid = self.session_id, "调拨未提交");
                self.send_system_chat("存档失败，物品未变动。", out);
                None
            }
        };
        // 鉴定和首次绑定按原协议先刷新实例，再确认穿戴。
        if let Some(changes) = &receipt {
            for item in &changes.refreshed {
                if let Ok(raw) = SRefreshItem::from_user_item(item).and_then(|m| m.encode()) {
                    out.push(Self::encode_raw(raw));
                }
            }
        }
        if let Ok(raw) = req.response(receipt.is_some()) {
            out.push(Self::encode_raw(raw));
        }
        let Some(receipt) = receipt else { return };
        if let Some((hp, mp)) = receipt.health {
            if let Some(stats) = self.current_stats.as_mut() {
                (stats.hp, stats.mp) = (hp, mp);
            }
            if let Ok(raw) = (crystal_shared_proto::user::SHealthChanged { hp, mp }).encode() {
                out.push(Self::encode_raw(raw));
            }
        }
        if let (Request::Split(m), Some(item)) = (&req, receipt.split) {
            if let Ok(raw) = (SSplitItem {
                grid: m.grid,
                item: Some(item),
            })
            .encode()
            {
                out.push(Self::encode_raw(raw));
            }
        }
        // 仓库的常规存取已由原协议明确给出两个格子。补齐其余变更的最终快照。
        if let Some(s) = receipt.storage {
            if !matches!(req, Request::Take(_) | Request::Store(_)) {
                if let Err(error) = Self::send_storage(&s.slots, out) {
                    tracing::warn!(?error, "无法同步仓库");
                }
            }
        }
        if !matches!(
            req.order(),
            Some(
                Order::Move(Grid::Storage, ..)
                    | Order::Split(Grid::Storage, ..)
                    | Order::Merge(Grid::Storage, Grid::Storage, ..)
            )
        ) {
            self.refresh_bag(out);
        }
    }

    pub(crate) fn handle_equip_item(&mut self, msg: CEquipItem, out: &mut Vec<Vec<u8>>) {
        self.inventory_request(Request::Equip(msg), out)
    }
    pub(crate) fn handle_remove_item(&mut self, msg: CRemoveItem, out: &mut Vec<Vec<u8>>) {
        self.inventory_request(Request::Remove(msg), out)
    }
    pub(crate) fn handle_move_item(&mut self, msg: CMoveItem, out: &mut Vec<Vec<u8>>) {
        self.inventory_request(Request::Move(msg), out)
    }
    pub(crate) fn handle_store_item(&mut self, msg: CStoreItem, out: &mut Vec<Vec<u8>>) {
        self.inventory_request(Request::Store(msg), out)
    }
    pub(crate) fn handle_take_back_item(&mut self, msg: CTakeBackItem, out: &mut Vec<Vec<u8>>) {
        self.inventory_request(Request::Take(msg), out)
    }
    pub(crate) fn handle_split_item(&mut self, msg: CSplitItem, out: &mut Vec<Vec<u8>>) {
        self.inventory_request(Request::Split(msg), out)
    }
    pub(crate) fn handle_merge_item(&mut self, msg: CMergeItem, out: &mut Vec<Vec<u8>>) {
        self.inventory_request(Request::Merge(msg), out)
    }
}
