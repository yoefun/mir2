use super::{
    dialogs::Panel,
    front::{Click, Field, Front, Mode},
    game::actors::Body,
    layout::Section,
    link::Link,
    *,
};
use bevy::{
    input::keyboard::KeyboardInput,
    prelude::*,
    state::app::StatesPlugin,
    window::{Ime, PrimaryWindow},
};
use crystal_client_net::session::Phase;
use crystal_shared_proto::{select::SelectInfo, user::SUserInformation};

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, StatesPlugin))
        .init_resource::<Assets<Font>>()
        .init_resource::<Assets<Image>>()
        .init_resource::<Assets<TextureAtlasLayout>>()
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<ButtonInput<MouseButton>>()
        .add_event::<KeyboardInput>()
        .add_event::<Ime>()
        .insert_resource(ClientOptions {
            data_dir: "test-assets-missing/Data".into(),
            ..default()
        })
        .add_plugins(ScenePlugin);
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    app.world_mut().spawn(Camera2dBundle::default());
    app.update();
    app
}

fn click(app: &mut App, cmd: Click) {
    app.world_mut().send_event(cmd);
    app.update();
}

fn login_role(app: &mut App) {
    let mut link = app.world_mut().resource_mut::<Link>();
    link.session.phase = Phase::Select;
    link.session.roles.push(SelectInfo {
        index: 71,
        name: "比奇城".into(),
        level: 18,
        class: 2,
        gender: 1,
        last_access_binary: 0,
    });
    link.session.selected = Some(71);
    app.update();
    app.update();
}

fn hero() -> SUserInformation {
    SUserInformation {
        quest_inventory: vec![None; 40],
        object_id: 23,
        real_id: 71,
        name: "比奇城".into(),
        guild_name: String::new(),
        guild_rank: String::new(),
        name_colour_argb: -1,
        class: 2,
        gender: 1,
        level: 18,
        location_x: 21,
        location_y: 30,
        direction: 1,
        hair: 2,
        hp: 68,
        mp: 96,
        experience: 10,
        max_experience: 200,
        level_effects: 0,
        has_hero: false,
        hero_behaviour: 0,
        gold: 500,
        credit: 0,
        has_expanded_storage: false,
        expanded_storage_expiry_binary: 0,
        magics: vec![],
        summoned_creature_type: 0,
        creature_summoned: false,
        allow_observe: false,
        observer: false,
    }
}

#[test]
fn widgets_handle_clicks_chinese_ime_password_mask_and_mismatched_confirmation() {
    let mut app = app();
    let world = app.world_mut();
    let mut buttons = world.query::<(&Click, &mut Interaction)>();
    let (_, mut button) = buttons
        .iter_mut(world)
        .find(|(c, _)| matches!(c, Click::Mode(Mode::Register)))
        .unwrap();
    *button = Interaction::Pressed;
    app.update();
    let mut front = app.world_mut().resource_mut::<Front>();
    assert_eq!(front.mode, Mode::Register);
    front.replace(Field::Account, "player");
    front.replace(Field::Password, "abc123");
    front.replace(Field::Confirm, "abc1234");
    assert!(!front.display(Field::Password, false).contains("abc"));
    click(&mut app, Click::Submit);
    assert_eq!(
        app.world().resource::<Link>().session.status,
        "两次输入的密码不一致"
    );
    login_role(&mut app);
    click(&mut app, Click::Mode(Mode::Create));
    let world = app.world_mut();
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(world);
    world.send_event(Ime::Preedit {
        window,
        value: "dao".into(),
        cursor: None,
    });
    app.update();
    assert_eq!(app.world().resource::<Front>().value(Field::Name), "");
    app.world_mut().send_event(Ime::Commit {
        window,
        value: "道士甲".into(),
    });
    app.update();
    assert_eq!(app.world().resource::<Front>().value(Field::Name), "道士甲");
    let world = app.world_mut();
    let mut buttons = world.query::<&Click>();
    let classes: Vec<_> = buttons
        .iter(world)
        .filter_map(|c| match c {
            Click::Class(id) => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(classes.len(), 3);
    assert!(classes.iter().all(|&c| c < 3));
    click(&mut app, Click::Back);
    assert_eq!(app.world().resource::<Front>().mode, Mode::Select);
}

#[test]
fn full_scene_schedule_disposes_scoped_entities_and_keeps_idle_nodes_stable() {
    let mut app = app();
    login_role(&mut app);
    let mut link = app.world_mut().resource_mut::<Link>();
    link.session.phase = Phase::Playing;
    link.session.play.user = Some(hero());
    link.session.play.bag.inventory = vec![None; 46];
    link.session.play.bag.equipment = vec![None; 14];
    app.update();
    app.update();
    let world = app.world_mut();
    assert_eq!(
        *world.resource::<State<SceneState>>().get(),
        SceneState::Game
    );
    let body = world.query_filtered::<Entity, With<Body>>().single(world);
    let bases: Vec<_> = world
        .query::<(Entity, &Section)>()
        .iter(world)
        .filter_map(|(e, s)| (*s == Section::Base).then_some(e))
        .collect();
    assert!(bases.len() > 35);
    for panel in [
        Panel::Inventory,
        Panel::Character,
        Panel::Social,
        Panel::Skills,
        Panel::Quests,
        Panel::Guild,
        Panel::Settings,
    ] {
        click(&mut app, Click::Panel(panel));
        let world = app.world_mut();
        assert!(world
            .query::<&Section>()
            .iter(world)
            .any(|s| *s == Section::Popup));
        click(&mut app, Click::Close);
    }
    let world = app.world_mut();
    assert!(world
        .query::<&Section>()
        .iter(world)
        .all(|s| *s == Section::Base));
    assert!(bases.iter().all(|&e| world.get_entity(e).is_some()));
    world.resource_mut::<Link>().end("断线");
    app.update();
    app.update();
    let world = app.world_mut();
    assert_eq!(
        *world.resource::<State<SceneState>>().get(),
        SceneState::Login
    );
    assert!(world.get_entity(body).is_none());
    assert!(bases.iter().all(|&e| world.get_entity(e).is_none()));
    assert_eq!(world.query::<&Camera2d>().iter(world).count(), 1);
}

#[test]
fn guild_panel_commits_chinese_text_before_confirmation_and_checks_treasury_permissions() {
    use crate::dialogs::guild::{Command, Tab};
    use crystal_client_net::play::{Action, GuildAction, GuildPrompt};
    use crystal_shared_proto::guild::SGuildStatus;
    let mut app = app();
    login_role(&mut app);
    let mut link = app.world_mut().resource_mut::<Link>();
    link.session.phase = Phase::Playing;
    link.session.play.user = Some(hero());
    link.session.play.social.guild_prompt = Some(GuildPrompt::Create);
    app.update();
    app.update();
    let world = app.world_mut();
    let mut front = world.resource_mut::<Front>();
    front.show(Panel::Guild);
    front.focus = Some(Field::Guild);
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(world);
    world.send_event(Ime::Commit {
        window,
        value: "比奇同盟".into(),
    });
    world
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Enter);
    app.update();
    let front = app.world().resource::<Front>();
    assert_eq!(front.value(Field::Guild), "比奇同盟");
    assert!(front.guild.confirm.is_none());
    assert_eq!(front.focus, Some(Field::Guild));
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .reset(KeyCode::Enter);
    click(&mut app, Click::Guild(Command::Answer));
    assert!(matches!(&app.world().resource::<Front>().guild.confirm,
        Some((_,Action::Guild(GuildAction::Answer(GuildPrompt::Create,name)))) if name=="比奇同盟"));
    click(&mut app, Click::Guild(Command::Back));
    assert!(app.world().resource::<Front>().guild.confirm.is_none());
    let mut link = app.world_mut().resource_mut::<Link>();
    link.session.play.social.guild_prompt = None;
    link.session.play.social.guild = Some(SGuildStatus {
        guild_name: "比奇同盟".into(),
        guild_rank_name: "成员".into(),
        level: 0,
        experience: 0,
        max_experience: 0,
        gold: 100,
        spare_points: 0,
        member_count: 2,
        max_members: 5,
        voting: false,
        item_count: 0,
        buff_count: 0,
        my_options: 0,
        my_rank_id: 1,
    });
    click(&mut app, Click::Guild(Command::Tab(Tab::Funds)));
    let pay_buttons = |app: &mut App| {
        let world = app.world_mut();
        world
            .query::<&Click>()
            .iter(world)
            .filter_map(|c| match c {
                Click::Guild(Command::Pay(deposit)) => Some(*deposit),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(pay_buttons(&mut app), [true]);
    let mut link = app.world_mut().resource_mut::<Link>();
    link.session.play.social.guild.as_mut().unwrap().my_rank_id = 0;
    link.session.play.revision += 1;
    app.update();
    let buttons = pay_buttons(&mut app);
    assert_eq!(buttons.len(), 2);
    assert!(buttons.contains(&false));
    click(&mut app, Click::Guild(Command::Pay(false)));
    assert!(app.world().resource::<Front>().guild.confirm.is_none());
    app.world_mut()
        .resource_mut::<Front>()
        .replace(Field::Amount, "88");
    click(&mut app, Click::Guild(Command::Pay(false)));
    assert!(matches!(
        app.world().resource::<Front>().guild.confirm,
        Some((_, Action::Guild(GuildAction::Withdraw(88))))
    ));
    click(&mut app, Click::Close);
    assert!(app.world().resource::<Front>().guild.confirm.is_none());
    assert_eq!(app.world().resource::<Front>().value(Field::Amount), "");
}

#[test]
fn bag_buttons_check_split_amount_enter_and_replaced_items_before_a_move() {
    use crate::dialogs::inventory::{self, Command::*};
    use crystal_client_net::play::{Action, ItemGrid::Inventory};
    use crystal_shared_proto::item_types::{AwakeData, StatsMap, UserItemData};
    let mut app = app();
    login_role(&mut app);
    let mut link = app.world_mut().resource_mut::<Link>();
    link.session.phase = Phase::Playing;
    link.session.play.user = Some(hero());
    let slots = &mut link.session.play.bag.inventory;
    *slots = vec![None; 46];
    slots[8] = Some(UserItemData {
        unique_id: 1001,
        item_index: 658,
        current_dura: 0,
        max_dura: 0,
        count: 9,
        soul_bound_id: -1,
        identified: true,
        cursed: false,
        slots: vec![],
        gem_count: 0,
        added_stats: StatsMap { entries: vec![] },
        awake: AwakeData {
            awake_type: 0,
            values: vec![],
        },
        refined_value: 0,
        refine_added: 0,
        refine_success_chance: 0,
        wedding_ring: 0,
        expire_info: None,
        rental_information: None,
        is_shop_item: false,
        sealed_info: None,
        gm_made: false,
    });
    app.update();
    app.update();
    click(&mut app, Click::Panel(Panel::Inventory));
    click(&mut app, Click::Item(Select(Inventory, 8)));
    let world = app.world_mut();
    let mut buttons = world.query::<(&Click, &mut Interaction)>();
    let (_, mut button) = buttons
        .iter_mut(world)
        .find(|(c, _)| matches!(c, Click::Item(Split(Inventory, 8))))
        .expect("可叠加物品应有拆分按钮");
    *button = Interaction::Pressed;
    app.update();
    let mut front = app.world_mut().resource_mut::<Front>();
    assert_eq!(front.focus, Some(Field::Amount));
    assert_eq!(front.value(Field::Amount), "4");
    front.replace(Field::Amount, "9");
    let key = |app: &mut App| {
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Enter);
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .reset(KeyCode::Enter);
    };
    key(&mut app);
    assert_eq!(
        app.world()
            .resource::<Link>()
            .session
            .play
            .messages
            .back()
            .unwrap(),
        "拆分数量必须小于原数量"
    );
    let mut front = app.world_mut().resource_mut::<Front>();
    assert!(front.items.splitting);
    front.replace(Field::Amount, "3");
    app.world_mut()
        .resource_scope(|world, mut front: Mut<Front>| {
            let play = &world.resource::<Link>().session.play;
            assert_eq!(
                inventory::action(Confirm, &mut front, play).unwrap(),
                Some(Action::Split(Inventory, 8, 3))
            );
            assert!(front.items.source.is_none());
            assert_eq!(front.value(Field::Amount), "");
        });
    click(&mut app, Click::Item(Select(Inventory, 8)));
    click(&mut app, Click::Item(Move(Inventory, 8)));
    app.world_mut()
        .resource_mut::<Link>()
        .session
        .play
        .bag
        .inventory[8]
        .as_mut()
        .unwrap()
        .unique_id = 1002;
    app.world_mut()
        .resource_scope(|world, mut front: Mut<Front>| {
            let play = &world.resource::<Link>().session.play;
            assert!(inventory::action(Select(Inventory, 9), &mut front, play).is_err());
            assert!(front.items.source.is_none());
        });
}

#[test]
fn dropping_currency_confirms_the_actual_amount_again_after_an_edit() {
    use crate::dialogs::inventory::{self, Command};
    use crystal_client_net::play::{Action, Play};
    let mut play = Play::default();
    play.user = Some(hero());
    let mut front = Front::default();
    front.show(Panel::Inventory);
    let click = |front: &mut Front| inventory::action(Command::Gold, front, &play);
    assert_eq!(click(&mut front).unwrap(), None);
    assert_eq!(front.focus, Some(Field::Amount));
    for amount in ["0", "999", "-2", "四十"] {
        front.replace(Field::Amount, amount);
        assert!(click(&mut front).is_err());
    }
    front.replace(Field::Amount, "500");
    assert_eq!(click(&mut front).unwrap(), None);
    assert_eq!(front.items.coins, Some(500));
    front.replace(Field::Amount, "4");
    assert_eq!(click(&mut front).unwrap(), None);
    assert_eq!(front.items.coins, Some(4));
    assert_eq!(click(&mut front).unwrap(), Some(Action::DropGold(4)));
    assert_eq!(front.items.coins, None);
    assert_eq!(front.value(Field::Amount), "");
    assert_eq!(play.user.unwrap().gold, 500);
}

#[test]
fn full_party_panel_and_map_markers_ignore_stale_locations_without_rebuilding_on_steps() {
    use crate::game::hud::MapMarker;
    use crate::layout::Dynamic;
    use crystal_client_net::play::Action;
    use crystal_game_model::Position;
    use crystal_shared_proto::{login::ServerPacketId as Id, user::group::*};
    let mut app = app();
    login_role(&mut app);
    let mut link = app.world_mut().resource_mut::<Link>();
    link.session.phase = Phase::Playing;
    let play = &mut link.session.play;
    play.user = Some(hero());
    play.map.file = "0".to_string();
    play.motion.pos = Position { x: 1, y: 1 };
    let location = |x: i32| {
        SSendMemberLocation {
            member_name: "紫霞道友".into(),
            member_location_x: x,
            member_location_y: 3,
        }
        .encode()
        .unwrap()
        .payload
    };
    for i in 0..15 {
        let name = match i {
            0 => "比奇城".to_string(),
            14 => "紫霞道友".into(),
            _ => format!("队友{i}"),
        };
        let payload = SAddMember { name }.encode().unwrap().payload;
        play.apply(Id::AddMember, &payload, 0).unwrap();
    }
    let area = |s: &str| {
        SGroupMembersMap {
            player_name: "紫霞道友".into(),
            player_map: s.into(),
        }
        .encode()
        .unwrap()
        .payload
    };
    play.apply(Id::GroupMembersMap, &area("比奇省"), 0).unwrap();
    play.apply(Id::SendMemberLocation, &location(2), 0).unwrap();
    app.update();
    app.update();
    click(&mut app, Click::Panel(Panel::Social));
    let world = app.world_mut();
    let popup: Vec<_> = world
        .query::<(Entity, &Section)>()
        .iter(world)
        .filter_map(|(entity, s)| (*s == Section::Popup).then_some(entity))
        .collect();
    let rows = world
        .query::<&Dynamic>()
        .iter(world)
        .filter(|d| matches!(d, Dynamic::GroupLocation(_)))
        .count();
    assert_eq!(rows, 15);
    let buttons = world
        .query::<&Click>()
        .iter(world)
        .filter(|cmd| matches!(cmd, Click::Play(Action::Kick(_))))
        .count();
    assert_eq!(buttons, 14);
    let marker_positions = |world: &mut World| {
        let mut markers = world.query::<&MapMarker>();
        let play = &world.resource::<Link>().session.play;
        markers
            .iter(world)
            .filter_map(|marker| marker.position(play))
            .collect::<Vec<_>>()
    };
    let shown = marker_positions(world);
    assert_eq!(shown.len(), 2);
    assert!(shown.contains(&Position { x: 2, y: 3 }));
    world
        .resource_mut::<Link>()
        .session
        .play
        .apply(Id::SendMemberLocation, &location(4), 100)
        .unwrap();
    app.update();
    let world = app.world_mut();
    assert!(marker_positions(world).contains(&Position { x: 4, y: 3 }));
    assert!(popup
        .iter()
        .all(|&entity| world.get_entity(entity).is_some()));
    let mut link = world.resource_mut::<Link>();
    let play = &mut link.session.play;
    play.apply(Id::GroupMembersMap, &area("盟重省"), 101)
        .unwrap();
    assert!(play.social.locations["紫霞道友"].position.is_none());
    play.apply(Id::SendMemberLocation, &location(5), 103)
        .unwrap();
    assert_eq!(marker_positions(world), [Position { x: 1, y: 1 }]);
    let mut link = world.resource_mut::<Link>();
    let play = &mut link.session.play;
    play.apply(Id::DeleteGroup, &[], 104).unwrap();
    play.apply(Id::GroupMembersMap, &area("比奇省"), 105)
        .unwrap();
    play.apply(Id::SendMemberLocation, &location(6), 106)
        .unwrap();
    assert!(play.social.locations.is_empty());
}

#[test]
fn body_hides_independent_layers_until_ready_and_names_follow_death_and_revival() {
    use crate::game::actors::{MainLayer, Nameplate, Part};
    use crystal_client_net::play::Pose;
    let mut app = app();
    login_role(&mut app);
    let mut link = app.world_mut().resource_mut::<Link>();
    link.session.phase = Phase::Playing;
    link.session.play.user = Some(hero());
    link.session.play.bag.inventory = vec![None; 46];
    link.session.play.bag.equipment = vec![None; 14];
    app.update();
    app.update();
    let world = app.world_mut();
    let body = world.query_filtered::<Entity, With<Body>>().single(world);
    let torso = world
        .query_filtered::<Entity, With<MainLayer>>()
        .single(world);
    let layers: Vec<_> = world
        .query_filtered::<Entity, (With<Part>, Without<MainLayer>)>()
        .iter(world)
        .collect();
    assert_eq!(layers.len(), 2);
    let overlays = world
        .query::<&crate::game::outline::HeroLayer>()
        .iter(world)
        .count();
    assert_eq!(overlays, 2);
    let label = world
        .query_filtered::<Entity, With<Nameplate>>()
        .single(world);
    let visibility = |app: &App, id: Entity| *app.world().get::<Visibility>(id).unwrap();
    // 测试文件夹没有图库，按独立帧到达的顺序模拟子图层可见性变化。
    assert_eq!(visibility(&app, body), Visibility::Hidden);
    for layer in layers {
        *app.world_mut().get_mut::<Visibility>(layer).unwrap() = Visibility::Inherited;
    }
    app.update();
    assert_eq!(visibility(&app, body), Visibility::Hidden);
    *app.world_mut().get_mut::<Visibility>(torso).unwrap() = Visibility::Inherited;
    app.update();
    assert_eq!(visibility(&app, body), Visibility::Inherited);
    assert_eq!(visibility(&app, label), Visibility::Inherited);
    for (pose, expected) in [
        (Pose::Dead, Visibility::Hidden),
        (Pose::Skeleton, Visibility::Hidden),
        (Pose::Idle, Visibility::Inherited),
    ] {
        app.world_mut()
            .resource_mut::<Link>()
            .session
            .play
            .motion
            .pose = pose;
        app.update();
        assert_eq!(visibility(&app, label), expected);
        assert_eq!(visibility(&app, body), Visibility::Inherited);
    }
}
