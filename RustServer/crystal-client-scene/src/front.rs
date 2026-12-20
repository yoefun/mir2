//! 界面导航和编辑状态。所有游戏动作交由会话层校验、编码。
use super::{dialogs::Panel, link::Link, ClientOptions, SceneState};
use bevy::{
    app::AppExit,
    input::keyboard::KeyboardInput,
    prelude::*,
    window::{Ime, PrimaryWindow},
};
use crystal_client_net::{
    play::Action,
    session::{Phase, Request},
};
use crystal_client_ui::TextInput;
use std::io;

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
pub(crate) enum Mode {
    #[default]
    Login,
    Register,
    Change,
    Select,
    Create,
    Delete,
    Game,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Field {
    Account,
    Password,
    NewPassword,
    Confirm,
    Name,
    Chat,
    Contact,
    Amount,
    Guild,
    Bulletin,
}
impl Field {
    pub fn mask(self) -> bool {
        matches!(self, Self::Password | Self::NewPassword | Self::Confirm)
    }
}

#[derive(Resource)]
pub(crate) struct Front {
    pub mode: Mode,
    pub focus: Option<Field>,
    fields: [TextInput; 10],
    pub guild: super::dialogs::guild::GuildView,
    pub class: u8,
    pub gender: u8,
    pub panel: Option<Panel>,
    pub page: usize,
    pub slot: Option<usize>,
    pub spell: Option<u8>,
    pub quest: Option<i32>,
    pub quest_page: Option<(i32, usize)>,
    pub reward: Option<usize>,
    pub confirm_item: Option<u64>,
    pub items: super::dialogs::inventory::Controls,
    pub base_dirty: bool,
    pub popup_dirty: bool,
    pub chat_history: bool,
    pub preedit: String,
    pub names: bool,
    pub volumes: bool,
    pub sound: bool,
    pub show_map: bool,
    pub ime_commit: bool,
}

impl Default for Front {
    fn default() -> Self {
        Self {
            mode: Mode::Login,
            focus: Some(Field::Account),
            guild: default(),
            fields: std::array::from_fn(|i| TextInput {
                max_length: Some(match i {
                    n if n == Field::Chat as usize => 80,
                    n if n == Field::Amount as usize => 10,
                    n if n == Field::Guild as usize => 20,
                    n if n == Field::Bulletin as usize => 28,
                    _ => 15,
                }),
                ..default()
            }),
            class: 0,
            gender: 0,
            panel: None,
            page: 0,
            slot: None,
            spell: None,
            quest: None,
            quest_page: None,
            reward: None,
            confirm_item: None,
            items: default(),
            base_dirty: true,
            popup_dirty: true,
            chat_history: false,
            preedit: String::new(),
            names: true,
            volumes: true,
            sound: true,
            show_map: true,
            ime_commit: false,
        }
    }
}

impl Front {
    pub fn value(&self, field: Field) -> &str {
        &self.fields[field as usize].text
    }
    pub fn replace(&mut self, field: Field, value: &str) {
        self.fields[field as usize].replace(value);
    }
    pub fn display(&self, field: Field, blink: bool) -> String {
        let focused = self.focus == Some(field);
        let mut text = self.fields[field as usize].display(field.mask(), blink && focused);
        if focused && !field.mask() {
            text.push_str(&self.preedit);
        }
        text
    }
    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.close_panels();
        self.base_dirty = true;
        self.focus = match mode {
            Mode::Login | Mode::Register | Mode::Change => {
                Some(if self.value(Field::Account).is_empty() {
                    Field::Account
                } else {
                    Field::Password
                })
            }
            Mode::Create | Mode::Delete => Some(Field::Name),
            _ => None,
        };
        self.preedit.clear();
        self.replace(Field::Confirm, "");
        self.replace(Field::NewPassword, "");
        self.replace(Field::Name, "");
    }
    pub fn close_panels(&mut self) {
        if self.panel == Some(Panel::Guild) {
            self.guild = default();
            self.replace(Field::Guild, "");
            self.replace(Field::Bulletin, "");
            self.replace(Field::Amount, "");
        }
        self.panel = None;
        self.page = 0;
        self.slot = None;
        self.spell = None;
        self.quest = None;
        self.quest_page = None;
        self.reward = None;
        self.confirm_item = None;
        self.reset_items();
        self.focus = None;
        self.popup_dirty = true;
        self.preedit.clear();
    }
    pub fn show(&mut self, panel: Panel) {
        self.close_panels();
        self.panel = Some(panel);
    }
    fn tab(&mut self) {
        use Field::*;
        let order: &[Field] = match self.mode {
            Mode::Login => &[Account, Password],
            Mode::Register => &[Account, Password, Confirm],
            Mode::Change => &[Account, Password, NewPassword, Confirm],
            Mode::Create | Mode::Delete => &[Name],
            Mode::Game if self.panel == Some(Panel::Social) => &[Contact, Amount],
            _ => return,
        };
        let at = order
            .iter()
            .position(|&v| Some(v) == self.focus)
            .map_or(0, |i| (i + 1) % order.len());
        self.focus = Some(order[at]);
        self.preedit.clear();
    }
}

#[derive(Event, Clone, Debug)]
pub(crate) enum Click {
    Focus(Field),
    Mode(Mode),
    Submit,
    Back,
    Exit,
    Choose(i32),
    Class(u8),
    Gender(u8),
    Panel(Panel),
    Close,
    Page(i8),
    Item(super::dialogs::inventory::Command),
    Spell(u8),
    Quest(i32),
    QuestPage(i32, usize),
    Reward(i32, usize),
    Activate,
    Drop,
    Invite,
    AddFriend,
    OfferGold,
    Logout,
    BackToLogin,
    Names,
    Volumes,
    Sound,
    Map,
    History,
    Cast(u8),
    Harvest,
    Guild(super::dialogs::guild::Command),
    Play(Action),
}

pub(crate) fn text_input(
    mut front: ResMut<Front>,
    mut keys: EventReader<KeyboardInput>,
    mut ime: EventReader<Ime>,
    buttons: Res<ButtonInput<KeyCode>>,
    mut window: Query<&mut Window, With<PrimaryWindow>>,
) {
    let focus = front.focus;
    let allow_ime = matches!(
        focus,
        Some(Field::Name | Field::Chat | Field::Contact | Field::Guild | Field::Bulletin)
    );
    if let Ok(mut win) = window.get_single_mut() {
        if win.ime_enabled != allow_ime {
            win.ime_enabled = allow_ime;
        }
        if allow_ime {
            let pos = match focus {
                Some(Field::Chat) => Vec2::new(235., 728.),
                Some(Field::Contact) => Vec2::new(232., 127.),
                Some(Field::Guild | Field::Bulletin) => Vec2::new(423., 478.),
                _ => Vec2::new(625., 320.),
            };
            if win.ime_position != pos {
                win.ime_position = pos
            }
        }
    }
    if front.ime_commit {
        front.ime_commit = false;
    }
    let Some(field) = focus else {
        keys.clear();
        ime.clear();
        return;
    };
    for event in ime.read() {
        if !allow_ime {
            continue;
        }
        match event {
            Ime::Preedit { value, .. } => front.preedit = value.clone(),
            Ime::Commit { value, .. } => {
                front.preedit.clear();
                front.ime_commit = true;
                front.fields[field as usize].insert(value);
            }
            Ime::Disabled { .. } => front.preedit.clear(),
            _ => {}
        }
    }
    let modifier = buttons.any_pressed([
        KeyCode::ControlLeft,
        KeyCode::ControlRight,
        KeyCode::AltLeft,
        KeyCode::AltRight,
    ]);
    for event in keys.read().filter(|k| k.state.is_pressed()) {
        if modifier || front.ime_commit || !front.preedit.is_empty() {
            continue;
        }
        if event.key_code == KeyCode::Tab {
            front.tab();
            continue;
        }
        if !matches!(
            event.key_code,
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Escape
        ) {
            front.fields[field as usize].handle_key(event);
        }
    }
}

pub(crate) fn keyboard(
    keys: Res<ButtonInput<KeyCode>>,
    front: Res<Front>,
    link: Res<Link>,
    mut send: EventWriter<Click>,
) {
    if !front.preedit.is_empty() || front.ime_commit {
        return;
    }
    if keys.just_pressed(KeyCode::Escape) {
        send.send(Click::Back);
        return;
    }
    if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]) {
        if front.items.splitting && front.focus == Some(Field::Amount) {
            send.send(Click::Item(super::dialogs::inventory::Command::Confirm));
        } else if front.items.coins == Some(0) && front.focus == Some(Field::Amount) {
            send.send(Click::Item(super::dialogs::inventory::Command::Gold));
        } else if front.focus == Some(Field::Account) {
            send.send(Click::Focus(Field::Password));
        } else if front.mode == Mode::Game && front.focus.is_none() {
            send.send(Click::Focus(Field::Chat));
        } else {
            send.send(Click::Submit);
        }
        return;
    }
    if front.mode == Mode::Select && !link.session.roles.is_empty() {
        let list = &link.session.roles;
        let at = list
            .iter()
            .position(|ch| Some(ch.index) == link.session.selected)
            .unwrap_or(0);
        if keys.just_pressed(KeyCode::ArrowUp) {
            send.send(Click::Choose(
                list[(at + list.len() - 1) % list.len()].index,
            ));
        }
        if keys.just_pressed(KeyCode::ArrowDown) {
            send.send(Click::Choose(list[(at + 1) % list.len()].index));
        }
    }
}

fn submit(link: &mut Link, front: &mut Front, options: &ClientOptions) -> io::Result<()> {
    match front.mode {
        Mode::Login => link.account(options, front, Request::Login)?,
        Mode::Register | Mode::Change => {
            let register = front.mode == Mode::Register;
            let field = if register {
                Field::Password
            } else {
                Field::NewPassword
            };
            if front.value(field) != front.value(Field::Confirm) {
                link.session.status = "两次输入的密码不一致".into();
                return Ok(());
            }
            link.account(
                options,
                front,
                if register {
                    Request::Register
                } else {
                    Request::Change
                },
            )?;
        }
        Mode::Select => {
            let pkt = link.session.enter()?;
            link.send(pkt)?;
        }
        Mode::Create => {
            let pkt = link
                .session
                .create(front.value(Field::Name), front.class, front.gender)?;
            link.send(pkt)?;
        }
        Mode::Delete => {
            let pkt = link.session.delete(front.value(Field::Name))?;
            link.send(pkt)?;
        }
        Mode::Game => match front.focus {
            Some(Field::Chat) => {
                link.play(Action::Chat(front.value(Field::Chat).into()))?;
                front.replace(Field::Chat, "");
                front.focus = None;
            }
            Some(Field::Contact) => {
                link.play(Action::Invite(front.value(Field::Contact).into()))?
            }
            _ => front.focus = None,
        },
    }
    Ok(())
}

pub(crate) fn act(
    mut actions: EventReader<Click>,
    mut link: ResMut<Link>,
    mut front: ResMut<Front>,
    options: Res<ClientOptions>,
    mut exit: EventWriter<AppExit>,
    state: Res<State<SceneState>>,
) {
    for event in actions.read() {
        let result = (|| -> io::Result<()> {
            match event {
                Click::Focus(field) => {
                    front.focus = Some(*field);
                    front.preedit.clear();
                }
                Click::Mode(mode) => {
                    if link.session.pending.is_none() {
                        front.set_mode(*mode);
                        link.session.status.clear();
                    }
                }
                Click::Choose(index) => {
                    link.session.selected = Some(*index);
                    front.base_dirty = true;
                }
                Click::Class(class) => {
                    front.class = *class;
                    front.base_dirty = true;
                }
                Click::Gender(gender) => {
                    front.gender = *gender;
                    front.base_dirty = true;
                }
                Click::Submit => submit(&mut link, &mut front, &options)?,
                Click::Exit => {
                    exit.send(AppExit::Success);
                }
                Click::BackToLogin => link.end("已返回登录"),
                Click::Logout => {
                    let p = link.session.logout()?;
                    link.send(p)?;
                }
                Click::Back => match front.mode {
                    Mode::Change | Mode::Register => front.set_mode(Mode::Login),
                    Mode::Create | Mode::Delete => front.set_mode(Mode::Select),
                    Mode::Select => link.end("已返回登录"),
                    Mode::Login => {
                        if link.session.pending.is_some() {
                            link.end("已取消连接")
                        } else {
                            front.focus = None;
                        }
                    }
                    Mode::Game => {
                        if front.items.source.is_some() || front.items.coins.is_some() {
                            front.reset_items();
                            front.popup_dirty = true;
                        } else if front.focus.take().is_some() {
                            front.preedit.clear();
                        } else if front.panel.is_some() {
                            super::dialogs::close(&mut front, &mut link);
                        } else {
                            link.play(Action::Stop)?;
                            front.show(Panel::Settings);
                        }
                    }
                },
                _ if *state.get() == SceneState::Game && link.session.phase == Phase::Playing => {
                    super::dialogs::action(event, &mut front, &mut link)?;
                }
                _ => {}
            }
            Ok(())
        })();
        if let Err(e) = result {
            link.report(e)
        }
    }
}

pub(crate) fn login(mut front: ResMut<Front>) {
    front.set_mode(Mode::Login);
}
pub(crate) fn select(mut front: ResMut<Front>) {
    front.set_mode(Mode::Select);
}
pub(crate) fn game(mut front: ResMut<Front>) {
    front.set_mode(Mode::Game);
    for field in [Field::Contact, Field::Chat, Field::Amount] {
        front.replace(field, "");
    }
}
