use super::{Book, Response};
use crate::{
    account::StoreError,
    quest::QuestJournal,
    world::{PlayerState, SessionId, World, WorldEvent, WorldProvider},
};
use rand::Rng;

pub struct Outcome {
    pub response: Response,
    pub events: Vec<WorldEvent>,
    pub balance: u32,
}

impl<P: WorldProvider> World<P> {
    /// NPC 与卷轴、GM 传送使用相同的地形和占位规则。
    pub(crate) fn teleport_target(
        &mut self,
        sid: SessionId,
        map_index: i32,
        location: Option<(i32, i32)>,
    ) -> Option<(i32, i32)> {
        let map = self.get_or_load_map(map_index)?;
        let current = self.player_position(sid)?;
        if let Some((x, y)) = location {
            if !map.is_walkable(x.try_into().ok()?, y.try_into().ok()?) {
                return None;
            }
        }
        self.spawn_monsters_for_map(map_index, &map);
        if let Some((x, y)) = location {
            return ((map_index, x, y) == (current.0, current.1, current.2)
                || !self.is_cell_blocked(map_index, x, y))
            .then_some((x, y));
        }
        // 无坐标的 MOVE 用于村内店铺。随机起点后至多扫描一圈，避开门口的反向传送。
        let cells = &map.walkable_cells;
        if cells.is_empty() {
            return None;
        }
        let offset = rand::thread_rng().gen_range(0..cells.len());
        cells[offset..]
            .iter()
            .chain(&cells[..offset])
            .map(|&(x, y)| (i32::from(x), i32::from(y)))
            .find(|&(x, y)| {
                !self.is_cell_blocked(map_index, x, y)
                    && !map
                        .info
                        .movements
                        .iter()
                        .any(|m| (m.source_x, m.source_y) == (x, y))
            })
    }

    pub(crate) fn finish_teleport(
        &mut self,
        sid: SessionId,
        old: (i32, i32, i32),
        events: &mut Vec<WorldEvent>,
    ) {
        let Some(p) = self.players.get_mut(&sid) else {
            return;
        };
        let (map_index, x, y, direction) = (p.map_index, p.x, p.y, p.direction);
        if std::mem::take(&mut p.in_trap_rock) {
            events.push(WorldEvent::InTrapRock {
                session_id: sid,
                trapped: false,
            });
        }
        self.remove_player_from_occupancy(sid, old.0, old.1, old.2);
        self.add_player_to_occupancy(sid, map_index, x, y);
        events.push(WorldEvent::MapChanged {
            session_id: sid,
            map_index,
            x,
            y,
            direction,
        });
    }

    /// 将脚本求值、背包变更及存档作为同一次操作。写入失败前不碰占位，也不出包。
    pub fn npc_action(
        &mut self,
        sid: SessionId,
        book: &Book,
        key: &str,
        gold: u32,
        commit: impl FnOnce(&PlayerState, &QuestJournal, u32) -> Result<(), StoreError>,
    ) -> Result<Outcome, &'static str> {
        let Some(player) = self.players.get(&sid) else {
            return Err("找不到角色");
        };
        if player.trade_partner.is_some() {
            return Err("请先结束交易");
        }
        let response = self
            .npc_response(sid, book, key, gold)
            .ok_or("当前无法使用该服务")?;
        let mut events = Vec::new();
        if response.destination.is_none()
            && response.exchange.is_none()
            && !response
                .flags
                .iter()
                .any(|&flag| player.quests.values().any(|q| q.need_flag(flag as i32)))
        {
            return Ok(Outcome {
                response,
                events,
                balance: gold,
            });
        }
        let mut balance = gold.checked_sub(response.fee).ok_or("金币不足")?;
        let old = (player.map_index, player.x, player.y);
        let mut next = player.clone();
        if let Some((file, location)) = &response.destination {
            // 纯数字也是文件名，绝对不能在找不到时退回用数据库索引传送。
            let dest = self
                .provider
                .get_map_info_by_file_name(file)
                .ok_or("该地图未开放")?
                .index;
            let (x, y) = self
                .teleport_target(sid, dest, *location)
                .ok_or("目的地无法到达")?;
            next.map_index = dest;
            next.x = x;
            next.y = y;
        }
        if let Some((name, count, amount)) = &response.exchange {
            let info = self
                .provider
                .get_item_info_by_name(name)
                .ok_or("此物品未开放")?;
            balance = balance.checked_add(*amount).ok_or("持有金币将超过上限")?;
            let mut needed = *count;
            for slot in &mut next.inventory.slots {
                let Some(item) = slot.as_mut().filter(|item| item.item_index == info.index) else {
                    continue;
                };
                let take = needed.min(item.count);
                needed -= take;
                item.count -= take;
                if item.count == 0 {
                    *slot = None
                }
                if needed == 0 {
                    break;
                }
            }
            if needed != 0 {
                return Err("缺少兑换物品");
            }
        }
        let original = self.players.insert(sid, next).expect("角色已经检查");
        if !response.flags.is_empty() {
            let mut flags = [false; 1999];
            for &flag in &response.flags {
                flags[flag] = true;
                self.apply_quest_flag_for_player(sid, flag as i32, &flags);
            }
        }
        if let Err(error) = self
            .quest_journal(sid)
            .map_err(StoreError::Io)
            .and_then(|journal| commit(&self.players[&sid], &journal, balance))
        {
            self.players.insert(sid, original);
            tracing::warn!(?error, sid, key, "NPC 服务存档失败，已恢复角色");
            return Err("保存失败，未扣除金币或物品");
        }
        if response.destination.is_some() {
            self.finish_teleport(sid, old, &mut events);
        }
        Ok(Outcome {
            response,
            events,
            balance,
        })
    }
}
