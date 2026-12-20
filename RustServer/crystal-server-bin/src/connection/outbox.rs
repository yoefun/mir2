//! 连接线程负责有状态的个人事件，模拟线程只排队。广播帧和个人事件共用一个顺序。
use super::{world, LoginConnection, Stage};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

pub(crate) type Outboxes = Arc<Mutex<HashMap<world::SessionId, Outbox>>>;

enum Delivery {
    Frame(Vec<u8>),
    Loot,
    Personal(Box<world::WorldEvent>),
}

#[derive(Default)]
pub(crate) struct Outbox(Vec<Delivery>);

impl Outbox {
    pub(crate) fn push(&mut self, bytes: Vec<u8>) {
        self.0.push(Delivery::Frame(bytes));
    }
    pub(crate) fn loot(&mut self) {
        if !matches!(self.0.last(), Some(Delivery::Loot)) {
            self.0.push(Delivery::Loot);
        }
    }
    pub(crate) fn personal(&mut self, event: world::WorldEvent) {
        self.0.push(Delivery::Personal(Box::new(event)));
    }
    pub(crate) fn append(&mut self, mut other: Self) {
        self.0.append(&mut other.0);
    }
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl LoginConnection {
    pub(crate) fn drain_outbox(&mut self, out: &mut Vec<Vec<u8>>) {
        let Some(queue) = self.outboxes.lock().unwrap().remove(&self.session_id) else {
            return;
        };
        self.deliver(queue, out);
    }

    pub(super) fn deliver(&mut self, queue: Outbox, out: &mut Vec<Vec<u8>>) {
        // 在处理需要回写或二次广播的事件前释放队列锁。
        for next in queue.0 {
            match next {
                Delivery::Frame(bytes) => out.push(bytes),
                Delivery::Loot => self.sync_loot(out),
                Delivery::Personal(event) if self.stage == Stage::InGame => match *event {
                    world::WorldEvent::PlayerDied { session_id }
                        if session_id == self.session_id =>
                    {
                        self.after_death(out);
                    }
                    event => {
                        self.handle_world_events(vec![event], out);
                    }
                },
                Delivery::Personal(_) => {}
            }
        }
    }
}
