use super::{Book, Response};
use crate::world::WorldProvider;
use crystal_game_model::{
    classic,
    locale::{choice_caption, dialogue_line, dialogue_text},
};
use std::collections::HashSet;

impl Book {
    fn text(&mut self, key: &str, value: &str) {
        self.replace_lines(key, value.lines().map(String::from).collect());
    }

    pub(super) fn classic_pages(&mut self, lines: &[String]) {
        // 用原文件名和标志行匹配随库的英文脚本，保留用户自行汉化的对话。
        let file = self.file.replace('\\', "/").to_ascii_lowercase();
        let file = file.trim_end_matches(".txt");
        let name = file.rsplit('/').next().unwrap_or("");
        let has = |s: &str| lines.iter().any(|line| line.trim().eq_ignore_ascii_case(s));
        if let Some(section) = translated_pages().get(file) {
            if has(section.anchor) {
                for (key, value) in &section.pages {
                    self.text(key, value);
                }
            }
        }
        // Jev 的三根石柱误判了前置任务 110，石墓石像用 COMPLETE 检查正在进行的 135。
        // 只有已经接到对应目标的玩家会改变进度。此处不会开放古代副本。
        let mark = match file {
            "mongchonprovince/wierdpillar" => Some((521, "石柱上留有一行模糊的刻痕。")),
            "mongchonprovince/strangepillar" => Some((522, "触碰石柱时，脚下传来微弱的震动。")),
            "mongchonprovince/mysteriouspillar" => Some((523, "石柱背后的纹路指向一条密道。")),
            "mongchonprovince/ashes" => Some((524, "灰烬下埋着迷失灵魂的遗骸。")),
            "mongchonprovince/stonetemple/stone" => Some((525, "石墓深处的石像上刻着古老的符号。")),
            _ => None,
        };
        if let Some((number, text)) = mark.filter(|&(n, _)| has(&format!("SET [{n}] 1"))) {
            self.marker(number, text);
        }
        // 原库孤独老人脚本的星期拼写有误，且 MOVE 写在无条件 SAY 的 ELSE 分支。
        // 以 NPC 可见日程为准，服务端在每次点选时都检查开放时间与距离。
        if file == "serpentvalley/connectionpath/mysteriousyu"
            && has("MOVE M001")
            && has("DAYOFWEEK SATURADAY")
        {
            self.text("@MAIN","这条通道通往未知暗殿。\n暗殿里的怪物真假难辨，进洞前请备好回城卷。\n<进入未知暗殿/@TalkWith_4> <离开/@Exit>");
            self.entrance("@TALKWITH_4", "M001");
        }
        let guide = name == "mirguide" && has("Welcome to the Mir world.");
        if guide {
            self.text("@MAIN-1","欢迎来到玛法大陆。想先了解什么？\n<基本操作/@Basic> <战斗与技能/@Combat> <练级地点/@Hunting> <三职业技能/@HelpBooks>");
            self.text("@BASIC","左键行走或交谈，右键跑步。\n方向键或 WASD 移动，按住 Shift 加速。\nB 背包　C 人物　Q 任务　M 地图\nT 社交　G 行会　O 设置　N 姓名\n<返回/@Main>");
            self.text("@COMBAT","按空格攻击，按住 Shift 左键强制攻击。\n从背包使用与职业、等级相符的技能书。\n按 V 选择技能，再按 F1 至 F8 绑定。\nTab 拾取，H 采集，数字 1 至 6 使用物品。\n<三职业技能/@HelpBooks> <返回/@Main>");
            self.text("@HUNTING","初出村庄可先找鸡、鹿和稻草人练手。\n学会基础技能后可进入骷髅洞和矿区。\n实力足够后再与伙伴同闯沃玛、祖玛寺庙。\n<返回/@Main>");
        }
        if guide
            || (self.has_page("@HELPBOOKS") && has("What kind of Books are you interested in?"))
        {
            self.text("@HELPBOOKS","请选择职业，查看修炼各级技能所需的人物等级。\n<战士/@War1> <法师/@Wiz1> <道士/@Tao1> <返回/@Main>");
            for (class, prefix) in ["WAR", "WIZ", "TAO"].iter().enumerate() {
                let mut skills: Vec<_> = (0..=255)
                    .filter_map(classic::skill)
                    .filter(|s| s.class as usize == class)
                    .collect();
                skills.sort_by_key(|s| s.levels[0]);
                let total = skills.len().div_ceil(6);
                for (page, chunk) in skills.chunks(6).enumerate() {
                    let mut menu: Vec<_> = chunk
                        .iter()
                        .map(|s| {
                            let [a, b, c] = s.levels;
                            format!("{}　{a} / {b} / {c} 级", s.name)
                        })
                        .collect();
                    if page > 0 {
                        menu.push(format!("<上一页/@{prefix}{page}>"))
                    }
                    if page + 1 < total {
                        menu.push(format!("<下一页/@{prefix}{}>", page + 2))
                    }
                    menu.push("<返回职业选择/@HELPBOOKS>".into());
                    self.replace_lines(&format!("@{prefix}{}", page + 1), menu);
                }
            }
        }
        if self.has_page("@CANDLE") && self.has_page("@DUNGEONESCAPE") && has("from monsters only")
        {
            self.text("@ASK","想了解哪种杂货？\n<蜡烛/@Candle> <地牢逃脱卷/@DungeonEscape> <随机传送卷/@RandomTeleport> <修复油/@RepairOil> <回城卷/@TownTeleport> <返回/@Main>");
            self.text("@CANDLE", "蜡烛能在黑暗的洞穴中照亮周围。\n<返回/@Ask>");
            self.text(
                "@DUNGEONESCAPE",
                "地牢逃脱卷能让你离开险地，回到村镇附近。\n<返回/@Ask>",
            );
            self.text(
                "@RANDOMTELEPORT",
                "随机传送卷能把你送到本层地图的另一处。\n部分地图禁止使用。\n<返回/@Ask>",
            );
            self.text("@REPAIROIL", "修复油可恢复手中武器的持久度。\n<返回/@Ask>");
            self.text(
                "@TOWNTELEPORT",
                "回城卷可以把你送回最近绑定的城镇。\n<返回/@Ask>",
            );
        }
        if self.has_page("@MEATHELP")
            && has("To get meat from any of the above, first of all kill the animal.")
        {
            self.text("@MEATHELP","击倒鸡、鹿等动物后，站在尸体旁边。\n将鼠标指向尸体，按 H 采集。\n带上鲜肉来找我就能出售。\n<返回/@Main>");
        }
        if self.has_page("@MBIND") && self.has_page("@GBBUNDLE") && has("Tell me your wishes.") {
            self.text("@MBIND","金条兑换手续费为 2000 金币。\n金砖兑换手续费为 10000 金币。\n<兑换金条/@GBar> <兑换金砖/@GBBundle> <返回/@Main>");
        }
        if self.has_page("@BRDMOVE") && has("Passengers, Please board the ship.") {
            self.text("@MAIN",if file.starts_with("prajnaisland/"){
                "客船即将开往比奇，船资 2000 金币。\n<乘船前往比奇/@BrdMove>"
            }else{
                "客船即将开往苍月岛，船资 2000 金币。\n<乘船前往苍月岛/@BrdMove> <打听消息/@TalkPI>"
            });
            self.text("@TALKPI","苍月岛的三座洞窟中盘踞着凶恶的妖魔。\n岛上百姓正盼着勇士们前来相助。\n<返回/@Main>");
        }
        if self.has_page("@TELE") && has("My service fee is 2000 gold.") {
            self.text(
                "@MAIN-1",
                "我可以护送你前往各地，路费为 2000 金币。\n<选择目的地/@Tele>",
            );
        }
    }

    pub fn visible_page(
        &self,
        result: &Response,
        db: &impl WorldProvider,
    ) -> (Vec<String>, HashSet<String>) {
        let mut keys = HashSet::new();
        let mut lines = Vec::new();
        for line in &result.lines {
            if [
                "<$PARCELAMOUNT>",
                "<$BELT>",
                "<$BOOTS>",
                "<$MOUNT>",
                "<$MOUNTLOYALTY>",
            ]
            .iter()
            .any(|mark| line.contains(mark))
            {
                continue;
            }
            let (body, buttons) = dialogue_line(line);
            if buttons.is_empty() {
                if !body.is_empty() && !body.starts_with("---") {
                    lines.push(dialogue_text(&body).to_string())
                }
                continue;
            }
            // Jev 常把英文按钮嵌进半句话。中文用完整操作名，避免留下词尾和分隔符。
            if !body.is_ascii() && !body.is_empty() {
                lines.push(body)
            }
            for (caption, key) in buttons {
                let key = key.to_ascii_uppercase();
                // 这些调查内容仅推动 Jev 的古代层扩展任务，没有经典版任务目标。
                if key == "@INFORMATION"
                    && self.checks_quest(&key, 152)
                    && db.get_quest_info(152).is_none()
                {
                    continue;
                }
                if key == "@TALK"
                    && (self.has_page("@LANG")
                        || self.has_page("@LISTEN")
                        || self.has_page("@EMPEROR"))
                    && db.get_quest_info(154).is_none()
                {
                    continue;
                }
                if classic::blocked_command(&key)
                    || (!self.has_page(&key) && !matches!(key.as_str(), "@EXIT" | "@CLOSE"))
                    || self
                        .destinations(&key)
                        .any(|file| db.get_map_info_by_file_name(file).is_none())
                {
                    continue;
                }
                if matches!(key.as_str(), "@BUY" | "@BUYNEW")
                    && !self
                        .goods
                        .iter()
                        .any(|(name, _)| db.get_item_info_by_name(name).is_some())
                {
                    continue;
                }
                if !keys.insert(key.clone()) {
                    continue;
                }
                lines.push(format!("<{}/{key}>", choice_caption(&caption, &key)));
            }
        }
        if result.exchange.is_some() {
            lines.push("兑换成功，请清点金币。".into());
        }
        if lines.is_empty() && result.key == "@MAIN" {
            lines.push("旅途辛苦了。".into())
        }
        (lines, keys)
    }
}

struct Section {
    anchor: &'static str,
    pages: Vec<(&'static str, String)>,
}

fn translated_pages() -> &'static std::collections::HashMap<&'static str, Section> {
    use std::{collections::HashMap, sync::OnceLock};
    // 中文页按文件名和标志行对应 Jev 版本，只读取对话和链接。
    static DATA: OnceLock<HashMap<&str, Section>> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut output = HashMap::new();
        let mut current = None;
        for line in include_str!("../../../../assets/zh-CN/NpcPages.txt").lines() {
            let Some((key, value)) = line.split_once('|') else {
                continue;
            };
            if key.starts_with('@') {
                if let Some(section) = current.as_deref_mut() {
                    let section: &mut Section = section;
                    section.pages.push((key, value.replace('|', "\n")));
                }
            } else {
                current = Some(output.entry(key).or_insert(Section {
                    anchor: value,
                    pages: vec![],
                }));
            }
        }
        output
    })
}
