use super::{
    audio, front,
    game::{self, actors, hud, spells, terrain},
    layout, link, ClientOptions, SceneState,
};
use bevy::prelude::*;

pub struct ScenePlugin;
impl Plugin for ScenePlugin {
    fn build(&self, app: &mut App) {
        if let Some(render) = app.get_sub_app_mut(bevy::render::RenderApp) {
            render.add_systems(
                bevy::render::ExtractSchedule,
                game::outline::extract.after(bevy::text::extract_text2d_sprite),
            );
        }
        app.init_resource::<ClientOptions>()
            .init_resource::<link::Link>()
            .init_resource::<front::Front>()
            .init_resource::<terrain::View>()
            .init_resource::<actors::Roster>()
            .init_state::<SceneState>()
            .enable_state_scoped_entities::<SceneState>()
            .add_event::<front::Click>()
            .add_systems(Startup, (layout::setup, link::start, audio::setup))
            .add_systems(OnEnter(SceneState::Login), front::login)
            .add_systems(OnEnter(SceneState::Select), front::select)
            .add_systems(OnEnter(SceneState::Game), front::game)
            .add_systems(OnExit(SceneState::Game), (terrain::reset, actors::reset))
            .add_systems(
                Update,
                (
                    (link::pump, layout::collect),
                    terrain::load.run_if(in_state(SceneState::Game)),
                    (front::text_input, layout::click),
                    front::keyboard,
                    game::input.run_if(in_state(SceneState::Game)),
                    front::act,
                    link::sync_scene,
                    game::advance.run_if(in_state(SceneState::Game)),
                    (layout::draw, audio::play),
                    (layout::art, layout::labels),
                    (
                        (terrain::scroll, actors::sync, spells::emit),
                        actors::animate,
                        (actors::reveal, spells::animate),
                        terrain::paint,
                        hud::update,
                        actors::damage,
                    )
                        .chain()
                        .run_if(in_state(SceneState::Game)),
                )
                    .chain(),
            );
    }
}
