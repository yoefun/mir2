//! Shared/Data/GuildData.cs 的 GuildRank 和 GuildMember，网络格式包含 Index。
use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub id: i32,
    pub last_login: i64,
    pub voted: bool,
    pub online: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rank {
    pub name: String,
    pub options: u8,
    pub index: u8,
    pub members: Vec<Member>,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "行会名单格式错误")
}

fn count(n: i32, max: usize) -> io::Result<usize> {
    usize::try_from(n)
        .ok()
        .filter(|&i| i <= max)
        .ok_or_else(invalid)
}

impl SGuildMemberChange {
    pub fn snapshot(ranks: &[Rank]) -> io::Result<Self> {
        if ranks.len() > 255 {
            return Err(invalid());
        }
        let mut buf = Vec::new();
        write_i32_le(&mut buf, ranks.len() as i32)?;
        for rank in ranks {
            write_string(&mut buf, &rank.name)?;
            buf.push(rank.options);
            write_i32_le(&mut buf, i32::from(rank.index))?;
            write_i32_le(
                &mut buf,
                i32::try_from(rank.members.len()).map_err(|_| invalid())?,
            )?;
            for m in &rank.members {
                write_string(&mut buf, &m.name)?;
                write_i32_le(&mut buf, m.id)?;
                write_i64_le(&mut buf, m.last_login)?;
                write_bool(&mut buf, m.voted)?;
                write_bool(&mut buf, m.online)?;
            }
        }
        if buf.len() > 65_528 {
            return Err(invalid());
        }
        Ok(Self {
            name: String::new(),
            rank_index: 0,
            status: 255,
            ranks_bytes: buf,
        })
    }

    pub fn ranks(&self) -> io::Result<Vec<Rank>> {
        if self.status <= 5 {
            return Ok(vec![]);
        }
        let mut c = Cursor::new(self.ranks_bytes.as_slice());
        let total = count(read_i32_le(&mut c)?, 255)?;
        let mut result = Vec::with_capacity(total);
        for _ in 0..total {
            let name = read_string(&mut c)?;
            let mut options = [0];
            c.read_exact(&mut options)?;
            let index = u8::try_from(read_i32_le(&mut c)?).map_err(|_| invalid())?;
            let n = read_i32_le(&mut c)?;
            // 即使姓名为空，每位成员至少需要 15 字节，先界定可分配的上限。
            let n = count(n, (self.ranks_bytes.len() - c.position() as usize) / 15)?;
            let mut members = Vec::with_capacity(n);
            for _ in 0..n {
                members.push(Member {
                    name: read_string(&mut c)?,
                    id: read_i32_le(&mut c)?,
                    last_login: read_i64_le(&mut c)?,
                    voted: read_bool(&mut c)?,
                    online: read_bool(&mut c)?,
                });
            }
            result.push(Rank {
                name,
                options: options[0],
                index,
                members,
            });
        }
        if c.position() as usize != self.ranks_bytes.len() {
            return Err(invalid());
        }
        Ok(result)
    }
}

#[test]
fn guild_roster_has_dotnet_string_id_time_and_presence_in_order() {
    let rank = Rank {
        name: "甲".into(),
        options: 2,
        index: 1,
        members: vec![Member {
            name: "B".into(),
            id: 3,
            last_login: 4,
            voted: false,
            online: true,
        }],
    };
    let packet = SGuildMemberChange::snapshot(std::slice::from_ref(&rank))
        .unwrap()
        .encode()
        .unwrap();
    assert_eq!(
        packet.payload,
        [
            0, 0, 255, 1, 0, 0, 0, 3, 0xe7, 0x94, 0xb2, 2, 1, 0, 0, 0, 1, 0, 0, 0, 1, b'B', 3, 0,
            0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 1
        ]
    );
    let mut decoded = SGuildMemberChange::decode(&packet.payload).unwrap();
    assert_eq!(decoded.ranks().unwrap(), [rank]);
    decoded.ranks_bytes.pop();
    assert!(decoded.ranks().is_err());
    decoded.ranks_bytes = i32::MAX.to_le_bytes().to_vec();
    assert!(decoded.ranks().is_err());
    assert!(CEditGuildNotice::decode(&i32::MAX.to_le_bytes()).is_err());
    assert!(SGuildNoticeChange::decode(&i32::MAX.to_le_bytes()).is_err());
}
