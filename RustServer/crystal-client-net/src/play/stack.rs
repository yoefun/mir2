//! 按服务器确认的物品编号同步。先点选目标，不在请求阶段预先扣除物品。
use super::{actions::invalid, items::Slots, Bag, ItemGrid as Grid, Play, Service};
use crystal_game_model::inventory::split_slot;
use crystal_shared_proto::{item::*, item_types::UserItemData as Item, packet::RawPacket};
use std::io;
use Grid::{Equipment, Inventory, Storage};

impl Bag {
    pub fn grid(&self, grid: Grid) -> &[Option<Item>] {
        match grid {
            Inventory => &self.inventory,
            Equipment => &self.equipment,
            Storage => &self.storage,
        }
    }

    fn grid_mut(&mut self, grid: Grid) -> &mut Slots {
        match grid {
            Inventory => &mut self.inventory,
            Equipment => &mut self.equipment,
            Storage => &mut self.storage,
        }
    }

    fn find(&self, grid: Grid, id: u64) -> Option<(usize, &Item)> {
        self.grid(grid).iter().enumerate().find_map(|(i, s)| {
            let item = s.as_ref()?;
            (item.unique_id == id).then_some((i, item))
        })
    }

    pub(super) fn moved(&mut self, m: SMoveItem) {
        let Some(grid) = Grid::from_byte(m.grid) else {
            return;
        };
        let slots = self.grid_mut(grid);
        if (m.from as usize) < slots.len() && (m.to as usize) < slots.len() {
            slots.swap(m.from as usize, m.to as usize);
        }
    }

    pub(super) fn merged(&mut self, m: SMergeItem) -> Option<()> {
        let from = Grid::from_byte(m.grid_from)?;
        let to = Grid::from_byte(m.grid_to)?;
        let (i, a) = self.find(from, m.id_from)?;
        let (j, b) = self.find(to, m.id_to)?;
        if a.item_index != b.item_index || m.id_from == m.id_to {
            return None;
        }
        let amount = self
            .info
            .get(&a.item_index)?
            .stack_size
            .checked_sub(b.count)?
            .min(a.count);
        let left = a.count - amount;
        self.grid_mut(to)[j].as_mut()?.count += amount;
        let src = &mut self.grid_mut(from)[i];
        if left == 0 {
            *src = None;
        } else {
            src.as_mut()?.count = left;
        }
        Some(())
    }

    pub(super) fn split_from(&mut self, m: SSplitItem1) -> Option<()> {
        let grid = Grid::from_byte(m.grid)?;
        let (i, old) = self.find(grid, m.unique_id)?;
        if grid == Equipment || m.count >= old.count {
            return None;
        }
        self.grid_mut(grid)[i].as_mut()?.count -= m.count;
        Some(())
    }

    pub(super) fn split_into(&mut self, m: SSplitItem) -> Option<()> {
        let item = m.item?;
        let grid = Grid::from_byte(m.grid)?;
        if grid == Equipment || item.count == 0 || self.find(grid, item.unique_id).is_some() {
            return None;
        }
        let info = self.info.get(&item.item_index)?;
        let i = split_slot(
            self.grid(grid),
            grid == Inventory,
            info.item_type,
            info.effect,
        )?;
        self.grid_mut(grid)[i] = Some(item);
        Some(())
    }
}

impl Play {
    fn checked_grid(&self, g: Grid) -> io::Result<&[Option<Item>]> {
        if g == Storage && self.merchant.service != Service::Storage {
            return Err(invalid("请先打开仓库"));
        }
        Ok(self.bag.grid(g))
    }

    pub(super) fn split_packet(&self, g: Grid, i: usize, count: u16) -> io::Result<RawPacket> {
        let slots = self.checked_grid(g)?;
        let item = slots
            .get(i)
            .and_then(Option::as_ref)
            .ok_or_else(|| invalid("请先选择物品"))?;
        if g == Equipment || count == 0 || count >= item.count {
            return Err(invalid("拆分数量必须大于零且小于当前数量"));
        }
        if !slots.iter().any(Option::is_none) {
            return Err(invalid("没有空位"));
        }
        CSplitItem {
            grid: g as u8,
            unique_id: item.unique_id,
            count,
        }
        .encode()
    }

    pub(super) fn arrange_packet(
        &self,
        from: Grid,
        i: usize,
        to: Grid,
        j: usize,
    ) -> io::Result<RawPacket> {
        let item = self
            .checked_grid(from)?
            .get(i)
            .and_then(Option::as_ref)
            .ok_or_else(|| invalid("物品已变更"))?;
        let target = self
            .checked_grid(to)?
            .get(j)
            .ok_or_else(|| invalid("目标格无效"))?;
        if let Some(dst) = target {
            if dst.unique_id == item.unique_id {
                return Err(invalid("请选择其他物品"));
            }
            if let Some(info) = self
                .bag
                .info
                .get(&item.item_index)
                .filter(|info| info.stack_size > 1 && dst.item_index == item.item_index)
            {
                if dst.count >= info.stack_size {
                    return Err(invalid("目标物品已叠满"));
                }
                return CMergeItem {
                    grid_from: from as u8,
                    grid_to: to as u8,
                    id_from: item.unique_id,
                    id_to: dst.unique_id,
                }
                .encode();
            }
            if from != to {
                return Err(invalid("目标格已有物品"));
            }
        }
        let (i, j) = (i as i32, j as i32);
        match (from, to) {
            (Inventory, Inventory) | (Storage, Storage) => CMoveItem {
                grid: from as u8,
                from: i,
                to: j,
            }
            .encode(),
            (Inventory, Storage) => CStoreItem { from: i, to: j }.encode(),
            (Storage, Inventory) => CTakeBackItem { from: i, to: j }.encode(),
            _ => Err(invalid("请选择背包或仓库中的物品")),
        }
    }
}
