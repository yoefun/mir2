//! Jev 服的数值与重装版有差异。在加载时覆盖原型，实例的附加属性及物品编号不变。
//! 采用的版本、装备资料及同形武器对应关系见 docs/经典版验收.md。
use crate::stats::Stat::{self, *};
use crystal_shared_proto::item_types::ItemInfoData;

pub(super) fn apply(item: &mut ItemInfoData) {
    if !matches!(item.item_type, 1 | 2 | 4..=7) {
        return;
    }
    // Jev 的男女布衣把防御下限也写成了 2，足以永久挡住攻击 1–2 的稻草人。
    // 仅修复这对原型的 2–2，保留定制服的其他区间、魔防、耐久和实例追加值。
    if item.item_type == 2 && matches!(item.name.as_str(), "BaseDress(M)" | "BaseDress(F)") {
        let stats = &mut item.stats.entries;
        if stats.contains(&(MinAC as u8, 2)) && stats.contains(&(MaxAC as u8, 2)) {
            stats.retain(|&(key, _)| key != MinAC as u8);
        }
        return;
    }
    // Shared.RequiredType 中 0 为等级，3/4/5 为攻击、魔法、道术上限。
    let (requirement, amount, weight, durability, stats): (u8, u8, u8, u16, &[(Stat, i32)]) =
        match item.name.as_str() {
            "WoodenSword" => (0, 1, 7, 4, &[(MinDC, 2), (MaxDC, 5)]),
            "Dagger" => (0, 1, 5, 10, &[(MinDC, 4), (MaxDC, 5)]),
            "EbonySword" => (0, 1, 8, 7, &[(MinDC, 4), (MaxDC, 8), (MaxMC, 1)]),
            "BronzeSword" => (0, 5, 9, 6, &[(MinDC, 3), (MaxDC, 7)]),
            "ShortSword" => (0, 10, 9, 8, &[(MinDC, 3), (MaxDC, 11)]),
            "IronSword" => (0, 10, 10, 10, &[(MinDC, 5), (MaxDC, 9)]),
            "BronzeAxe" => (0, 13, 10, 10, &[(MaxDC, 15)]),
            "PickAxe" => (0, 11, 10, 10, &[(MaxDC, 9)]),
            "HookedSword" => (0, 15, 25, 18, &[(MinDC, 4), (MaxDC, 12)]),
            "Trident" => (
                0,
                15,
                12,
                12,
                &[(MinDC, 3), (MaxDC, 11), (MinMC, 1), (MaxMC, 2)],
            ),
            "Scimitar" => (
                0,
                15,
                16,
                14,
                &[(MinDC, 5), (MaxDC, 10), (MaxMC, 1), (MinSC, 1), (MaxSC, 1)],
            ),
            "SteelSword" => (0, 19, 20, 18, &[(MinDC, 6), (MaxDC, 12)]),
            "HookedSpear" => (
                0,
                20,
                13,
                12,
                &[(MinDC, 4), (MaxDC, 10), (MinMC, 1), (MaxMC, 3)],
            ),
            "PrinceDagger" => (0, 20, 8, 11, &[(MinDC, 8), (MaxDC, 10), (Accuracy, 2)]),
            "KrissSword" => (
                0,
                20,
                20,
                17,
                &[
                    (MinDC, 6),
                    (MaxDC, 11),
                    (MinSC, 1),
                    (MaxSC, 2),
                    (Accuracy, 1),
                ],
            ),
            "MartialSword" => (0, 20, 27, 19, &[(MinDC, 5), (MaxDC, 15)]),
            "PowerAxe" => (0, 22, 40, 25, &[(MaxDC, 20)]),
            "PurifierSword" => (0, 25, 20, 20, &[(MinDC, 10), (MaxDC, 13)]),
            "GreatAxe" => (0, 26, 60, 28, &[(MaxDC, 25)]),
            "MageStaff" => (
                0,
                26,
                10,
                15,
                &[(MinDC, 5), (MaxDC, 10), (MinMC, 2), (MaxMC, 5)],
            ),
            "SerpentSword" => (
                0,
                26,
                26,
                24,
                &[
                    (MinDC, 7),
                    (MaxDC, 14),
                    (MinSC, 1),
                    (MaxSC, 3),
                    (Accuracy, 1),
                ],
            ),
            "DragonSword" => (0, 28, 58, 30, &[(MinDC, 7), (MaxDC, 22)]),
            "JudgementMace" => (0, 30, 80, 32, &[(MaxDC, 30)]),
            "BloodStealerSword" => (
                4,
                27,
                12,
                20,
                &[
                    (MinDC, 3),
                    (MaxDC, 14),
                    (MinMC, 3),
                    (MaxMC, 5),
                    (Accuracy, 5),
                ],
            ),
            "SoulSpringWand" => (
                5,
                25,
                15,
                25,
                &[(MinDC, 8), (MaxDC, 16), (MinSC, 3), (MaxSC, 5)],
            ),
            "DragonSlayer" => (0, 34, 99, 33, &[(MinDC, 5), (MaxDC, 35)]),
            "SoulSabre" => (
                0,
                35,
                40,
                22,
                &[
                    (MinDC, 8),
                    (MaxDC, 20),
                    (MinSC, 3),
                    (MaxSC, 6),
                    (Accuracy, 1),
                ],
            ),
            "WarMageStaff" => (
                0,
                35,
                20,
                18,
                &[(MinDC, 6), (MaxDC, 12), (MinMC, 2), (MaxMC, 6)],
            ),
            "DragonStaff" => (
                0,
                35,
                26,
                10,
                &[(MinDC, 6), (MaxDC, 13), (MinMC, 2), (MaxMC, 8)],
            ),
            "WarSpiritBlade" => (3, 46, 85, 35, &[(MinDC, 12), (MaxDC, 26)]),
            "MagicScythe" => (
                4,
                28,
                25,
                28,
                &[(MinDC, 10), (MaxDC, 18), (MinMC, 3), (MaxMC, 6)],
            ),
            "StoneBambooFan" => (
                0,
                35,
                45,
                30,
                &[(MinDC, 5), (MaxDC, 13), (MinSC, 4), (MaxSC, 10)],
            ),
            "IronArmour(M)" | "IronArmour(F)" => (
                3,
                46,
                40,
                30,
                &[(MinAC, 5), (MaxAC, 9), (MinMAC, 3), (MaxMAC, 5)],
            ),
            "WizardRobe(M)" | "WitchRobe(F)" => (
                4,
                28,
                19,
                25,
                &[
                    (MinAC, 4),
                    (MaxAC, 7),
                    (MinMAC, 3),
                    (MaxMAC, 4),
                    (MinMC, 1),
                    (MaxMC, 4),
                ],
            ),
            "PearlArmour(M)" | "PearlArmour(F)" => (
                5,
                27,
                26,
                28,
                &[
                    (MinAC, 4),
                    (MaxAC, 7),
                    (MinMAC, 3),
                    (MaxMAC, 4),
                    (MinSC, 1),
                    (MaxSC, 4),
                ],
            ),
            "SteelArmour(M)" | "SteelArmour(F)" => (
                0,
                40,
                62,
                35,
                &[
                    (MinAC, 5),
                    (MaxAC, 12),
                    (MinMAC, 4),
                    (MaxMAC, 7),
                    (MinDC, 1),
                    (MaxDC, 2),
                ],
            ),
            "DragonRobe(M)" | "DragonRobe(F)" => (
                0,
                40,
                21,
                26,
                &[
                    (MinAC, 4),
                    (MaxAC, 9),
                    (MinMAC, 4),
                    (MaxMAC, 6),
                    (MinMC, 2),
                    (MaxMC, 5),
                ],
            ),
            "TitanArmour(M)" | "TitanArmour(F)" => (
                0,
                40,
                37,
                30,
                &[
                    (MinAC, 4),
                    (MaxAC, 9),
                    (MinMAC, 4),
                    (MaxMAC, 6),
                    (MinSC, 2),
                    (MaxSC, 5),
                ],
            ),
            "GreatHelmet" => (
                3,
                40,
                20,
                7,
                &[(MinAC, 4), (MaxAC, 5), (MinMAC, 2), (MaxMAC, 3), (MaxDC, 1)],
            ),
            "HeroNecklace" => (3, 40, 2, 7, &[(MinDC, 3), (MaxDC, 6)]),
            "8TrigramWheel" => (3, 40, 2, 7, &[(MaxAC, 1), (MinDC, 2), (MaxDC, 3)]),
            "BoundlessRing" => (3, 40, 2, 7, &[(MaxMAC, 1), (MaxDC, 7)]),
            "WisdomCoronet" => (
                4,
                28,
                2,
                7,
                &[(MinAC, 4), (MaxAC, 4), (MinMAC, 1), (MaxMAC, 2), (MaxMC, 1)],
            ),
            "AdamantineNecklace" => (4, 28, 1, 7, &[(MinMC, 1), (MaxMC, 8), (Accuracy, 2)]),
            "HangMaWheel" => (4, 28, 1, 7, &[(MaxAC, 1), (MaxMC, 4)]),
            "ThunderRing" => (4, 28, 1, 7, &[(MaxMAC, 1), (MinMC, 1), (MaxMC, 6)]),
            "TaoCoronet" => (
                5,
                25,
                3,
                7,
                &[(MinAC, 4), (MaxAC, 4), (MinMAC, 1), (MaxMAC, 2), (MaxSC, 1)],
            ),
            "RequiemNecklace" => (5, 25, 1, 7, &[(MinSC, 2), (MaxSC, 7), (Accuracy, 2)]),
            "BokMaWheel" => (
                5,
                25,
                1,
                7,
                &[(MinAC, 1), (MaxAC, 2), (MinSC, 1), (MaxSC, 4)],
            ),
            "TaeGukRing" => (5, 25, 1, 7, &[(MaxMAC, 1), (MinSC, 2), (MaxSC, 7)]),
            _ => return,
        };
    item.required_type = requirement;
    item.required_amount = amount;
    item.weight = weight;
    item.durability = durability * 1000;
    item.stats.entries = stats
        .iter()
        .map(|&(stat, value)| (stat as u8, value))
        .collect();
}
