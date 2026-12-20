//! 测试所有在用音效的可读性和回退规则，不依赖声卡。
use crystal_client_asset::sound::{self, Cue};
use crystal_game_model::{Cast, Position};
use std::{collections::HashSet, env, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(env::args_os().nth(1).ok_or("缺少 Sound 目录")?);
    let files = sound::read_sounds(&dir);
    let mut required = HashSet::from([Cue::Interface]);
    for running in [false, true] {
        for right in [false, true] {
            required.insert(Cue::Step(running, right));
        }
    }
    for spell in 1..=u8::MAX {
        for gender in 0..=1 {
            let cast = Cast {
                at: 0,
                owner: 1,
                from: Position::default(),
                to: Position { x: 3, y: 1 },
                target_id: 2,
                direction: 2,
                spell,
                level: 3,
            };
            sound::cues(cast, gender, |cue, _| {
                required.insert(cue);
            });
        }
    }
    let mut count = 0;
    for &cue in &required {
        let actual =
            sound::source(cue, &files).ok_or_else(|| format!("缺少或无法播放音效 {cue:?}"))?;
        if actual != cue {
            count += 1;
            println!("{cue:?} 使用 {actual:?}");
        }
    }
    println!("音效检查通过，共 {} 种，回退 {count} 种", required.len());
    Ok(())
}
