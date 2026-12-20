//! 完成导入和版本筛选后建立只读索引。保留原来的表顺序，脚本和存档继续使用原编号。
use super::*;
use std::{collections::HashMap, ops::Deref, sync::Arc};

#[derive(Clone, Debug)]
pub struct RuntimeDatabase(Arc<Tables>);

#[derive(Debug)]
struct Tables {
    db: WorldDatabase,
    maps: Index,
    monsters: Index,
    items: Index,
    npcs: Index,
    spells: Index,
    quests: Index,
    buffs: Index,
}

/// 常规编号直接寻址。限制额外空间，以兼容使用负号或大编号的自定义表。
#[derive(Debug, Default)]
struct Index {
    rows: Vec<usize>,
    other: HashMap<i32, usize>,
}

impl Index {
    fn new(keys: impl ExactSizeIterator<Item = i32>) -> Self {
        let limit = keys.len().saturating_mul(8).clamp(256, 65_536);
        let mut result = Self::default();
        for (row, key) in keys.enumerate() {
            let offset = key as usize;
            if offset < limit {
                if offset >= result.rows.len() {
                    result.rows.resize(offset + 1, usize::MAX);
                }
                // 和 WorldProvider 默认的 iter().find 一致，重号保留首次出现的行。
                if result.rows[offset] == usize::MAX {
                    result.rows[offset] = row;
                }
            } else {
                result.other.entry(key).or_insert(row);
            }
        }
        result
    }

    fn lookup<'a, T>(&self, table: &'a [T], key: i32) -> Option<&'a T> {
        let row = self
            .rows
            .get(key as usize)
            .or_else(|| self.other.get(&key))?;
        table.get(*row)
    }
}

impl WorldDatabase {
    /// 运行中的连接与模拟世界共用相同快照，不暴露可变表，以免索引失效。
    pub fn into_runtime(self) -> RuntimeDatabase {
        RuntimeDatabase(Arc::new(Tables {
            maps: Index::new(self.map_infos.iter().map(|v| v.index)),
            monsters: Index::new(self.monster_infos.iter().map(|v| v.index)),
            items: Index::new(self.item_infos.iter().map(|v| v.index)),
            npcs: Index::new(self.npc_infos.iter().map(|v| v.index)),
            spells: Index::new(self.magic_infos.iter().map(|v| i32::from(v.spell))),
            quests: Index::new(self.quest_infos.iter().map(|v| v.id.0)),
            buffs: Index::new(
                self.buff_infos
                    .iter()
                    .map(|v| i32::from(v.buff_type.as_u8())),
            ),
            db: self,
        }))
    }
}

impl Deref for RuntimeDatabase {
    type Target = WorldDatabase;
    fn deref(&self) -> &Self::Target {
        &self.0.db
    }
}

impl WorldProvider for RuntimeDatabase {
    fn conquest_infos(&self) -> &[ConquestInfo] {
        &self.conquest_infos
    }
    fn map_infos(&self) -> &[MapInfo] {
        &self.map_infos
    }
    fn item_infos(&self) -> &[ItemInfoData] {
        &self.item_infos
    }
    fn monster_infos(&self) -> &[MonsterInfo] {
        &self.monster_infos
    }
    fn npc_infos(&self) -> &[NpcInfo] {
        &self.npc_infos
    }
    fn magic_infos(&self) -> &[MagicInfo] {
        &self.magic_infos
    }
    fn quest_infos(&self) -> &[QuestInfo] {
        &self.quest_infos
    }
    fn buff_infos(&self) -> &[BuffInfo] {
        &self.buff_infos
    }
    fn recipe_infos(&self) -> &[RecipeInfo] {
        &self.recipe_infos
    }

    fn get_map_info(&self, index: i32) -> Option<&MapInfo> {
        self.0.maps.lookup(&self.map_infos, index)
    }
    fn get_monster_info(&self, index: i32) -> Option<&MonsterInfo> {
        self.0.monsters.lookup(&self.monster_infos, index)
    }
    fn get_item_info(&self, index: i32) -> Option<&ItemInfoData> {
        self.0.items.lookup(&self.item_infos, index)
    }
    fn get_npc_info(&self, index: i32) -> Option<&NpcInfo> {
        self.0.npcs.lookup(&self.npc_infos, index)
    }
    fn get_magic_info(&self, spell: u8) -> Option<&MagicInfo> {
        self.0.spells.lookup(&self.magic_infos, i32::from(spell))
    }
    fn get_quest_info(&self, id: i32) -> Option<&QuestInfo> {
        self.0.quests.lookup(&self.quest_infos, id)
    }
    fn get_buff_info(&self, kind: BuffType) -> Option<&BuffInfo> {
        self.0
            .buffs
            .lookup(&self.buff_infos, i32::from(kind.as_u8()))
    }
}

#[test]
fn sparse_negative_and_duplicate_content_ids_keep_the_first_row() {
    let table = [
        ("首", 5),
        ("负", -1),
        ("重复", 5),
        ("大", i32::MAX),
        ("大重", i32::MAX),
        ("小", i32::MIN),
    ];
    let index = Index::new(table.iter().map(|&(_, id)| id));
    assert_eq!(index.rows.len(), 6);
    assert_eq!(index.other.len(), 3);
    for key in [5, -1, i32::MAX, i32::MIN, 0, 6, 40, 10000000] {
        assert_eq!(index.lookup(&table, key), table.iter().find(|v| v.1 == key));
    }
}
