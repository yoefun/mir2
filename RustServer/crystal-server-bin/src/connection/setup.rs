//! 启动时按筛选后的物品表顺序编码。各连接只复制发往该客户端的帧，
//! 不反复序列化物品，也不为每个连接克隆地图图标和配置表。
use crystal_server_core::world::{RuntimeDatabase, WorldConfig};
use crystal_shared_proto::item::SNewItemInfo;
use std::io;

pub(crate) struct SessionSetup {
    pub(super) config: WorldConfig,
    pub(super) items: Vec<Vec<u8>>,
}

impl SessionSetup {
    pub(crate) fn new(db: &RuntimeDatabase, config: WorldConfig) -> io::Result<Self> {
        let mut items = Vec::with_capacity(db.item_infos.len());
        for info in &db.item_infos {
            let raw = SNewItemInfo::from_item_info(info)?.encode()?;
            if raw.payload.len() > u16::MAX as usize - 4 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("物品 {} 数据超出协议帧长度", info.index),
                ));
            }
            items.push(raw.encode());
        }
        Ok(Self { config, items })
    }
}
