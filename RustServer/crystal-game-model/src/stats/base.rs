//! Shared/BaseStats.cs 使用单精度浮点计算，在套用上限后截去小数。
use super::{Stat, Stats};

#[derive(Copy, Clone, Debug)]
pub enum StatFormula {
    Health,
    Mana,
    Weight,
    Stat,
}

#[derive(Copy, Clone, Debug)]
pub struct BaseStatConfig {
    pub stat: Stat,
    pub formula: StatFormula,
    pub base: i32,
    pub gain: f32,
    pub gain_rate: f32,
    pub max: i32,
}

impl BaseStatConfig {
    pub fn calculate(&self, job: u8, level: u16) -> i32 {
        if self.gain == 0.0 {
            return self.base;
        }

        let lvl = level as f32;
        let gain = self.gain;
        let gain_rate = self.gain_rate;
        let max_cap = if self.max > 0 {
            self.max as f32
        } else {
            i32::MAX as f32
        };

        let raw = match self.formula {
            StatFormula::Health => match job {
                0 => self.base as f32 + ((lvl / gain) + gain_rate + (lvl / 20.0)) * lvl,
                _ => self.base as f32 + ((lvl / gain) + gain_rate) * lvl,
            },
            StatFormula::Mana => match job {
                1 => self.base as f32 + (((lvl / gain) + 2.0) * 2.2 * lvl) + (lvl * gain_rate),
                2 => (self.base as f32 + (lvl / gain) * 2.2 * lvl) + (lvl * gain_rate),
                _ => self.base as f32 + (lvl * gain) + (lvl * gain_rate),
            },
            StatFormula::Weight => self.base as f32 + ((lvl / gain) * lvl),
            StatFormula::Stat => self.base as f32 + (lvl / gain),
        };

        let clamped = raw.min(max_cap);
        clamped as i32
    }
}

pub fn for_level(rules: &[BaseStatConfig], class: u8, level: u16) -> Stats {
    let mut stats = Stats::default();
    for rule in rules {
        let value = rule.calculate(class, level);
        if value != 0 {
            stats.set(rule.stat, value);
        }
    }
    stats
}
