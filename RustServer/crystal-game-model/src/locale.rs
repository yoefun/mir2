//! 只在展示时查中文名。协议、数据库、任务脚本仍使用原始索引和标识。
use std::{collections::HashMap, sync::OnceLock};
mod quest;
pub use quest::{quest_line, strip_markup};
mod dialogue;
pub use dialogue::{choice_caption, dialogue_line, dialogue_text};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Item,
    Map,
    Monster,
    Npc,
    Quest,
}

#[derive(Default)]
struct Names {
    by_id: HashMap<(Kind, i32), (&'static str, &'static str)>,
    by_text: HashMap<Kind, HashMap<&'static str, &'static str>>,
}

fn table() -> &'static Names {
    static NAMES: OnceLock<Names> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names = Names::default();
        for (kind, csv) in [
            (
                Kind::Item,
                include_str!("../../../docs/translations/items_translation.csv"),
            ),
            (
                Kind::Map,
                include_str!("../../../docs/translations/maps_translation.csv"),
            ),
            (
                Kind::Monster,
                include_str!("../../../docs/translations/monsters_translation.csv"),
            ),
            (
                Kind::Npc,
                include_str!("../../../docs/translations/npcs_translation.csv"),
            ),
            (
                Kind::Quest,
                include_str!("../../../docs/translations/quests_translation.csv"),
            ),
        ] {
            for row in csv.lines().skip(1) {
                let mut fields = row.split(';').map(str::trim);
                let Some(id) = fields.nth(1).and_then(|v| v.parse::<i32>().ok()) else {
                    continue;
                };
                if kind == Kind::Map {
                    fields.next();
                }
                let (Some(source), Some(zh)) = (fields.next(), fields.next()) else {
                    continue;
                };
                if source.is_empty() || zh.is_empty() {
                    continue;
                }
                names.by_id.insert((kind, id), (source, zh));
                names.by_text.entry(kind).or_default().insert(source, zh);
            }
        }
        // Jev 英文名称仍是脚本键。用运行时内容表覆盖直译，并按原名兼容索引重排。
        use crate::classic::catalog::{rows, ITEMS, MAPS};
        for (kind, csv) in [(Kind::Item, ITEMS), (Kind::Map, MAPS)] {
            for (id, key, field, zh) in rows(csv) {
                let source = if kind == Kind::Item { key } else { field };
                names.by_id.insert((kind, id), (source, zh));
                names.by_text.entry(kind).or_default().insert(source, zh);
            }
        }
        for (id, zh) in [(2, "工艺师的请求"), (4, "替屠夫狩猎"), (121, "拯救苍月岛")]
        {
            if let Some((source, title)) = names.by_id.get_mut(&(Kind::Quest, id)) {
                *title = zh;
                names
                    .by_text
                    .entry(Kind::Quest)
                    .or_default()
                    .insert(source, zh);
            }
        }
        names
    })
}

/// 不同导出版本有时会重排 Index，只在原名也吻合时使用该行。
pub fn display(kind: Kind, id: i32, original: &str) -> &str {
    if let Some(&(source, zh)) = table().by_id.get(&(kind, id)) {
        if source.eq_ignore_ascii_case(original) {
            return zh;
        }
    }
    label(kind, original)
}

/// 场景对象的 ObjectID 是临时编号，不能当成静态数据库索引。
pub fn label(kind: Kind, original: &str) -> &str {
    table()
        .by_text
        .get(&kind)
        .and_then(|m| m.get(original))
        .copied()
        .unwrap_or(original)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chinese_labels_do_not_change_keys_or_mix_kinds() {
        assert_eq!(display(Kind::Item, 221, "WoodenSword"), "木剑");
        assert_eq!(display(Kind::Item, 221, "BaseDress(M)"), "布衣（男）");
        assert_eq!(display(Kind::Item, 221, "自定义装备"), "自定义装备");
        assert_eq!(display(Kind::Map, 1, "BichonProvince"), "比奇省");
        assert_eq!(label(Kind::Monster, "Deer"), "鹿");
        assert_eq!(label(Kind::Npc, "WoodenSword"), "WoodenSword");
        assert_eq!(label(Kind::Quest, "Assistant's Request"), "助手的请求");
    }
}
