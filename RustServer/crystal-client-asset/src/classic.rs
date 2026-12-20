//! Bevy 资产桥。保留正在显示的强句柄，异步读取图块，不在渲染循环等待解压。
mod shadow;
use bevy::{
    prelude::*,
    render::{
        render_asset::RenderAssetUsages,
        render_resource::{Extent3d, TextureDimension, TextureFormat},
    },
    tasks::{block_on, AsyncComputeTaskPool, Task},
};
pub use crystal_lib::Frame;
use crystal_lib::{
    localization::{self, Region},
    LibFile, LibImage,
};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq)]
pub enum Library {
    Select,
    SelectGlow,
    GlowTile(u16),
    Interface,
    Item,
    Ground,
    Effect,
    Magic,
    MiniMap,
    Spell(u8),
    SpellGlow(u8),
    Tile(u16),
    Armour(u16),
    Hair(u16),
    Weapon(u16),
    Npc(u16),
    Monster(u16),
    MonsterGlow(u16),
    Dragon,
    DragonGlow,
}

impl Library {
    fn source(self) -> Self {
        match self {
            Self::SelectGlow => Self::Select,
            Self::GlowTile(i) => Self::Tile(i),
            Self::SpellGlow(i) => Self::Spell(i),
            Self::MonsterGlow(i) => Self::Monster(i),
            Self::DragonGlow => Self::Dragon,
            _ => self,
        }
    }
    pub fn filename(self) -> Option<String> {
        let base = match self {
            Self::Dragon => "Dragon".into(),
            Self::SelectGlow
            | Self::GlowTile(_)
            | Self::SpellGlow(_)
            | Self::MonsterGlow(_)
            | Self::DragonGlow => return self.source().filename(),
            Self::Spell(1) => "Magic".into(),
            Self::Spell(i @ 2..=3) => format!("Magic{i}"),
            Self::Spell(_) => return None,
            Self::Select => "ChrSel".into(),
            Self::Interface => "Prguse".into(),
            Self::Item => "Items".into(),
            Self::Ground => "dnitems".into(),
            Self::Effect => "Effect".into(),
            Self::Magic => "MagIcon".into(),
            Self::MiniMap => "mmap".into(),
            Self::Armour(i) => format!("CArmour/{i:02}"),
            Self::Hair(i) => format!("CHair/{i:02}"),
            Self::Weapon(i) => format!("CWeapon/{i:02}"),
            Self::Npc(i) => format!("NPC/{i:02}"),
            Self::Monster(i) => format!("Monster/{i:03}"),
            Self::Tile(i) => match i {
                0 => "Map/WemadeMir2/Tiles".into(),
                1 => "Map/WemadeMir2/SmTiles".into(),
                2 => "Map/WemadeMir2/Objects".into(),
                3..=28 => format!("Map/WemadeMir2/Objects{}", i - 1),
                90 => "Map/WemadeMir2/Objects_32bit".into(),
                100..=150 => {
                    let (prefix, n) = if i < 110 {
                        ("Tiles", i - 100)
                    } else if i < 120 {
                        ("SmTiles", i - 110)
                    } else {
                        ("Objects", i - 120)
                    };
                    let suffix = if n == 0 {
                        String::new()
                    } else {
                        (n + 1).to_string()
                    };
                    format!("Map/ShandaMir2/{prefix}{suffix}")
                }
                190 => "Map/ShandaMir2/AniTiles1".into(),
                200..=274 | 300..=374 => {
                    let biome = ["", "Wood", "Sand", "Snow", "Forest"][((i % 100) / 15) as usize];
                    let file = [
                        "Tilesc",
                        "Tiles30c",
                        "Tiles5c",
                        "Smtilesc",
                        "Housesc",
                        "Cliffsc",
                        "Dungeonsc",
                        "Innersc",
                        "Furnituresc",
                        "Wallsc",
                        "smObjectsc",
                        "Animationsc",
                        "Object1c",
                        "Object2c",
                    ]
                    .get(((i % 100) % 15) as usize)?;
                    if i < 300 {
                        format!("Map/WemadeMir3/{biome}/{file}")
                    } else {
                        format!("Map/ShandaMir3/{file}{biome}")
                    }
                }
                _ => return None,
            },
        };
        Some(format!("{base}.Lib"))
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct Picture(pub Library, pub usize);

#[derive(Clone, Debug)]
pub struct SpriteImage {
    pub texture: Handle<Image>,
    pub offset: Vec2,
    pub size: Vec2,
}

pub fn image(width: u32, height: u32, bytes: Vec<u8>) -> Image {
    Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        bytes,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    )
}

#[derive(Resource)]
pub struct TitleAtlas {
    pub texture: Handle<Image>,
    layout: Handle<TextureAtlasLayout>,
    indices: HashMap<usize, (usize, Region)>,
}

impl TitleAtlas {
    pub fn load(
        root: &Path,
        images: &mut Assets<Image>,
        layouts: &mut Assets<TextureAtlasLayout>,
    ) -> Self {
        let custom = root.join("zh-CN/Title.png");
        let data = fs::read(&custom)
            .ok()
            .and_then(|bytes| {
                localization::read_atlas(&bytes)
                    .map_err(|e| warn!("{}，使用内置中文图集。{e}", custom.display()))
                    .ok()
            })
            .unwrap_or_else(|| {
                localization::read_atlas(include_bytes!("../../assets/zh-CN/Title.png"))
                    .expect("内置中文图集损坏")
            });
        let (regions, height, pixels) = data;
        let size = UVec2::new(localization::WIDTH as u32, height as u32);
        let texture = images.add(image(size.x, size.y, pixels));
        let mut layout = TextureAtlasLayout::new_empty(size);
        let mut indices = HashMap::new();
        for r in regions {
            let index = layout.add_texture(URect::new(
                r.left as u32,
                r.top as u32,
                (r.left + r.width) as u32,
                (r.top + r.height) as u32,
            ));
            indices.insert(r.id, (index, r));
        }
        Self {
            texture,
            layout: layouts.add(layout),
            indices,
        }
    }
    pub fn get(&self, id: usize) -> Option<(TextureAtlas, Region)> {
        let &(index, r) = self.indices.get(&id)?;
        Some((
            TextureAtlas {
                layout: self.layout.clone(),
                index,
            },
            r,
        ))
    }
}

/// 原包中有少数掉落图留空（神水 119、远古之树 1401）。保留图号，缺图时用同号背包图。
pub fn ground_image<'a>(
    archive: &LibFile,
    id: usize,
    items: impl FnOnce() -> Option<&'a LibFile>,
) -> Result<(LibImage, bool), crystal_lib::LibError> {
    let img = archive.get_image(id);
    if let Ok(img) = img {
        if img.pixels_bgra.chunks_exact(4).any(|p| p[3] > 0) {
            return Ok((img, false));
        }
    }
    let items = items().ok_or(crystal_lib::LibError::CorruptImageHeader)?;
    Ok((items.get_image(id)?, true))
}

type Book = Arc<OnceLock<Option<LibFile>>>;

fn open_library<'a>(book: &'a Book, root: &Path, library: Library) -> Option<&'a LibFile> {
    book.get_or_init(|| {
        let path = root.join(library.filename()?);
        LibFile::load(&path)
            .map_err(|err| warn!("无法读取 {}，{err}", path.display()))
            .ok()
    })
    .as_ref()
}
struct Prepared {
    size: Vec2,
    offset: Vec2,
    pixels: Vec<u8>,
}

/// 黑底发光帧以峰值亮度为覆盖率。保留原始色相，使材质可共用 Bevy Sprite/UI 批次。
fn glow_alpha(bytes: &mut [u8]) {
    for p in bytes.chunks_exact_mut(4) {
        let peak = u32::from(p[0].max(p[1]).max(p[2]));
        if peak == 0 {
            p[3] = 0;
            continue;
        }
        for v in &mut p[..3] {
            *v = ((u32::from(*v) * 255 + peak / 2) / peak) as u8;
        }
        p[3] = ((u32::from(p[3]) * peak * peak + 32512) / 65025) as u8;
    }
}

/// 客户端异步任务和图库验收共用的像素转换，保留库内尺寸、偏移和原始文件。
pub fn sprite_rgba(key: Picture, img: LibImage) -> Vec<u8> {
    let width = usize::from(img.width);
    let solid_robe = key == Picture(Library::Armour(4), 918)
        && (img.width, img.height, img.x, img.y) == (60, 76, 3, -48);
    let mut pixels = img.into_rgba();
    if key.0 != key.0.source() {
        glow_alpha(&mut pixels);
    } else if matches!(
        key.0,
        Library::Armour(_)
            | Library::Npc(_)
            | Library::Monster(_)
            | Library::Tile(2..=28 | 90 | 120..=150)
    ) {
        // 摄像机跟随人物时，建筑、怪物和 NPC 的投影同样会在屏幕上移动。
        if !solid_robe || !shadow::restore_robe(&mut pixels) {
            shadow::resolve(&mut pixels, width);
        }
    }
    pixels
}

impl Prepared {
    fn from_image(key: Picture, img: LibImage) -> Self {
        let size = Vec2::new(img.width as f32, img.height as f32);
        let offset = Vec2::new(img.x as f32, img.y as f32);
        let pixels = sprite_rgba(key, img);
        Self {
            size,
            offset,
            pixels,
        }
    }
}
struct Cached {
    image: Option<SpriteImage>,
    used: u64,
}

#[derive(Resource)]
pub struct PictureCache {
    data: Arc<PathBuf>,
    books: HashMap<Library, Book>,
    cache: HashMap<Picture, Cached>,
    pending: HashMap<Picture, Task<Option<Prepared>>>,
    tick: u64,
    pub uploaded: usize,
    pub tile_uploads: usize,
    pub missed: usize,
    pub revision: u64,
}

impl PictureCache {
    pub fn new(path: PathBuf) -> Self {
        Self {
            data: Arc::new(path),
            books: HashMap::new(),
            cache: HashMap::new(),
            pending: HashMap::new(),
            tick: 0,
            uploaded: 0,
            tile_uploads: 0,
            missed: 0,
            revision: 0,
        }
    }

    pub fn frame(&self, lib: Library, action: u8) -> Option<Frame> {
        self.books.get(&lib)?.get()?.as_ref()?.frame(action)
    }

    pub fn request(&mut self, key: Picture) -> Option<&SpriteImage> {
        if let Some(entry) = self.cache.get_mut(&key) {
            entry.used = self.tick;
            return entry.image.as_ref();
        }
        if self.pending.len() >= 96 || self.pending.contains_key(&key) {
            return None;
        }
        let root = self.data.clone();
        let book = self.books.entry(key.0.source()).or_default().clone();
        let fallback = (key.0 == Library::Ground)
            .then(|| self.books.entry(Library::Item).or_default().clone());
        let task = AsyncComputeTaskPool::get().spawn(async move {
            let archive = open_library(&book, &root, key.0)?;
            let img = if let Some(fallback) = fallback {
                ground_image(archive, key.1, || {
                    open_library(&fallback, &root, Library::Item)
                })
                .ok()?
                .0
            } else {
                archive.get_image(key.1).ok()?
            };
            Some(Prepared::from_image(key, img))
        });
        self.pending.insert(key, task);
        None
    }

    /// 验收时只读比对场景正在持有的 Bevy 图像，避免为了统计延长句柄寿命。
    pub fn resident_images(&self) -> impl Iterator<Item = AssetId<Image>> + '_ {
        self.cache
            .values()
            .filter_map(|entry| entry.image.as_ref().map(|i| i.texture.id()))
    }

    pub fn pending(&self) -> usize {
        self.pending.len()
    }
    pub fn ready(&self, key: Picture) -> bool {
        self.cache.contains_key(&key)
    }

    /// 限制单次更新的上传量，定期清理无人持有且超过 180 帧未访问的图像。
    pub fn collect(&mut self, images: &mut Assets<Image>) {
        self.tick += 1;
        if !self.pending.is_empty() {
            let mut bytes = 0;
            let done: Vec<_> = self
                .pending
                .iter()
                .filter(|(_, t)| t.is_finished())
                .take(48)
                .map(|(&k, _)| k)
                .collect();
            for k in done {
                let Some(task) = self.pending.remove(&k) else {
                    continue;
                };
                let sprite = block_on(task).map(
                    |Prepared {
                         size,
                         offset,
                         pixels,
                     }| {
                        bytes += pixels.len();
                        self.uploaded += 1;
                        if matches!(k.0.source(), Library::Tile(_)) {
                            self.tile_uploads += 1;
                        }
                        let texture = images.add(image(size.x as u32, size.y as u32, pixels));
                        SpriteImage {
                            texture,
                            offset,
                            size,
                        }
                    },
                );
                if sprite.is_none() {
                    self.missed += 1;
                }
                self.cache.insert(
                    k,
                    Cached {
                        image: sprite,
                        used: self.tick,
                    },
                );
                self.revision = self.revision.wrapping_add(1);
                if bytes >= 8 * 1024 * 1024 {
                    break;
                }
            }
        }
        if self.tick % 120 == 0 {
            self.cache.retain(|_, entry| {
                // 静态地砖在首次上传后移除 Painting，不再每帧 request。
                // 强句柄仍由精灵或界面持有时延长复用期，不另存一份同图纹理。
                if let Some(SpriteImage {
                    texture: Handle::Strong(handle),
                    ..
                }) = &entry.image
                {
                    if Arc::strong_count(handle) > 1 {
                        entry.used = self.tick;
                    }
                }
                self.tick.saturating_sub(entry.used) < 180
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn static_tiles_are_reused_while_drawn_and_release_after_the_last_sprite() {
        let mut images = Assets::<Image>::default();
        let mut cache = PictureCache::new(PathBuf::new());
        let key = Picture(Library::Tile(0), 112);
        let missing = Picture(Library::Tile(0), 9999);
        let sprite = images.add(image(1, 1, vec![255; 4]));
        let id = sprite.id();
        cache.cache.insert(
            key,
            Cached {
                image: Some(SpriteImage {
                    texture: sprite.clone(),
                    offset: Vec2::ZERO,
                    size: Vec2::ONE,
                }),
                used: 0,
            },
        );
        cache.cache.insert(
            missing,
            Cached {
                image: None,
                used: 0,
            },
        );
        for _ in 0..480 {
            cache.collect(&mut images)
        }
        assert!(cache.ready(key));
        assert!(!cache.ready(missing));
        assert_eq!(cache.request(key).unwrap().texture.id(), id);
        assert_eq!(cache.pending(), 0);
        drop(sprite);
        for _ in 0..120 {
            cache.collect(&mut images)
        }
        assert!(cache.ready(key));
        for _ in 0..120 {
            cache.collect(&mut images)
        }
        assert!(!cache.ready(key));
    }

    #[test]
    fn effect_frames_remove_black_without_erasing_coloured_light() {
        let mut pixels = [0, 0, 0, 255, 255, 160, 70, 255, 128, 64, 0, 255];
        glow_alpha(&mut pixels);
        assert_eq!(pixels, [0, 0, 0, 0, 255, 160, 70, 255, 255, 128, 0, 64]);
        assert_eq!(Library::GlowTile(2).filename(), Library::Tile(2).filename());
    }
    #[test]
    fn libraries_and_biomes_follow_mlibrary_numbering() {
        for (lib, name) in [
            (Library::Monster(9), "Monster/009.Lib"),
            (Library::Npc(5), "NPC/05.Lib"),
            (Library::Tile(3), "Map/WemadeMir2/Objects2.Lib"),
            (Library::Tile(121), "Map/ShandaMir2/Objects2.Lib"),
            (Library::Tile(230), "Map/WemadeMir3/Sand/Tilesc.Lib"),
        ] {
            assert_eq!(lib.filename().as_deref(), Some(name))
        }
        assert!(Library::Tile(65535).filename().is_none());
    }
    #[test]
    fn built_in_title_can_be_loaded_without_external_files() {
        let mut images = Assets::<Image>::default();
        let mut layouts = Assets::<TextureAtlasLayout>::default();
        let atlas = TitleAtlas::load(Path::new("missing"), &mut images, &mut layouts);
        assert_eq!(images.len(), 1);
        assert_eq!(layouts.len(), 1);
        assert_eq!(atlas.get(340).unwrap().1.label, "进入游戏");
        assert!(atlas.get(663).is_none());
    }
}
