//! 匹配任务编号、段、行号和原文，避免不同导出或已汉化脚本套错文本。
use super::*;
type Lines = HashMap<(i32, &'static str, i32), (&'static str, String)>;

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
            if zh.trim().is_empty() {
                continue;
            }
            let mut label = strip_markup(zh);
            for &(name, value) in &terms {
                if label.contains(name) {
                    label = label.replace(name, value);
                }
            }
            label = label
                .replace("按 \"H\" 键查看帮助", "按 Q 键查看任务")
                .replace("般若岛", "苍月岛");
            lines.insert((id, kind, index), (src.trim(), label));
        }
        lines
    })
}

pub fn quest_line(id: i32, kind: &'static str, index: usize, src: &str) -> String {
    if let Some((orig, zh)) = translations().get(&(id, kind, index as i32)) {
        if *orig == src.trim() {
            return zh.clone();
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
