use super::{LoginConnection, Stage};
use crystal_server_core::world::{
    map_item::{Order, Receipt},
    WorldEvent, WorldProvider,
};
use crystal_shared_proto::{
    item::{CDropGold, CDropItem, SDropItem},
    login::CPickUp,
    scene::{SGainedGold, SGainedItem, SLoseGold, SObjectGold, SObjectItem, SObjectRemove},
};

impl LoginConnection {
    pub(super) fn sync_loot(&mut self, out: &mut Vec<Vec<u8>>) {
        if self.stage != Stage::InGame {
            return;
        }
        let changes = self.loot_view.changes(
            &self.world.lock().unwrap(),
            self.session_id,
            Self::DATA_RANGE as u32,
        );
        self.send_loot(changes, out);
    }

    pub(super) fn send_loot(&self, changes: Vec<WorldEvent>, out: &mut Vec<Vec<u8>>) {
        for change in changes {
            let packet = match change {
                WorldEvent::ItemDropped {
                    object_id,
                    x,
                    y,
                    item_index,
                    count,
                    ..
                } => {
                    let Some(info) = self.world_db.get_item_info(item_index) else {
                        continue;
                    };
                    let mut name = crystal_server_core::world::map_item::loot_name(info);
                    if count > 1 {
                        name.push_str(&format!(" ({count})"));
                    }
                    SObjectItem {
                        object_id: object_id as u32,
                        name,
                        name_colour_argb: Self::item_name_colour_for_grade(info.grade),
                        location_x: x,
                        location_y: y,
                        image: info.image,
                        grade: info.grade,
                    }
                    .encode()
                }
                WorldEvent::GoldDropped {
                    object_id,
                    x,
                    y,
                    gold,
                    ..
                } => SObjectGold {
                    object_id: object_id as u32,
                    gold,
                    location_x: x,
                    location_y: y,
                }
                .encode(),
                WorldEvent::MapItemRemoved { object_id, .. } => SObjectRemove {
                    object_id: object_id as u32,
                }
                .encode(),
                _ => continue,
            };
            if let Ok(raw) = packet {
                out.push(Self::encode_raw(raw));
            }
        }
    }

    fn apply_loot(&mut self, order: Order, out: &mut Vec<Vec<u8>>) -> bool {
        let (Some(id), Some(index), Some(stats)) = (
            &self.account_id,
            self.current_char_index,
            &self.current_stats,
        ) else {
            return false;
        };
        let result = self.world.lock().unwrap().loot_order(
            self.session_id,
            order,
            id.clone(),
            stats.clone(),
            |a, level, journal| {
                if a.index != index {
                    return Err(
                        std::io::Error::new(std::io::ErrorKind::InvalidData, "角色已切换").into(),
                    );
                }
                self.store.save_progress(a, level, journal)
            },
        );
        let Receipt {
            event,
            gained,
            gold_delta,
        } = match result {
            Err(s) => {
                if !s.is_empty() {
                    self.send_system_chat(s, out);
                }
                return false;
            }
            Ok(receipt) => receipt,
        };
        // 拾取时先通知本人获得物品或金币，再向所有可见玩家同步物件消失。
        if let Some(item) = &gained {
            if let Ok(raw) = SGainedItem::from_user_item(item).and_then(|p| p.encode()) {
                out.push(Self::encode_raw(raw));
            }
        }
        if gold_delta != 0 {
            if let Some(stats) = self.current_stats.as_mut() {
                stats.gold += gold_delta;
            }
            if gold_delta > 0 {
                if let Ok(raw) = (SGainedGold {
                    gold: gold_delta as u32,
                })
                .encode()
                {
                    out.push(Self::encode_raw(raw));
                }
            }
        }
        if let Some(change) = event {
            self.handle_world_events(vec![change], out);
        }
        if gold_delta < 0 {
            if let Ok(raw) = (SLoseGold {
                gold: (-gold_delta) as u32,
            })
            .encode()
            {
                out.push(Self::encode_raw(raw));
            }
        }
        if gained.is_some() {
            self.refresh_bag(out);
        }
        true
    }

    pub(crate) fn handle_drop_item(&mut self, msg: CDropItem, out: &mut Vec<Vec<u8>>) {
        if self.stage != Stage::InGame {
            return;
        }
        let success =
            !msg.hero_inventory && self.apply_loot(Order::Drop(msg.unique_id, msg.count), out);
        let ack = SDropItem {
            unique_id: msg.unique_id,
            count: msg.count,
            hero_item: msg.hero_inventory,
            success,
        };
        if let Ok(raw) = ack.encode() {
            out.push(Self::encode_raw(raw));
        }
        if success {
            self.refresh_bag(out);
        }
    }

    pub(crate) fn handle_drop_gold(&mut self, msg: CDropGold, out: &mut Vec<Vec<u8>>) {
        if self.stage == Stage::InGame {
            self.apply_loot(Order::Gold(msg.amount), out);
        }
    }

    pub(crate) fn handle_pick_up(&mut self, _msg: CPickUp, out: &mut Vec<Vec<u8>>) {
        if self.stage == Stage::InGame {
            self.apply_loot(Order::PickUp, out);
        }
    }
}
