//! 行会 JSON 保存职务、会费和战争，character_guilds 继续供角色登录查表。
use super::{CharacterAssets, Connection, GuildInfo, SqliteAccountStore, StoreError};
use crystal_server_core::{guild::GuildMember, world::Job};
use std::io;

fn invalid(reason: &str) -> StoreError {
    io::Error::new(io::ErrorKind::InvalidData, reason).into()
}

impl SqliteAccountStore {
    pub(super) fn commit_guild(
        &self,
        guild: &GuildInfo,
        assets: Option<&CharacterAssets>,
        members: bool,
    ) -> Result<(), StoreError> {
        let json = serde_json::to_string(guild).map_err(|e| StoreError::Serde(e.to_string()))?;
        self.with_conn(|conn|{
            let tx=Self::map_sql_err(conn.unchecked_transaction())?;
            if let Some(a)=assets{
                let key=(a.account.as_str(),a.index);
                let exists=Self::map_sql_err(tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM characters WHERE account_id=?1 AND idx=?2)",
                    key,|r|r.get::<_,bool>(0)))?;
                if !exists||u32::try_from(a.stats.gold).is_err(){return Err(invalid("角色或金币异常"))}
                Self::write_position(&tx,key.0,key.1,&a.position)?;
                Self::write_stats(&tx,key.0,key.1,&a.stats)?;
                Self::write_items(&tx,key.0,key.1,&a.inventory,&a.equipment,&a.refine)?;
            }
            if members{
                let count=guild.ranks.iter().map(|r|r.members.len()).sum::<usize>();
                if count!=guild.member_count as usize || (count>0 && guild.ranks.first().is_none_or(|r|r.index!=0||r.members.is_empty())){
                    return Err(invalid("行会人数或会长记录异常"));
                }
                Self::map_sql_err(tx.execute("DELETE FROM character_guilds WHERE guild_name=?1",[&guild.name]))?;
                // 保持角色的账号内索引。不同账号可以有相同的 idx，按全服唯一角色名定位。
                let mut add=Self::map_sql_err(tx.prepare(
                    "INSERT INTO character_guilds(account_id,idx,guild_name,rank_index)
                     SELECT account_id,idx,?1,?2 FROM characters WHERE name=?3 COLLATE NOCASE"))?;
                for rank in &guild.ranks{
                    for member in &rank.members{
                        if Self::map_sql_err(add.execute((&guild.name,rank.index,&member.name)))?!=1{
                            return Err(invalid("行会成员角色不存在或重名"));
                        }
                    }
                }
            }
            if members&&guild.member_count==0{
                if Self::map_sql_err(tx.execute("DELETE FROM guilds WHERE id=?1 AND name=?2",(guild.id.0,&guild.name)))?!=1{
                    return Err(invalid("待解散的行会不存在"));
                }
            }else if Self::map_sql_err(tx.execute(
                "INSERT INTO guilds(id,name,data_json) VALUES(?1,?2,?3)
                 ON CONFLICT(id) DO UPDATE SET data_json=excluded.data_json WHERE guilds.name=excluded.name",
                (guild.id.0,&guild.name,&json)))?!=1{
                return Err(invalid("行会编号已占用"));
            }
            Self::map_sql_err(tx.commit())
        })
    }

    /// 旧版 Rust 只有 character_guilds 写入了会长和成员，事后补齐名单且不改旧编号。
    pub(super) fn hydrate_guild(
        conn: &Connection,
        guild: &mut GuildInfo,
    ) -> Result<(), StoreError> {
        guild.ensure_ranks();
        for member in guild.ranks.iter_mut().flat_map(|rank| &mut rank.members) {
            member.online = false;
        }
        let mut query = Self::map_sql_err(conn.prepare(
            "SELECT g.rank_index,c.idx,c.name,c.class,c.level,c.last_access_binary
             FROM character_guilds g JOIN characters c ON c.idx=g.idx AND g.account_id=c.account_id
             WHERE g.guild_name=?1 ORDER BY c.name",
        ))?;
        let mut rows = Self::map_sql_err(query.query([&guild.name]))?;
        while let Some(row) = Self::map_sql_err(rows.next())? {
            let name: String = Self::map_sql_err(row.get(2))?;
            let Some(class) = Job::from_u8(Self::map_sql_err(row.get(3))?) else {
                continue;
            };
            let level = Self::map_sql_err(row.get(4))?;
            if let Some(member) = guild
                .ranks
                .iter_mut()
                .flat_map(|r| &mut r.members)
                .find(|m| m.name.eq_ignore_ascii_case(&name))
            {
                member.level = level;
                member.class = class;
                continue;
            }
            let rank: u8 = Self::map_sql_err(row.get(0))?;
            let pos = guild
                .ranks
                .iter()
                .position(|r| r.index == rank)
                .unwrap_or(guild.ranks.len() - 1);
            guild.ranks[pos].members.push(GuildMember {
                id: Self::map_sql_err(row.get(1))?,
                name,
                class,
                level,
                last_login_ticks: Self::map_sql_err(row.get(5))?,
                online: false,
            });
        }
        guild.member_count = guild.ranks.iter().map(|r| r.members.len() as i32).sum();
        Ok(())
    }
}
