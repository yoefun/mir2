use super::*;
use crystal_game_model::{
    movement::{next_step, path_to, TURN_DELAY_MS},
    terrain::Terrain,
};
use crystal_shared_proto::{
    login::*,
    npc::{CRepairItem, CSRepairItem},
    packet::RawPacket,
};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Tile(Position),
    Interact(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Navigate(Target, bool),
    Turn(u8),
    Step(u8, bool),
    Attack(u8),
    PickUp,
    Harvest(u8),
    Revive,
    Stop,
    Chat(String),
    Cast(u8, Position, Option<u32>),
    Bind(u8, u8),
    Use(usize),
    Unequip(usize),
    Move(usize, usize),
    Arrange(ItemGrid, usize, ItemGrid, usize),
    Split(ItemGrid, usize, u16),
    Drop(usize),
    DropGold(u32),
    Store(usize),
    Take(usize),
    EquipStored(usize),
    Call(String),
    Buy(usize),
    Sell(usize),
    Repair(usize),
    DepositMaterial(usize),
    TakeMaterial(usize),
    CancelRefine,
    Refine(usize),
    CheckRefine(usize),
    Inspect(u32),
    Mode(u8),
    PetMode(u8),
    SwitchGroup,
    GuildNotice,
    Guild(GuildAction),
    Invite(String),
    Kick(String),
    Reply(bool),
    Friend(String),
    Unfriend(i32),
    Trade,
    CancelTrade,
    OfferGold(u32),
    ConfirmTrade(bool),
    OfferItem(usize, usize),
    Retrieve(usize, usize),
    AcceptQuest(i32),
    AbandonQuest(i32),
    FinishQuest(i32),
    ChooseReward(i32, usize),
}

pub(super) fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, reason)
}

impl Play {
    pub fn stop(&mut self) {
        self.travel = None;
        self.goal = None;
        self.route.clear();
    }

    fn blocked(&self) -> HashSet<Position> {
        self.nearby
            .values()
            .filter(|o| o.blocking())
            .map(|o| o.motion.pos)
            .collect()
    }

    fn step(&mut self, direction: u8, run: bool, end: Position, now: u64) -> RawPacket {
        self.expected = Some((end, now));
        self.next_move = now + MOVE_DELAY_MS;
        if run {
            CRun { direction }.encode()
        } else {
            CWalk { direction }.encode()
        }
    }

    /// 每次只发送一个未确认的移动包。动态目标移动或被占位时重新规划。
    pub fn advance(&mut self, map: &Terrain<Vec<u8>>, now: u64) -> io::Result<Option<RawPacket>> {
        if let Some((_, sent)) = self.expected {
            if now.saturating_sub(sent) < 2500 {
                return Ok(None);
            }
            self.expected = None;
            self.stop();
            return Err(invalid("位置同步超时，请重新移动"));
        }
        let Some(travel) = self.travel else {
            return Ok(None);
        };
        if self.dead || now < self.next_move || self.user.is_none() {
            return Ok(None);
        }
        let from = self.motion.pos;
        let (goal, radius) = match travel {
            Target::Tile(p) => (p, 0),
            Target::Interact(id) => {
                let Some(o) = self.nearby.get(&id).filter(|o| !o.hidden) else {
                    self.stop();
                    return Ok(None);
                };
                let distance = from.distance(o.motion.pos);
                match o.kind {
                    ObjectKind::Npc(_) if distance <= 2 => {
                        self.stop();
                        self.merchant = Merchant {
                            id: Some(id),
                            ..Default::default()
                        };
                        return self.action(Action::Call("@MAIN".into()), now);
                    }
                    ObjectKind::Npc(_) => (o.motion.pos, 2),
                    ObjectKind::Monster(_) if o.motion.pose.is_corpse() => {
                        self.stop();
                        return Ok(None);
                    }
                    ObjectKind::Monster(_) if distance <= 1 => {
                        let dir = from.towards(o.motion.pos).unwrap_or(self.motion.dir);
                        return self.action(Action::Attack(dir), now);
                    }
                    ObjectKind::Monster(_) => (o.motion.pos, 1),
                    ObjectKind::Item(_) | ObjectKind::Gold(_) if distance == 0 => {
                        self.stop();
                        return Ok(Some(CPickUp.encode()));
                    }
                    ObjectKind::Item(_) | ObjectKind::Gold(_) => (o.motion.pos, 0),
                    ObjectKind::Player { .. } => {
                        self.stop();
                        return self.action(Action::Inspect(id), now);
                    }
                    _ => {
                        self.stop();
                        return Ok(None);
                    }
                }
            }
        };
        if from == goal {
            self.stop();
            return Ok(None);
        }
        let occupied = self.blocked();
        let passable = |p: Position| map.is_walkable(p.x, p.y) && !occupied.contains(&p);
        let mut probe = from;
        let blocked = self.route.iter().take(2).any(|&dir| {
            if let Some(next) = probe.step(dir) {
                probe = next;
                !passable(next)
            } else {
                true
            }
        });
        if self.goal != Some(goal) || self.route.is_empty() || blocked {
            let Some(path) = path_to(from, goal, radius, passable) else {
                self.stop();
                return Err(invalid("此处无法到达"));
            };
            self.goal = Some(goal);
            self.route = path;
        }
        let run = self.running && !self.attributes.overloaded();
        let Some(next) = next_step(from, &mut self.route, run) else {
            self.stop();
            return Ok(None);
        };
        Ok(Some(self.step(next.direction, next.run, next.end, now)))
    }

    pub fn action(&mut self, action: Action, now: u64) -> io::Result<Option<RawPacket>> {
        use Action::*;
        let Some(user) = self.user.as_ref() else {
            return Ok(None);
        };
        if self.dead && !matches!(action, Chat(_) | Revive | Stop) {
            return Ok(None);
        }
        let item = |idx: usize| {
            self.bag
                .inventory
                .get(idx)
                .and_then(Option::as_ref)
                .ok_or_else(|| invalid("背包格为空"))
        };
        let free = |slots: &items::Slots| {
            slots
                .iter()
                .position(Option::is_none)
                .map(|x| x as i32)
                .ok_or_else(|| invalid("没有空位"))
        };
        let packet = match action {
            Stop => {
                self.stop();
                self.target = None;
                return Ok(None);
            }
            Navigate(target, run) => {
                self.stop();
                self.running = run;
                self.travel = Some(target);
                self.target = match target {
                    Target::Interact(id) => Some(id),
                    _ => None,
                };
                return Ok(None);
            }
            Turn(direction) if direction < 8 => {
                if now < self.next_move || self.expected.is_some() {
                    return Ok(None);
                }
                self.stop();
                self.next_move = now + TURN_DELAY_MS;
                CTurn { direction }.encode()
            }
            Step(dir, run) if dir < 8 => {
                let run = run && !self.attributes.overloaded();
                if self.expected.is_some() || now < self.next_move {
                    return Ok(None);
                }
                self.stop();
                let first = self
                    .motion
                    .pos
                    .step(dir)
                    .ok_or_else(|| invalid("方向无效"))?;
                let end = if run {
                    first.step(dir).ok_or_else(|| invalid("方向无效"))?
                } else {
                    first
                };
                self.step(dir, run, end, now)
            }
            Attack(direction) if direction < 8 => {
                if now < self.next_attack || now < self.next_move {
                    return Ok(None);
                }
                let delay = classic::melee_delay_ms(
                    user.level,
                    self.attributes
                        .total
                        .get(crystal_game_model::stats::Stat::AttackSpeed),
                ) as u64;
                self.next_attack = now.saturating_add(delay);
                self.next_move = now.saturating_add(550);
                self.motion
                    .set(self.motion.pos, direction, Pose::Swing, now);
                let has_target = |point: Option<Position>| {
                    self.nearby.values().any(|actor| {
                        Some(actor.motion.pos) == point
                            && actor.blocking()
                            && matches!(
                                actor.kind,
                                ObjectKind::Monster(_) | ObjectKind::Player { .. }
                            )
                    })
                };
                let front = self.motion.pos.step(direction);
                let adjacent = has_target(front);
                let half_moon = self.toggled.contains(&4)
                    && self.magics.iter().any(|m| {
                        m.spell == 4
                            && i32::from(m.base_cost) + i32::from(m.level) * i32::from(m.level_cost)
                                <= user.mp
                    });
                let spell = if adjacent && self.toggled.contains(&8) {
                    8
                } else if half_moon
                    && (adjacent
                        || [7, 1, 2]
                            .iter()
                            .any(|i| has_target(self.motion.pos.step((direction + i) % 8))))
                {
                    4
                } else if self.toggled.contains(&3)
                    && has_target(front.and_then(|p| p.step(direction)))
                {
                    3
                } else if adjacent && self.toggled.contains(&2) {
                    2
                } else {
                    0
                };
                if spell == 2 {
                    self.toggled.retain(|&s| s != 2);
                }
                // ObjectAttack 只发给旁观者，本人按本次提交的招式同步播放。
                if spell != 0 {
                    let level = self
                        .magics
                        .iter()
                        .find(|s| s.spell == spell)
                        .map_or(0, |m| m.level);
                    self.swing_effect(
                        user.object_id,
                        self.motion.pos,
                        spell,
                        level,
                        direction,
                        now,
                    );
                }
                CAttack { direction, spell }.encode()
            }
            PickUp => CPickUp.encode(),
            Harvest(direction) if direction < 8 => {
                if self.expected.is_some() || now < self.next_move {
                    return Ok(None);
                }
                self.stop();
                self.next_move = now.saturating_add(classic::HARVEST_DELAY_MS);
                self.motion
                    .set(self.motion.pos, direction, Pose::Harvest, now);
                CHarvest { direction }.encode()?
            }
            Revive if self.dead => CTownRevive.encode(),
            Chat(message) => {
                let message = message.trim();
                if message.is_empty() {
                    return Ok(None);
                }
                if message.encode_utf16().count() > classic::MAX_CHAT_UTF16
                    || message.contains(['\r', '\n', '\0'])
                {
                    return Err(invalid("消息过长或包含换行"));
                }
                if classic::blocked_command(message) {
                    return Err(invalid("本版本未开放该功能"));
                }
                CChat {
                    message: message.into(),
                    linked_items: Vec::new(),
                }
                .encode()?
            }
            Bind(spell, key) if key <= 8 && classic::owns_skill(user.class, spell) => {
                let old_key = self
                    .magics
                    .iter()
                    .find(|m| m.spell == spell)
                    .ok_or_else(|| invalid("没有学会该技能"))?
                    .key;
                for m in &mut self.magics {
                    if m.spell == spell {
                        m.key = key
                    } else if m.key == key {
                        m.key = 0
                    }
                }
                self.revision += 1;
                CMagicKey {
                    spell,
                    key,
                    old_key,
                }
                .encode()
            }
            Cast(spell, point, target) if classic::owns_skill(user.class, spell) => {
                let m = self
                    .magics
                    .iter()
                    .find(|m| m.spell == spell)
                    .ok_or_else(|| invalid("没有学会该技能"))?;
                if matches!(spell, 1 | 2 | 62) {
                    return Err(invalid("被动技能自动生效"));
                }
                if matches!(spell, 3 | 4 | 8) {
                    if spell == 8
                        && (self.toggled.contains(&8)
                            || self.cooldowns.get(&8).is_some_and(|&t| now < t))
                    {
                        return Ok(None);
                    }
                    CSpellToggle {
                        spell,
                        can_use_state: (!self.toggled.contains(&spell)) as i8,
                    }
                    .encode()?
                } else {
                    if now < self.next_move
                        || now < self.next_spell
                        || self.cooldowns.get(&spell).is_some_and(|&t| now < t)
                    {
                        return Ok(None);
                    }
                    let direction = self.motion.pos.towards(point).unwrap_or(self.motion.dir);
                    let object_id = user.object_id;
                    let target_id = target.unwrap_or(if matches!(spell, 61 | 67 | 69 | 71) {
                        object_id
                    } else {
                        0
                    });
                    let point = if target_id == object_id {
                        self.motion.pos
                    } else {
                        point
                    };
                    self.next_spell = now.saturating_add(1800);
                    if spell != 5 {
                        self.next_move = now.saturating_add(600);
                    }
                    self.cooldowns
                        .insert(spell, now.saturating_add(m.delay.max(0) as u64));
                    self.motion.set(self.motion.pos, direction, Pose::Cast, now);
                    self.stop();
                    CMagic {
                        object_id,
                        spell,
                        direction,
                        target_id,
                        x: point.x,
                        y: point.y,
                        spell_target_lock: target.is_some(),
                    }
                    .encode()?
                }
            }
            Use(idx) => {
                let data = item(idx)?;
                let info = self
                    .bag
                    .info
                    .get(&data.item_index)
                    .ok_or_else(|| invalid("该物品未开放"))?;
                let unique_id = data.unique_id;
                if let Some(to) = self.bag.slot_for(info.item_type) {
                    CEquipItem {
                        grid: 1,
                        unique_id,
                        to,
                    }
                    .encode()?
                } else {
                    CUseItem { unique_id, grid: 1 }.encode()?
                }
            }
            EquipStored(idx) if self.merchant.service == Service::Storage => {
                let item = self
                    .bag
                    .storage
                    .get(idx)
                    .and_then(Option::as_ref)
                    .ok_or_else(|| invalid("仓库格为空"))?;
                CEquipItem {
                    grid: ItemGrid::Storage as u8,
                    unique_id: item.unique_id,
                    to: self
                        .bag
                        .wear_slot(item)
                        .ok_or_else(|| invalid("该物品不能穿戴"))?,
                }
                .encode()?
            }
            Unequip(idx) => {
                let unique_id = self
                    .bag
                    .equipment
                    .get(idx)
                    .and_then(Option::as_ref)
                    .ok_or_else(|| invalid("装备格为空"))?
                    .unique_id;
                CRemoveItem {
                    grid: 1,
                    unique_id,
                    to: free(&self.bag.inventory)?,
                }
                .encode()?
            }
            Arrange(from, i, to, j) => self.arrange_packet(from, i, to, j)?,
            Split(grid, i, count) => self.split_packet(grid, i, count)?,
            Move(from, to) if from < self.bag.inventory.len() && to < self.bag.inventory.len() => {
                CMoveItem {
                    grid: 1,
                    from: from as i32,
                    to: to as i32,
                }
                .encode()?
            }
            DropGold(amount) => {
                if amount == 0 || amount > user.gold {
                    return Err(invalid("金币不足或数量无效"));
                }
                CDropGold { amount }.encode()?
            }
            Drop(idx) => CDropItem {
                unique_id: item(idx)?.unique_id,
                count: 1,
                hero_inventory: false,
            }
            .encode()?,
            Store(idx) if self.merchant.service == Service::Storage => {
                item(idx)?;
                CStoreItem {
                    from: idx as i32,
                    to: free(&self.bag.storage)?,
                }
                .encode()?
            }
            Take(idx) if self.merchant.service == Service::Storage => CTakeBackItem {
                from: idx as i32,
                to: free(&self.bag.inventory)?,
            }
            .encode()?,
            DepositMaterial(index)
                if self.merchant.service == Service::Refine && !self.merchant.refining =>
            {
                item(index)?;
                let to = self
                    .bag
                    .materials
                    .iter()
                    .position(Option::is_none)
                    .ok_or_else(|| invalid("材料栏已满"))?;
                crystal_shared_proto::npc::CDepositRefineItem {
                    from: index as i32,
                    to: to as i32,
                }
                .encode()?
            }
            TakeMaterial(index) if self.merchant.service == Service::Refine => {
                self.bag
                    .materials
                    .get(index)
                    .and_then(Option::as_ref)
                    .ok_or_else(|| invalid("材料不存在"))?;
                crystal_shared_proto::npc::CRetrieveRefineItem {
                    from: index as i32,
                    to: free(&self.bag.inventory)?,
                }
                .encode()?
            }
            CancelRefine if self.merchant.service == Service::Refine => {
                crystal_shared_proto::npc::CRefineCancel.encode()
            }
            Refine(index)
                if self.merchant.service == Service::Refine && !self.merchant.refining =>
            {
                let weapon = item(index)?;
                if self.bag.materials.iter().all(Option::is_none) {
                    return Err(invalid("请先放入升级材料"));
                }
                if weapon.refine_added != 0 {
                    return Err(invalid("请先鉴定武器"));
                }
                crystal_shared_proto::npc::CRefineItem {
                    unique_id: weapon.unique_id,
                }
                .encode()?
            }
            CheckRefine(index) if self.merchant.service == Service::CheckRefine => {
                let weapon = item(index)?;
                if weapon.refine_added == 0 {
                    return Err(invalid("此武器无需鉴定"));
                }
                crystal_shared_proto::npc::CCheckRefine {
                    unique_id: weapon.unique_id,
                }
                .encode()?
            }
            Call(key) if !classic::blocked_command(&key) => {
                let object_id = self.merchant.id.ok_or_else(|| invalid("请先与 NPC 对话"))?;
                CCallNPC { object_id, key }.encode()?
            }
            Buy(index) if matches!(self.merchant.service, Service::Buy | Service::BuySell) => {
                let offer = self
                    .merchant
                    .goods
                    .get(index)
                    .ok_or_else(|| invalid("此商品已下架"))?;
                CBuyItem {
                    item_index: offer.item.unique_id,
                    count: offer.item.count,
                    panel_type: self.merchant.panel,
                }
                .encode()?
            }
            Sell(idx) if matches!(self.merchant.service, Service::Sell | Service::BuySell) => {
                CSellItem {
                    unique_id: item(idx)?.unique_id,
                    count: 1,
                }
                .encode()?
            }
            Repair(idx) if self.merchant.service == Service::Repair => CRepairItem {
                unique_id: item(idx)?.unique_id,
            }
            .encode()?,
            Repair(idx) if self.merchant.service == Service::SpecialRepair => CSRepairItem {
                unique_id: item(idx)?.unique_id,
            }
            .encode()?,
            Inspect(object_id) => CInspect {
                object_id,
                ranking: false,
                hero: false,
            }
            .encode()?,
            Mode(mode) if mode <= 5 => CChangeAMode { mode }.encode(),
            PetMode(mode) if mode <= 3 => CChangePMode { mode }.encode(),
            SwitchGroup => CSwitchGroup {
                allow_group: !self.social.allow_group,
            }
            .encode()?,
            Guild(action) => self.guild_packet(action)?,
            GuildNotice => {
                crystal_shared_proto::guild::CRequestGuildInfo { info_type: 0 }.encode()?
            }
            Invite(name) => CAddMember { name }.encode()?,
            Kick(name) => CDelMember { name }.encode()?,
            Reply(accept) => match self.social.invite.take() {
                Some(Invitation::Group(_)) => CGroupInvite {
                    accept_invite: accept,
                }
                .encode()?,
                Some(Invitation::Trade(_)) => CTradeReply { accept }.encode()?,
                Some(Invitation::Guild(_)) => CGuildInvite {
                    accept_invite: accept,
                }
                .encode()?,
                None => return Ok(None),
            },
            Friend(name) => CAddFriend {
                name,
                blocked: false,
            }
            .encode()?,
            Unfriend(character_index) => CRemoveFriend { character_index }.encode()?,
            Trade => CTradeRequest.encode(),
            CancelTrade => CTradeCancel.encode(),
            OfferGold(amount)
                if self.social.trade.is_some() && amount > 0 && amount <= user.gold =>
            {
                self.social.trade_locked = false;
                CTradeGold { amount }.encode()?
            }
            ConfirmTrade(locked) if self.social.trade.is_some() => {
                self.social.trade_locked = locked;
                CTradeConfirm { locked }.encode()?
            }
            OfferItem(from, to)
                if self.social.trade.is_some()
                    && self.social.offered.get(to).is_some_and(Option::is_none) =>
            {
                item(from)?;
                self.social.offer_pending = Some((from, to));
                self.social.trade_locked = false;
                CDepositTradeItem {
                    from: from as i32,
                    to: to as i32,
                }
                .encode()?
            }
            Retrieve(from, to)
                if self.social.trade.is_some()
                    && self.social.offered.get(from).is_some_and(Option::is_some) =>
            {
                self.social.trade_locked = false;
                CRetrieveTradeItem {
                    from: from as i32,
                    to: to as i32,
                }
                .encode()?
            }
            AcceptQuest(quest_index) => {
                let q = self
                    .social
                    .quests
                    .get(&quest_index)
                    .ok_or_else(|| invalid("任务不存在"))?;
                CAcceptQuest {
                    quest_index,
                    npc_index: q.npc,
                }
                .encode()?
            }
            FinishQuest(quest_index) => CFinishQuest {
                quest_index,
                selected_item_index: if self
                    .social
                    .quests
                    .get(&quest_index)
                    .is_some_and(|q| !q.select.is_empty())
                {
                    return Err(invalid("请先选择任务奖励"));
                } else {
                    -1
                },
            }
            .encode()?,
            ChooseReward(quest_index, choice) => {
                if !self
                    .social
                    .quests
                    .get(&quest_index)
                    .is_some_and(|q| choice < q.select.len())
                {
                    return Err(invalid("奖励序号无效"));
                }
                CFinishQuest {
                    quest_index,
                    selected_item_index: choice as i32,
                }
                .encode()?
            }
            AbandonQuest(quest_index) => CAbandonQuest { quest_index }.encode()?,
            _ => return Err(invalid("当前不可执行此操作")),
        };
        Ok(Some(packet))
    }
}
