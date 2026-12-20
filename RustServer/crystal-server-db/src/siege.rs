//! 独立保存沙巴克归属。角色扣款、商店税和行会提款都必须和对应的城务一起落盘。
use super::{OptionalExtension, SiegeState, SiegeWrite, SqliteAccountStore, StoreError};
use std::io;

impl SqliteAccountStore {
    pub(super) fn read_siege(&self) -> Result<Option<SiegeState>, StoreError> {
        self.with_conn(|conn| {
            let json = Self::map_sql_err(
                conn.query_row("SELECT data_json FROM sabuk WHERE id=1", [], |r| {
                    r.get::<_, String>(0)
                })
                .optional(),
            )?;
            json.map(|s| serde_json::from_str(&s).map_err(|e| StoreError::Serde(e.to_string())))
                .transpose()
        })
    }

    pub(super) fn commit_siege(
        &self,
        state: &SiegeState,
        change: SiegeWrite<'_>,
    ) -> Result<(), StoreError> {
        let json = serde_json::to_string(state).map_err(|e| StoreError::Serde(e.to_string()))?;
        self.with_conn(|conn| {
            let tx = Self::map_sql_err(conn.unchecked_transaction())?;
            match change {
                SiegeWrite::State => (),
                SiegeWrite::Character(assets, level, journal) => {
                    Self::write_progress(&tx, assets, level, journal)?
                }
                SiegeWrite::Guild(g) => {
                    let data =
                        serde_json::to_string(g).map_err(|e| StoreError::Serde(e.to_string()))?;
                    let rows = Self::map_sql_err(tx.execute(
                        "UPDATE guilds SET data_json=?3 WHERE id=?1 AND name=?2",
                        (g.id.0, &g.name, data),
                    ))?;
                    if rows != 1 {
                        return Err(
                            io::Error::new(io::ErrorKind::NotFound, "城主行会不存在").into()
                        );
                    }
                }
            }
            Self::map_sql_err(tx.execute(
                "INSERT INTO sabuk(id,data_json) VALUES(1,?1)
                 ON CONFLICT(id) DO UPDATE SET data_json=excluded.data_json",
                [json],
            ))?;
            Self::map_sql_err(tx.commit())
        })
    }
}
