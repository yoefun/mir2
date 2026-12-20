use super::*;
use crystal_client_net::play::ItemGrid::{self as Grid, Inventory, Storage};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Command {
    Select(Grid, usize),
    Move(Grid, usize),
    Split(Grid, usize),
    Gold,
    Confirm,
    Cancel,
    Take(usize),
}

#[derive(Default, Debug)]
pub(crate) struct Controls {
    pub store: Option<usize>,
    pub source: Option<(Grid, usize, u64)>,
    pub splitting: bool,
    pub coins: Option<u32>,
}

impl Front {
    pub(crate) fn reset_items(&mut self) {
        if self.items.splitting || self.items.coins.is_some() {
            self.replace(Field::Amount, "");
            self.focus = None;
        }
        self.items = Controls::default();
        self.slot = None;
        self.confirm_item = None;
    }
}

pub(crate) fn action(cmd: Command, front: &mut Front, play: &Play) -> io::Result<Option<Action>> {
    use Command::*;
    let item = |grid, n: usize| {
        play.bag
            .grid(grid)
            .get(n)
            .and_then(Option::as_ref)
            .ok_or_else(|| invalid("请选择物品"))
    };
    let check = |grid, n, id| {
        let current = item(grid, n)?;
        if current.unique_id != id {
            return Err(invalid("物品已变更，请重新选择"));
        }
        Ok(current)
    };
    front.confirm_item = None;
    match cmd {
        Select(to, j) => {
            let from = front.items.source.filter(|_| !front.items.splitting);
            front.reset_items();
            if let Some((grid, i, id)) = from {
                check(grid, i, id)?;
                if grid != to || i != j {
                    return Ok(Some(Action::Arrange(grid, i, to, j)));
                }
            }
            if item(to, j).is_ok() {
                match to {
                    Inventory => front.slot = Some(j),
                    Storage => front.items.store = Some(j),
                    _ => {}
                }
            }
        }
        Move(grid, i) | Split(grid, i) => {
            let data = item(grid, i)?;
            let split = matches!(cmd, Split(..));
            if split {
                if data.count < 2 {
                    return Err(invalid("此物品无法拆分"));
                }
                front.replace(Field::Amount, &(data.count / 2).to_string());
                front.focus = Some(Field::Amount);
            }
            front.items.source = Some((grid, i, data.unique_id));
            front.items.splitting = split;
        }
        Confirm => {
            let Some((g, i, id)) = front.items.source.filter(|_| front.items.splitting) else {
                return Ok(None);
            };
            let count = front
                .value(Field::Amount)
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|n| *n > 0)
                .ok_or_else(|| invalid("请输入有效数量"))?;
            let selected = check(g, i, id)?;
            if count >= selected.count {
                return Err(invalid("拆分数量必须小于原数量"));
            }
            front.reset_items();
            return Ok(Some(Action::Split(g, i, count)));
        }
        Gold => {
            if front.panel != Some(Panel::Inventory) || front.slot.is_some() {
                return Ok(None);
            }
            let balance = play.user.as_ref().map_or(0, |u| u.gold);
            if front.items.coins.is_none() {
                if balance == 0 {
                    return Err(invalid("没有可丢弃的金币"));
                }
                front.replace(Field::Amount, "");
                front.focus = Some(Field::Amount);
                front.items.coins = Some(0);
            } else {
                let n = front
                    .value(Field::Amount)
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .filter(|n| *n > 0 && *n <= balance)
                    .ok_or_else(|| invalid("金币不足或数量无效"))?;
                if front.items.coins == Some(n) {
                    front.reset_items();
                    return Ok(Some(Action::DropGold(n)));
                }
                front.items.coins = Some(n);
                front.focus = None;
            }
        }
        Cancel => front.reset_items(),
        Take(i) => {
            item(Storage, i)?;
            front.reset_items();
            return Ok(Some(Action::Take(i)));
        }
    }
    Ok(None)
}

pub(super) fn buttons(
    ui: &mut Ui,
    front: &Front,
    grid: Grid,
    i: usize,
    item: &UserItemData,
    x: f32,
    main: &str,
    click: Click,
) {
    let y = 526.;
    let op = |c| Click::Item(c);
    if let Some((g, slot, uid)) = front.items.source {
        if g != grid || i != slot || uid != item.unique_id {
            ui.text(x, y + 6., 251., 14., PAPER, "物品已变更，请重新选择");
        } else if front.items.splitting {
            ui.text(x, y + 6., 60., 15., PAPER, "拆出");
            ui.input(x + 55., y, 94., Field::Amount);
            ui.button(x + 160., y, 119., 32., "确认拆分", op(Command::Confirm));
        } else {
            ui.text(x, y + 6., 285., 14., PAPER, "选择目标格，同类物品自动合并");
        }
        ui.button(x + 290., y, 110., 32., "取消", op(Command::Cancel));
        return;
    }
    let width = if item.count > 1 { 94. } else { 128. };
    ui.button(x, y, width, 32., main, click);
    ui.button(
        x + width + 8.,
        y,
        width,
        32.,
        "移动",
        op(Command::Move(grid, i)),
    );
    if item.count > 1 {
        ui.button(x + 204., y, width, 32., "拆分", op(Command::Split(grid, i)));
    }
    if grid == Inventory && front.panel == Some(Panel::Inventory) {
        let confirm = front.confirm_item == Some(item.unique_id);
        ui.select(
            x + 408. - width,
            y,
            width,
            32.,
            if confirm { "确认丢一件" } else { "丢弃" },
            Click::Drop,
            confirm,
        );
    }
}
