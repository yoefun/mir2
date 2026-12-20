//! 导出索引可重排。地图以文件名、物品以标识和类型为准，保留原始数据以兼容存档。
use std::{collections::HashMap, sync::OnceLock};

pub(crate) const ITEMS: &str = include_str!("../../../assets/zh-CN/ClassicItems.csv");
pub(crate) const MONSTERS: &str = include_str!("../../../assets/zh-CN/ClassicMonsters.csv");
pub(crate) const MAPS: &str = include_str!("../../../assets/zh-CN/ClassicMaps.csv");

pub(crate) fn rows(
    csv: &'static str,
) -> impl Iterator<Item = (i32, &'static str, &'static str, &'static str)> {
    csv.lines().skip(1).map(|row| {
        let mut fields = row.split(';');
        let id = fields
            .next()
            .and_then(|v| v.parse().ok())
            .expect("JevIndex");
        let [key, field, zh] = std::array::from_fn(|_| fields.next().expect("内容表缺列").trim());
        assert!(
            !key.is_empty() && !field.is_empty() && !zh.is_empty() && fields.next().is_none(),
            "{row}"
        );
        (id, key, field, zh)
    })
}

fn map_names() -> &'static HashMap<&'static str, &'static str> {
    static NAMES: OnceLock<HashMap<&str, &str>> = OnceLock::new();
    NAMES.get_or_init(|| rows(MAPS).map(|(_, file, _, zh)| (file, zh)).collect())
}

pub fn map_title(file: &str) -> Option<&'static str> {
    let names = map_names();
    names
        .get(file)
        .or_else(|| {
            file.bytes()
                .any(|c| c.is_ascii_lowercase())
                .then(|| names.get(file.to_ascii_uppercase().as_str()))
                .flatten()
        })
        .copied()
}

pub fn map_available(file: &str) -> bool {
    map_title(file).is_some()
}

/// 按名称的白名单同时约束商店、掉落、任务奖励和脚本。不能只检查装备等级，
/// 否则零等级的商城券、领地卷轴以及按属性穿戴的高阶武器仍会通过。
pub fn item_available(name: &str, item_type: u8) -> bool {
    static TYPES: OnceLock<HashMap<&str, u8>> = OnceLock::new();
    let types = TYPES.get_or_init(|| {
        rows(ITEMS)
            .map(|(_, name, ty, _)| (name, ty.parse().expect("ItemType")))
            .collect()
    });
    types.get(name) == Some(&item_type)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn tables_are_unambiguous_and_in_chinese() {
        for csv in [ITEMS, MAPS, MONSTERS] {
            let mut ids = HashSet::new();
            let mut keys = HashSet::new();
            for (id, key, _, zh) in rows(csv) {
                assert!(
                    ids.insert(id) && keys.insert(key.to_ascii_uppercase()),
                    "{key}"
                );
                assert!(
                    zh.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c)),
                    "{zh}"
                );
            }
        }
        assert_eq!(map_title("d2013"), Some("封魔殿"));
        assert_eq!(map_title("D10062"), Some("赤月魔穴"));
        assert!(item_available("WoodenSword", 1));
        assert!(!item_available("WoodenSword", 17));
        assert!(!item_available("GTTeleport", 17));
        assert!(!item_available("CreditTicket", 13));
    }
}
