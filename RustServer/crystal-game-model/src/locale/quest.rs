//! 匹配任务编号、段、行号和原文，避免不同导出或已汉化脚本套错文本。
use super::*;
type Key = (i32, &'static str, i32);
type Lines = HashMap<Key, Line>;

struct Line {
    original: &'static str,
    legacy: &'static str,
    translated: String,
}

impl Line {
    fn matches(&self, source: &str) -> bool {
        let input = source.trim();
        !input.is_empty() && (input == self.original || input == self.legacy)
    }
}

fn classic_lines() -> impl Iterator<Item = (Key, &'static str)> {
    include_str!("../../../assets/zh-CN/QuestLines.csv")
        .lines()
        .skip(1)
        .map(|row| {
            let mut parts = row.splitn(4, ';');
            let id = parts.next()?.parse().ok()?;
            let section = parts.next()?;
            let index = parts.next()?.parse().ok()?;
            Some(((id, section, index), parts.next()?))
        })
        .map(|row| row.expect("任务汉化表格式无效"))
}

fn translations() -> &'static Lines {
    static DATA: OnceLock<Lines> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut terms = include_str!("../../../assets/zh-CN/QuestTerms.csv")
            .lines()
            .skip(1)
            .filter_map(|row| row.split_once(';'))
            .collect::<Vec<_>>();
        terms.sort_unstable_by_key(|(name, _)| std::cmp::Reverse(name.len()));
        let mut lines = Lines::new();
        let mut classic: HashMap<_, _> = classic_lines().collect();
        for row in include_str!("../../../../docs/translations/quest_details_translation.csv")
            .lines()
            .skip(1)
        {
            let mut fields = row.splitn(7, ';');
            let Some(id) = fields.next().and_then(|s| s.parse::<i32>().ok()) else {
                continue;
            };
            let Some(kind) = fields.nth(2) else { continue };
            let Some(index) = fields.next().and_then(|s| s.parse().ok()) else {
                continue;
            };
            let (Some(src), Some(zh)) = (fields.next(), fields.next()) else {
                continue;
            };
            let key = (id, kind, index);
            let translated = if let Some(text) = classic.remove(&key) {
                text.to_owned()
            } else {
                if zh.trim().is_empty() {
                    continue;
                }
                let mut label = strip_markup(zh);
                for &(name, value) in &terms {
                    if label.contains(name) {
                        label = label.replace(name, value);
                    }
                }
                label
                    .replace("按 \"H\" 键查看帮助", "按 Q 键查看任务")
                    .replace("般若岛", "苍月岛")
            };
            lines.insert(
                key,
                Line {
                    original: src.trim(),
                    legacy: zh.trim(),
                    translated,
                },
            );
        }
        lines
    })
}

/// 数据库有英文及部分预翻译两种版本。只有旧库的已知提示可替换成交付 NPC 的实际位置。
pub fn known_quest_destination(id: i32, src: &str) -> bool {
    translations()
        .get(&(id, "GotoMessage", 0))
        .is_some_and(|line| line.matches(src))
}

/// 调查任务和脚本文字同时匹配，避免同号自定义标志被替换。
pub fn quest_flag(id: i32, number: i32, message: &str) -> &str {
    match (id, number, message) {
        (105, 524, "Find the LostSouls Body") => "寻找迷失灵魂的遗骸",
        (111, 521, "Find the WierdPillar") => "调查古怪石柱",
        (111, 522, "Find the StrangePillar") => "调查奇怪石柱",
        (111, 523, "Find the MysteriousPillar") => "调查神秘石柱",
        (135, 525, "Find the Stone in Stone Temple") => "调查石墓中的神秘石像",
        _ => message,
    }
}

pub fn quest_line(id: i32, kind: &'static str, index: usize, src: &str) -> String {
    if let Some(line) = translations().get(&(id, kind, index as i32)) {
        if line.matches(src) {
            return line.translated.clone();
        }
    }
    strip_markup(src)
}

/// 去掉 C# 客户端专用的颜色标记，保留内容、坐标和不完整标记。
pub fn strip_markup(mut text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    while let Some((left, rest)) = text.split_once('{') {
        out.push_str(left);
        let Some((span, next)) = rest.split_once('}') else {
            out.push('{');
            out.push_str(rest);
            return out;
        };
        if let Some((visible, _)) = span.rsplit_once('/') {
            out.push_str(visible);
        } else {
            out.push('{');
            out.push_str(span);
            out.push('}');
        }
        text = next;
    }
    out.push_str(text);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn classic_lines_match_both_source_encodings_and_preserve_custom_quests() {
        let mut unique = std::collections::HashSet::new();
        for (key, text) in classic_lines() {
            assert!(unique.insert(key), "重复的任务行 {key:?}");
            let line = &translations()[&key];
            assert!(!text.trim().is_empty() && !text.contains("占位"), "{key:?}");
            assert_eq!(line.translated, text);
            let get = |s| quest_line(key.0, key.1, key.2 as usize, s);
            assert_eq!(get(line.original), text, "原文 {key:?}");
            if !line.legacy.is_empty() {
                assert_eq!(get(line.legacy), text, "旧译 {key:?}");
            }
            assert_eq!(get("自编内容"), "自编内容");
            assert_eq!(get(text), text);
        }
        assert!(known_quest_destination(1, "Deliver Leaves to CraftsLady"));
        assert!(known_quest_destination(1, "把树叶送到 CraftsLady 那里。"));
        assert!(!known_quest_destination(1, "把树叶交给村长"));
        assert!(!known_quest_destination(1, ""));
        assert_eq!(
            quest_flag(111, 522, "Find the StrangePillar"),
            "调查奇怪石柱"
        );
        assert_eq!(quest_flag(111, 522, "自编目标"), "自编目标");
        assert_eq!(
            quest_flag(1, 522, "Find the StrangePillar"),
            "Find the StrangePillar"
        );
    }

    #[test]
    fn quest_targets_match_the_monster_label_including_plural_forms() {
        let monsters: HashMap<_, _> = monster_labels().map(|(_, en, _, zh)| (en, zh)).collect();
        for row in include_str!("../../../assets/zh-CN/QuestTerms.csv")
            .lines()
            .skip(1)
        {
            let (term, zh) = row.split_once(';').unwrap();
            let base = term
                .strip_suffix("'s")
                .or_else(|| term.strip_suffix('s'))
                .unwrap_or(term);
            if let Some(&title) = monsters.get(term).or_else(|| monsters.get(base)) {
                assert_eq!(zh, title, "{term}");
            }
        }
        let src = "Kill {SpiderBat/Crimson} and collect 20 {BatPoison/LightSteelBlue}.";
        let label = quest_line(129, "TaskDescription", 0, src);
        assert!(
            label.contains("月魔蜘蛛") && !label.contains("SpiderBat"),
            "{label}"
        );
    }

    #[test]
    fn detail_substitution_preserves_changed_and_chinese_sources() {
        let src = "Transport {CannibalLeaves/LightSteelBlue} to {CraftLady/LimeGreen}";
        let zh = quest_line(1, "TaskDescription", 0, src);
        assert!(
            zh.contains("食人花叶") && zh.contains("工艺师") && !zh.contains('{'),
            "{zh}"
        );
        assert_eq!(
            quest_line(1, "TaskDescription", 0, "前往{比奇/Red}"),
            "前往比奇"
        );
        assert_eq!(quest_line(1, "TaskDescription", 0, "Changed"), "Changed");
        assert_eq!(strip_markup("你好 {123:45} {残缺"), "你好 {123:45} {残缺");
    }
}
