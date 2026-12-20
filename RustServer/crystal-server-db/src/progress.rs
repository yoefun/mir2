//! 角色进度可以和商店税、攻城消耗在同一事务中提交。
use super::{CharacterAssets, Connection, QuestJournal, SqliteAccountStore, StoreError};
use std::io;

impl SqliteAccountStore {
    pub(super) fn write_progress(
        tx: &Connection,
        a: &CharacterAssets,
        level: u16,
        journal: &QuestJournal,
    ) -> Result<(), StoreError> {
        let key = (a.account.as_str(), a.index);
        let data = serde_json::to_string(journal).map_err(|e| StoreError::Serde(e.to_string()))?;
        let rows = Self::map_sql_err(tx.execute(
            "UPDATE characters SET level = ?3 WHERE account_id = ?1 AND idx = ?2",
            (key.0, key.1, level),
        ))?;
        if rows != 1 {
            return Err(io::Error::new(io::ErrorKind::NotFound, "存档角色不存在").into());
        }
        Self::write_position(tx, key.0, key.1, &a.position)?;
        if let Some(magics) = &a.magics {
            Self::write_magics(tx, key.0, key.1, magics)?;
        }
        Self::write_stats(tx, key.0, key.1, &a.stats)?;
        Self::write_items(tx, key.0, key.1, &a.inventory, &a.equipment, &a.refine)?;
        if let Some(order) = &a.refining {
            let bytes = order.weapon.encode_to_bytes()?;
            Self::map_sql_err(tx.execute(
                "INSERT INTO character_refinements(account_id,idx,weapon,ready_at_ms) VALUES(?1,?2,?3,?4)
                 ON CONFLICT(account_id,idx) DO UPDATE SET weapon=excluded.weapon,ready_at_ms=excluded.ready_at_ms",
                (key.0,key.1,bytes,order.ready_at_ms)))?;
        } else {
            Self::map_sql_err(tx.execute(
                "DELETE FROM character_refinements WHERE account_id=?1 AND idx=?2",
                key,
            ))?;
        }
        Self::map_sql_err(tx.execute(
            "INSERT INTO character_quests(account_id,idx,journal_json) VALUES(?1,?2,?3)
             ON CONFLICT(account_id,idx) DO UPDATE SET journal_json=excluded.journal_json",
            (key.0, key.1, &data),
        ))?;
        Ok(())
    }
}
