use super::*;
use crystal_game_model::locale::{display, Kind};
use crystal_shared_proto::{
    io::{read_bool, read_f32_le, read_i32_le},
    item::*,
    item_types::{ItemInfoData, UserItemData},
    npc::*,
};
use std::io::Read;

pub type Slots = Vec<Option<UserItemData>>;

#[derive(Default)]
pub struct Bag {
    pub info: HashMap<i32, ItemInfoData>,
    pub inventory: Slots,
    pub equipment: Slots,
    pub storage: Slots,
    pub materials: [Option<UserItemData>; 16],
    pub revision: u64,
}

impl Bag {
    pub(super) fn attack_speed(&self) -> i32 {
        const ATTACK_SPEED: u8 = 14;
        self.equipment
            .iter()
            .flatten()
            .filter_map(|item| {
                let info = self.info.get(&item.item_index)?;
                if info.durability != 0 && item.current_dura == 0 {
                    return None;
                }
                Some(
                    info.stats
                        .entries
                        .iter()
                        .chain(&item.added_stats.entries)
                        .filter(|(key, _)| *key == ATTACK_SPEED)
                        .fold(0i32, |total, (_, value)| total.saturating_add(*value)),
                )
            })
            .fold(0i32, i32::saturating_add)
    }

    pub fn name(&self, index: i32) -> &str {
        let Some(info) = self.info.get(&index) else {
            return "未知物品";
        };
        if info.item_type == 20 {
            if let Ok(id) = u8::try_from(info.shape) {
                if let Some(skill) = classic::skill(id) {
                    return skill.name;
                }
            }
        }
        display(Kind::Item, index, &info.name)
    }

    pub fn slot_for(&self, item_type: u8) -> Option<i32> {
        let free = |slot| self.equipment.get(slot).is_some_and(Option::is_none);
        Some(match item_type {
            1 => 0,
            2 => 1,
            4 => 2,
            12 => 3,
            5 => 4,
            6 => {
                if free(5) {
                    5
                } else {
                    6
                }
            }
            7 => {
                if free(7) {
                    7
                } else {
                    8
                }
            }
            8 => 9,
            9 => 10,
            10 => 11,
            _ => return None,
        })
    }

    pub fn shape(&self, equipment_slot: usize) -> i16 {
        self.equipment
            .get(equipment_slot)
            .and_then(Option::as_ref)
            .and_then(|item| self.info.get(&item.item_index))
            .map(|info| info.shape)
            .unwrap_or(-1)
    }

    fn adjust(&mut self, id: u64, count: u16) {
        if let Some(slot) = self
            .inventory
            .iter_mut()
            .find(|s| s.as_ref().is_some_and(|item| item.unique_id == id))
        {
            if let Some(item) = slot {
                item.count = item.count.saturating_sub(count);
                if item.count == 0 {
                    *slot = None
                }
            }
        }
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    #[default]
    None,
    Talk,
    Buy,
    BuySell,
    Sell,
    Repair,
    SpecialRepair,
    Storage,
    Refine,
    CheckRefine,
}

#[derive(Debug)]
pub struct Offer {
    pub item: UserItemData,
    pub price: u32,
}
#[derive(Default)]
pub struct Merchant {
    pub id: Option<u32>,
    pub service: Service,
    pub page: Vec<String>,
    pub choices: Vec<(String, String)>,
    pub goods: Vec<Offer>,
    pub panel: u8,
    pub refine_rate: u32,
    pub refining: bool,
}

fn translation(text: &str) -> &str {
    match text.trim().to_ascii_lowercase().as_str() {
        "purchase" | "buy" | "buy items" | "buy goods" | "purchase items" | "shop" => "购买",
        "sell" | "sell items" | "sell goods" => "出售",
        "repair" | "repair items" => "修理",
        "special repair" | "srepair" => "特殊修理",
        "upgrade" | "refine" => "升级武器",
        "check" | "check weapon" => "检查武器",
        "return" | "back" | "previous" | "main" | "back to main" => "返回",
        "next" | "next page" => "下一页",
        "storage" | "store" | "access storage" | "warehouse" => "仓库",
        "close" | "exit" | "cancel" | "leave" => "离开",
        "yes" | "ok" | "accept" => "确定",
        "no" | "decline" => "取消",
        "buy back" | "buyback" => "回购",
        "quest" | "quests" => "任务",
        "what can i do for you?" | "how can i help you?" | "what do you need?" => "需要点什么？",
        _ => text.trim(),
    }
}

impl Merchant {
    pub fn upgrade_cost(&self, required: u8) -> Option<u32> {
        self.refine_rate
            .checked_mul(10)?
            .checked_mul(u32::from(required))
    }
    fn dialogue(&mut self, lines: Vec<String>) {
        self.goods.clear();
        self.service = if lines.is_empty() {
            Service::None
        } else {
            Service::Talk
        };
        self.choices.clear();
        self.page.clear();
        for line in lines {
            let (body, choices) = crystal_game_model::locale::dialogue_line(&line);
            for (caption, key) in choices {
                let normalized = key.to_ascii_uppercase();
                if !classic::blocked_command(&key)
                    && !matches!(normalized.as_str(), "@EXIT" | "@CLOSE")
                {
                    let caption = crystal_game_model::locale::choice_caption(
                        translation(&caption),
                        &normalized,
                    );
                    self.choices.push((caption.to_string(), key));
                }
            }
            let text = translation(&body);
            if !text.trim_matches([' ', '.', ',']).is_empty() {
                self.page.push(text.to_owned())
            }
        }
    }
}

pub(super) fn list_len(reader: &mut &[u8], limit: usize) -> io::Result<usize> {
    let n = read_i32_le(reader)?;
    if n < 0 || n as usize > limit || n as usize > reader.len() {
        Err(io::Error::new(io::ErrorKind::InvalidData, "列表长度异常"))
    } else {
        Ok(n as usize)
    }
}

pub(super) fn read_slots(reader: &mut &[u8]) -> io::Result<Slots> {
    (0..list_len(reader, 2048)?)
        .map(|_| {
            read_bool(reader)?
                .then(|| UserItemData::decode(reader))
                .transpose()
        })
        .collect()
}

impl Play {
    pub(super) fn apply_items(&mut self, id: Id, b: &[u8]) -> io::Result<bool> {
        match id {
            Id::NewItemInfo => {
                let info = ItemInfoData::decode_from_bytes(b)?;
                self.bag.info.insert(info.index, info);
            }
            Id::UserSlotsRefresh => {
                let m = SUserSlotsRefresh::decode(b)?;
                // 交易发起方收到背包刷新，对方收到 STradeItem。仅在唯一编号离开背包后确认放入。
                if self.social.trade.is_some() {
                    let contains = |id| m.inventory.iter().flatten().any(|it| it.unique_id == id);
                    if let Some((from, to)) = self.social.offer_pending.take() {
                        if let (Some(Some(item)), Some(slot)) = (
                            self.bag.inventory.get(from),
                            self.social.offered.get_mut(to),
                        ) {
                            if !contains(item.unique_id) {
                                *slot = Some(item.clone());
                            }
                        }
                    }
                    for slot in &mut self.social.offered {
                        if slot.as_ref().is_some_and(|item| contains(item.unique_id)) {
                            *slot = None;
                        }
                    }
                }
                for material in &mut self.bag.materials {
                    if material.as_ref().is_some_and(|item| {
                        m.inventory
                            .iter()
                            .flatten()
                            .any(|i| i.unique_id == item.unique_id)
                    }) {
                        *material = None;
                    }
                }
                self.bag.inventory = m.inventory;
                self.bag.equipment = m.equipment;
            }
            Id::UserStorage => {
                let mut r = b;
                self.bag.storage = if read_bool(&mut r)? {
                    read_slots(&mut r)?
                } else {
                    vec![]
                };
            }
            Id::GainedItem | Id::RefreshItem | Id::ItemUpgraded => {
                let item = UserItemData::decode_from_bytes(b)?;
                let uid = item.unique_id;
                if id == Id::GainedItem {
                    self.message(format!(
                        "获得 {} × {}",
                        self.bag.name(item.item_index),
                        item.count
                    ));
                }
                if let Some(slot) = self
                    .bag
                    .inventory
                    .iter_mut()
                    .chain(&mut self.bag.equipment)
                    .find(|slot| slot.as_ref().is_some_and(|old| old.unique_id == uid))
                {
                    *slot = Some(item);
                } else if id == Id::GainedItem {
                    if let Some(slot) = self.bag.inventory.iter_mut().find(|s| s.is_none()) {
                        *slot = Some(item);
                    }
                }
            }
            Id::DeleteItem => {
                let m = SDeleteItem::decode(b)?;
                self.bag.adjust(m.unique_id, m.count);
            }
            Id::StoreItem => {
                let m = SStoreItem::decode(b)?;
                if m.success {
                    if let (Some(src), Some(dst)) = (
                        self.bag.inventory.get_mut(m.from as usize),
                        self.bag.storage.get_mut(m.to as usize),
                    ) {
                        *dst = src.take();
                    }
                } else {
                    self.message("物品无法存入仓库")
                }
            }
            Id::TakeBackItem => {
                let m = STakeBackItem::decode(b)?;
                if m.success {
                    if let (Some(src), Some(dst)) = (
                        self.bag.storage.get_mut(m.from as usize),
                        self.bag.inventory.get_mut(m.to as usize),
                    ) {
                        *dst = src.take();
                    }
                } else {
                    self.message("物品无法取出")
                }
            }
            Id::UseItem => {
                if !SUseItem::decode(b)?.success {
                    self.message("当前无法使用该物品")
                }
            }
            Id::EquipItem => {
                if !SEquipItem::decode(b)?.success {
                    self.message("不符合装备条件")
                }
            }
            Id::RemoveItem => {
                if !SRemoveItem::decode(b)?.success {
                    self.message("无法卸下装备")
                }
            }
            Id::MoveItem => {
                let m = SMoveItem::decode(b)?;
                if m.success {
                    self.bag.moved(m);
                } else {
                    self.message("无法移动物品")
                }
            }
            Id::SplitItem1 => {
                let m = SSplitItem1::decode(b)?;
                if m.success {
                    self.bag.split_from(m);
                } else {
                    self.message("无法拆分物品，请检查数量和空位")
                }
            }
            Id::SplitItem => {
                self.bag.split_into(SSplitItem::decode(b)?);
            }
            Id::MergeItem => {
                let m = SMergeItem::decode(b)?;
                if m.success {
                    self.bag.merged(m);
                } else {
                    self.message("无法合并这些物品")
                }
            }
            Id::DropItem => {
                if !SDropItem::decode(b)?.success {
                    self.message("无法丢弃该物品")
                }
            }
            Id::SellItem => {
                if !SSellItem::decode(b)?.success {
                    self.message("无法出售该物品")
                }
            }
            Id::DuraChanged => {
                let m = SDuraChanged::decode(b)?;
                if let Some(item) = self
                    .bag
                    .equipment
                    .iter_mut()
                    .chain(&mut self.bag.inventory)
                    .flatten()
                    .find(|i| i.unique_id == m.unique_id)
                {
                    item.current_dura = m.current_dura;
                }
            }
            Id::ItemRepaired => {
                let m = SItemRepaired::decode(b)?;
                if let Some(item) = self
                    .bag
                    .inventory
                    .iter_mut()
                    .chain(&mut self.bag.equipment)
                    .flatten()
                    .find(|i| i.unique_id == m.unique_id)
                {
                    item.max_dura = m.max_dura;
                    item.current_dura = m.current_dura;
                }
            }
            Id::NpcResponse => self.merchant.dialogue(SNpcResponse::decode(b)?.page),
            Id::NpcSell => {
                self.merchant.service = if self.merchant.service == Service::Buy {
                    Service::BuySell
                } else {
                    Service::Sell
                }
            }
            Id::NpcRepair => self.merchant.service = Service::Repair,
            Id::NpcsRepair => self.merchant.service = Service::SpecialRepair,
            Id::NpcRefine => {
                let packet = SNpcRefine::decode(b)?;
                if !packet.rate.is_finite() || packet.rate < 0. || packet.rate.fract() != 0. {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "升级费率无效"));
                }
                self.merchant.refine_rate = packet.rate as u32;
                self.merchant.refining = packet.refining;
                self.merchant.service = Service::Refine;
            }
            Id::NpcCheckRefine => {
                SNpcCheckRefine::decode(b)?;
                self.merchant.service = Service::CheckRefine;
            }
            Id::NpcCollectRefine => {
                if SNpcCollectRefine::decode(b)?.success {
                    self.merchant.refining = false;
                }
            }
            Id::DepositRefineItem => {
                let result = SDepositRefineItem::decode(b)?;
                if result.success {
                    if let (Some(from), Some(to)) = (
                        self.bag.inventory.get_mut(result.from as usize),
                        self.bag.materials.get_mut(result.to as usize),
                    ) {
                        if to.is_none() {
                            *to = from.take();
                        }
                    }
                }
            }
            Id::RetrieveRefineItem => {
                let result = SRetrieveRefineItem::decode(b)?;
                if result.success {
                    if let (Some(from), Some(to)) = (
                        self.bag.materials.get_mut(result.from as usize),
                        self.bag.inventory.get_mut(result.to as usize),
                    ) {
                        if to.is_none() {
                            *to = from.take();
                        }
                    }
                }
            }
            Id::RefineItem => {
                let result = SRefineItem::decode(b)?;
                self.bag.adjust(result.unique_id, 1);
                if self.merchant.service == Service::Refine {
                    self.bag.materials.fill(None);
                    self.merchant.refining = true;
                }
            }
            Id::NPCStorage => self.merchant.service = Service::Storage,
            Id::NpcGoods => {
                let goods = SNpcGoods::decode(b)?;
                let mut r = goods.goods_bytes.as_slice();
                let items = (0..list_len(&mut r, 4096)?)
                    .map(|_| UserItemData::decode(&mut r))
                    .collect::<io::Result<Vec<_>>>()?;
                let rate = read_f32_le(&mut r)?;
                if !rate.is_finite() || rate < 0.0 {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "商品费率无效"));
                }
                let mut control = [0; 2];
                r.read_exact(&mut control)?;
                self.merchant.panel = control[0];
                self.merchant.goods = items
                    .into_iter()
                    .filter_map(|item| {
                        let info = self.bag.info.get(&item.item_index)?;
                        let price = crystal_game_model::price::Price {
                            base: info.price,
                            durability: info.durability,
                            maximum: item.max_dura,
                            current: item.current_dura,
                            additions: item.added_stats.entries.len(),
                        }
                        .buy(item.count, rate)?;
                        Some(Offer { item, price })
                    })
                    .collect();
                self.merchant.service = Service::Buy;
            }
            _ => return Ok(false),
        }
        self.bag.revision = self.bag.revision.wrapping_add(1);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixed_npc_lines_preserve_destinations_and_hide_extensions() {
        let mut m = Merchant::default();
        m.dialogue(vec![
            "<Purchase/@Buy> <Sell/@Sell> <Hero/@SummonHero>".into(),
            "<Close/@exit>".into(),
        ]);
        assert_eq!(
            m.choices,
            vec![
                ("购买".into(), "@Buy".into()),
                ("出售".into(), "@Sell".into())
            ]
        );
        assert!(m.page.is_empty());
    }
    #[test]
    fn impossible_storage_lengths_rejected_before_allocation() {
        let mut p = Play::default();
        assert!(p
            .apply(Id::UserStorage, &[1, 255, 255, 255, 127], 0)
            .is_err());
        p.apply(Id::UserStorage, &[1, 2, 0, 0, 0, 0, 0], 0).unwrap();
        assert_eq!(p.bag.storage.len(), 2);
    }
}
