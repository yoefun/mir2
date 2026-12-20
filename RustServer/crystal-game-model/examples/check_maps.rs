//! 对比已安装客户端和服务器的地图文件。不向仓库复制游戏资源。
use crystal_game_model::{classic, terrain::Terrain};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::PathBuf,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1).map(PathBuf::from);
    let client = args.next().ok_or("missing client Map directory")?;
    let server = args.next().ok_or("missing server Maps directory")?;
    // 带服务端内容清单时，双向验证开放地图，避免整张客户端地图丢失却被跳过。
    let mut expected = BTreeSet::new();
    if let Some(path) = args.next() {
        for line in fs::read_to_string(path)?
            .lines()
            .filter(|l| l.starts_with("Map\t1\t"))
        {
            expected.insert(
                line.split('\t')
                    .nth(5)
                    .ok_or("invalid map record")?
                    .to_ascii_uppercase(),
            );
        }
        if expected.is_empty() {
            return Err("empty active map manifest".into());
        }
    }
    let mut counts = BTreeMap::new();
    let mut verified = 0;
    let mut cells = 0u64;
    for file in fs::read_dir(client)? {
        let file = file?;
        let path = file.path();
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("map"))
        {
            continue;
        }
        let file_name = path.file_stem().unwrap().to_string_lossy();
        let included = classic::map_available(&file_name)
            || classic::rooms::ROOMS
                .iter()
                .any(|r| r.terrain.eq_ignore_ascii_case(&file_name));
        let bytes = fs::read(&path)?;
        let t = Terrain::parse(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        *counts.entry(format!("{:?}", t.format())).or_insert(0) += 1;
        if !included {
            continue;
        }
        let other = server.join(file.file_name());
        let remote = fs::read(&other).map_err(|e| format!("{}: {e}", other.display()))?;
        if bytes != remote {
            let reference = Terrain::parse(remote)?;
            if t.width() != reference.width()
                || t.height() != reference.height()
                || !t.attributes().eq(reference.attributes())
            {
                return Err(format!("collision mismatch: {}", path.display()).into());
            }
        }
        let (x, y) = (t.width() - 1, t.height() - 1);
        assert!(t.layers(x, y).is_some() && t.layers(0, 0).is_some());
        cells += u64::from(t.width()) * u64::from(t.height());
        expected.remove(
            &path
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .to_ascii_uppercase(),
        );
        verified += 1;
    }
    if !expected.is_empty() {
        return Err(format!("缺少客户端地图 {expected:?}").into());
    }
    if verified == 0 {
        return Err("no classic maps found".into());
    }
    println!("{counts:?}, {verified} classic map pairs, {cells} cells");
    Ok(())
}
