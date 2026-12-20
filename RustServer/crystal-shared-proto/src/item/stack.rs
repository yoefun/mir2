//! MirGridType 和 Shared/ServerPackets.cs 中的两个拆分回包。
//! 先用 SplitItem1 确认源堆变化，成功后才用 SplitItem 给出新物品。
use super::*;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemGrid {
    Inventory = 1,
    Equipment = 2,
    Storage = 4,
}

impl ItemGrid {
    pub fn from_byte(grid: u8) -> Option<Self> {
        match grid {
            1 => Some(Self::Inventory),
            2 => Some(Self::Equipment),
            4 => Some(Self::Storage),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SSplitItem {
    pub item: Option<UserItemData>,
    pub grid: u8,
}

impl SSplitItem {
    pub fn encode(&self) -> io::Result<RawPacket> {
        let mut payload = Vec::new();
        write_bool(&mut payload, self.item.is_some())?;
        if let Some(item) = &self.item {
            item.encode(&mut payload)?;
        }
        payload.push(self.grid);
        Ok(RawPacket {
            id: ServerPacketId::SplitItem as i16,
            payload,
        })
    }

    pub fn decode(mut payload: &[u8]) -> io::Result<Self> {
        let item = read_bool(&mut payload)?
            .then(|| UserItemData::decode(&mut payload))
            .transpose()?;
        let [grid] = payload else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "拆分物品缺少目标栏位或存在多余数据",
            ));
        };
        Ok(Self { item, grid: *grid })
    }
}

#[derive(Clone, Debug)]
pub struct SSplitItem1 {
    pub grid: u8,
    pub unique_id: u64,
    pub count: u16,
    pub success: bool,
}

impl SSplitItem1 {
    pub fn encode(&self) -> io::Result<RawPacket> {
        let mut payload = Vec::with_capacity(12);
        payload.push(self.grid);
        write_u64_le(&mut payload, self.unique_id)?;
        write_u16_le(&mut payload, self.count)?;
        write_bool(&mut payload, self.success)?;
        Ok(RawPacket {
            id: ServerPacketId::SplitItem1 as i16,
            payload,
        })
    }

    pub fn decode(payload: &[u8]) -> io::Result<Self> {
        let [grid, rest @ ..] = payload else {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "拆分确认缺少栏位",
            ));
        };
        let mut r = rest;
        let unique_id = read_u64_le(&mut r)?;
        let count = read_u16_le(&mut r)?;
        let success = read_bool(&mut r)?;
        if !r.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "拆分确认存在多余数据",
            ));
        }
        Ok(Self {
            grid: *grid,
            unique_id,
            count,
            success,
        })
    }
}

#[test]
fn split_and_merge_follow_dotnet_grid_ids_acknowledgements_and_optional_items() {
    let unique_id = 0x0807060504030201;
    let grid = ItemGrid::Storage as u8;
    let request = CSplitItem {
        grid,
        unique_id,
        count: 0x201,
    }
    .encode()
    .unwrap();
    assert_eq!(request.id, 21);
    assert_eq!(request.payload, [4, 1, 2, 3, 4, 5, 6, 7, 8, 1, 2]);
    let ack = SSplitItem1 {
        grid,
        unique_id,
        count: 0x201,
        success: true,
    }
    .encode()
    .unwrap();
    assert_eq!(ack.id, 43);
    assert_eq!(ack.payload, [4, 1, 2, 3, 4, 5, 6, 7, 8, 1, 2, 1]);
    assert!(SSplitItem1::decode(&ack.payload).unwrap().success);
    assert!(SSplitItem1::decode(&request.payload).is_err());
    let response = SSplitItem { item: None, grid }.encode().unwrap();
    assert_eq!(response.id, 42);
    assert_eq!(response.payload, [0, 4]);
    assert!(SSplitItem::decode(&response.payload)
        .unwrap()
        .item
        .is_none());
    assert!(SSplitItem::decode(&[1, 4]).is_err());
    assert!(SSplitItem::decode(&[0]).is_err());
    let req = CMergeItem {
        grid_from: 1,
        grid_to: grid,
        id_from: unique_id,
        id_to: 9,
    }
    .encode()
    .unwrap();
    assert_eq!(req.id, 17);
    assert_eq!(
        req.payload,
        [1, 4, 1, 2, 3, 4, 5, 6, 7, 8, 9, 0, 0, 0, 0, 0, 0, 0]
    );
    let res = SMergeItem {
        grid_from: 1,
        grid_to: grid,
        id_from: unique_id,
        id_to: 9,
        success: false,
    }
    .encode()
    .unwrap();
    assert_eq!(res.id, 37);
    assert_eq!(res.payload, [req.payload.as_slice(), &[0]].concat());
    assert_eq!(ItemGrid::from_byte(2), Some(ItemGrid::Equipment));
    assert_eq!(ItemGrid::from_byte(3), None);
}
