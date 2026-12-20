//! 行会状态和完整名单沿用 Crystal 的 GuildMemberChange.Status = 255。
//! 行会经验、增益、物品仓库等扩展字段保留原位置，经典客户端不启用。
use super::LoginConnection;
use crystal_server_core::guild::{GuildInfo, GuildRank};
use crystal_shared_proto::{guild::*, packet::RawPacket, scene::SChat};

pub(super) fn encode(result: std::io::Result<RawPacket>) -> Option<Vec<u8>> {
    match result {
        Ok(p) if p.payload.len() <= 65531 => Some(LoginConnection::encode_raw(p)),
        Ok(_) => {
            tracing::warn!("行会数据超出协议包长");
            None
        }
        Err(e) => {
            tracing::warn!(?e, "行会回包编码失败");
            None
        }
    }
}

pub(super) fn chat(message: String) -> Option<Vec<u8>> {
    encode(
        SChat {
            message,
            chat_type: 8,
        }
        .encode(),
    )
}

pub(super) fn status(member: Option<(&GuildInfo, &GuildRank)>) -> Option<Vec<u8>> {
    let (guild_name, guild_rank_name, my_options, my_rank_id, member_count, max_members, gold) =
        match member {
            Some((g, r)) => (
                g.name.clone(),
                r.name.clone(),
                r.options & 0x47,
                i32::from(r.index),
                g.member_count,
                g.member_cap,
                g.gold,
            ),
            None => (String::new(), String::new(), 0, 0, 0, 0, 0),
        };
    encode(
        SGuildStatus {
            guild_name,
            guild_rank_name,
            my_options,
            my_rank_id,
            member_count,
            max_members,
            gold,
            level: 0,
            experience: 0,
            max_experience: 0,
            spare_points: 0,
            voting: false,
            item_count: 0,
            buff_count: 0,
        }
        .encode(),
    )
}

pub(super) fn notice(g: &GuildInfo) -> Option<Vec<u8>> {
    encode(
        SGuildNoticeChange {
            update: g.notice.len() as i32,
            notice: g.notice.clone(),
        }
        .encode(),
    )
}

pub(super) fn roster(g: &GuildInfo) -> Option<Vec<u8>> {
    let ranks = g
        .ranks
        .iter()
        .map(|r| Rank {
            index: r.index,
            name: r.name.clone(),
            options: r.options & 0x47,
            members: r
                .members
                .iter()
                .map(|m| Member {
                    name: m.name.clone(),
                    id: m.id,
                    last_login: m.last_login_ticks,
                    online: m.online,
                    voted: false,
                })
                .collect(),
        })
        .collect::<Vec<_>>();
    encode(SGuildMemberChange::snapshot(&ranks).and_then(|p| p.encode()))
}
