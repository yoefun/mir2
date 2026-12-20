//! 经典版使用的 NPCSegment 子集。启动时解析一次。每次呼叫只求值，不访问文件。
//! 直到整条分支（含 GOTO）通过检查，调用方才可应用其结果。
use crate::world::{SessionId, World, WorldProvider};
use std::collections::HashMap;

#[derive(Debug, Default)]
pub struct Book {
    pub file: String,
    pub goods: Vec<(String, u16)>,
    pub types: Vec<u8>,
    pages: HashMap<String, Vec<Segment>>,
}

#[derive(Debug, Default)]
struct Segment {
    tests: Vec<Test>,
    yes: Vec<Act>,
    no: Vec<Act>,
}

#[derive(Debug)]
enum Test {
    Number(String, String, i64),
    Item(String, i32),
    Quest(i32, bool),
    Random(u32),
    Unsupported,
}

#[derive(Debug)]
enum Act {
    Say(String),
    Go(String),
    Move(String, Option<(i32, i32)>),
    Fee(u32),
    Flag(usize),
    Take(String, u16),
    Pay(u32),
    End,
    Unsupported,
}

#[derive(Debug, Default, PartialEq)]
pub struct Response {
    pub key: String,
    pub lines: Vec<String>,
    pub destination: Option<(String, Option<(i32, i32)>)>,
    pub fee: u32,
    pub flags: Vec<usize>,
    pub exchange: Option<(String, u16, u32)>,
    /// 失败文本可以显示，不能同时打开被拒的服务。
    pub denied: bool,
}

impl Test {
    fn parse(line: &str) -> Option<Self> {
        let parts: Vec<_> = line.split_ascii_whitespace().collect();
        let name = parts.first()?.to_ascii_uppercase();
        Some(match (name.as_str(), parts.as_slice()) {
            ("CHECKPKPOINT" | "LEVEL" | "CHECKGOLD", [_, cmp, n]) => {
                Self::Number(name.clone(), cmp.to_string(), n.parse().ok()?)
            }
            ("RANDOM", [_, n]) => Self::Random(n.parse::<u32>().ok().filter(|v| *v != 0)?),
            ("CHECKITEM", [_, item, count]) => Self::Item(
                item.to_string(),
                count.parse::<i32>().ok().filter(|v| *v > 0)?,
            ),
            ("CHECKQUEST", [_, quest, mode]) => {
                Self::Quest(quest.parse().ok()?, mode.eq_ignore_ascii_case("ACTIVE"))
            }
            _ => return None,
        })
    }
}

impl Act {
    fn parse(line: &str) -> Option<Self> {
        let parts: Vec<_> = line.split_ascii_whitespace().collect();
        Some(
            match (
                parts.first()?.to_ascii_uppercase().as_str(),
                parts.as_slice(),
            ) {
                ("GOTO", [_, key]) => Self::Go(key.to_ascii_uppercase()),
                ("MOVE", [_, file, x, y]) => {
                    Self::Move(file.to_string(), Some((x.parse().ok()?, y.parse().ok()?)))
                }
                ("MOVE", [_, file]) => Self::Move(file.to_string(), None),
                ("TAKEGOLD", [_, gold]) => Self::Fee(gold.parse().ok()?),
                ("GIVEGOLD", [_, gold]) => Self::Pay(gold.parse().ok()?),
                ("TAKEITEM", [_, item, n]) => {
                    Self::Take(item.to_string(), n.parse::<u16>().ok().filter(|v| *v > 0)?)
                }
                ("SET", [_, flag, "1"]) => Self::Flag(
                    flag.strip_prefix('[')?
                        .strip_suffix(']')?
                        .parse::<usize>()
                        .ok()
                        .filter(|v| *v < 1999)?,
                ),
                ("BREAK" | "CLOSE", [_]) => Self::End,
                _ => return None,
            },
        )
    }
}

#[derive(Clone, Copy)]
enum Section {
    Other,
    Types,
    Trade,
    Check,
    Say(bool),
    Apply(bool),
}

impl Book {
    pub fn parse(file: &str, lines: &[String]) -> Self {
        use Section::*;
        let mut book = Self {
            file: file.to_string(),
            ..Default::default()
        };
        // Jev 两处录入差异，限制在原文件和原脚本语句，避免改变自定义收费。
        let name = file.replace('\\', "/").to_ascii_lowercase();
        let sabuk_potion = name == "mongchonprovince/sabukwall/potion";
        let no_fee = name == "bichonprovince/bichonwall/bichon_teleport2"
            && lines
                .windows(2)
                .any(|rows| rows[0].trim() == "MOVE 0 289 617" && rows[1].trim().is_empty());
        let mut page = None;
        let mut section = Other;
        for source in lines {
            let line = source.trim();
            let line = if sabuk_potion && line == "1[@MAIN]" {
                "[@MAIN]"
            } else {
                line
            };
            if line.is_empty() || line.starts_with(';') || line.starts_with("//") {
                continue;
            }
            if let Some(title) = line
                .strip_prefix('[')
                .and_then(|v| v.split_once(']').map(|p| p.0.trim().to_ascii_uppercase()))
            {
                page = None;
                section = match title.as_str() {
                    "TYPES" => Types,
                    "TRADE" => Trade,
                    s if s.starts_with('@') => {
                        page = Some(book.pages.entry(title).or_default());
                        Say(false)
                    }
                    _ => Other,
                };
                continue;
            }
            match section {
                Trade => {
                    // 过滤不支持的货物也不能重排索引，商品唯一号低 32 位沿用源行号。
                    let mut words = line.split_whitespace();
                    if let Some(name) = words.next() {
                        let count = words.next().and_then(|s| s.parse().ok()).unwrap_or(1);
                        book.goods.push((name.to_string(), count));
                    }
                    continue;
                }
                Types => {
                    if let Ok(n) = line.parse() {
                        book.types.push(n);
                    }
                    continue;
                }
                _ => {}
            }
            let Some(segments) = page.as_deref_mut() else {
                continue;
            };
            if line.starts_with('#') {
                section = match line.to_ascii_uppercase().as_str() {
                    "#IF" => {
                        segments.push(Segment::default());
                        Check
                    }
                    "#SAY" => Say(false),
                    "#ELSESAY" => Say(true),
                    "#ACT" => Apply(false),
                    "#ELSEACT" => Apply(true),
                    _ => {
                        // 不识别的控制指令不能让紧随的动作变成无条件动作。
                        segments.push(Segment {
                            tests: vec![Test::Unsupported],
                            ..Default::default()
                        });
                        Other
                    }
                };
                continue;
            }
            if segments.is_empty() {
                segments.push(Segment::default())
            }
            let segment = segments.last_mut().unwrap();
            match section {
                Check => segment
                    .tests
                    .push(Test::parse(line).unwrap_or(Test::Unsupported)),
                Say(other) | Apply(other) => {
                    let output = if other {
                        &mut segment.no
                    } else {
                        &mut segment.yes
                    };
                    if matches!(section, Say(_)) {
                        output.push(Act::Say(line.to_string()));
                    }
                    // 旧版英文 LOCALMESSAGE 由中文任务进度通知代替。
                    else if !line
                        .split_whitespace()
                        .next()
                        .is_some_and(|s| s.eq_ignore_ascii_case("LOCALMESSAGE"))
                    {
                        output.push(Act::parse(line).unwrap_or(Act::Unsupported));
                    }
                }
                _ => {}
            }
        }
        if no_fee {
            if let Some(segment) = book.pages.get_mut("@BORDER").and_then(|s| s.first_mut()) {
                if matches!(segment.yes.as_slice(),[Act::Move(file,Some((289,617)))] if file=="0")
                    && segment.no.is_empty()
                {
                    segment.yes.push(Act::Fee(2000));
                    segment.no.push(Act::Go("@GOLD".into()));
                }
            }
        }
        book.classic_pages(lines);
        book
    }

    pub(super) fn replace_lines(&mut self, key: &str, lines: Vec<String>) {
        self.pages.insert(
            key.to_string(),
            vec![Segment {
                yes: lines.into_iter().map(Act::Say).collect(),
                ..Default::default()
            }],
        );
    }

    pub(super) fn marker(&mut self, flag: usize, message: &str) {
        self.pages.insert(
            "@MAIN".into(),
            vec![Segment {
                yes: vec![Act::Flag(flag), Act::Say(message.into())],
                ..Default::default()
            }],
        );
    }

    pub(super) fn checks_quest(&self, key: &str, id: i32) -> bool {
        self.pages.get(key).is_some_and(|segments| {
            segments.iter().any(|s| {
                s.tests
                    .iter()
                    .any(|t| matches!(t,Test::Quest(value,_) if *value==id))
            })
        })
    }

    pub(super) fn entrance(&mut self, key: &str, file: &str) {
        self.pages.insert(
            key.to_owned(),
            vec![Segment {
                yes: vec![Act::Move(file.to_string(), None)],
                ..Default::default()
            }],
        );
    }

    pub fn has_page(&self, key: &str) -> bool {
        self.pages.contains_key(key)
    }

    pub fn destinations(&self, key: &str) -> impl Iterator<Item = &str> {
        self.pages
            .get(key)
            .into_iter()
            .flatten()
            .flat_map(|s| s.yes.iter().chain(&s.no))
            .filter_map(|action| {
                if let Act::Move(file, _) = action {
                    Some(file.as_str())
                } else {
                    None
                }
            })
    }

    pub fn resolve(&self, key: &str, facts: &Facts<'_>) -> Option<Response> {
        self.resolve_with(key, facts, |n| {
            rand::Rng::gen_ratio(&mut rand::thread_rng(), 1, n)
        })
    }

    /// 资源验收可固定随机分支，逐个核对多个落点。
    pub fn resolve_with(
        &self,
        key: &str,
        facts: &Facts<'_>,
        mut choose: impl FnMut(u32) -> bool,
    ) -> Option<Response> {
        let mut response = Response {
            key: key.to_ascii_uppercase(),
            ..Default::default()
        };
        let mut take = None;
        let mut pay = None;
        'pages: for _ in 0..16 {
            if crystal_game_model::classic::blocked_command(&response.key) {
                return None;
            }
            let segments = self.pages.get(&response.key)?;
            response.denied = false;
            'segments: for segment in segments {
                let mut allowed = true;
                for condition in &segment.tests {
                    allowed &= match condition {
                        Test::Random(n) => choose(*n),
                        _ => facts.matches(condition)?,
                    };
                }
                response.denied |= !allowed;
                let branch = if allowed { &segment.yes } else { &segment.no };
                for action in branch {
                    match action {
                        Act::Say(line) => response.lines.push(line.clone()),
                        Act::Go(page) => {
                            response.key.clone_from(page);
                            continue 'pages;
                        }
                        Act::Move(file, location) => {
                            if response
                                .destination
                                .replace((file.clone(), *location))
                                .is_some()
                            {
                                return None;
                            }
                        }
                        Act::Fee(cost) => response.fee = response.fee.checked_add(*cost)?,
                        Act::Flag(flag) => response.flags.push(*flag),
                        Act::Take(item, n) if take.is_none() => take = Some((item, *n)),
                        Act::Pay(amount) if pay.is_none() => pay = Some(*amount),
                        Act::End => break 'segments,
                        _ => return None,
                    }
                }
            }
            if response.fee > facts.gold || (response.fee != 0 && response.destination.is_none()) {
                return None;
            }
            if take.is_some() || pay.is_some() {
                let (name, count) = take?;
                if response.destination.is_some() || (facts.items)(name) < i32::from(count) {
                    return None;
                }
                response.exchange = Some((name.clone(), count, pay?));
            }
            return Some(response);
        }
        None // 缺少标签、循环跳转或超深嵌套均不得产生部分副作用。
    }
}

/// 只读取当前分支依赖的物品和任务，无需复制背包或整个任务日志。
pub struct Facts<'a> {
    pub gold: u32,
    pub pk: i32,
    pub level: u16,
    pub items: &'a dyn Fn(&str) -> i32,
    pub quest: &'a dyn Fn(i32, bool) -> bool,
}
impl Facts<'_> {
    fn matches(&self, test: &Test) -> Option<bool> {
        Some(match test {
            Test::Number(field, cmp, n) => {
                let value = match field.as_str() {
                    "LEVEL" => i64::from(self.level),
                    "CHECKGOLD" => i64::from(self.gold),
                    "CHECKPKPOINT" => i64::from(self.pk),
                    _ => return None,
                };
                match cmp.as_str() {
                    ">" => value > *n,
                    ">=" => value >= *n,
                    "<" => value < *n,
                    "<=" => value <= *n,
                    "=" | "==" => value == *n,
                    "!=" | "<>" => value != *n,
                    _ => return None,
                }
            }
            Test::Item(name, count) => (self.items)(name) >= *count,
            Test::Quest(id, active) => (self.quest)(*id, *active),
            Test::Random(_) | Test::Unsupported => return None,
        })
    }
}

impl<P: WorldProvider> World<P> {
    pub fn npc_response(
        &self,
        sid: SessionId,
        book: &Book,
        key: &str,
        gold: u32,
    ) -> Option<Response> {
        let p = self.players.get(&sid).filter(|p| !p.dead)?;
        book.resolve(
            key,
            &Facts {
                gold,
                pk: p.pk_points,
                level: p.level,
                items: &|name| self.player_item_count_by_name(sid, name),
                quest: &|id, active| {
                    if active {
                        p.quests.contains_key(&crate::quest::QuestId(id))
                    } else {
                        p.completed_quests.contains(&id)
                    }
                },
            },
        )
    }
}
