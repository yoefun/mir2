//! 任务列表与详情独立翻页，切换任务时不沿用上一项的奖励或正文位置。
use super::*;

const ROWS: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tone {
    Story,
    Goal,
    Reward,
}

fn lines<'a>(
    detail: &'a str,
    target: &'a str,
    progress: &'a [String],
    rewards: &'a str,
) -> Vec<(Tone, &'a str)> {
    let mut rows = Vec::new();
    let mut append = |tone, text: &'a str| {
        if !text.is_empty() {
            rows.extend(wrap_line(text, 50).into_iter().map(|row| (tone, row)));
        }
    };
    append(Tone::Story, detail);
    append(Tone::Goal, target);
    for task in progress {
        append(Tone::Goal, task);
    }
    append(Tone::Reward, rewards);
    rows
}

fn content(ui: &mut Ui, id: i32, page: usize, rows: &[(Tone, &str)]) {
    let total = rows.len().div_ceil(ROWS);
    let page = page.min(total.saturating_sub(1));
    if total > 1 {
        if page > 0 {
            ui.button(675., 124., 45., 26., "上页", Click::QuestPage(id, page - 1));
        }
        ui.center(
            720.,
            128.,
            61.,
            14.,
            MUTED,
            format!("{} / {}", page + 1, total),
        );
        if page + 1 < total {
            ui.button(781., 124., 45., 26., "下页", Click::QuestPage(id, page + 1));
        }
    }
    let mut top = 169.;
    let mut previous = None;
    for &(tone, line) in rows.iter().skip(page * ROWS).take(ROWS) {
        if previous.is_some_and(|before| before != tone) {
            top += 10.;
        }
        let color = match tone {
            Tone::Story => PAPER,
            Tone::Goal => JADE,
            Tone::Reward => GOLD,
        };
        ui.text(407., top, 425., 16., color, line);
        top += 23.;
        previous = Some(tone);
    }
}

pub(super) fn draw(ui: &mut Ui, front: &Front, play: &Play) {
    heading(ui, 160., 64., 704., 518., "任务日志");
    let social = &play.social;
    let mut available: Vec<_> = social
        .quests
        .iter()
        .filter(|(id, _)| play.quest_visible(**id))
        .collect();
    available.sort_by_key(|(id, _)| {
        (
            !social.ready.contains(id),
            !social.active.contains_key(id),
            **id,
        )
    });
    let total = available.len().div_ceil(9);
    let page = front.page.min(total.saturating_sub(1));
    ui.text(
        186.,
        129.,
        191.,
        15.,
        MUTED,
        format!(
            "进行中 {}  已完成 {}",
            social.active.len(),
            social.completed.len()
        ),
    );
    if available.is_empty() {
        ui.text(
            390.,
            211.,
            420.,
            16.,
            PAPER,
            "暂无任务，请与附近的村民交谈。",
        );
    }
    let visible = available
        .iter()
        .skip(page * 9)
        .take(9)
        .copied()
        .collect::<Vec<_>>();
    let current = front
        .quest
        .filter(|id| visible.iter().any(|(key, _)| *key == id))
        .or_else(|| visible.first().map(|(id, _)| **id));
    for (i, (id, quest)) in visible.into_iter().enumerate() {
        let state = if social.ready.contains(id) {
            "交 "
        } else if social.active.contains_key(id) {
            "● "
        } else {
            ""
        };
        ui.select(
            181.,
            165. + 38. * i as f32,
            199.,
            33.,
            &format!("{state}{}", brief(&quest.title, 10)),
            Click::Quest(*id),
            Some(*id) == current,
        );
    }
    pages(ui, 180., 530., page, total);
    let Some((id, q)) = current.and_then(|id| Some((id, social.quests.get(&id)?))) else {
        return;
    };
    let ready = social.ready.contains(&id);
    let active = social.active.contains_key(&id);
    let text = if ready && !q.on_complete.is_empty() {
        &q.on_complete
    } else if active && !q.on_return.is_empty() {
        &q.on_return
    } else {
        &q.detail
    };
    let item = |(key, count): &(i32, u16)| format!("{} ×{}", play.bag.name(*key), count);
    let fixed = q.fixed.iter().map(item).collect::<Vec<_>>().join("  ");
    let rewards = format!("奖励    经验 {}    金币 {}    {fixed}", q.exp, q.gold);
    let detail = text.join("");
    let target = q.tasks.join("");
    let progress = social
        .active
        .get(&id)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let rows = lines(&detail, &target, progress, rewards.trim_end());
    let page = front
        .quest_page
        .filter(|&(key, _)| key == id)
        .map_or(0, |(_, n)| n);
    let width = if rows.len() > ROWS { 260. } else { 421. };
    ui.text(407., 128., width, 20., GOLD, &q.title);
    content(ui, id, page, &rows);
    if !q.select.is_empty() {
        ui.text(407., 402., 425., 14., MUTED, "选择一件奖励");
        for (i, entry) in q.select.iter().enumerate().take(6) {
            ui.select(
                407. + (i % 3) as f32 * 143.,
                428. + (i / 3) as f32 * 34.,
                139.,
                31.,
                &brief(&item(entry), 11),
                Click::Reward(id, i),
                front.quest == Some(id) && front.reward == Some(i),
            );
        }
    }
    if active {
        ui.button(
            704.,
            517.,
            118.,
            33.,
            "放弃任务",
            Click::Play(Action::AbandonQuest(id)),
        );
        if ready && play.nearby.contains_key(&q.finish_npc) {
            let action = if q.select.is_empty() {
                Some(Action::FinishQuest(id))
            } else if q.select.len() == 1 {
                Some(Action::ChooseReward(id, 0))
            } else {
                front
                    .reward
                    .filter(|_| front.quest == Some(id))
                    .map(|n| Action::ChooseReward(id, n))
            };
            if let Some(action) = action {
                ui.picture_button(273, 412., 517., 92., 33., Click::Play(action));
            } else {
                ui.text(407., 525., 274., 14., GOLD, "请先选择奖励");
            }
        } else {
            ui.text(
                407.,
                525.,
                274.,
                14.,
                MUTED,
                if ready {
                    "请前往交付人身边"
                } else {
                    "任务进行中"
                },
            );
        }
    } else {
        ui.picture_button(
            270,
            412.,
            517.,
            92.,
            33.,
            Click::Play(Action::AcceptQuest(id)),
        );
    }
}

#[test]
fn long_journal_has_separate_pages_for_progress_and_rewards_without_truncation() {
    let description = "石柱旁的线索。".repeat(26);
    let target = "在比奇矿区消灭五种僵尸。";
    let progress = ["钻地僵尸", "雷电僵尸", "爬行僵尸", "黑衣僵尸", "灰衣僵尸"]
        .map(|name| format!("击败 {name}  3/5"));
    let rewards = "奖励  经验 1000  金币 1000  木剑 ×1  金创药（小）×5";
    let rows = lines(&description, target, &progress, rewards);
    assert!(rows.len() > ROWS);
    assert_eq!(rows.last().unwrap().0, Tone::Reward);
    let output = rows
        .chunks(ROWS)
        .flatten()
        .map(|(_, line)| *line)
        .collect::<String>();
    assert_eq!(
        output,
        format!("{description}{target}{}{rewards}", progress.concat())
    );
    assert!(rows.iter().all(|(_, line)| line
        .chars()
        .map(|c| if c.is_ascii() { 1 } else { 2 })
        .sum::<usize>()
        <= 50));
}
