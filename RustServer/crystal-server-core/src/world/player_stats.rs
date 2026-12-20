use crate::stats::Stats;
use super::{configs::base_stats, Job};

#[derive(Clone, Debug, Default)]
pub struct PlayerStats {
    pub base: Stats,
    pub equip: Stats,
    pub buffs: Stats,
    pub passives: Stats,
    pub env: Stats,
    pub total: Stats,
    pub dirty_mask: u64,
}

#[derive(Copy, Clone, Debug)]
pub enum AttributeGroup {
    BasePrimary,
    Offense,
    Defense,
    Resist,
    Move,
    Misc,
}

impl AttributeGroup {
    pub fn mask(self) -> u64 {
        match self {
            AttributeGroup::BasePrimary => 1 << 0,
            AttributeGroup::Offense => 1 << 1,
            AttributeGroup::Defense => 1 << 2,
            AttributeGroup::Resist => 1 << 3,
            AttributeGroup::Move => 1 << 4,
            AttributeGroup::Misc => 1 << 5,
        }
    }
}

#[derive(Copy, Clone, Debug)]
pub enum RecalcReason {
    LevelUp,
    EquipChanged,
    BuffChanged,
    PassiveChanged,
    EnvChanged,
    Login,
}

impl RecalcReason {
    pub fn groups(self) -> u64 {
        match self {
            RecalcReason::LevelUp => {
                AttributeGroup::BasePrimary.mask()
                    | AttributeGroup::Offense.mask()
                    | AttributeGroup::Defense.mask()
                    | AttributeGroup::Resist.mask()
                    | AttributeGroup::Move.mask()
                    | AttributeGroup::Misc.mask()
            }
            RecalcReason::EquipChanged => {
                AttributeGroup::Offense.mask()
                    | AttributeGroup::Defense.mask()
                    | AttributeGroup::Resist.mask()
                    | AttributeGroup::Move.mask()
            }
            RecalcReason::BuffChanged => {
                AttributeGroup::Offense.mask()
                    | AttributeGroup::Defense.mask()
                    | AttributeGroup::Resist.mask()
                    | AttributeGroup::Move.mask()
                    | AttributeGroup::Misc.mask()
            }
            RecalcReason::PassiveChanged => {
                AttributeGroup::Offense.mask()
                    | AttributeGroup::Defense.mask()
                    | AttributeGroup::Resist.mask()
                    | AttributeGroup::Misc.mask()
            }
            RecalcReason::EnvChanged => {
                AttributeGroup::Offense.mask()
                    | AttributeGroup::Defense.mask()
                    | AttributeGroup::Resist.mask()
                    | AttributeGroup::Move.mask()
                    | AttributeGroup::Misc.mask()
            }
            RecalcReason::Login => {
                AttributeGroup::BasePrimary.mask()
                    | AttributeGroup::Offense.mask()
                    | AttributeGroup::Defense.mask()
                    | AttributeGroup::Resist.mask()
                    | AttributeGroup::Move.mask()
                    | AttributeGroup::Misc.mask()
            }
        }
    }
}

impl PlayerStats {
    pub fn mark_dirty(&mut self, reason: RecalcReason) {
        self.dirty_mask |= reason.groups();
    }

    pub fn clear_dirty(&mut self) {
        self.dirty_mask = 0;
    }

    pub fn set_base_from_level(&mut self, job: Job, level: u16) {
        self.base = base_stats::calc_base_stats_for_level(job, level);
        self.dirty_mask |= AttributeGroup::BasePrimary.mask();
    }

    /// Replace the aggregated equipment stats layer with the provided values.
    /// Callers are expected to build `equip_stats` by summing all equipped
    /// items in a way that mirrors C# RefreshEquipmentStats, including base
    /// item stats, added stats, awakening bonuses, sockets, and set bonuses.
    pub fn set_equip_stats(&mut self, equip_stats: &Stats) {
        self.equip = equip_stats.clone();
        self.mark_dirty(RecalcReason::EquipChanged);
    }

    /// Replace the aggregated buff stats layer with the provided values.
    /// Callers are expected to build `buff_stats` by summing all active buffs
    /// in a way that mirrors C# RefreshBuffs (Buff.Stats plus any special
    /// handling for transform, fast run, etc.).
    pub fn set_buff_stats(&mut self, buff_stats: &Stats) {
        self.buffs = buff_stats.clone();
        self.mark_dirty(RecalcReason::BuffChanged);
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty_mask != 0
    }

    pub fn recalc_if_dirty(&mut self) {
        if self.dirty_mask != 0 {
            self.recalc_all();
            self.dirty_mask = 0;
        }
    }

    pub fn recalc_if_dirty_for_job(&mut self, job: Job) {
        if self.dirty_mask != 0 {
            self.recalc_all_for_job(job);
            self.dirty_mask = 0;
        }
    }

    fn recalc_all(&mut self) {
        self.total.clear();
        self.total.add(&self.base);
        self.total.add(&self.equip);
        self.total.add(&self.buffs);
        self.total.add(&self.passives);
        self.total.add(&self.env);
    }

    fn recalc_all_for_job(&mut self, job: Job) {
        self.recalc_all();
        self.total.finish(&base_stats::base_caps_for_job(job));
    }
}
