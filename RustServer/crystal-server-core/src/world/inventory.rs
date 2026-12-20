//! 背包、装备和账号仓库。只在候选快照上调拨，提交后再发布背包和回包。
pub mod equipment;
use super::{PlayerState, SessionId, World, WorldProvider};
use crate::{
    account::{AccountStorage, CharacterAssets, CharacterStats, StoreError},
    item::next_item_id,
    quest::QuestJournal,
};
use crystal_game_model::inventory::split_slot;
use crystal_shared_proto::{
    item::ItemGrid as Grid,
    item_types::{ItemInfoData, UserItemData as Item},
};
use Grid::{Equipment, Inventory, Storage};

#[derive(Clone, Copy, Debug)]
pub enum Order {
    Store(i32, i32),
    Take(i32, i32),
    Equip(Grid, u64, i32),
    Remove(Grid, u64, i32),
    Move(Grid, i32, i32),
    Split(Grid, u64, u16),
    Merge(Grid, Grid, u64, u64),
}

impl Order {
    pub fn needs_storage(self) -> bool {
        matches!(
            self,
            Self::Store(..)
                | Self::Take(..)
                | Self::Move(Storage, ..)
                | Self::Equip(Storage, ..)
                | Self::Remove(Storage, ..)
                | Self::Split(Storage, ..)
                | Self::Merge(Storage, ..)
                | Self::Merge(_, Storage, ..)
        )
    }
}

#[derive(Default)]
pub struct Receipt {
    pub split: Option<Item>,
    pub refreshed: Vec<Item>,
    pub health: Option<(i32, i32)>,
    unlock: bool,
    pub storage: Option<AccountStorage>,
}

struct Slots<'a> {
    bag: &'a mut [Option<Item>],
    worn: &'a mut [Option<Item>],
    store: &'a mut [Option<Item>],
}

fn locate(slots: &[Option<Item>], uid: u64) -> Option<(usize, &Item)> {
    slots.iter().enumerate().find_map(|(index, slot)| {
        let item = slot.as_ref()?;
        (item.unique_id == uid && item.count > 0).then_some((index, item))
    })
}

fn can_store(info: &ItemInfoData, item: &Item) -> bool {
    const DONT_STORE: i16 = 8;
    info.bind & DONT_STORE == 0
        && !item
            .rental_information
            .as_ref()
            .is_some_and(|r| r.binding_flags & DONT_STORE != 0)
}

impl Slots<'_> {
    fn grid(&mut self, grid: Grid) -> &mut [Option<Item>] {
        match grid {
            Inventory => self.bag,
            Equipment => self.worn,
            Storage => self.store,
        }
    }

    fn apply<P: WorldProvider>(
        &mut self,
        world: &World<P>,
        player: &PlayerState,
        order: Order,
    ) -> Option<Receipt> {
        let db = &world.provider;
        let mut done = Receipt::default();
        match order {
            Order::Equip(grid, id, to) => self.equip(world, player, grid, id, to, &mut done)?,
            Order::Remove(grid, id, to) => self.remove(db, player, grid, id, to, &mut done)?,
            Order::Move(grid, from, to) => {
                if grid == Equipment {
                    return None;
                }
                let slots = self.grid(grid);
                slots.get(from as usize)?.as_ref()?;
                slots.get(to as usize)?;
                slots.swap(from as usize, to as usize);
            }
            Order::Take(from, to) | Order::Store(from, to) => {
                let deposit = matches!(order, Order::Store(..));
                let (src, dst) = if deposit {
                    (&mut self.bag, &mut self.store)
                } else {
                    (&mut self.store, &mut self.bag)
                };
                let src = src.get_mut(from as usize)?;
                let item = src.as_ref()?;
                let info = db.get_item_info(item.item_index)?;
                let dst = dst.get_mut(to as usize)?;
                if dst.is_some() || (deposit && !can_store(info, item)) {
                    return None;
                }
                *dst = src.take();
            }
            Order::Split(grid, id, count) => {
                if grid == Equipment || count == 0 {
                    return None;
                }
                let slots = self.grid(grid);
                let (from, item) = locate(slots, id)?;
                let info = db.get_item_info(item.item_index)?;
                if count >= item.count
                    || info.stack_size <= 1
                    || item.slots.iter().any(Option::is_some)
                {
                    return None;
                }
                let to = split_slot(slots, grid == Inventory, info.item_type, info.effect)?;
                // 保留期限、绑定及来源。旧存档中存在受限的可叠加道具，不能通过拆分解除限制。
                let mut split = item.clone();
                split.unique_id = next_item_id();
                split.count = count;
                slots[from].as_mut()?.count -= count;
                slots[to] = Some(split.clone());
                done.split = Some(split);
            }
            Order::Merge(from, to, src_id, dst_id) => {
                if src_id == dst_id {
                    return None;
                }
                let (src, item) = locate(self.grid(from), src_id)?;
                let info = db.get_item_info(item.item_index)?;
                if info.stack_size <= 1
                    || (to == Storage && !can_store(info, item))
                    || ((from == Equipment || to == Equipment) && info.item_type != 8)
                    || item.slots.iter().any(Option::is_some)
                {
                    return None;
                }
                let count = item.count;
                let item = item.clone();
                let (dst, target) = locate(self.grid(to), dst_id)?;
                if target.count >= info.stack_size || !crate::item::same_stack(&item, target) {
                    return None;
                }
                let n = count.min(info.stack_size - target.count);
                self.grid(to)[dst].as_mut()?.count += n;
                let source = &mut self.grid(from)[src];
                if count == n {
                    *source = None;
                } else {
                    source.as_mut()?.count -= n;
                }
            }
        }
        Some(done)
    }
}

impl<P: WorldProvider> World<P> {
    pub fn inventory_order(
        &mut self,
        sid: SessionId,
        order: Order,
        account: String,
        stats: CharacterStats,
        mut storage: Option<AccountStorage>,
        commit: impl FnOnce(
            &CharacterAssets,
            u16,
            &QuestJournal,
            Option<&AccountStorage>,
        ) -> Result<(), StoreError>,
    ) -> Result<Option<Receipt>, StoreError> {
        let Some(p) = self.players.get(&sid) else {
            return Ok(None);
        };
        if p.dead || p.trade_partner.is_some() || order.needs_storage() != storage.is_some() {
            return Ok(None);
        }
        let mut assets = CharacterAssets::snapshot(account, stats, p);
        let slots = storage.as_mut().map_or(&mut [][..], |s| s.classic_mut());
        let mut grids = Slots {
            bag: &mut assets.inventory.slots,
            worn: &mut assets.equipment.slots,
            store: slots,
        };
        let Some(mut receipt) = grids.apply(self, p, order) else {
            return Ok(None);
        };
        let equipped = matches!(
            order,
            Order::Equip(..)
                | Order::Remove(..)
                | Order::Merge(Equipment, ..)
                | Order::Merge(_, Equipment, ..)
        )
        .then(|| {
            let mut stats = p.stats.clone();
            let looks = equipment::calculate(
                &self.provider,
                &assets.equipment,
                p.level,
                p.job,
                &mut stats,
            );
            let (hp, mp) = equipment::cap(&stats, p.hp, p.mp);
            if (hp, mp) != (p.hp, p.mp) {
                (assets.stats.hp, assets.stats.mp) = (hp, mp);
                receipt.health = Some((hp, mp));
            }
            (stats, looks)
        });
        // 纯背包换位沿用正常的角色存档周期，不在整理时逐格阻塞数据库。
        if !matches!(order, Order::Move(Inventory, ..)) {
            commit(
                &assets,
                p.level,
                &self.quest_journal(sid)?,
                storage.as_ref(),
            )?;
        }
        let p = self
            .players
            .get_mut(&sid)
            .expect("结算期间持有世界独占访问权");
        p.inventory = assets.inventory;
        if let Some((stats, looks)) = equipped {
            p.equipment = assets.equipment;
            p.stats = stats;
            p.looks = looks;
            (p.hp, p.mp) = (assets.stats.hp, assets.stats.mp);
            if receipt.unlock {
                p.unlock_curse = false;
            }
        }
        receipt.storage = storage;
        Ok(Some(receipt))
    }
}
