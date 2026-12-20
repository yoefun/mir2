mod attributes;
use super::*;
use crystal_client_asset::classic::{Library, Picture};
use crystal_game_model::classic::{self, CLASS_NAMES};

pub(super) fn draw(ui: &mut Ui, play: &Play, inspect: bool) {
    let Some(me) = play.user.as_ref() else { return };
    let (name, guild, level, class, equipment) = if inspect {
        let Some(p) = play.social.inspect.as_ref() else {
            return;
        };
        (&p.name, &p.guild_name, p.level, p.class, &p.equipment)
    } else {
        (
            &me.name,
            &me.guild_name,
            me.level,
            me.class,
            &play.bag.equipment,
        )
    };
    heading(
        ui,
        551.,
        65.,
        445.,
        516.,
        if inspect {
            "查看人物"
        } else {
            "人物装备"
        },
    );
    ui.text(
        574.,
        133.,
        390.,
        18.,
        GOLD,
        format!("{}    {}级{}", name, level, CLASS_NAMES[class as usize]),
    );
    ui.text(
        574.,
        165.,
        390.,
        15.,
        MUTED,
        if guild.is_empty() {
            "暂无行会"
        } else {
            guild.as_str()
        },
    );
    for (i, label) in [
        "武器", "衣服", "头盔", "照明", "项链", "左镯", "右镯", "左戒", "右戒", "护符",
    ]
    .into_iter()
    .enumerate()
    {
        let (x, y) = (571. + 205. * (i % 2) as f32, 201. + 63. * (i / 2) as f32);
        let item = equipment.get(i).and_then(Option::as_ref);
        if !inspect && item.is_some() {
            ui.button(x, y, 195., 46., "", Click::Play(Action::Unequip(i)));
        } else {
            ui.rect(x, y, 195., 46., INK);
        }
        ui.text(x + 49., y + 5., 136., 13., MUTED, label);
        if let Some(item) = item {
            inventory::icon(ui, play, item, x + 6., y + 7., 32.);
            ui.text(
                x + 49.,
                y + 22.,
                140.,
                14.,
                PAPER,
                brief(play.bag.name(item.item_index), 9),
            );
        }
    }
    if !inspect {
        attributes::draw(ui, play);
        ui.center(570., 535., 404., 15., MUTED, "点击装备卸至背包");
    }
}

pub(super) fn skills(ui: &mut Ui, front: &Front, play: &Play) {
    heading(ui, 263., 67., 498., 507., "技能与快捷键");
    if play.magics.is_empty() {
        ui.center(
            283.,
            251.,
            457.,
            17.,
            PAPER,
            "还没有学会技能。\n达到修炼等级后，可在背包中使用技能书。",
        );
        return;
    }
    for (i, magic) in play.magics.iter().take(18).enumerate() {
        let (x, y) = (284. + 154. * (i % 3) as f32, 130. + 47. * (i / 3) as f32);
        ui.select(
            x,
            y,
            147.,
            43.,
            "",
            Click::Spell(magic.spell),
            front.spell == Some(magic.spell),
        );
        ui.icon(
            Picture(Library::Magic, magic.icon as usize),
            x + 4.,
            y + 6.,
            31.,
            31.,
        );
        let name = classic::skill(magic.spell).map_or(magic.name.as_str(), |s| s.name);
        ui.text(x + 40., y + 4., 105., 14., GOLD, name);
        let binding = if magic.key > 0 {
            format!("F{}", magic.key)
        } else {
            String::new()
        };
        ui.text(
            x + 40.,
            y + 23.,
            105.,
            12.,
            PAPER,
            format!("{}级   {binding}", magic.level),
        );
    }
    if let Some(m) = play.magics.iter().find(|m| Some(m.spell) == front.spell) {
        let active = play.toggled.contains(&m.spell);
        ui.text(
            286.,
            425.,
            444.,
            15.,
            JADE,
            format!(
                "熟练度 {}    基础消耗 {}    冷却 {} 毫秒   {}",
                m.experience,
                m.base_cost,
                m.delay,
                if active { "已开启" } else { "" }
            ),
        );
        if matches!(m.spell, 1 | 2 | 62) {
            ui.text(286., 465., 445., 15., MUTED, "被动技能生效后无需按键。");
            return;
        }
        for key in 1..=8 {
            ui.select(
                285. + 57. * (key - 1) as f32,
                467.,
                51.,
                30.,
                &format!("F{key}"),
                Click::Play(Action::Bind(m.spell, key)),
                m.key == key,
            );
        }
        ui.button(
            421.,
            516.,
            174.,
            30.,
            "清除快捷键",
            Click::Play(Action::Bind(m.spell, 0)),
        );
    } else {
        ui.text(
            285.,
            455.,
            444.,
            15.,
            MUTED,
            "先选择技能，再按 F1 至 F8 绑定快捷键。",
        );
    }
}
