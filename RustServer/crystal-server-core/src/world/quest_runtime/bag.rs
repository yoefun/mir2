use super::*;
use std::collections::HashSet;

/// 正常分叠和任务包的分叠规则相同。传回余量，保证多个半满格也能正确填充。
fn stack(slots: &mut [Option<UserItemData>], info: &ItemInfoData, mut count: u16) -> u16 {
    let max = info.stack_size.max(1);
    if max > 1 {
        for item in slots
            .iter_mut()
            .flatten()
            .filter(|i| i.item_index == info.index)
        {
            let add = count.min(max.saturating_sub(item.count));
            item.count += add;
            count -= add;
            if count == 0 {
                break;
            }
        }
    }
    count
}

pub(super) fn give_carry(
    p: &mut PlayerState,
    info: &ItemInfoData,
    mut count: u16,
) -> Result<(), &'static str> {
    let max = info.stack_size.max(1);
    while count > 0 {
        let part = count.min(max);
        let mut item = create_fresh_user_item(info, next_item_id(), part);
        let left = stack(&mut p.quest_inventory, info, part);
        if left > 0 {
            let free = p
                .quest_inventory
                .iter_mut()
                .find(|i| i.is_none())
                .ok_or("任务背包已满")?;
            item.count = left;
            *free = Some(item.clone());
        }
        // 按原始新增数量通知客户端，由客户端按相同的堆叠规则合并。
        item.count = part;
        p.quest_updates.push(QuestUpdate::Gained(item));
        count -= part;
    }
    Ok(())
}

pub(super) fn take(p: &mut PlayerState, id: i32, mut count: u16) -> Result<(), &'static str> {
    for slot in &mut p.quest_inventory {
        let Some(item) = slot.as_mut().filter(|i| i.item_index == id) else {
            continue;
        };
        let n = count.min(item.count);
        p.quest_updates
            .push(QuestUpdate::Removed(item.unique_id, n));
        item.count -= n;
        count -= n;
        if item.count == 0 {
            *slot = None;
        }
        if count == 0 {
            return Ok(());
        }
    }
    Err("缺少交付所需的任务物品")
}

impl<P: WorldProvider> World<P> {
    pub(super) fn place_rewards(
        p: &mut PlayerState,
        info: &ItemInfoData,
        mut count: u16,
        out: &mut Vec<UserItemData>,
    ) -> Result<(), &'static str> {
        let max = info.stack_size.max(1);
        while count > 0 {
            let part = count.min(max);
            let mut item = create_fresh_user_item(info, next_item_id(), part);
            let left = stack(&mut p.inventory.slots, info, part);
            if left > 0 {
                let slot = Self::pickup_slot_for_inventory(&p.inventory, info)
                    .ok_or("背包空间不足，无法领取任务奖励")?;
                item.count = left;
                p.inventory.slots[slot] = Some(item.clone());
            }
            item.count = part;
            out.push(item);
            count -= part;
        }
        Ok(())
    }

    pub(super) fn clean_quest_bag(&self, p: &mut PlayerState) {
        let needed: HashSet<_> = p
            .quests
            .keys()
            .filter_map(|q| self.provider.get_quest_info(q.0))
            .flat_map(|q| {
                q.carry_items
                    .iter()
                    .chain(&q.item_tasks)
                    .map(|t| t.item_index)
            })
            .collect();
        for slot in &mut p.quest_inventory {
            // 留存来自其他版本的物品，避免覆盖旧档。
            if slot.as_ref().is_some_and(|i| {
                !needed.contains(&i.item_index)
                    && self.provider.get_item_info(i.item_index).is_some()
            }) {
                let item = slot.take().unwrap();
                p.quest_updates
                    .push(QuestUpdate::Removed(item.unique_id, item.count));
            }
        }
        for (id, progress) in &mut p.quests {
            let Some(q) = self.provider.get_quest_info(id.0) else {
                continue;
            };
            if q.item_tasks.is_empty() {
                continue;
            }
            let previous = progress.task_list.clone();
            progress.process_item(&p.quest_inventory);
            progress.check_completed(q, self.provider.item_infos(), self.current_time_ms());
            if previous != progress.task_list {
                p.quest_updates.push(QuestUpdate::Update(progress.clone()));
            }
        }
    }
}
