//! 人物基础值、装备、被动技能和最终上限。双端统一计算，无引擎和网络依赖。
pub mod base;
use std::collections::BTreeMap;

#[repr(u8)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stat {
    MinAC = 0,
    MaxAC = 1,
    MinMAC = 2,
    MaxMAC = 3,
    MinDC = 4,
    MaxDC = 5,
    MinMC = 6,
    MaxMC = 7,
    MinSC = 8,
    MaxSC = 9,

    Accuracy = 10,
    Agility = 11,
    HP = 12,
    MP = 13,
    AttackSpeed = 14,
    Luck = 15,
    BagWeight = 16,
    HandWeight = 17,
    WearWeight = 18,
    Reflect = 19,
    Strong = 20,
    Holy = 21,
    Freezing = 22,
    PoisonAttack = 23,

    MagicResist = 30,
    PoisonResist = 31,
    HealthRecovery = 32,
    SpellRecovery = 33,
    PoisonRecovery = 34,
    CriticalRate = 35,
    CriticalDamage = 36,

    // Elemental resistances
    FireResist = 50,
    IceResist = 51,
    LightningResist = 52,
    WindResist = 53,
    EarthResist = 54,
    HolyResist = 55,
    DarkResist = 56,

    MaxACRatePercent = 40,
    MaxMACRatePercent = 41,
    MaxDCRatePercent = 42,
    MaxMCRatePercent = 43,
    MaxSCRatePercent = 44,
    AttackSpeedRatePercent = 45,
    HPRatePercent = 46,
    MPRatePercent = 47,
    HPDrainRatePercent = 48,

    ExpRatePercent = 100,
    ItemDropRatePercent = 101,
    GoldDropRatePercent = 102,
    MineRatePercent = 103,
    GemRatePercent = 104,
    FishRatePercent = 105,
    CraftRatePercent = 106,
    SkillGainMultiplier = 107,
    AttackBonus = 108,

    LoverExpRatePercent = 120,
    MentorDamageRatePercent = 121,
    MentorExpRatePercent = 123,
    DamageReductionPercent = 124,
    EnergyShieldPercent = 125,
    EnergyShieldHPGain = 126,
    ManaPenaltyPercent = 127,
    TeleportManaPenaltyPercent = 128,
    Hero = 129,

    Unknown = 255,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub values: BTreeMap<Stat, i32>,
}

impl Stats {
    pub fn get(&self, stat: Stat) -> i32 {
        *self.values.get(&stat).unwrap_or(&0)
    }

    pub fn set(&mut self, stat: Stat, value: i32) {
        if value == 0 {
            self.values.remove(&stat);
        } else {
            self.values.insert(stat, value);
        }
    }

    pub fn add(&mut self, other: &Stats) {
        for (stat, value) in &other.values {
            let current = self.get(*stat);
            self.set(*stat, current.saturating_add(*value));
        }
    }

    pub fn clear(&mut self) {
        self.values.clear();
    }
}

impl Stat {
    pub fn from_u8(id: u8) -> Stat {
        match id {
            0 => Stat::MinAC,
            1 => Stat::MaxAC,
            2 => Stat::MinMAC,
            3 => Stat::MaxMAC,
            4 => Stat::MinDC,
            5 => Stat::MaxDC,
            6 => Stat::MinMC,
            7 => Stat::MaxMC,
            8 => Stat::MinSC,
            9 => Stat::MaxSC,
            10 => Stat::Accuracy,
            11 => Stat::Agility,
            12 => Stat::HP,
            13 => Stat::MP,
            14 => Stat::AttackSpeed,
            15 => Stat::Luck,
            16 => Stat::BagWeight,
            17 => Stat::HandWeight,
            18 => Stat::WearWeight,
            19 => Stat::Reflect,
            20 => Stat::Strong,
            21 => Stat::Holy,
            22 => Stat::Freezing,
            23 => Stat::PoisonAttack,
            30 => Stat::MagicResist,
            31 => Stat::PoisonResist,
            32 => Stat::HealthRecovery,
            33 => Stat::SpellRecovery,
            34 => Stat::PoisonRecovery,
            35 => Stat::CriticalRate,
            36 => Stat::CriticalDamage,
            40 => Stat::MaxACRatePercent,
            41 => Stat::MaxMACRatePercent,
            42 => Stat::MaxDCRatePercent,
            43 => Stat::MaxMCRatePercent,
            44 => Stat::MaxSCRatePercent,
            45 => Stat::AttackSpeedRatePercent,
            46 => Stat::HPRatePercent,
            47 => Stat::MPRatePercent,
            48 => Stat::HPDrainRatePercent,
            100 => Stat::ExpRatePercent,
            101 => Stat::ItemDropRatePercent,
            102 => Stat::GoldDropRatePercent,
            103 => Stat::MineRatePercent,
            104 => Stat::GemRatePercent,
            105 => Stat::FishRatePercent,
            106 => Stat::CraftRatePercent,
            107 => Stat::SkillGainMultiplier,
            108 => Stat::AttackBonus,
            120 => Stat::LoverExpRatePercent,
            121 => Stat::MentorDamageRatePercent,
            123 => Stat::MentorExpRatePercent,
            124 => Stat::DamageReductionPercent,
            125 => Stat::EnergyShieldPercent,
            126 => Stat::EnergyShieldHPGain,
            127 => Stat::ManaPenaltyPercent,
            128 => Stat::TeleportManaPenaltyPercent,
            129 => Stat::Hero,
            _ => Stat::Unknown,
        }
    }
}

impl Stats {
    pub fn from_entries(entries: &[(u8, i32)]) -> Self {
        let mut stats = Self::default();
        for &(key, n) in entries {
            if n != 0 {
                stats.set(Stat::from_u8(key), n);
            }
        }
        stats
    }

    /// 物品原始值与持久化的附加值分开叠加。经典版不启用觉醒与镶嵌。
    pub fn item(base: &[(u8, i32)], added: &[(u8, i32)]) -> Self {
        let mut stats = Self::from_entries(base);
        stats.add(&Self::from_entries(added));
        stats
    }

    fn increase(&mut self, stat: Stat, value: i32) {
        self.set(stat, self.get(stat).saturating_add(value));
    }

    /// 基本剑术、攻杀剑术、精神力战法。技能编号对应 Shared/Enums.cs。
    pub fn passives(spells: impl IntoIterator<Item = (u8, u8)>) -> Self {
        let mut result = Self::default();
        for (spell, level) in spells {
            let tier = level.min(3) as usize;
            match spell {
                1 => result.increase(Stat::Accuracy, i32::from(level) * 3),
                2 => {
                    result.increase(Stat::Accuracy, i32::from(level));
                    result.increase(Stat::MaxDC, [5, 6, 7, 8][tier]);
                }
                62 => result.increase(Stat::Accuracy, [0, 3, 5, 8][tier]),
                _ => {}
            }
        }
        result
    }

    /// 各来源相加后执行一次。与 C# 一样先乘百分比、向零取整，再应用职业上限。
    pub fn finish(&mut self, caps: &Self) {
        use Stat::*;
        for (key, rate) in [
            (HP, HPRatePercent),
            (MP, MPRatePercent),
            (MaxAC, MaxACRatePercent),
            (MaxMAC, MaxMACRatePercent),
            (MaxDC, MaxDCRatePercent),
            (MaxMC, MaxMCRatePercent),
            (MaxSC, MaxSCRatePercent),
            (AttackSpeed, AttackSpeedRatePercent),
        ] {
            let value = i64::from(self.get(key));
            let rate = i64::from(self.get(rate));
            if value != 0 && rate != 0 {
                let total = value + (value * rate) / 100;
                self.set(key, total.clamp(i32::MIN as i64, i32::MAX as i64) as i32);
            }
        }
        for (&stat, &cap) in &caps.values {
            if self.get(stat) > cap {
                self.set(stat, cap);
            }
        }
        for key in [HP, MP, MinAC, MaxAC, MinMAC, MaxMAC, MaxDC, MaxMC, MaxSC] {
            self.set(key, self.get(key).max(0));
        }
        for (min, max) in [(MinDC, MaxDC), (MinMC, MaxMC), (MinSC, MaxSC)] {
            self.set(min, self.get(min).clamp(0, self.get(max)));
        }
    }
}

#[test]
fn percentage_limits_passives_and_large_modifiers_are_deterministic() {
    use Stat::*;
    let mut stats = Stats::passives([(1, 3), (2, 2), (62, 3), (255, 255)]);
    assert_eq!((stats.get(Accuracy), stats.get(MaxDC)), (19, 7));
    stats.add(&Stats::item(
        &[(HP as u8, 51), (MaxDC as u8, 9)],
        &[(MinDC as u8, 50), (MaxDC as u8, 1)],
    ));
    stats.set(HPRatePercent, -10);
    stats.set(MaxDCRatePercent, 30);
    stats.set(MP, i32::MAX);
    stats.set(MPRatePercent, i32::MAX);
    let mut caps = Stats::default();
    caps.set(MaxDC, 20);
    stats.finish(&caps);
    assert_eq!((stats.get(HP), stats.get(MP)), (46, i32::MAX));
    assert_eq!((stats.get(MinDC), stats.get(MaxDC)), (20, 20));
}
