//! 行会界面只提交意图。建会、宣战必须先收到管理员请求，余额和职务以回包为准。
use super::{actions::invalid, *};
use crystal_shared_proto::{guild::*, packet::RawPacket};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuildPrompt {
    Create,
    War,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuildAction {
    Answer(GuildPrompt, String),
    Members,
    Publish(Vec<String>),
    Recruit(String),
    Remove(String),
    Transfer(String, u8),
    Rename(u8, String),
    AddRank,
    Permission(u8, u8, bool),
    Donate(u32),
    Withdraw(u32),
}

impl Play {
    pub(super) fn guild_packet(&mut self, op: GuildAction) -> io::Result<RawPacket> {
        use GuildAction::*;
        let edit = |change_type, rank_index, name, rank_name| {
            CEditGuildMember {
                change_type,
                rank_index,
                name,
                rank_name,
            }
            .encode()
        };
        match op {
            Answer(prompt, name) => {
                if self.social.guild_prompt != Some(prompt) {
                    return Err(invalid("请重新与管理员交谈"));
                }
                let packet = match prompt {
                    GuildPrompt::Create => CGuildNameReturn { name }.encode()?,
                    GuildPrompt::War => CGuildWarReturn { name }.encode()?,
                };
                self.social.guild_prompt = None;
                Ok(packet)
            }
            Members => CRequestGuildInfo { info_type: 1 }.encode(),
            Publish(notice) => CEditGuildNotice { notice }.encode(),
            Recruit(name) => edit(0, 0, name, String::new()),
            Remove(name) => edit(1, 0, name, String::new()),
            Transfer(name, index) => edit(2, index, name, String::new()),
            Rename(index, name) => edit(3, index, String::new(), name),
            AddRank => edit(4, 0, String::new(), String::new()),
            Permission(index, bit, allow) => edit(
                5,
                index,
                if allow { "true" } else { "false" }.into(),
                bit.to_string(),
            ),
            Donate(amount) | Withdraw(amount) if amount > 0 => CGuildStorageGoldChange {
                change_type: u8::from(matches!(op, Withdraw(_))),
                amount,
            }
            .encode(),
            _ => Err(invalid("请填写有效金币数")),
        }
    }

    pub(super) fn apply_guild(&mut self, id: Id, b: &[u8]) -> io::Result<bool> {
        match id {
            Id::GuildInvite => {
                self.social.invite = Some(Invitation::Guild(SGuildInvite::decode(b)?.name))
            }
            Id::GuildNameRequest => {
                SGuildNameRequest::decode(b)?;
                self.social.guild_prompt = Some(GuildPrompt::Create);
            }
            Id::GuildRequestWar => {
                SGuildRequestWar::decode(b)?;
                self.social.guild_prompt = Some(GuildPrompt::War);
            }
            Id::GuildStatus => {
                let guild = SGuildStatus::decode(b)?;
                if let Some(me) = &mut self.user {
                    if me.guild_name != guild.guild_name || guild.guild_name.is_empty() {
                        self.social.notice.clear();
                        self.social.ranks.clear();
                    }
                    me.guild_name.clone_from(&guild.guild_name);
                    me.guild_rank.clone_from(&guild.guild_rank_name);
                }
                self.social.guild = (!guild.guild_name.is_empty()).then_some(guild);
            }
            Id::GuildNoticeChange => {
                let m = SGuildNoticeChange::decode(b)?;
                if m.update >= 0 {
                    self.social.notice = m.notice;
                }
            }
            Id::GuildMemberChange => {
                let m = SGuildMemberChange::decode(b)?;
                if m.status == 255 {
                    self.social.ranks = m.ranks()?;
                }
            }
            Id::GuildStorageGoldChange => {
                let m = SGuildStorageGoldChange::decode(b)?;
                let verb = match m.change_type {
                    0 => "捐献",
                    1 => "提取",
                    2 => "支出",
                    3 => "转入税金",
                    _ => return Ok(true),
                };
                self.message(format!("[行会] {} {verb} {} 金币", m.name, m.amount));
            }
            Id::ObjectGuildNameChanged => {
                let m = SObjectGuildNameChanged::decode(b)?;
                if let Some(actor) = self.nearby.get_mut(&m.object_id) {
                    actor.guild_name = m.guild_name;
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
