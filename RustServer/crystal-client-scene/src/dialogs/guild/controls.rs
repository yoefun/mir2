use super::*;
use crystal_client_net::play::{GuildAction as Op, GuildPrompt};

#[derive(Default, Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum Tab {
    #[default]
    Notice,
    Members,
    Ranks,
    Funds,
}

#[derive(Default)]
pub(crate) struct GuildView {
    pub tab: Tab,
    pub rank: u8,
    pub confirm: Option<(String, Action)>,
}

#[derive(Clone, Debug)]
pub(crate) enum Command {
    Tab(Tab),
    Select(u8),
    Answer,
    Append,
    Recruit,
    Rename(u8),
    Transfer(String, u8),
    Remove(String),
    Pay(bool),
    Leave,
    Clear,
    Confirm,
    Back,
}

fn name(front: &Front) -> io::Result<String> {
    let value = front.value(Field::Guild).trim();
    if value.is_empty() {
        return Err(invalid("请先填写名称"));
    }
    Ok(value.to_owned())
}

pub(crate) fn action(
    command: &Command,
    front: &mut Front,
    play: &Play,
) -> io::Result<Option<Action>> {
    if front.panel != Some(Panel::Guild) {
        return Ok(None);
    }
    front.focus = None;
    front.preedit.clear();
    fn ask(front: &mut Front, message: String, op: Op) -> io::Result<Option<Action>> {
        front.guild.confirm = Some((message, Action::Guild(op)));
        Ok(None)
    }
    match command {
        Command::Tab(tab) => {
            front.guild.tab = *tab;
            front.guild.confirm = None;
            front.page = 0;
            front.replace(Field::Guild, "");
            front.replace(Field::Amount, "");
            Ok(match tab {
                Tab::Notice => Some(Action::GuildNotice),
                Tab::Members | Tab::Ranks => Some(Action::Guild(Op::Members)),
                Tab::Funds => None,
            })
        }
        Command::Select(index) => {
            front.guild.rank = *index;
            front.replace(Field::Guild, "");
            Ok(None)
        }
        Command::Answer => {
            let prompt = play
                .social
                .guild_prompt
                .ok_or_else(|| invalid("请重新与管理员交谈"))?;
            let value = name(front)?;
            if !(3..=20).contains(&value.encode_utf16().count())
                || !value.chars().all(char::is_alphanumeric)
            {
                return Err(invalid("行会名称请使用 3 至 20 个汉字、字母或数字"));
            }
            let question = match prompt {
                GuildPrompt::Create => format!("确认交付材料和金币，建立「{value}」？"),
                GuildPrompt::War => format!("确认支付宣战费，向「{value}」宣战？"),
            };
            ask(front, question, Op::Answer(prompt, value))
        }
        Command::Append => {
            let line = front.value(Field::Bulletin).trim();
            if line.is_empty() {
                return Err(invalid("请先填写公告内容"));
            }
            let mut notice = play.social.notice.clone();
            if notice.len() >= 200 {
                return Err(invalid("行会公告已达 200 行"));
            }
            notice.push(line.to_owned());
            front.replace(Field::Bulletin, "");
            front.page = (text_rows(&notice, 72).len() - 1) / 7;
            Ok(Some(Action::Guild(Op::Publish(notice))))
        }
        Command::Clear => ask(
            front,
            "确认清空全部行会公告？".into(),
            Op::Publish(Vec::new()),
        ),
        Command::Rename(index) => Ok(Some(Action::Guild(Op::Rename(*index, name(front)?)))),
        Command::Recruit => Ok(Some(Action::Guild(Op::Recruit(name(front)?)))),
        Command::Transfer(member, index) => {
            let rank = play
                .social
                .ranks
                .iter()
                .find(|r| r.index == *index)
                .ok_or_else(|| invalid("请选择目标职务"))?;
            ask(
                front,
                format!("确认将 {member} 的职务改为「{}」？", rank.name),
                Op::Transfer(member.clone(), *index),
            )
        }
        Command::Remove(member) => ask(
            front,
            format!("确认将 {member} 移出行会？"),
            Op::Remove(member.clone()),
        ),
        Command::Pay(deposit) => {
            let amount = front
                .value(Field::Amount)
                .parse::<u32>()
                .ok()
                .filter(|&amount| amount > 0)
                .ok_or_else(|| invalid("请填写有效的金币数"))?;
            if *deposit {
                ask(
                    front,
                    format!("确认向行会捐献 {amount} 金币？"),
                    Op::Donate(amount),
                )
            } else {
                ask(
                    front,
                    format!("确认从行会提取 {amount} 金币？"),
                    Op::Withdraw(amount),
                )
            }
        }
        Command::Leave => {
            let dissolve = play
                .social
                .guild
                .as_ref()
                .is_some_and(|g| g.member_count == 1);
            front.guild.confirm = Some((
                if dissolve {
                    "你是最后一位成员，确认解散行会？"
                } else {
                    "确认退出行会？"
                }
                .into(),
                Action::Chat("@退出行会".into()),
            ));
            Ok(None)
        }
        Command::Confirm => Ok(front.guild.confirm.take().map(|(_, op)| op)),
        Command::Back => {
            front.guild.confirm = None;
            Ok(None)
        }
    }
}
