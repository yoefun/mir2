//! Shared/BaseStats.cs 的 BaseStats(BinaryReader)。保留原始包接口供透明转发。
use super::SBaseStatsInfo;
use crate::{
    io::{read_f32_le, read_i32_le},
    item_types::StatsMap,
};
use std::io::{self, Read};

#[derive(Debug, Clone)]
pub struct BaseStatData {
    pub stat: u8,
    pub formula: u8,
    pub base: i32,
    pub gain: f32,
    pub gain_rate: f32,
    pub max: i32,
}

#[derive(Debug, Clone)]
pub struct BaseStatsData {
    pub job: u8,
    pub rules: Vec<BaseStatData>,
    pub caps: StatsMap,
}

impl SBaseStatsInfo {
    pub fn read_rules(mut payload: &[u8]) -> io::Result<BaseStatsData> {
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "基础属性配置无效");
        let mut job = [0];
        payload.read_exact(&mut job)?;
        let count = read_i32_le(&mut payload)?;
        if !(0..=256).contains(&count) || payload.len() < count as usize * 18 + 4 {
            return Err(invalid());
        }
        let mut rules = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let mut ids = [0; 2];
            payload.read_exact(&mut ids)?;
            let rule = BaseStatData {
                stat: ids[0],
                formula: ids[1],
                base: read_i32_le(&mut payload)?,
                gain: read_f32_le(&mut payload)?,
                gain_rate: read_f32_le(&mut payload)?,
                max: read_i32_le(&mut payload)?,
            };
            if rule.formula > 3 || !rule.gain.is_finite() || !rule.gain_rate.is_finite() {
                return Err(invalid());
            }
            rules.push(rule);
        }
        let caps = StatsMap::decode(&mut payload)?;
        if !payload.is_empty() {
            return Err(invalid());
        }
        Ok(BaseStatsData {
            job: job[0],
            rules,
            caps,
        })
    }
}

#[test]
fn base_stat_fields_match_binary_writer_and_reject_partial_rules() {
    // 法师，MP，Mana，基础 15，成长 0.5，修正 -1，最大 100，魔法躲避上限 2。
    let data: [u8; 32] = [
        1, 1, 0, 0, 0, 13, 1, 15, 0, 0, 0, 0, 0, 0, 63, 0, 0, 128, 191, 100, 0, 0, 0, 1, 0, 0, 0,
        30, 2, 0, 0, 0,
    ];
    let parsed = SBaseStatsInfo::read_rules(&data).unwrap();
    let rule = &parsed.rules[0];
    assert_eq!((parsed.job, rule.stat, rule.formula), (1, 13, 1));
    assert_eq!(
        (rule.base, rule.gain, rule.gain_rate, rule.max),
        (15, 0.5, -1., 100)
    );
    assert_eq!(parsed.caps.entries, [(30, 2)]);
    for i in 0..data.len() {
        assert!(SBaseStatsInfo::read_rules(&data[..i]).is_err());
    }
    for (offset, value) in [
        (1, i32::MAX),
        (1, -1),
        (23, i32::MAX),
        (11, f32::NAN.to_bits() as i32),
        (15, f32::INFINITY.to_bits() as i32),
    ] {
        let mut bad = data;
        bad[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        assert!(SBaseStatsInfo::read_rules(&bad).is_err());
    }
    let mut extra = data.to_vec();
    extra.push(0);
    assert!(SBaseStatsInfo::read_rules(&extra).is_err());
}
