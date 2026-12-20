//! 依据服务端发来的职业成长表和物品实例计算人物面板。
//! 只有影响属性的包触发更新。移动、聊天以及 Bevy 每帧绘制直接读取结果。
use super::*;
use crystal_game_model::{
    inventory::item_weight,
    stats::{
        base::{self, BaseStatConfig, StatFormula},
        Stat, Stats,
    },
};
use crystal_shared_proto::stats::SBaseStatsInfo;

#[derive(Default)]
pub struct Attributes {
    rules: Vec<BaseStatConfig>,
    caps: Stats,
    pub total: Stats,
    pub bag: i32,
    pub hand: i32,
    pub wear: i32,
}

impl Attributes {
    pub fn loaded(&self) -> bool {
        !self.rules.is_empty()
    }

    pub fn overloaded(&self) -> bool {
        self.loaded() && self.bag > self.total.get(Stat::BagWeight)
    }

    pub(super) fn read(bytes: &[u8], class: Option<u8>) -> io::Result<Self> {
        let data = SBaseStatsInfo::read_rules(bytes)?;
        if Some(data.job) != class || data.rules.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "基础属性与当前角色不匹配",
            ));
        }
        let rules = data
            .rules
            .into_iter()
            .map(|r| BaseStatConfig {
                stat: Stat::from_u8(r.stat),
                formula: match r.formula {
                    0 => StatFormula::Health,
                    1 => StatFormula::Mana,
                    2 => StatFormula::Weight,
                    _ => StatFormula::Stat,
                },
                base: r.base,
                gain: r.gain,
                gain_rate: r.gain_rate,
                max: r.max,
            })
            .filter(|r| r.stat != Stat::Unknown)
            .collect();
        Ok(Self {
            rules,
            caps: Stats::from_entries(&data.caps.entries),
            ..Self::default()
        })
    }
}

impl Play {
    pub(super) fn refresh_attributes(&mut self, id: Id) {
        use Id::*;
        if !matches!(
            id,
            BaseStatsInfo
                | LevelChanged
                | AddBuff
                | RemoveBuff
                | Death
                | MagicLeveled
                | NewMagic
                | RemoveMagic
                | UserSlotsRefresh
                | GainedItem
                | DeleteItem
                | RefreshItem
                | ItemUpgraded
                | ItemRepaired
                | DuraChanged
                | StoreItem
                | TakeBackItem
                | MergeItem
                | SplitItem
                | SplitItem1
                | DepositRefineItem
                | RetrieveRefineItem
                | NewItemInfo
        ) {
            return;
        }
        let Some(user) = &self.user else { return };
        if id == NewItemInfo && self.bag.inventory.is_empty() && self.bag.equipment.is_empty() {
            return;
        }
        let attr = &mut self.attributes;
        let mut total = base::for_level(&attr.rules, user.class, user.level);
        attr.bag = self
            .bag
            .inventory
            .iter()
            .flatten()
            .filter_map(|item| {
                let info = self.bag.info.get(&item.item_index)?;
                Some(item_weight(info.item_type, info.weight, item.count))
            })
            .fold(0, i32::saturating_add);
        attr.hand = 0;
        attr.wear = 0;
        for item in self.bag.equipment.iter().flatten() {
            let Some(info) = self.bag.info.get(&item.item_index) else {
                continue;
            };
            let weight = item_weight(info.item_type, info.weight, item.count);
            if matches!(info.item_type, 1 | 12) {
                attr.hand = attr.hand.saturating_add(weight);
            } else {
                attr.wear = attr.wear.saturating_add(weight);
            }
            if info.durability == 0 || item.current_dura > 0 {
                total.add(&Stats::item(&info.stats.entries, &item.added_stats.entries));
            }
        }
        for buff in self.buffs.values() {
            total.add(&buff.stats);
        }
        total.add(&Stats::passives(
            self.magics.iter().map(|m| (m.spell, m.level)),
        ));
        total.finish(&attr.caps);
        attr.total = total;
    }
}
