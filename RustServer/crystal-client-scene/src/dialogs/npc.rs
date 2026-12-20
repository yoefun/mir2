use super::*;

pub(super) fn draw(ui: &mut Ui, front: &Front, play: &Play) {
    let merchant = &play.merchant;
    if merchant.service == Service::None {
        return;
    }
    let actor = merchant.id.and_then(|id| play.nearby.get(&id));
    let name = actor.map_or("交谈", |o| o.name.as_str());
    heading(ui, 45., 65., 467., 516., &brief(name, 15));
    match merchant.service {
        Service::Storage => {
            inventory::draw(ui, front, play);
            ui.title(0, 68., 132., 1.12);
            ui.text(173., 130., 304., 14., PAPER, "点击仓库中的物品取回");
            let total = play.bag.storage.len().min(80).div_ceil(40);
            let page = front.page.min(total.saturating_sub(1));
            for (i, item) in play.bag.storage.iter().enumerate().skip(page * 40).take(40) {
                let (x, y) = (
                    68. + 53. * (i % 8) as f32,
                    174. + 54. * ((i % 40) / 8) as f32,
                );
                if let Some(it) = item {
                    ui.button(x, y, 49., 49., "", Click::Play(Action::Take(i)));
                    inventory::icon(ui, play, it, x + 8., y + 8., 32.);
                } else {
                    ui.rect(x, y, 49., 49., INK);
                }
            }
            pages(ui, 175., 465., page, total);
        }
        Service::Buy | Service::BuySell => {
            if merchant.service == Service::BuySell {
                inventory::draw(ui, front, play);
            }
            let total = merchant.goods.len().div_ceil(8);
            let page = front.page.min(total.saturating_sub(1));
            if total == 0 {
                ui.text(66., 146., 400., 16., MUTED, "当前暂无商品");
            }
            for (i, offer) in merchant.goods.iter().enumerate().skip(page * 8).take(8) {
                let y = 124. + 44. * (i % 8) as f32;
                inventory::icon(ui, play, &offer.item, 72., y + 3., 32.);
                let name = play.bag.name(offer.item.item_index);
                let label = if offer.item.count > 1 {
                    format!("{} ×{}", brief(name, 8), offer.item.count)
                } else {
                    brief(name, 11)
                };
                ui.text(119., y + 9., 176., 15., PAPER, label);
                ui.text(298., y + 9., 102., 14., GOLD, offer.price.to_string());
                ui.picture_button(312, 403., y + 6., 80., 25., Click::Play(Action::Buy(i)));
            }
            pages(ui, 170., 482., page, total);
            if merchant
                .choices
                .iter()
                .any(|(_, key)| key.eq_ignore_ascii_case("@BUYBACK"))
            {
                ui.button(
                    385.,
                    477.,
                    94.,
                    30.,
                    "回购物品",
                    Click::Play(Action::Call("@BUYBACK".into())),
                );
            }
        }
        Service::Refine | Service::CheckRefine => {
            inventory::draw(ui, front, play);
            if merchant.service == Service::CheckRefine {
                ui.text(72., 134., 401., 19., GOLD, "鉴定武器");
                ui.text(
                    72.,
                    189.,
                    404.,
                    16.,
                    PAPER,
                    "请选择背包中标有“待鉴定”的武器。",
                );
                ui.text(
                    72.,
                    239.,
                    404.,
                    16.,
                    PAPER,
                    "鉴定成功可提高攻击、魔法或道术。",
                );
                ui.text(72., 293., 404., 16., RED, "鉴定失败，武器将破碎。");
            } else if merchant.refining {
                ui.text(72., 154., 403., 19., GOLD, "武器正在升级");
                ui.text(
                    72.,
                    208.,
                    403.,
                    16.,
                    PAPER,
                    "请返回对话，选择“取回武器”查看进度。",
                );
            } else {
                ui.text(71., 131., 240., 19., GOLD, "升级材料");
                ui.text(266., 135., 226., 14., MUTED, "点击材料可取回");
                for (i, slot) in play.bag.materials.iter().enumerate() {
                    let (x, y) = (70. + 52. * (i % 8) as f32, 171. + 53. * (i / 8) as f32);
                    if let Some(item) = slot {
                        ui.button(x, y, 48., 48., "", Click::Play(Action::TakeMaterial(i)));
                        inventory::icon(ui, play, item, x + 8., y + 8., 32.);
                    } else {
                        ui.rect(x, y, 48., 48., INK);
                    }
                }
                ui.text(
                    72.,
                    288.,
                    411.,
                    15.,
                    PAPER,
                    "先放入黑铁矿石和首饰，再选择背包中的武器。",
                );
                ui.text(
                    72.,
                    318.,
                    411.,
                    15.,
                    PAPER,
                    "首饰的最高属性决定升级方向，三项不能并列。",
                );
                ui.text(
                    72.,
                    353.,
                    411.,
                    15.,
                    RED,
                    "确认后将扣费并消耗材料。鉴定失败会损失武器。",
                );
                let price = front
                    .slot
                    .and_then(|n| play.bag.inventory.get(n)?.as_ref())
                    .and_then(|it| play.bag.info.get(&it.item_index))
                    .filter(|i| i.item_type == 1)
                    .and_then(|i| merchant.upgrade_cost(i.required_amount));
                let amount = price.map_or_else(|| "请选择武器".to_owned(), |v| format!("{v} 金币"));
                ui.text(72., 409., 395., 17., GOLD, format!("升级费用  {amount}"));
                ui.text(
                    72.,
                    452.,
                    240.,
                    15.,
                    MUTED,
                    format!("携带金币  {}", play.user.as_ref().map_or(0, |u| u.gold)),
                );
                if play.bag.materials.iter().any(Option::is_some) {
                    ui.button(
                        354.,
                        446.,
                        123.,
                        31.,
                        "取回全部材料",
                        Click::Play(Action::CancelRefine),
                    );
                }
            }
        }
        Service::Sell | Service::Repair | Service::SpecialRepair => {
            inventory::draw(ui, front, play);
            let hint = match merchant.service {
                Service::Sell => "在背包选择要出售的物品。",
                Service::Repair => "请选择背包内需要修理的装备。",
                Service::SpecialRepair => "特殊修理可保留装备的持久上限。",
                _ => "",
            };
            ui.text(72., 156., 407., 16., PAPER, hint);
        }
        Service::Talk => {
            let rows = text_rows(&merchant.page, 50);
            let choices = merchant.choices.len().div_ceil(8);
            let text_pages = rows.len().div_ceil(6);
            let count = text_pages.max(choices);
            let page = front.page.min(count.saturating_sub(1));
            let start = page.min(text_pages.saturating_sub(1)) * 6;
            let lines = rows[start..rows.len().min(start + 6)].join("\n");
            ui.text(70., 136., 418., 15., PAPER, lines);
            let options = page.min(choices.saturating_sub(1)) * 8;
            for (i, (caption, key)) in merchant.choices.iter().enumerate().skip(options).take(8) {
                ui.button(
                    72. + 211. * (i % 2) as f32,
                    307. + 39. * ((i % 8) / 2) as f32,
                    202.,
                    32.,
                    &brief(caption, 13),
                    Click::Play(Action::Call(key.clone())),
                );
            }
            pages(ui, 169., 478., page, count);
            if actor.is_some_and(|o| o.quests.iter().any(|id| play.quest_visible(*id))) {
                ui.picture_button(530, 220., 527., 96., 27., Click::Panel(Panel::Quests));
            }
        }
        Service::None => {}
    }
    if merchant.service != Service::Talk {
        ui.button(
            198.,
            529.,
            157.,
            28.,
            "返回对话",
            Click::Play(Action::Call("@MAIN".into())),
        );
    }
}

pub(super) fn quests(ui: &mut Ui, front: &Front, play: &Play) {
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
    ui.text(407., 128., 421., 20., GOLD, &q.title);
    let text = if ready && !q.on_complete.is_empty() {
        &q.on_complete
    } else if active && !q.on_return.is_empty() {
        &q.on_return
    } else {
        &q.detail
    };
    ui.text(407., 168., 423., 15., PAPER, brief(&text.join(""), 123));
    let mut tasks = q.tasks.join("");
    if let Some(progress) = social.active.get(&id) {
        if !tasks.is_empty() && !progress.is_empty() {
            tasks.push('\n');
        }
        tasks.push_str(&progress.join("  "));
    }
    ui.text(407., 279., 425., 15., JADE, brief(&tasks, 78));
    let item = |(key, count): &(i32, u16)| format!("{} ×{}", play.bag.name(*key), count);
    let fixed = q.fixed.iter().map(item).collect::<Vec<_>>().join("  ");
    ui.text(
        407.,
        369.,
        425.,
        14.,
        GOLD,
        brief(&format!("经验 {}  金币 {}   {fixed}", q.exp, q.gold), 34),
    );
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
