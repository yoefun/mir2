//! 经典沙巴克只启用皇宫争夺。使用服务器日历排期，存档用 UTC 毫秒，客户端统一显示北京时间。
use crate::{conquest::ConquestInfo, guild::GuildId};
use chrono::{DateTime, FixedOffset, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Battle {
    pub challenger: GuildId,
    pub defender: Option<GuildId>,
    pub start_ms: i64,
    pub end_ms: i64,
}

pub(super) const HOUR: i64 = 3_600_000;
fn beijing() -> FixedOffset {
    FixedOffset::east_opt(8 * 3600).unwrap()
}

impl Battle {
    pub(super) fn application(
        now: i64,
        challenger: GuildId,
        defender: Option<GuildId>,
    ) -> Option<Self> {
        let today = DateTime::<Utc>::from_timestamp_millis(now)?
            .with_timezone(&beijing())
            .date_naive();
        let start = today
            .checked_add_days(chrono::Days::new(2))?
            .and_hms_opt(20, 0, 0)?
            .and_local_timezone(beijing())
            .single()?
            .timestamp_millis();
        Some(Self {
            challenger,
            defender,
            start_ms: start,
            end_ms: start.checked_add(3 * HOUR)?,
        })
    }

    pub fn date(self) -> String {
        DateTime::<Utc>::from_timestamp_millis(self.start_ms)
            .map(|d| {
                d.with_timezone(&beijing())
                    .format("%Y年%m月%d日 20:00 至 23:00")
                    .to_string()
            })
            .unwrap_or_default()
    }
    pub fn active(self, now: i64) -> bool {
        (self.start_ms..self.end_ms).contains(&now)
    }
    pub fn participant(self, id: GuildId) -> bool {
        self.challenger == id || self.defender == Some(id)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiegeState {
    pub owner: Option<GuildId>,
    pub battle: Option<Battle>,
    pub tax: u8,
    pub treasury: u32,
}

impl SiegeState {
    pub(super) fn valid(&self) -> bool {
        matches!(self.tax, 0 | 10 | 15 | 20 | 25)
            && self.battle.is_none_or(|b| {
                b.end_ms.checked_sub(b.start_ms) == Some(3 * HOUR)
                    && b.defender != Some(b.challenger)
                    && self.owner.is_none_or(|id| b.participant(id))
                    && !b.date().is_empty()
            })
    }
}

/// 战场尺寸与门点来自导入的 ConquestInfo，按经典时长版规则覆盖 Jev 的演示时段。
#[derive(Debug, Clone)]
pub(crate) struct Sabuk {
    pub layout: ConquestInfo,
    pub state: SiegeState,
    pub started: bool,
    pub next_check: i64,
}

impl Sabuk {
    pub(crate) fn new(layout: ConquestInfo) -> Self {
        Self {
            layout,
            state: SiegeState::default(),
            started: false,
            next_check: 0,
        }
    }
    pub(crate) fn contains(&self, map: i32, x: i32, y: i32) -> bool {
        let c = &self.layout;
        if map == c.palace_index || c.extra_maps.contains(&map) {
            return true;
        }
        map == c.map_index
            && (c.full_map
                || x.abs_diff(c.location_x).max(y.abs_diff(c.location_y)) <= u32::from(c.size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_beijing_calendar_days_cross_month_and_midnight_without_changing_the_three_hour_window() {
        let just_before = DateTime::parse_from_rfc3339("2024-02-28T15:59:59.999Z")
            .unwrap()
            .timestamp_millis();
        for (now, day) in [
            (just_before, "2024年03月01日"),
            (just_before + 1, "2024年03月02日"),
        ] {
            let battle = Battle::application(now, GuildId(1), None).unwrap();
            assert_eq!(battle.date(), format!("{day} 20:00 至 23:00"));
            assert!(!battle.active(battle.start_ms - 1));
            assert!(battle.active(battle.start_ms));
            assert!(battle.active(battle.end_ms - 1));
            assert!(!battle.active(battle.end_ms));
        }
    }
}
