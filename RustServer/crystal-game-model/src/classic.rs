//! 1.76 “重装上阵”。只限制运行时的玩法，不改 Shared/Enums.cs 对应的存档和协议编号。

pub const CLASS_NAMES: [&str; 3] = ["战士", "法师", "道士"];
pub const MAX_CHARACTERS: usize = 4;
/// Shared/Globals.cs MaxGroup
pub const MAX_GROUP_SIZE: usize = 15;
pub const MAX_CHAT_UTF16: usize = 80;
pub const HARVEST_DELAY_MS: u64 = 350;

/// HumanObject.RefreshAttackSpeed，服务端限频与客户端预测使用同一公式。
pub fn melee_delay_ms(level: u16, attack_speed: i32) -> i64 {
    (1400 - i64::from(attack_speed) * 60 - (i64::from(level) * 14).min(370)).max(550)
}

/// 经典地狱火的伤害和画面共用同一条轨迹。方向独立判障，不穿墙。
pub fn hell_fire(
    from: crate::Position,
    direction: u8,
    level: u8,
    walkable: impl Fn(crate::Position) -> bool,
    mut emit: impl FnMut(crate::Position, u32),
) {
    if direction > 7 {
        return;
    }
    let directions = [direction, (direction + 1) % 8, (direction + 7) % 8];
    for &dir in &directions[..if level >= 3 { 3 } else { 1 }] {
        let mut pos = from;
        for step in 0..4 {
            let Some(next) = pos.step(dir).filter(|&p| walkable(p)) else {
                break;
            };
            pos = next;
            emit(pos, 500 + 100 * step);
        }
    }
}

pub fn playable(class: u8, gender: u8) -> bool {
    (class as usize) < CLASS_NAMES.len() && gender <= 1
}

pub fn valid_account(s: &str) -> bool {
    (3..=15).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_alphanumeric())
}

pub fn valid_password(s: &str) -> bool {
    (5..=15).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_alphanumeric())
}

pub fn valid_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || ('\u{4e00}'..='\u{9fa5}').contains(&c)
}

/// 与 MirEnvir/Envir.NewCharacter 的检查顺序相同，重复名由存储层另行判定。
pub fn check_character(name: &str, gender: u8, class: u8, count: usize) -> Result<(), u8> {
    if !(3..=15).contains(&name.chars().count()) || !name.chars().all(valid_name_char) {
        Err(1)
    } else if gender > 1 {
        Err(2)
    } else if !playable(class, gender) {
        Err(3)
    } else if count >= MAX_CHARACTERS {
        Err(4)
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Skill {
    pub class: u8,
    pub name: &'static str,
    pub levels: [u8; 3],
}

/// 逐项映射而不使用职业编号区间，防止刺客、弓手以及魔龙版技能混入。
pub fn skill(id: u8) -> Option<Skill> {
    let (class, name, levels) = match id {
        1 => (0, "基本剑术", [7, 11, 16]),
        2 => (0, "攻杀剑术", [19, 22, 24]),
        3 => (0, "刺杀剑术", [25, 27, 29]),
        4 => (0, "半月弯刀", [28, 31, 34]),
        5 => (0, "野蛮冲撞", [30, 34, 39]),
        8 => (0, "烈火剑法", [35, 37, 40]),
        31 => (1, "火球术", [7, 11, 16]),
        32 => (1, "抗拒火环", [12, 15, 19]),
        33 => (1, "诱惑之光", [13, 18, 24]),
        34 => (1, "大火球", [19, 23, 25]),
        35 => (1, "地狱火", [16, 21, 26]),
        36 => (1, "雷电术", [17, 20, 23]),
        37 => (1, "瞬息移动", [19, 22, 25]),
        38 => (1, "爆裂火焰", [22, 27, 31]),
        39 => (1, "火墙", [24, 29, 33]),
        40 => (1, "疾光电影", [26, 29, 32]),
        42 => (1, "地狱雷光", [30, 32, 34]),
        43 => (1, "魔法盾", [31, 34, 38]),
        44 => (1, "圣言术", [32, 35, 39]),
        46 => (1, "冰咆哮", [35, 37, 40]),
        61 => (2, "治愈术", [7, 11, 16]),
        62 => (2, "精神力战法", [9, 13, 19]),
        63 => (2, "施毒术", [14, 17, 20]),
        64 => (2, "灵魂火符", [18, 21, 24]),
        65 => (2, "召唤骷髅", [19, 23, 26]),
        67 => (2, "隐身术", [20, 23, 26]),
        68 => (2, "集体隐身术", [21, 25, 29]),
        69 => (2, "幽灵盾", [22, 24, 26]),
        70 => (2, "心灵启示", [26, 30, 35]),
        71 => (2, "神圣战甲术", [25, 27, 29]),
        73 => (2, "困魔咒", [28, 30, 32]),
        75 => (2, "群体治愈术", [33, 35, 38]),
        78 => (2, "召唤神兽", [35, 37, 40]),
        _ => return None,
    };
    Some(Skill {
        class,
        name,
        levels,
    })
}

pub fn owns_skill(class: u8, spell: u8) -> bool {
    skill(spell).is_some_and(|s| s.class == class)
}

pub(crate) mod catalog;
pub mod rooms;
pub use catalog::{item_available, map_available, map_title};

pub fn blocked_command(raw: &str) -> bool {
    let Some(command) = raw.split_whitespace().next() else {
        return false;
    };
    if !command.starts_with(['@', '/']) {
        return false;
    }
    let command = command[1..]
        .split('/')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    matches!(
        command.as_str(),
        "SUMMONHERO"
            | "CREATEHERO"
            | "MANAGEHERO"
            | "HERO"
            | "RIDE"
            | "ADDSTORAGE"
            | "ALLOWOBSERVE"
            | "GAMESHOP"
            | "MARKET"
            | "CONSIGN"
            | "TRUSTMERCHANT"
            | "SENDPARCEL"
            | "COLLECTPARCEL"
            | "PARCEL"
            | "FISHING"
            | "AWAKENING"
            | "DISASSEMBLE"
            | "RENTAL"
            | "CRAFT"
            | "MAIL"
            | "MARRIAGE"
            | "REPLACEWEDRING"
            | "DIVORCE"
            | "MENTOR"
            | "GUILDTERRITORY"
            | "PURCHASEGUILDTERRITORY"
            | "REINCARNATION"
            | "RANKING"
            | "AUCTION"
            | "REVIVEHERO"
            | "SEALHERO"
            | "REBIRTHMAIN"
            | "RB1"
            | "RB2"
            | "RB3"
            | "RB1APPLY"
            | "RB2APPLY"
            | "RB3APPLY"
            | "ASSA1"
            | "ASSA2"
            | "ARC1"
            | "ARC2"
            | "ARC3"
            | "SINSKILL"
            | "ARCSKILL"
            | "ARCSKILL2"
            | "GO-HAIRDRESSER"
            | "HAIRCUT"
            | "BRDMOVE1"
            | "TALKWV"
            | "GCHEST"
            | "OMACAVEA"
            | "WOOMAA"
            | "STONETOMBA"
            | "ZUMATEMPLEA"
            | "PRAJNACAVEA"
            | "BUYSTONE"
            | "BUYSTONENOW"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_and_name_limits_match_globals() {
        assert!(valid_account("abc") && valid_account("123456789012345"));
        assert!(!valid_account("ab") && !valid_account("a_b") && !valid_account("测试号"));
        assert!(
            valid_password("abc12")
                && !valid_password("abcd")
                && !valid_password("1234567890123456")
        );
        for name in ["比奇城", "_a1", "玛法传奇玛法传奇玛法传奇玛法传"] {
            assert_eq!(check_character(name, 0, 0, 0), Ok(()));
        }
        for name in ["短名", "a b", "abc!", "a🐉b", "1234567890123456"] {
            assert_eq!(check_character(name, 2, 3, 4), Err(1));
        }
        assert_eq!(check_character("英雄甲", 2, 3, 4), Err(2));
        assert_eq!(check_character("英雄甲", 1, 3, 4), Err(3));
        assert_eq!(check_character("英雄甲", 1, 2, 4), Err(4));
    }

    #[test]
    fn only_classic_skills_and_classes_are_available() {
        let mut counts = [0; 3];
        for id in 0..=255 {
            assert_eq!(playable(id, 1), id <= 2);
            if let Some(s) = skill(id) {
                counts[s.class as usize] += 1;
                assert!(owns_skill(s.class, id));
                assert!(!owns_skill((s.class + 1) % 3, id));
                assert!(s.levels[0] < s.levels[1] && s.levels[1] < s.levels[2]);
            }
        }
        assert_eq!(counts, [6, 14, 13]);
        for id in [0, 6, 9, 41, 47, 72, 77, 80, 91, 121, 151, 200, 255] {
            assert_eq!(skill(id), None);
        }
        assert_eq!(skill(33).unwrap().name, "诱惑之光");
        assert_eq!(skill(78).unwrap().name, "召唤神兽");
    }

    #[test]
    fn classic_map_filenames_are_case_insensitive_and_not_paths() {
        for file in [
            "0", "3", "0110", "D10062", "d71601", "D5061", "D401", "D021", "4", "5", "D2051A",
            "D2067", "D2079", "D2013",
        ] {
            assert!(map_available(file), "{file}");
        }
        for file in [
            "",
            "../0",
            "D401.map",
            "D001A",
            "GA32",
            "01041",
            "D2041",
            "D02013",
            "HELL00",
            "DogYoArena2",
            "WhiteVillage",
        ] {
            assert!(!map_available(file), "{file}");
        }
    }
}
