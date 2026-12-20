//! 登录和选角状态机。只处理协议，不持有窗口、渲染资源或网络线程。
use crate::play::Play;
use crystal_game_model::classic;
use crystal_shared_proto::{login::*, packet::RawPacket, select::*};
use std::io;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Offline,
    Connecting,
    Version,
    Login,
    Select,
    Playing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Register,
    Login,
    Change,
    Create,
    Delete,
    Enter,
    Logout,
}

#[derive(Default)]
pub struct Session {
    pub phase: Phase,
    pub pending: Option<Request>,
    pub roles: Vec<SelectInfo>,
    pub selected: Option<i32>,
    pub status: String,
    pub play: Play,
    pub ping_ms: Option<u64>,
    queued: Option<RawPacket>,
}

fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, reason)
}

impl Session {
    pub fn disconnect(&mut self, reason: impl Into<String>) {
        *self = Self {
            status: reason.into(),
            ..Self::default()
        };
    }

    fn available(&self, allowed: &[Phase]) -> io::Result<()> {
        if self.pending.is_some() {
            return Err(invalid("请等待服务器回应"));
        }
        if !allowed.contains(&self.phase) {
            return Err(invalid("当前阶段无法执行该操作"));
        }
        Ok(())
    }

    /// 首个账号请求将等到收到版本确认后再发出。密码只保留在待发包中。
    pub fn account(
        &mut self,
        req: Request,
        account: &str,
        password: &str,
        new_password: &str,
    ) -> io::Result<Option<RawPacket>> {
        self.available(&[Phase::Offline, Phase::Login])?;
        if !classic::valid_account(account) {
            return Err(invalid("账号需要 3 至 15 个英文字母或数字"));
        }
        if !classic::valid_password(password) {
            return Err(invalid("密码需要 5 至 15 个英文字母或数字"));
        }
        let account_id = account.to_owned();
        let password = password.to_owned();
        let packet = match req {
            Request::Login => CLogin {
                account_id,
                password,
            }
            .encode()?,
            Request::Register => CNewAccount {
                account_id,
                password,
                birth_date_binary: 0,
                user_name: String::new(),
                secret_question: String::new(),
                secret_answer: String::new(),
                email_address: String::new(),
            }
            .encode()?,
            Request::Change if classic::valid_password(new_password) => CChangePassword {
                account_id,
                current_password: password,
                new_password: new_password.into(),
            }
            .encode()?,
            Request::Change => return Err(invalid("新密码需要 5 至 15 个英文字母或数字")),
            _ => return Err(invalid("账号操作无效")),
        };
        self.pending = Some(req);
        self.status = "正在连接服务器…".into();
        if self.phase == Phase::Login {
            return Ok(Some(packet));
        }
        self.queued = Some(packet);
        self.phase = Phase::Connecting;
        Ok(None)
    }

    pub fn current_role(&self) -> Option<&SelectInfo> {
        self.roles.iter().find(|ch| Some(ch.index) == self.selected)
    }

    pub fn create(&mut self, name: &str, class: u8, gender: u8) -> io::Result<RawPacket> {
        self.available(&[Phase::Select])?;
        if let Err(code) = classic::check_character(name, gender, class, self.roles.len()) {
            return Err(invalid(create_error(code)));
        }
        let pkt = CNewCharacter {
            name: name.to_owned(),
            gender,
            class,
        }
        .encode()?;
        self.pending = Some(Request::Create);
        Ok(pkt)
    }

    pub fn delete(&mut self, confirmation: &str) -> io::Result<RawPacket> {
        self.available(&[Phase::Select])?;
        let role = self.current_role().ok_or_else(|| invalid("请先选择角色"))?;
        if role.name != confirmation {
            return Err(invalid("请准确输入要删除的角色名"));
        }
        let pkt = CDeleteCharacter {
            character_index: role.index,
        }
        .encode()?;
        self.pending = Some(Request::Delete);
        Ok(pkt)
    }

    pub fn enter(&mut self) -> io::Result<RawPacket> {
        self.available(&[Phase::Select])?;
        let role = self.current_role().ok_or_else(|| invalid("请先选择角色"))?;
        let pkt = CStartGame {
            character_index: role.index,
        }
        .encode()?;
        self.pending = Some(Request::Enter);
        self.status = "正在进入玛法大陆…".into();
        Ok(pkt)
    }

    pub fn logout(&mut self) -> io::Result<RawPacket> {
        self.available(&[Phase::Playing])?;
        self.pending = Some(Request::Logout);
        Ok(CLogOut.encode())
    }

    fn set_roles(&mut self, mut roles: Vec<SelectInfo>) {
        roles.retain(|ch| classic::playable(ch.class, ch.gender));
        roles.truncate(classic::MAX_CHARACTERS);
        self.phase = Phase::Select;
        self.pending = None;
        self.roles = roles;
        if self.current_role().is_none() {
            self.selected = self.roles.first().map(|ch| ch.index)
        }
        self.status = if self.roles.is_empty() {
            "请先创建角色"
        } else {
            "请选择要进入游戏的角色"
        }
        .into();
        self.play = Play::default();
    }

    pub fn receive(&mut self, pkt: RawPacket, now_ms: u64) -> io::Result<Option<RawPacket>> {
        use ServerPacketId as Id;
        let Some(id) = Id::from_i16(pkt.id) else {
            return Ok(None);
        };
        let b = &pkt.payload;
        match (self.phase, id) {
            (_, Id::Disconnect) => {
                let reason = SDisconnect::decode(b)?.reason;
                self.disconnect(format!("已断开连接（{reason}）"));
            }
            (_, Id::ReturnToLogin) => self.disconnect("请重新登录"),
            (_, Id::KeepAlive) => {
                let sent = SKeepAlive::decode(b)?.time;
                if let Ok(ms) = u64::try_from(sent) {
                    self.ping_ms = now_ms.checked_sub(ms)
                }
            }
            (Phase::Connecting, Id::Connected) => {
                SConnected::decode(b)?;
                self.phase = Phase::Version;
                return Ok(Some(
                    CClientVersion {
                        version_hash: Vec::new(),
                    }
                    .encode()?,
                ));
            }
            (Phase::Version, Id::ClientVersion) => {
                if SClientVersion::decode(b)?.result != 1 {
                    self.disconnect("客户端版本不匹配");
                    return Ok(None);
                }
                self.phase = Phase::Login;
                self.status = "等待账号验证…".into();
                return Ok(self.queued.take());
            }
            (Phase::Login, Id::LoginSuccess) if self.pending == Some(Request::Login) => {
                self.set_roles(SLoginSuccess::decode(b)?.characters);
            }
            (Phase::Login, Id::Login) => {
                self.status = match SLogin::decode(b)?.result {
                    1 => "账号格式错误",
                    2 => "密码格式错误",
                    3 => "账号不存在",
                    4 => "账号或密码错误",
                    5 => "该账号已经在线",
                    _ => "登录失败",
                }
                .into();
                self.pending = None;
            }
            (Phase::Login, Id::LoginBanned | Id::ChangePasswordBanned) => {
                self.status = "该账号已被停用".into();
                self.pending = None;
            }
            (Phase::Login, Id::NewAccount) => {
                self.status = match SNewAccount::decode(b)?.result {
                    8 => "注册成功，可以登录了",
                    7 => "该账号已被注册",
                    _ => "账号注册失败",
                }
                .into();
                self.pending = None;
            }
            (Phase::Login, Id::ChangePassword) => {
                self.status = match SChangePassword::decode(b)?.result {
                    6 => "修改成功，请使用新密码登录",
                    4 => "账号不存在",
                    5 => "原密码错误",
                    _ => "密码修改失败",
                }
                .into();
                self.pending = None;
            }
            (Phase::Select, Id::NewCharacterSuccess) if self.pending == Some(Request::Create) => {
                let role = SNewCharacterSuccess::decode(b)?.char_info;
                if classic::playable(role.class, role.gender)
                    && self.roles.len() < classic::MAX_CHARACTERS
                {
                    self.selected = Some(role.index);
                    self.roles.push(role);
                    self.status = "角色创建成功".into();
                }
                self.pending = None;
            }
            (Phase::Select, Id::NewCharacter) => {
                self.status = create_error(SNewCharacter::decode(b)?.result).into();
                self.pending = None;
            }
            (Phase::Select, Id::DeleteCharacterSuccess)
                if self.pending == Some(Request::Delete) =>
            {
                let index = SDeleteCharacterSuccess::decode(b)?.character_index;
                self.roles.retain(|role| role.index != index);
                self.selected = self.roles.first().map(|role| role.index);
                self.status = "角色已删除".into();
                self.pending = None;
            }
            (Phase::Select, Id::DeleteCharacter) => {
                self.status = "角色删除失败，行会成员请先退会".into();
                self.pending = None;
            }
            (Phase::Select, Id::StartGame) if self.pending == Some(Request::Enter) => {
                let result = SStartGame::decode(b)?.result;
                self.pending = None;
                self.status = match result {
                    4 => {
                        self.phase = Phase::Playing;
                        "正在接收地图和角色数据…"
                    }
                    3 => "出生地图不可用，请联系管理员",
                    1 | 2 => "角色不可用",
                    _ => "进入游戏失败，请重试",
                }
                .into();
            }
            (Phase::Select, Id::StartGameDelay | Id::StartGameBanned) => {
                self.status = if id == Id::StartGameDelay {
                    "请稍后再进入游戏"
                } else {
                    "该角色已被停用"
                }
                .into();
                self.pending = None;
            }
            (Phase::Playing, Id::LogOutSuccess) => {
                self.set_roles(SLogOutSuccess::decode(b)?.characters);
            }
            (Phase::Playing, Id::LogOutFailed) => {
                self.play.message("当前无法退出，请稍后再试");
                self.pending = None;
            }
            (Phase::Playing, _) => self.play.apply(id, b, now_ms)?,
            _ => {}
        }
        Ok(None)
    }
}

fn create_error(code: u8) -> &'static str {
    match code {
        1 => "角色名为 3 至 15 个汉字、字母、数字或下划线",
        2 => "请选择性别",
        3 => "只开放战士、法师和道士",
        4 => "每个账号最多创建四个角色",
        5 => "该角色名已被使用",
        _ => "角色创建失败",
    }
}
