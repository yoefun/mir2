//! 对照 MapRespawn.LoadRoutes 及 RouteInfo.FromText。路线与刷新表均保持原顺序。
use crate::world::content;
use std::path::{Component, Path};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoutePoint {
    pub x: i32,
    pub y: i32,
    pub delay_ms: i64,
}

fn parse(line: &str) -> Option<RoutePoint> {
    let mut fields = line.split(',').filter(|s| !s.is_empty()).map(str::trim);
    let x = fields.next()?.parse().ok()?;
    let y = fields.next()?.parse().ok()?;
    let delay = fields
        .next()
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or(0);
    Some(RoutePoint {
        x,
        y,
        delay_ms: i64::from(delay),
    })
}

/// 先用原始相对路径读取内容包或磁盘。Jev 的 CastleGi-Ryoong 目录在磁盘上为 CastleGI-Ryoong。
pub fn read_patrol(root: &Path, name: &str) -> Option<Vec<RoutePoint>> {
    if name.is_empty() {
        return None;
    }
    let relative = format!("{}.txt", name.replace('\\', "/"));
    let relative = Path::new(&relative);
    if relative
        .components()
        .any(|v| !matches!(v, Component::Normal(_)))
    {
        return None;
    }
    let data = match content::read_to_string(&root.join(relative)) {
        Ok(data) => data,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let mut path = root.to_owned();
            for part in relative {
                let actual = path
                    .read_dir()
                    .ok()?
                    .flatten()
                    .find(|e| e.file_name().eq_ignore_ascii_case(part))?;
                path = actual.path();
            }
            content::read_to_string(&path).ok()?
        }
        Err(_) => return None,
    };
    let points: Vec<_> = data.lines().filter_map(parse).collect();
    (!points.is_empty()).then_some(points)
}

#[test]
fn patrol_csv_preserves_delays_skips_bad_coordinates_and_tolerates_invalid_waits() {
    let locations = "417,164\n坏坐标,0\n360,,99, 300000\n416,165,无\n15\n-1,2,999999999999"
        .lines()
        .filter_map(parse)
        .map(|p| (p.x, p.y, p.delay_ms))
        .collect::<Vec<_>>();
    assert_eq!(
        locations,
        [(417, 164, 0), (360, 99, 300000), (416, 165, 0), (-1, 2, 0)]
    );
}
