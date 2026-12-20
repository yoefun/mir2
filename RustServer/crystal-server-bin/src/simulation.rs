//! 无窗口的 Bevy 固定调度。网络线程处理连接，玩法代码不依赖 Bevy。
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bevy_app::{App, FixedUpdate, ScheduleRunnerPlugin};
use bevy_ecs::prelude::{In, IntoSystem, Res, Resource};
use bevy_time::{Fixed, Time, TimePlugin, Virtual};
use crystal_server_core::world::{World, WorldDatabase, WorldEvent};

type SharedWorld = Arc<Mutex<World<WorldDatabase>>>;
const STEP: Duration = Duration::from_millis(50);

#[derive(Resource)]
struct Simulation(SharedWorld);

fn simulate(clock: Res<Time<Fixed>>, world: Res<Simulation>) -> Vec<WorldEvent> {
    world
        .0
        .lock()
        .unwrap()
        .update(clock.elapsed().as_millis() as i64)
}

fn build(
    world: SharedWorld,
    mut dispatch: impl FnMut(Vec<WorldEvent>) + Send + Sync + 'static,
) -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin)
        .insert_resource(Simulation(world))
        .insert_resource(Time::<Fixed>::from_duration(STEP))
        // 最多追赶五步，避免一次长暂停造成无界事件堆积。
        .insert_resource(Time::<Virtual>::from_max_delta(STEP * 5))
        // 先释放世界锁，再按顺序消费本步产生的事件，不复制广播列表。
        .add_systems(
            FixedUpdate,
            simulate.pipe(move |In(events)| dispatch(events)),
        );
    app
}

pub(crate) fn run(
    world: SharedWorld,
    dispatch: impl FnMut(Vec<WorldEvent>) + Send + Sync + 'static,
) {
    build(world, dispatch)
        .add_plugins(ScheduleRunnerPlugin::run_loop(STEP))
        .run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_time::TimeUpdateStrategy;
    use crystal_server_core::world::WorldConfig;
    use crystal_shared_proto::map_types::WorldMapSetupData;

    #[test]
    fn fixed_schedule_preserves_order_releases_lock_and_limits_catch_up() {
        let cfg = WorldConfig::new(
            ".",
            ".",
            1,
            20,
            1.0,
            0,
            WorldMapSetupData {
                enabled: false,
                icons: vec![],
            },
            false,
            false,
        );
        let world = Arc::new(Mutex::new(World::new(WorldDatabase::new(), cfg)));
        let ticks = Arc::new(Mutex::new(Vec::new()));
        let recorded = ticks.clone();
        let mut app = build(world.clone(), move |_| {
            let now = world
                .try_lock()
                .expect("dispatch must run outside simulation lock")
                .current_time_ms();
            recorded.lock().unwrap().push(now);
        });
        for ms in [0, 49, 1, 125, 25, 5000] {
            app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                ms,
            )));
            app.update();
        }
        assert_eq!(
            *ticks.lock().unwrap(),
            [50, 100, 150, 200, 250, 300, 350, 400, 450]
        );
    }
}
