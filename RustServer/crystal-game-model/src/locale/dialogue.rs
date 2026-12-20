//! 一行对话允许多个链接、双层尖括号、颜色后缀和普通占位符。
//! 返回正文与原始指令。汉化永远只替换正文和按钮标题。
use super::{strip_markup, HashMap, OnceLock};

pub fn dialogue_line(line: &str) -> (String, Vec<(String, String)>) {
    let value = strip_markup(line).replace("<<", "<").replace(">>", ">");
    let mut rest = value.as_str();
    let mut body = String::new();
    let mut links = Vec::new();
    while let Some((prefix, after)) = rest.split_once('<') {
        let Some((entry, tail)) = after.split_once('>') else {
            break;
        };
        body.push_str(prefix);
        rest = tail;
        if let Some((label, cmd)) = entry.split_once('/') {
            let cmd = cmd
                .split('/')
                .next()
                .unwrap_or("")
                .trim()
                .trim_start_matches('@');
            if !cmd.is_empty() && !cmd.contains(char::is_whitespace) && cmd.len() <= 29 {
                links.push((label.trim().into(), format!("@{cmd}")));
                continue;
            }
        }
        body.push('<');
        body.push_str(entry);
        body.push('>');
    }
    body.push_str(rest);
    (body.trim().to_string(), links)
}

pub fn dialogue_text(text: &str) -> &str {
    static DATA: OnceLock<HashMap<&str, &str>> = OnceLock::new();
    let table = DATA.get_or_init(|| {
        include_str!("../../../assets/zh-CN/NpcText.csv")
            .lines()
            .skip(1)
            .filter_map(|row| row.split_once(';'))
            .collect()
    });
    table
        .get(text.trim())
        .copied()
        .unwrap_or_else(|| text.trim())
}

pub fn choice_caption<'a>(caption: &'a str, key: &str) -> &'a str {
    if !caption.is_ascii() {
        return caption;
    }
    match key {
        "@BUY" | "@BUYNEW" => "购买物品",
        "@BUYSELL" | "@BUYSELLNEW" => "买卖物品",
        "@BUYBACK" => "回购物品",
        "@SELL" => "出售物品",
        "@REPAIR" => "普通修理",
        "@SREPAIR" => "特殊修理",
        "@REFINE" => "升级武器",
        "@REFINECHECK" => "检查武器",
        "@REFINECOLLECT" => "取回武器",
        "@STORAGE" => "存取物品",
        "@MBIND" => "兑换金币",
        "@GBAR" => "金条换取 998000 金币",
        "@GBBUNDLE" => "金砖换取 4990000 金币",
        "@TELE" => "选择目的地",
        "@BORDER" => "边界村",
        "@BICHONWALL" => "比奇城",
        "@SERPENT" => "毒蛇山谷",
        "@MUDWALL" => "盟重土城",
        "@TAOVILLAGE" => "白日门",
        "@CASTLEGI" => "封魔谷",
        "@CAMP" => "沃玛森林",
        "@BRDMOVE" if caption.contains("Bichon") => "乘船前往比奇",
        "@BRDMOVE" => "乘船前往苍月岛",
        "@TALKPI" => "苍月岛",
        "@TALK" => "打听消息",
        "@GO-WEAP" | "@WEAP" | "@WEAPON" => "武器店",
        "@GO-CLOTH" | "@CLOTH" | "@ARMOUR" => "服装店",
        "@GO-INN" | "@STORE" => "客栈",
        "@GO-ACCESS" | "@JEWEL" | "@ACCESS" => "首饰店",
        "@GO-POT" | "@POT" | "@REAGENT" => "药店",
        "@GO-PALACE" => "比奇皇宫",
        "@GO-BOOK" | "@BOOK" => "书店",
        "@GO-MEAT" => "肉铺",
        "@GO-HAIRDRESSER" => "理发店",
        "@PED" => "杂货店",
        "@CHIEF" => "村长家",
        "@MAIN" => "返回",
        "@MAIN-1" => "前往村镇商铺",
        "@EXIT" | "@CLOSE" => "离开",
        "@HELPBOOKS" => "查询技能",
        "@MEATHELP" => "如何割肉",
        "@ASK" => "了解详情",
        "@CREATEGUILD" => "建立行会",
        "@REQUESTWAR" => "行会宣战",
        "@REQUESTCASTLEWAR" => "申请攻城",
        "@BUILDGUILDEXP" => "建会条件",
        "@GUILDWAREXP" => "行会战规则",
        _ => dialogue_text(caption),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn coloured_links_and_placeholders_keep_separate_keys() {
        let (body, buttons) =
            dialogue_line("欢迎 {<$USERNAME>/Coral} <<前往/@Tele>> <英雄/@CreateHero/Green>");
        assert_eq!(body, "欢迎 <$USERNAME>");
        assert_eq!(
            buttons,
            [
                ("前往".into(), "@Tele".into()),
                ("英雄".into(), "@CreateHero".into())
            ]
        );
        assert!(crate::classic::blocked_command("@CreateHero/Green"));
        assert_eq!(
            choice_caption("To Prajna Island", "@BRDMOVE"),
            "乘船前往苍月岛"
        );
        assert_eq!(dialogue_text("这是一段自定义内容"), "这是一段自定义内容");
    }
}
