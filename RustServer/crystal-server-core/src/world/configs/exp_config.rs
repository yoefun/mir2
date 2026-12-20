use once_cell::sync::Lazy;
use std::collections::HashMap;
use std::path::Path;

use crate::world::content;

const MAX_LEVEL: u16 = 500;

/// Experience table for normal characters, loaded from ExpList.ini.
/// Index 0 corresponds to Level 1, mirroring C# Settings.ExperienceList.
pub static EXP_TABLE: Lazy<Vec<i64>> = Lazy::new(|| load_exp_table(Path::new("./Configs/ExpList.ini")));

/// Get a shared reference to the global experience table.
pub fn exp_table() -> &'static Vec<i64> {
    &EXP_TABLE
}

/// Convenience helper to get MaxExperience for a given level.
pub fn max_experience_for_level(level: u16) -> i64 {
    if level == 0 || level > MAX_LEVEL {
        return 0;
    }
    // Vec index is level - 1.
    *EXP_TABLE.get(level as usize - 1).unwrap_or(&0)
}

fn load_exp_table(path: &Path) -> Vec<i64> {
    // Parse the ini once into a map of Level -> value, then simulate the
    // C# LoadEXP loop where missing entries fall back to the previous
    // level's required experience.
    let mut level_values: HashMap<u16, i64> = HashMap::new();

    if let Ok(text) = content::read_to_string(path) {
        let mut current_section: Option<String> = None;
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with(';') || line.starts_with('#') {
                continue;
            }

            if line.starts_with('[') && line.ends_with(']') {
                let name = &line[1..line.len() - 1];
                current_section = Some(name.to_string());
                continue;
            }

            let mut parts = line.splitn(2, '=');
            let key = parts.next().unwrap_or("").trim();
            let value = parts.next().unwrap_or("").trim();
            if key.is_empty() {
                continue;
            }

            if let Some(section) = &current_section {
                if section == "Exp" {
                    if let Some(lvl_str) = key.strip_prefix("Level") {
                        if let Ok(lvl) = lvl_str.parse::<u16>() {
                            if let Ok(v) = value.parse::<i64>() {
                                level_values.insert(lvl, v);
                            }
                        }
                    }
                }
            }
        }
    }

    // 从仓库根目录和打包目录启动时没有 ./Configs。使用配套 ExpList.ini 的默认曲线，
    // 避免缺文件时每级只需 100 经验。自定义 INI 仍按 C# 规则沿用上一项。
    if level_values.is_empty() {
        const FIRST: [i64; 61] = [100, 200, 300, 400, 600, 900, 1_200, 1_700, 2_500, 6_000, 8_000, 10_000, 15_000, 30_000, 40_000, 50_000, 70_000, 100_000, 120_000, 140_000, 250_000, 300_000, 350_000, 400_000, 500_000, 700_000, 1_000_000, 1_400_000, 1_800_000, 2_000_000, 2_400_000, 2_800_000, 3_200_000, 3_600_000, 4_000_000, 4_800_000, 5_600_000, 8_200_000, 9_000_000, 12_000_000, 16_000_000, 30_000_000, 50_000_000, 80_000_000, 120_000_000, 160_000_000, 200_000_000, 250_000_000, 300_000_000, 350_000_000, 400_000_000, 480_000_000, 560_000_000, 640_000_000, 740_000_000, 840_000_000, 950_000_000, 1_000_000_000, 1_200_000_000, 1_350_000_000, 1_500_000_000];
        return (1..=MAX_LEVEL).map(|lvl| FIRST.get(usize::from(lvl - 1)).copied()
            .unwrap_or_else(|| (i64::from(lvl) - 46) * 100_000_000)).collect();
    }
    let mut table = Vec::with_capacity(MAX_LEVEL as usize);
    // C# default starting value when reading ExpList.ini.
    let mut last: i64 = 100;
    for lvl in 1..=MAX_LEVEL {
        if let Some(&v) = level_values.get(&lvl) {
            last = v;
        }
        table.push(last);
    }

    table
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_ini_uses_supplied_exp_curve() {
        let t=load_exp_table(Path::new("missing/config/ExpList.ini"));
        assert_eq!(t.len(),500);
        assert_eq!((t[0],t[1],t[6],t[39],t[61],t[499]),(100,200,1200,12_000_000,1_600_000_000,45_400_000_000));
        assert!(t.windows(2).all(|w|w[0]<w[1]));
    }
}
