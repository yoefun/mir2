use super::{Battle, SiegeState, SiegeWrite};
use crate::{
    account::{CharacterAssets, CharacterStats, StoreError},
    guild::GuildInfo,
    world::{npc::NpcInfo, SessionId, World, WorldProvider},
};

const BICHON: &str = "BichonProvince/BichonWall/Administrator";
const OFFICER: &str = "MongchonProvince/SabukWall/Conquest";

#[derive(Debug, Clone, Copy)]
pub enum SiegeOrder {
    Apply,
    Tax(u8),
    Withdraw,
}
impl SiegeOrder {
    pub fn from_page(file: &str, key: &str) -> Option<Self> {
        let file = file.replace('\\', "/");
        if file.eq_ignore_ascii_case(BICHON) && key == "@REQUESTCASTLEWARNOW" {
            return Some(Self::Apply);
        }
        if !file.eq_ignore_ascii_case(OFFICER) {
            return None;
        }
        match key {
            "@TAX1" => Some(Self::Tax(10)),
            "@TAX2" => Some(Self::Tax(15)),
            "@TAX3" => Some(Self::Tax(20)),
            "@TAX4" => Some(Self::Tax(25)),
            "@WITHDRAWAL1" => Some(Self::Withdraw),
            _ => None,
        }
    }

    pub fn officer(file: &str) -> bool {
        file.replace('\\', "/").eq_ignore_ascii_case(OFFICER)
    }
    pub fn administrator(file: &str) -> bool {
        file.replace('\\', "/").eq_ignore_ascii_case(BICHON)
    }
}

pub struct SiegeReceipt {
    pub message: String,
    pub paid: u32,
    pub transfer: Option<(GuildInfo, u32)>,
}

impl<P: WorldProvider> World<P> {
    /// 仅经营沙巴克商铺的商人收取攻城税。Jev 原库未填 Conquest 字段，按脚本目录补齐对应商铺。
    pub fn merchant_rate(&self, sid: SessionId, npc: &NpcInfo) -> f32 {
        let base = f32::from(npc.rate) / 100.;
        let Some(siege) = self.sabuk.as_ref() else {
            return base;
        };
        if siege.state.owner.is_none() || siege.state.tax == 0 {
            return base;
        }
        let trade = npc.conquest == siege.layout.id.0
            || npc
                .file_name
                .replace('\\', "/")
                .to_ascii_lowercase()
                .starts_with("mongchonprovince/sabukwall/");
        if !trade
            || self
                .players
                .get(&sid)
                .is_some_and(|p| self.owns_conquest(siege.layout.id.0, &p.guild_name))
        {
            return base;
        }
        (base * f32::from(siege.state.tax) + f32::from(npc.rate)) / 100.
    }

    pub fn siege_order(
        &mut self,
        sid: SessionId,
        npc: &NpcInfo,
        order: SiegeOrder,
        account: String,
        stats: CharacterStats,
        save: impl FnOnce(&SiegeState, SiegeWrite<'_>) -> Result<(), StoreError>,
    ) -> Result<SiegeReceipt, &'static str> {
        let p = self.players.get(&sid).ok_or("角色已离线。")?;
        if !self.can_see_npc(sid, npc, 16) || p.trade_partner.is_some() || p.hp <= 0 || p.dead {
            return Err("请靠近管理员再试。");
        }
        let siege = self.sabuk.as_ref().ok_or("尚未开放沙巴克攻城。")?;
        let now = self.calendar_ms();
        let mut state = siege.state.clone();
        let guild = self
            .guilds
            .get_guild_by_name(&p.guild_name)
            .filter(|g| g.rank_of(&p.name).is_some_and(|r| r.index == 0))
            .ok_or("只有行会会长可以办理攻城事务。")?;
        let denied = "只有占领沙巴克的行会会长可以管理城务。";
        let failed = |e| {
            tracing::warn!(?e, "攻城事务未提交");
            "攻城资料保存失败，本次操作已取消。"
        };
        let mut receipt = SiegeReceipt {
            message: String::new(),
            paid: 0,
            transfer: None,
        };
        match order {
            SiegeOrder::Apply => {
                if !SiegeOrder::administrator(&npc.file_name) || p.pk_points >= 200 {
                    return Err("当前不能申请攻城。");
                }
                if state.owner == Some(guild.id) {
                    return Err("本行会已经占领沙巴克。");
                }
                if state.battle.is_some() {
                    return Err("沙巴克已有攻城安排。");
                }
                const FEE: u32 = 1_000_000;
                if stats.gold < i64::from(FEE) {
                    return Err("申请攻城需要一百万金币。");
                }
                let relic = self
                    .provider
                    .get_item_info_by_name("ZumaRelic")
                    .ok_or("缺少祖玛头像资料。")?;
                let mut assets = CharacterAssets::snapshot(account, stats, p);
                let slot = assets
                    .inventory
                    .slots
                    .iter_mut()
                    .find(|slot| {
                        slot.as_ref()
                            .is_some_and(|it| it.item_index == relic.index && it.count > 0)
                    })
                    .ok_or("请先准备祖玛头像。")?;
                let item = slot.as_mut().unwrap();
                item.count -= 1;
                if item.count == 0 {
                    *slot = None;
                }
                assets.stats.gold -= i64::from(FEE);
                let b =
                    Battle::application(now, guild.id, state.owner).ok_or("无法计算攻城时间。")?;
                state.battle = Some(b);
                let journal = self.quest_journal(sid).map_err(|_| "读取任务记录失败。")?;
                save(&state, SiegeWrite::Character(&assets, p.level, &journal)).map_err(failed)?;
                receipt.message = format!(
                    "{} 已申请攻打沙巴克，开战时间为北京时间 {}。",
                    guild.name,
                    b.date()
                );
                receipt.paid = FEE;
                self.players.get_mut(&sid).unwrap().inventory = assets.inventory;
            }
            SiegeOrder::Tax(_) | SiegeOrder::Withdraw => {
                if !SiegeOrder::officer(&npc.file_name)
                    || npc.map_index != siege.layout.palace_index
                    || state.owner != Some(guild.id)
                {
                    return Err(denied);
                }
                if state.battle.is_some_and(|b| b.active(now)) {
                    return Err("攻城期间暂停办理城务。");
                }
                if let SiegeOrder::Tax(rate) = order {
                    if !matches!(rate, 10 | 15 | 20 | 25) {
                        return Err("无效的税率。");
                    }
                    if rate == state.tax {
                        return Err("当前已是该税率。");
                    }
                    state.tax = rate;
                    save(&state, SiegeWrite::State).map_err(failed)?;
                    receipt.message = format!("沙巴克商铺税率已调整为 {rate}%。");
                } else {
                    let amount = state.treasury;
                    if amount == 0 {
                        return Err("沙巴克尚无可提取的税金。");
                    }
                    let mut guild = guild.clone();
                    guild.gold = guild.gold.checked_add(amount).ok_or("行会资金已达上限。")?;
                    state.treasury = 0;
                    save(&state, SiegeWrite::Guild(&guild)).map_err(failed)?;
                    receipt.message = format!("沙巴克税金 {amount} 已转入行会。");
                    self.guilds.publish(guild.clone());
                    receipt.transfer = Some((guild, amount));
                }
            }
        }
        let siege = self.sabuk.as_mut().unwrap();
        siege.state = state;
        Ok(receipt)
    }
}
