//! 1024 × 768 逻辑画布。静态控件按场景构建，动态文字、图标和按钮只在值变化时更新。
use super::{
    front::{Click, Field, Front},
    link::Link,
    ClientOptions, SceneState,
};
use bevy::{prelude::*, ui::FocusPolicy};
use crystal_client_asset::classic::{Library, Picture, PictureCache, TitleAtlas};
use crystal_client_net::play::{Play, Pose};
use crystal_game_model::{classic::CLASS_NAMES, stats::Stat};

pub const GOLD: Color = Color::srgb(1., 0.83, 0.48);
pub const INK: Color = Color::srgb(0.115, 0.086, 0.066);
pub const PAPER: Color = Color::srgb(0.96, 0.89, 0.72);
pub const MUTED: Color = Color::srgb(0.77, 0.68, 0.54);
pub const JADE: Color = Color::srgb(0.57, 0.93, 0.68);
pub const RED: Color = Color::srgb(1., 0.5, 0.36);
pub const BRONZE: Color = Color::srgb(0.60, 0.43, 0.24);
const BUTTON: Color = Color::srgb(0.235, 0.137, 0.079);

#[derive(Resource)]
pub(crate) struct Fonts {
    pub body: Handle<Font>,
    pub title: Handle<Font>,
}

pub(crate) fn setup(
    options: Res<ClientOptions>,
    mut fonts: ResMut<Assets<Font>>,
    mut images: ResMut<Assets<Image>>,
    mut layouts: ResMut<Assets<TextureAtlasLayout>>,
    mut commands: Commands,
) {
    let load = |path: &std::path::Path| {
        std::fs::read(path)
            .ok()
            .and_then(|b| Font::try_from_bytes(b).ok())
    };
    let body = options
        .fonts()
        .find_map(|p| load(&p))
        .map(|f| fonts.add(f))
        .unwrap_or_else(|| {
            warn!("未找到中文字体，请通过 --font 设置中文字体文件");
            Handle::default()
        });
    let title = load(std::path::Path::new("C:/Windows/Fonts/simkai.ttf"))
        .map(|f| fonts.add(f))
        .unwrap_or_else(|| body.clone());
    commands.insert_resource(Fonts { body, title });
    commands.insert_resource(TitleAtlas::load(
        &options.data_dir,
        &mut images,
        &mut layouts,
    ));
    commands.insert_resource(PictureCache::new(options.data_dir.clone()));
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Section {
    Base,
    Popup,
}

#[derive(Component, Clone, Copy)]
pub(crate) enum Dynamic {
    Status,
    Input(Field),
    Info,
    Map,
    Chat,
    Life,
    Mana,
    Exp,
    Gold,
    Target,
    Skill(u8),
    Key(usize),
    Location,
    GroupLocation(usize),
    Tip,
    Buffs,
    Ailments,
}
#[derive(Component, Clone, Copy)]
pub(crate) struct Artwork(pub Picture);

#[derive(Component, Clone, Copy)]
pub(crate) struct Preview {
    pub center: Vec2,
    pub base: usize,
    pub overlay: bool,
}

#[derive(Component, Clone, Copy)]
pub(crate) struct ButtonSkin(pub Option<usize>);
#[derive(Component)]
pub(crate) struct Block;

pub(crate) struct Ui<'a, 'w, 's> {
    pub commands: &'a mut Commands<'w, 's>,
    pub fonts: &'a Fonts,
    pub atlas: &'a TitleAtlas,
    pub state: SceneState,
    pub section: Section,
    pub z: i32,
}

pub fn area(x: f32, y: f32, w: f32, h: f32) -> Style {
    Style {
        position_type: PositionType::Absolute,
        left: Val::Px(x),
        top: Val::Px(y),
        width: Val::Px(w),
        height: Val::Px(h),
        ..default()
    }
}

impl Ui<'_, '_, '_> {
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) -> Entity {
        self.commands
            .spawn((
                NodeBundle {
                    style: area(x, y, w, h),
                    background_color: color.into(),
                    z_index: ZIndex::Global(self.z),
                    focus_policy: FocusPolicy::Pass,
                    ..default()
                },
                StateScoped(self.state),
                self.section,
            ))
            .id()
    }
    pub fn panel(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let z = self.z;
        self.rect(
            x - 3.,
            y - 3.,
            w + 6.,
            h + 6.,
            Color::srgba(0.02, 0.01, 0., 0.8),
        );
        self.z += 1;
        let root = self
            .commands
            .spawn((
                NodeBundle {
                    style: Style {
                        border: UiRect::all(Val::Px(1.)),
                        ..area(x, y, w, h)
                    },
                    background_color: Color::srgba(0.063, 0.05, 0.043, 0.97).into(),
                    border_color: BRONZE.into(),
                    focus_policy: FocusPolicy::Block,
                    z_index: ZIndex::Global(self.z),
                    ..default()
                },
                Block,
                Interaction::None,
                StateScoped(self.state),
                self.section,
            ))
            .id();
        let _ = root;
        self.z += 1;
        self.rect(x + 4., y + 4., w - 8., 1., Color::srgb(0.37, 0.24, 0.13));
        self.rect(
            x + 4.,
            y + h - 5.,
            w - 8.,
            1.,
            Color::srgb(0.37, 0.24, 0.13),
        );
        for (cx, cy) in [
            (x, y),
            (x + w - 5., y),
            (x, y + h - 5.),
            (x + w - 5., y + h - 5.),
        ] {
            self.rect(cx, cy, 5., 5., GOLD);
        }
        self.z = z + 3;
    }

    pub fn text(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        size: f32,
        color: Color,
        s: impl Into<String>,
    ) -> Entity {
        self.label(x, y, w, size, color, s.into(), false)
    }
    pub fn center(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        size: f32,
        color: Color,
        s: impl Into<String>,
    ) -> Entity {
        self.label(x, y, w, size, color, s.into(), true)
    }
    fn label(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        size: f32,
        color: Color,
        s: String,
        center: bool,
    ) -> Entity {
        let font = if size >= 24. {
            self.fonts.title.clone()
        } else {
            self.fonts.body.clone()
        };
        let mut bundle = TextBundle::from_section(
            s,
            TextStyle {
                font,
                font_size: size,
                color,
            },
        );
        bundle.style = Style {
            position_type: PositionType::Absolute,
            left: Val::Px(x),
            top: Val::Px(y),
            width: Val::Px(w),
            ..default()
        };
        if center {
            bundle.text.justify = JustifyText::Center;
        }
        bundle.focus_policy = FocusPolicy::Pass;
        bundle.z_index = ZIndex::Global(self.z + 3);
        self.commands
            .spawn((bundle, StateScoped(self.state), self.section))
            .id()
    }
    pub fn bound(&mut self, x: f32, y: f32, w: f32, size: f32, color: Color, what: Dynamic) {
        let e = self.text(x, y, w, size, color, "");
        self.commands.entity(e).insert(what);
    }
    pub fn title(&mut self, id: usize, x: f32, y: f32, scale: f32) -> Entity {
        let (atlas, r) = self.atlas.get(id).expect("中文图集中缺少标题");
        self.commands
            .spawn((
                ImageBundle {
                    image: UiImage::new(self.atlas.texture.clone()),
                    style: area(x, y, r.width as f32 * scale, r.height as f32 * scale),
                    focus_policy: FocusPolicy::Pass,
                    z_index: ZIndex::Global(self.z + 1),
                    ..default()
                },
                atlas,
                StateScoped(self.state),
                self.section,
            ))
            .id()
    }
    pub fn icon(&mut self, picture: Picture, x: f32, y: f32, w: f32, h: f32) -> Entity {
        self.commands
            .spawn((
                ImageBundle {
                    style: area(x, y, w, h),
                    z_index: ZIndex::Global(self.z + 2),
                    focus_policy: FocusPolicy::Pass,
                    visibility: Visibility::Hidden,
                    ..default()
                },
                Artwork(picture),
                StateScoped(self.state),
                self.section,
            ))
            .id()
    }
    pub fn preview(&mut self, class: u8, gender: u8, x: f32, y: f32) {
        let base = 20 + class as usize * 20 + gender as usize * 280;
        for overlay in [false, true] {
            self.commands.spawn((
                ImageBundle {
                    style: area(x, y, 1., 1.),
                    focus_policy: FocusPolicy::Pass,
                    z_index: ZIndex::Global(self.z + overlay as i32),
                    visibility: Visibility::Hidden,
                    ..default()
                },
                Preview {
                    center: Vec2::new(x, y),
                    base,
                    overlay,
                },
                StateScoped(self.state),
                self.section,
            ));
        }
    }
    pub fn picture_button(
        &mut self,
        id: usize,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        cmd: Click,
    ) -> Entity {
        let (atlas, _) = self.atlas.get(id).expect("中文图集中缺少按钮");
        self.commands
            .spawn((
                ButtonBundle {
                    style: area(x, y, w, h),
                    image: UiImage::new(self.atlas.texture.clone()),
                    z_index: ZIndex::Global(self.z + 1),
                    ..default()
                },
                atlas,
                ButtonSkin(Some(id)),
                cmd,
                Block,
                StateScoped(self.state),
                self.section,
            ))
            .id()
    }
    pub fn button(&mut self, x: f32, y: f32, w: f32, h: f32, label: &str, cmd: Click) -> Entity {
        self.select(x, y, w, h, label, cmd, false)
    }
    pub fn select(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: &str,
        cmd: Click,
        selected: bool,
    ) -> Entity {
        let color = if selected {
            Color::srgb(0.48, 0.195, 0.085)
        } else {
            BUTTON
        };
        let entity = self
            .commands
            .spawn((
                ButtonBundle {
                    style: Style {
                        border: UiRect::all(Val::Px(1.)),
                        ..area(x, y, w, h)
                    },
                    background_color: color.into(),
                    border_color: if selected { GOLD } else { BRONZE }.into(),
                    z_index: ZIndex::Global(self.z + 1),
                    ..default()
                },
                ButtonSkin(None),
                cmd,
                Block,
                StateScoped(self.state),
                self.section,
            ))
            .id();
        if !label.is_empty() {
            self.center(
                x + 1.,
                y + (h - 18.) / 2.,
                w - 2.,
                14.,
                if selected { Color::WHITE } else { PAPER },
                label,
            );
        }
        entity
    }
    pub fn input(&mut self, x: f32, y: f32, w: f32, field: Field) {
        self.commands.spawn((
            ButtonBundle {
                style: Style {
                    border: UiRect::all(Val::Px(1.)),
                    ..area(x, y, w, 30.)
                },
                background_color: Color::srgb(0.03, 0.027, 0.022).into(),
                border_color: BRONZE.into(),
                z_index: ZIndex::Global(self.z + 1),
                ..default()
            },
            Click::Focus(field),
            Block,
            StateScoped(self.state),
            self.section,
        ));
        self.bound(x + 8., y + 5., w - 14., 15., PAPER, Dynamic::Input(field));
    }
}

pub(crate) fn click(
    mut q: Query<
        (
            &Interaction,
            &Click,
            Option<&ButtonSkin>,
            Option<&mut TextureAtlas>,
            &mut BorderColor,
        ),
        Changed<Interaction>,
    >,
    atlas: Res<TitleAtlas>,
    mut events: EventWriter<Click>,
) {
    for (interaction, cmd, skin, image, mut border) in &mut q {
        let state = match *interaction {
            Interaction::None => 0,
            Interaction::Hovered => 1,
            Interaction::Pressed => 2,
        };
        if let (Some(ButtonSkin(Some(id))), Some(mut image)) = (skin, image) {
            if let Some((next, _)) = atlas.get(*id + state) {
                image.index = next.index;
            }
        } else if skin.is_some() {
            border.0 = if state == 0 { BRONZE } else { GOLD };
        }
        if *interaction == Interaction::Pressed {
            events.send(cmd.clone());
        }
    }
}

pub(crate) fn collect(mut cache: ResMut<PictureCache>, mut images: ResMut<Assets<Image>>) {
    cache.collect(&mut images);
}

pub(crate) fn art(
    mut cache: ResMut<PictureCache>,
    link: Res<Link>,
    mut icons: Query<(&Artwork, &mut UiImage, &mut Visibility), Without<Preview>>,
    mut previews: Query<(&Preview, &mut UiImage, &mut Visibility, &mut Style), Without<Artwork>>,
) {
    for (art, mut image, mut visible) in &mut icons {
        if let Some(sprite) = cache.request(art.0) {
            if image.texture != sprite.texture {
                image.texture = sprite.texture.clone();
            }
            if *visible == Visibility::Hidden {
                *visible = Visibility::Inherited;
            }
        }
    }
    for (preview, mut image, mut visible, mut style) in &mut previews {
        let index =
            preview.base + if preview.overlay { 560 } else { 0 } + ((link.now / 250) % 16) as usize;
        let library = if preview.overlay {
            Library::SelectGlow
        } else {
            Library::Select
        };
        let Some(sprite) = cache.request(Picture(library, index)) else {
            continue;
        };
        if sprite.texture != image.texture {
            image.texture = sprite.texture.clone();
            let scale = 1.16;
            let pos = preview.center + sprite.offset * scale;
            *style = area(pos.x, pos.y, sprite.size.x * scale, sprite.size.y * scale);
            *visible = Visibility::Inherited;
        }
    }
}

pub(crate) fn draw(
    mut commands: Commands,
    state: Res<State<SceneState>>,
    mut front: ResMut<Front>,
    link: Res<Link>,
    atlas: Res<TitleAtlas>,
    fonts: Res<Fonts>,
    roots: Query<(Entity, &Section)>,
    mut last: Local<(u64, u64)>,
) {
    let game = *state.get() == SceneState::Game;
    let play = &link.session.play;
    if game && front.panel.is_some() && *last != (play.revision, play.bag.revision) {
        front.popup_dirty = true;
    }
    *last = (play.revision, play.bag.revision);
    if !front.base_dirty && !front.popup_dirty {
        return;
    }
    for (entity, &section) in &roots {
        if (section == Section::Base && front.base_dirty)
            || (section == Section::Popup && front.popup_dirty)
        {
            commands.entity(entity).despawn_recursive();
        }
    }
    let mut ui = Ui {
        commands: &mut commands,
        state: *state.get(),
        fonts: &fonts,
        atlas: &atlas,
        section: Section::Base,
        z: 0,
    };
    if front.base_dirty {
        match *state.get() {
            SceneState::Login => super::login::draw(&mut ui, &front, &link),
            SceneState::Select => super::select::draw(&mut ui, &front, &link),
            SceneState::Game => super::game::hud::draw(&mut ui),
        }
        front.base_dirty = false;
    }
    if front.popup_dirty {
        if game {
            ui.section = Section::Popup;
            ui.z = 40;
            super::dialogs::draw(&mut ui, &front, play);
        }
        front.popup_dirty = false;
    }
}

pub fn brief(text: &str, n: usize) -> String {
    if text.chars().count() <= n {
        return text.to_owned();
    }
    text.chars()
        .take(n.saturating_sub(1))
        .chain(std::iter::once('…'))
        .collect()
}

fn hud(what: Dynamic, play: &Play, link: &Link, front: &Front) -> String {
    let Some(p) = &play.user else {
        return String::new();
    };
    match what {
        Dynamic::Info => format!(
            "{}  ·  {}级{}",
            brief(&p.name, 10),
            p.level,
            CLASS_NAMES[p.class as usize]
        ),
        Dynamic::Map => play.map.display_name().to_owned(),
        Dynamic::GroupLocation(row) => {
            let Some(entry) = play
                .social
                .group
                .get(row)
                .and_then(|name| play.social.locations.get(name))
            else {
                return String::new();
            };
            let area = brief(&entry.map, 8);
            match entry.position {
                Some(p) => format!("{area}   ({}, {})", p.x, p.y),
                None => area,
            }
        }
        Dynamic::Location => format!(
            "{}，{}    {} ms",
            play.motion.pos.x,
            play.motion.pos.y,
            link.session.ping_ms.unwrap_or(0)
        ),
        Dynamic::Life => format!("生命   {} / {}", p.hp, play.attributes.total.get(Stat::HP)),
        Dynamic::Mana => format!("魔力   {} / {}", p.mp, play.attributes.total.get(Stat::MP)),
        Dynamic::Exp => {
            if p.max_experience > 0 {
                format!(
                    "经验   {:.1}%",
                    100. * (p.experience as f64 / p.max_experience as f64).clamp(0., 1.)
                )
            } else {
                format!("经验   {}", p.experience)
            }
        }
        Dynamic::Gold => format!("金币   {}", p.gold),
        Dynamic::Buffs => play
            .buffs
            .values()
            .filter_map(|b| match b.remaining_ms(link.now) {
                Some(0) => None,
                Some(_) if b.paused => Some(format!("{} 已暂停", b.label)),
                Some(ms) => Some(format!("{} {}秒", b.label, ms.div_ceil(1000))),
                None => Some(b.label.to_owned()),
            })
            .collect::<Vec<_>>()
            .join("   "),
        Dynamic::Ailments => play
            .condition
            .ailments()
            .chain(play.attributes.overloaded().then_some("负重过高，无法跑步"))
            .collect::<Vec<_>>()
            .join("   "),
        Dynamic::Target => {
            play.target
                .and_then(|id| play.nearby.get(&id))
                .map_or(String::new(), |o| {
                    let mut name = o.name.clone();
                    if let Some(health) = o.health.filter(|_| o.health_until > link.now) {
                        name.push_str(&format!("   {health}%"));
                    }
                    for text in o.condition.ailments() {
                        name.push_str("  ");
                        name.push_str(text);
                    }
                    name
                })
        }
        Dynamic::Chat => {
            let n = if front.chat_history { 12 } else { 4 };
            let lines: Vec<_> = play
                .messages
                .iter()
                .skip(play.messages.len().saturating_sub(n))
                .map(|v| brief(v, 29))
                .collect();
            lines.join("\n")
        }
        Dynamic::Skill(k) => play.magics.iter().find(|m| m.key == k).map_or_else(
            || format!("F{k}"),
            |m| {
                let wait = play
                    .cooldowns
                    .get(&m.spell)
                    .copied()
                    .unwrap_or(0)
                    .saturating_sub(link.now);
                let name =
                    crystal_game_model::classic::skill(m.spell).map_or(m.name.as_str(), |s| s.name);
                if wait > 0 {
                    format!("F{k}  {}秒", wait.div_ceil(1000))
                } else {
                    format!("F{k} {}", brief(name, 5))
                }
            },
        ),
        Dynamic::Key(i) => play
            .bag
            .inventory
            .get(i)
            .and_then(Option::as_ref)
            .map_or_else(
                || format!("{}", i + 1),
                |it| format!("{}  ×{}", i + 1, it.count),
            ),
        Dynamic::Tip => {
            if play.dead || play.motion.pose == Pose::Dead {
                "按 R 回城复活".into()
            } else {
                String::new()
            }
        }
        _ => String::new(),
    }
}

pub(crate) fn labels(
    front: Res<Front>,
    link: Res<Link>,
    mut bound: Query<(Ref<Dynamic>, &mut Text)>,
    mut previous: Local<Option<(u64, u64, u64, bool)>>,
    mut borders: Query<(&Click, &mut BorderColor)>,
) {
    let play = &link.session.play;
    // 位置、背包、聊天有变化时立即更新。无变化时只需刷新倒计时和光标。
    let snapshot = (
        play.revision,
        play.bag.revision,
        link.now / 250,
        front.chat_history,
    );
    let changed = previous.as_ref() != Some(&snapshot);
    if changed {
        *previous = Some(snapshot);
    }
    for (kind, mut text) in &mut bound {
        if !changed
            && !kind.is_added()
            && !matches!(*kind, Dynamic::Input(_) | Dynamic::Status | Dynamic::Target)
        {
            continue;
        }
        let s = match *kind {
            Dynamic::Status => brief(&link.session.status, 36),
            Dynamic::Input(field) => {
                let value = front.display(field, (link.now / 500) % 2 == 0);
                if field == Field::Chat && value.is_empty() && front.focus != Some(field) {
                    "按回车聊天".into()
                } else if field == Field::Chat && value.chars().count() > 28 {
                    value.chars().skip(value.chars().count() - 28).collect()
                } else {
                    value
                }
            }
            what => hud(what, &link.session.play, &link, &front),
        };
        if text.sections[0].value != s {
            text.sections[0].value = s;
        }
    }
    if front.is_changed() {
        for (cmd, mut border) in &mut borders {
            if let Click::Focus(field) = cmd {
                let color = if front.focus == Some(*field) {
                    GOLD
                } else {
                    BRONZE
                };
                if border.0 != color {
                    border.0 = color;
                }
            }
        }
    }
}
