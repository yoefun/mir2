//! 只读取经典界面、步伐和技能音效。外部 WAV 在交给 Bevy 解码前检查格式。
use crystal_game_model::{classic, Cast};
use std::{collections::HashMap, fs, path::Path};

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum Cue {
    Interface,
    Mine,
    Step(bool, bool),
    Spell(u8, u8),
}

pub fn cues(cast: Cast, gender: u8, mut play: impl FnMut(Cue, u64)) {
    let spell = cast.spell;
    if spell == 201 {
        play(Cue::Mine, cast.at);
        return;
    }
    if classic::skill(spell).is_none() || matches!(spell, 1 | 5 | 62) {
        return;
    }
    let delay = cast.at.saturating_add(500);
    let impact = delay.saturating_add(u64::from(cast.from.distance(cast.to).min(16)) * 50);
    let mut send = |part, at| play(Cue::Spell(spell, part), at);
    match spell {
        2 => send(gender.min(1), cast.at),
        8 => send(1, cast.at),
        31 | 34 | 64 => {
            send(0, cast.at);
            send(1, delay);
            send(2, impact);
        }
        68 | 69 | 71 => {
            send(0, cast.at);
            send(1, impact);
        }
        33 | 35 | 38 | 39 | 44 | 46 | 61 | 63 | 70 | 73 | 75 => {
            send(0, cast.at);
            send(1, delay);
        }
        _ => send(0, cast.at),
    }
}

fn decode(bytes: &[u8]) -> Option<u64> {
    let reader = hound::WavReader::new(bytes).ok()?;
    let spec = reader.spec();
    if !(1..=2).contains(&spec.channels)
        || !(8000..=96000).contains(&spec.sample_rate)
        || !matches!(spec.bits_per_sample, 8 | 16 | 24 | 32)
        || reader.duration() == 0
    {
        return None;
    }
    let ms = u64::from(reader.duration()) * 1000 / u64::from(spec.sample_rate);
    if ms > 30_000
        || u64::from(reader.len()) * u64::from(spec.bits_per_sample) > bytes.len() as u64 * 8
    {
        return None;
    }
    Some(ms)
}

pub fn source<T>(cue: Cue, files: &HashMap<Cue, T>) -> Option<Cue> {
    if files.contains_key(&cue) {
        return Some(cue);
    }
    // 神圣战甲术起手缺失时，复用同类幽灵盾的起手音。命中音仍用原文件。
    if cue == Cue::Spell(71, 0) && files.contains_key(&Cue::Spell(69, 0)) {
        Some(Cue::Spell(69, 0))
    } else {
        None
    }
}

pub type SoundFiles = HashMap<Cue, (Vec<u8>, u64)>;

pub fn read_sounds(root: &Path) -> SoundFiles {
    let mut result = HashMap::new();
    let mut load = |key, name: &str| {
        let path = root.join(name);
        if !fs::metadata(&path).is_ok_and(|m| m.len() <= 8 * 1024 * 1024) {
            return;
        }
        let Ok(bytes) = fs::read(path) else { return };
        if let Some(ms) = decode(&bytes) {
            result.insert(key, (bytes, ms));
        }
    };
    load(Cue::Interface, "103.wav");
    load(Cue::Mine, "91.wav"); // SoundList.lst 的 10091
    for n in 1..=4 {
        load(Cue::Step(n >= 3, n % 2 == 0), &format!("{n}.wav"));
    }
    for id in 1..=u8::MAX {
        if classic::skill(id).is_none() {
            continue;
        }
        for part in 0..=2 {
            load(Cue::Spell(id, part), &format!("M{id}-{part}.wav"));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crystal_game_model::Position;

    #[test]
    fn magic_sound_cues_distinguish_windup_flight_and_hit() {
        let cast = Cast {
            owner: 1,
            at: 250,
            from: Position { x: 3, y: 5 },
            to: Position { x: 9, y: 6 },
            direction: 2,
            spell: 31,
            level: 1,
            target_id: 2,
        };
        let mut sounds = vec![];
        cues(cast, 0, |cue, at| sounds.push((cue, at)));
        assert_eq!(
            sounds,
            [
                (Cue::Spell(31, 0), 250),
                (Cue::Spell(31, 1), 750),
                (Cue::Spell(31, 2), 1050)
            ]
        );
        cues(Cast { spell: 2, ..cast }, 1, |cue, at| {
            sounds.push((cue, at))
        });
        assert_eq!(sounds.last(), Some(&(Cue::Spell(2, 1), 250)));
        cues(Cast { spell: 121, ..cast }, 0, |_, _| {
            panic!("未开放的技能音效")
        });
        assert!(decode(b"RIFF1234WAVE").is_none());
    }
}
