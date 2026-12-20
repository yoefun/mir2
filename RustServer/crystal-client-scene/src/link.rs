use super::{
    front::{Field, Front, Mode},
    ClientOptions, SceneState,
};
use bevy::prelude::*;
use crystal_client_net::{
    play::Action,
    session::{Phase, Request, Session},
    NetClient, NetEvent, ReconnectStrategy,
};
use crystal_shared_proto::{
    login::{CKeepAlive, ServerPacketId as Id},
    packet::RawPacket,
};
use std::io;

#[derive(Resource, Default)]
pub(crate) struct Link {
    pub session: Session,
    client: Option<NetClient>,
    pub now: u64,
    keep_alive: u64,
    last_receive: u64,
    auto_start: Option<i32>,
}

impl Link {
    pub fn end(&mut self, reason: impl Into<String>) {
        self.client = None;
        self.session.disconnect(reason);
        self.auto_start = None;
    }
    pub fn send(&mut self, packet: RawPacket) -> io::Result<()> {
        if self
            .client
            .as_ref()
            .is_some_and(|client| client.send_raw(packet).is_ok())
        {
            Ok(())
        } else {
            self.end("连接已断开，请重新登录");
            Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "发送失败，连接已断开",
            ))
        }
    }
    pub fn account(
        &mut self,
        options: &ClientOptions,
        front: &Front,
        req: Request,
    ) -> io::Result<()> {
        let packet = self.session.account(
            req,
            front.value(Field::Account),
            front.value(Field::Password),
            front.value(Field::NewPassword),
        )?;
        if let Some(pkt) = packet {
            return self.send(pkt);
        }
        self.last_receive = self.now;
        self.keep_alive = self.now;
        match NetClient::connect_with_strategy(&options.server_addr, ReconnectStrategy::disabled())
        {
            Ok(client) => {
                self.client = Some(client);
                Ok(())
            }
            Err(e) => {
                self.end("无法建立连接");
                Err(e)
            }
        }
    }
    pub fn play(&mut self, action: Action) -> io::Result<()> {
        if self.session.phase == Phase::Playing && self.session.pending.is_none() {
            if let Some(p) = self.session.play.action(action, self.now)? {
                self.send(p)?;
            }
        }
        Ok(())
    }
    pub fn report(&mut self, error: impl ToString) {
        if self.session.phase == Phase::Playing {
            self.session.play.message(error.to_string());
        } else {
            self.session.status = error.to_string();
        }
    }
}

pub(crate) fn start(
    mut options: ResMut<ClientOptions>,
    mut link: ResMut<Link>,
    mut front: ResMut<Front>,
) {
    if let Some(name) = &options.account {
        front.replace(Field::Account, name);
    }
    if let Some(password) = options
        .password
        .take()
        .filter(|_| options.account.is_some())
    {
        front.replace(Field::Password, &password);
        link.auto_start = options.start;
        if let Err(e) = link.account(&options, &front, Request::Login) {
            link.report(e);
        }
    }
}

/// 受理包数有帧预算，握手和心跳依赖真实时钟，不受游戏暂停或时间缩放影响。
pub(crate) fn pump(mut link: ResMut<Link>, mut front: ResMut<Front>, time: Res<Time<Real>>) {
    link.now = time.elapsed().as_millis() as u64;
    if link.client.is_none() {
        return;
    }
    let now = link.now;
    for _ in 0..128 {
        let Some(event) = link.client.as_mut().and_then(NetClient::try_recv) else {
            break;
        };
        match event {
            NetEvent::Error(error) => {
                warn!("连接异常，{error}");
                link.end("无法连接服务器，请检查地址或稍后重试");
                break;
            }
            NetEvent::Disconnected => {
                link.end("网络已断开，请重新登录");
                break;
            }
            NetEvent::Connected => link.last_receive = now,
            NetEvent::Packet(packet) => {
                let id = Id::from_i16(packet.id);
                let account_ok = matches!(
                    (id, packet.payload.first()),
                    (Some(Id::NewAccount), Some(8)) | (Some(Id::ChangePassword), Some(6))
                );
                link.last_receive = now;
                match link.session.receive(packet, now) {
                    Ok(Some(reply)) => {
                        if let Err(error) = link.send(reply) {
                            link.report(error);
                            break;
                        }
                    }
                    Err(error) => {
                        warn!("收到无效的 {id:?}，{error}");
                        if link.session.phase != Phase::Playing
                            || matches!(
                                id,
                                Some(
                                    Id::UserInformation | Id::MapInformation | Id::UserSlotsRefresh
                                )
                            )
                        {
                            link.end("服务器数据不完整，请重新登录");
                            break;
                        }
                    }
                    _ => {}
                }
                if link.session.phase == Phase::Offline {
                    link.client = None;
                    break;
                }
                match id {
                    Some(Id::LoginSuccess) => {
                        front.replace(Field::Password, "");
                        if let Some(index) = link.auto_start.take() {
                            if link.session.roles.iter().any(|r| r.index == index) {
                                link.session.selected = Some(index);
                                if let Ok(pkt) = link.session.enter() {
                                    let _ = link.send(pkt);
                                }
                            } else {
                                link.session.status = "指定的角色不存在，请重新选择".into();
                            }
                        }
                    }
                    Some(Id::NewAccount | Id::ChangePassword) => {
                        // 服务端返回成功后才退出注册/改密页。
                        if account_ok {
                            if id == Some(Id::ChangePassword) {
                                front.replace(Field::Password, "");
                                front.replace(Field::NewPassword, "");
                            }
                            front.set_mode(Mode::Login);
                        }
                    }
                    Some(Id::NewCharacterSuccess | Id::DeleteCharacterSuccess) => {
                        front.set_mode(Mode::Select);
                        front.replace(Field::Name, "");
                    }
                    Some(Id::MapChanged) => front.close_panels(),
                    Some(Id::GuildNameRequest | Id::GuildRequestWar) => {
                        front.show(super::dialogs::Panel::Guild);
                        front.focus = Some(Field::Guild);
                    }
                    Some(
                        Id::NpcResponse
                        | Id::NpcGoods
                        | Id::NpcSell
                        | Id::NpcRepair
                        | Id::NpcsRepair
                        | Id::NPCStorage
                        | Id::NpcRefine,
                    ) => {
                        if link.session.play.merchant.service
                            == crystal_client_net::play::Service::None
                        {
                            front.close_panels();
                        } else {
                            front.show(super::dialogs::Panel::Merchant);
                        }
                    }
                    Some(
                        Id::GroupInvite | Id::TradeRequest | Id::TradeAccept | Id::GuildInvite,
                    ) => front.show(super::dialogs::Panel::Social),
                    Some(Id::PlayerInspect) => front.show(super::dialogs::Panel::Inspect),
                    _ => {}
                }
            }
        }
    }
    if link.client.is_some() && now.saturating_sub(link.last_receive) > 15000 {
        link.end("服务器响应超时，请重新登录");
    } else if matches!(
        link.session.phase,
        Phase::Login | Phase::Select | Phase::Playing
    ) && now.saturating_sub(link.keep_alive) >= 2500
    {
        link.keep_alive = now;
        if let Ok(p) = (CKeepAlive { time: now as i64 }).encode() {
            let _ = link.send(p);
        }
    }
}

pub(crate) fn sync_scene(
    link: Res<Link>,
    state: Res<State<SceneState>>,
    mut next: ResMut<NextState<SceneState>>,
) {
    let target = match link.session.phase {
        Phase::Select => SceneState::Select,
        Phase::Playing => SceneState::Game,
        _ => SceneState::Login,
    };
    if *state.get() != target {
        next.set(target)
    }
}
