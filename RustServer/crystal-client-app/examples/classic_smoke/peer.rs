//! 第二个真实 TCP 会话。仅供回环联调，登录和动作均经正式客户端的状态机。
use crystal_client_net::{
    play::{Action, Invitation},
    session::{Phase, Request, Session},
    NetClient, NetEvent, ReconnectStrategy,
};

const ACCOUNT: &str = "ClassicPeer";
const PASSWORD: &str = "peer176test";
const PLAYER: &str = "玛法旅人";
pub const FRIEND: &str = "紫霞道友";

pub struct Peer {
    connection: NetClient,
    session: Session,
}

impl Peer {
    pub fn connect(port: u16) -> Self {
        let connection = NetClient::connect_with_strategy(
            &format!("127.0.0.1:{port}"),
            ReconnectStrategy::disabled(),
        )
        .unwrap();
        let mut session = Session::default();
        assert!(session
            .account(Request::Register, ACCOUNT, PASSWORD, "")
            .unwrap()
            .is_none());
        Self {
            connection,
            session,
        }
    }

    pub fn update(&mut self, now: u64) {
        for _ in 0..128 {
            match self.connection.try_recv() {
                Some(NetEvent::Packet(packet)) => {
                    if let Some(reply) = self.session.receive(packet, now).unwrap() {
                        self.connection.send_raw(reply).unwrap();
                    }
                }
                Some(NetEvent::Connected) => {}
                None => break,
                Some(error) => panic!("联调队友连接中断 {error:?}"),
            }
        }
        if self.session.pending.is_some() {
            return;
        }
        let request = match self.session.phase {
            Phase::Login => {
                assert!(
                    self.session.status.contains("注册成功"),
                    "{}",
                    self.session.status
                );
                self.session
                    .account(Request::Login, ACCOUNT, PASSWORD, "")
                    .unwrap()
                    .unwrap()
            }
            Phase::Select if self.session.roles.is_empty() => {
                self.session.create(FRIEND, 2, 0).unwrap()
            }
            Phase::Select => self.session.enter().unwrap(),
            Phase::Playing if self.session.play.social.invite.is_some() => {
                assert_eq!(
                    self.session.play.social.invite,
                    Some(Invitation::Group(PLAYER.into()))
                );
                self.session
                    .play
                    .action(Action::Reply(true), now)
                    .unwrap()
                    .unwrap()
            }
            _ => return,
        };
        self.connection.send_raw(request).unwrap();
    }

    pub fn ready(&self) -> bool {
        self.session.play.user.is_some() && self.session.play.social.allow_group
    }

    pub fn together(&self, leader: bool) -> bool {
        let social = &self.session.play.social;
        let names = if leader {
            [FRIEND, PLAYER]
        } else {
            [PLAYER, FRIEND]
        };
        social.group == names
            && names.iter().all(|name| {
                social
                    .locations
                    .get(*name)
                    .is_some_and(|entry| entry.map == "比奇省" && entry.position.is_some())
            })
    }

    pub fn alone(&self) -> bool {
        self.session.play.social.group.is_empty() && self.session.play.social.locations.is_empty()
    }

    pub fn invite(&mut self, now: u64) {
        let packet = self
            .session
            .play
            .action(Action::Invite(PLAYER.into()), now)
            .unwrap()
            .unwrap();
        self.connection.send_raw(packet).unwrap();
    }
}
