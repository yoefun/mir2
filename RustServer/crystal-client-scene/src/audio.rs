//! 声音与画面共用服务器动作时刻。异步加载，切图或静音时清理未播放的命中音。
use crate::{
    front::{Click, Front},
    link::Link,
    ClientOptions, SceneState,
};
use bevy::{
    prelude::*,
    tasks::{block_on, IoTaskPool, Task},
};
use crystal_client_asset::sound::{self, Cue, SoundFiles};
use crystal_client_net::play::{ObjectKind, Pose};
use std::collections::{HashMap, HashSet};

#[derive(Resource, Default)]
pub(crate) struct Sounds {
    loading: Option<Task<SoundFiles>>,
    sources: HashMap<Cue, (Handle<AudioSource>, u64)>,
    pending: Vec<(Cue, u64)>,
    epoch: u64,
    last_step: Option<u64>,
    right: bool,
}

#[derive(Component)]
pub(crate) struct Voice(u64);

pub(crate) fn setup(
    options: Res<ClientOptions>,
    assets: Option<Res<Assets<AudioSource>>>,
    mut commands: Commands,
) {
    let mut sounds = Sounds::default();
    if let (Some(_), Some(root)) = (assets, options.data_dir.parent()) {
        let dir = root.join("Sound");
        sounds.loading = Some(IoTaskPool::get().spawn(async move { sound::read_sounds(&dir) }));
    }
    commands.insert_resource(sounds);
}

pub(crate) fn play(
    mut commands: Commands,
    mut sounds: ResMut<Sounds>,
    front: Res<Front>,
    link: Res<Link>,
    mut clicks: EventReader<Click>,
    mut assets: Option<ResMut<Assets<AudioSource>>>,
    voices: Query<(Entity, &Voice)>,
    state: Res<State<SceneState>>,
    mut played: Local<HashSet<Cue>>,
) {
    let button = clicks.read().any(|cmd| !matches!(cmd, Click::Play(_)));
    let sounds = &mut *sounds;
    if sounds.loading.as_ref().is_some_and(Task::is_finished) {
        let files = block_on(sounds.loading.take().unwrap());
        if let Some(assets) = assets.as_mut() {
            for (cue, (bytes, ms)) in files {
                let source = assets.add(AudioSource {
                    bytes: bytes.into(),
                });
                sounds.sources.insert(cue, (source, ms));
            }
        }
    }
    let now = link.now;
    let scene = &link.session.play;
    let changed = sounds.epoch != scene.map_epoch;
    let game = *state.get() == SceneState::Game;
    if changed || !game || !front.sound {
        sounds.epoch = scene.map_epoch;
        sounds.pending.clear();
        sounds.last_step = None;
    }
    let mut count = 0;
    for (entity, voice) in &voices {
        // 无音频设备时 AudioSink 不会自动结束，限制等待中的实体寿命。
        if !front.sound || changed || voice.0 <= now {
            commands.entity(entity).despawn();
        } else {
            count += 1;
        }
    }
    if !front.sound || sounds.sources.is_empty() {
        return;
    }
    if button {
        sounds.pending.push((Cue::Interface, now));
    }
    if game {
        let motion = scene.motion;
        if matches!(motion.pose, Pose::Walk | Pose::Run) && sounds.last_step != Some(motion.since) {
            sounds.last_step = Some(motion.since);
            sounds.right = !sounds.right;
            sounds
                .pending
                .push((Cue::Step(motion.pose == Pose::Run, sounds.right), now));
        }
        for &cast in &scene.casts {
            if cast.from.distance(motion.pos) > 12 {
                continue;
            }
            let gender = if scene.is_me(cast.owner) {
                scene.user.as_ref().map_or(0, |u| u.gender)
            } else {
                match scene.nearby.get(&cast.owner).map(|a| a.kind) {
                    Some(ObjectKind::Player { gender, .. }) => gender,
                    _ => 0,
                }
            };
            sound::cues(cast, gender, |cue, at| {
                if sounds.pending.len() < 96 {
                    sounds.pending.push((cue, at));
                }
            });
        }
    }
    played.clear();
    sounds.pending.retain(|&(cue, at)| {
        if at > now {
            return true;
        }
        if now - at > 200 || count >= 16 || !played.insert(cue) {
            return false;
        }
        let source = sound::source(cue, &sounds.sources).and_then(|key| sounds.sources.get(&key));
        if let Some((source, ms)) = source {
            commands.spawn((
                AudioBundle {
                    source: source.clone(),
                    settings: PlaybackSettings::DESPAWN,
                },
                Voice(now + ms + 1000),
            ));
            count += 1;
        }
        false
    });
}
