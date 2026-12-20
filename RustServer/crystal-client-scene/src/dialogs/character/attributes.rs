use super::*;
use crystal_game_model::stats::Stat::*;

pub(super) fn draw(ui: &mut Ui, play: &Play) {
    let Some(me) = &play.user else { return };
    let attr = &play.attributes;
    ui.panel(28., 65., 445., 516.);
    ui.text(48., 77., 220., 23., GOLD, "人物属性");
    ui.rect(43., 113., 415., 1., BRONZE);
    if !attr.loaded() {
        ui.center(48., 302., 405., 16., MUTED, "正在读取属性");
        return;
    }
    let get = |key| attr.total.get(key);
    ui.bound(49., 131., 193., 17., RED, Dynamic::Life);
    ui.bound(252., 131., 192., 17., PAPER, Dynamic::Mana);
    ui.text(
        49.,
        161.,
        390.,
        15.,
        JADE,
        format!("经验   {} / {}", me.experience, me.max_experience),
    );

    let range = |lo, hi| format!("{} – {}", get(lo), get(hi));
    for (i, (label, number)) in [
        ("攻击", range(MinDC, MaxDC)),
        ("防御", range(MinAC, MaxAC)),
        ("魔法", range(MinMC, MaxMC)),
        ("魔御", range(MinMAC, MaxMAC)),
        ("道术", range(MinSC, MaxSC)),
        ("幸运", get(Luck).to_string()),
        ("准确", get(Accuracy).to_string()),
        ("敏捷", get(Agility).to_string()),
        ("攻击速度", format!("{:+}", get(AttackSpeed))),
        ("神圣", get(Holy).to_string()),
    ]
    .into_iter()
    .enumerate()
    {
        let x = 47. + 207. * (i % 2) as f32;
        let y = 200. + 37. * (i / 2) as f32;
        ui.rect(x, y, 199., 32., INK);
        ui.text(x + 10., y + 5., 82., 16., MUTED, label);
        ui.text(x + 97., y + 5., 98., 16., PAPER, number);
    }
    ui.rect(46., 395., 409., 1., BRONZE);
    for (i, (label, value, limit)) in [
        ("背包负重", attr.bag, BagWeight),
        ("穿戴负重", attr.wear, WearWeight),
        ("腕力", attr.hand, HandWeight),
    ]
    .into_iter()
    .enumerate()
    {
        let max = get(limit);
        let y = 411. + 36. * i as f32;
        ui.text(50., y, 90., 15., MUTED, label);
        let color = if value > max { RED } else { GOLD };
        ui.rect(141., y + 7., 176., 7., INK);
        if value > 0 && max > 0 {
            ui.rect(
                141.,
                y + 7.,
                176. * (value as f32 / max as f32).min(1.),
                7.,
                color,
            );
        }
        ui.text(337., y, 115., 15., color, format!("{value} / {max}"));
    }
    if attr.overloaded() {
        ui.center(43., 534., 415., 15., RED, "背包超重，减轻负重后可恢复跑步");
    } else {
        ui.center(
            43.,
            534.,
            415.,
            15.,
            MUTED,
            format!(
                "近战攻击间隔   {} 毫秒",
                classic::melee_delay_ms(me.level, get(AttackSpeed))
            ),
        );
    }
}
