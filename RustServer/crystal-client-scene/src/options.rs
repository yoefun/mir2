use bevy::prelude::*;
use std::path::{Path, PathBuf};

#[derive(Resource, Clone)]
pub struct ClientOptions {
    pub server_addr: String,
    pub data_dir: PathBuf,
    pub map_dir: Option<PathBuf>,
    pub font_path: Option<PathBuf>,
    pub account: Option<String>,
    pub password: Option<String>,
    pub start: Option<i32>,
}

impl ClientOptions {
    pub fn default_data() -> PathBuf {
        // Windows 不区分 Data 与 data。账号数据库目录可能早于真正的素材目录被找到。
        let library =
            |dir: &Path| dir.join("ChrSel.Lib").is_file() && dir.join("Prguse.Lib").is_file();
        for dir in [
            "Data",
            "Build/Client/Debug/Data",
            "../Build/Client/Debug/Data",
        ] {
            if library(Path::new(dir)) {
                return dir.into();
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            for dir in exe.ancestors().skip(1) {
                for rel in ["Data", "Build/Client/Debug/Data"] {
                    let path = dir.join(rel);
                    if library(&path) {
                        return path;
                    }
                }
            }
        }
        "Data".into()
    }

    pub(crate) fn map_path(&self, index: i32, file: &str) -> Option<PathBuf> {
        if !crystal_game_model::classic::rooms::terrain_allowed(index, file) {
            return None;
        }
        let name = format!("{file}.map");
        if let Some(root) = &self.map_dir {
            return Some(root.join(name));
        }
        let root = self.data_dir.parent()?;
        let path = root.join("Map").join(&name);
        if path.is_file() {
            return Some(path);
        }
        // 开发树中 C# 客户端缺少少数室内图，可共用本仓库服务端的同名 .map。
        if root.ends_with("Client/Debug") {
            let shared = root
                .parent()?
                .parent()?
                .join("Server/Debug/Maps")
                .join(name);
            if shared.is_file() {
                return Some(shared);
            }
        }
        Some(path)
    }

    pub(crate) fn fonts(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.font_path.iter().cloned().chain([
            self.data_dir.join("zh-CN/Font.ttf"),
            self.data_dir.join("zh-CN/Font.otf"),
            "C:/Windows/Fonts/msyh.ttc".into(),
            "C:/Windows/Fonts/simhei.ttf".into(),
            "C:/Windows/Fonts/NotoSansSC-VF.ttf".into(),
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc".into(),
            "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc".into(),
            "/System/Library/Fonts/PingFang.ttc".into(),
        ])
    }
}

impl Default for ClientOptions {
    fn default() -> Self {
        Self {
            server_addr: "127.0.0.1:7000".into(),
            data_dir: Self::default_data(),
            map_dir: None,
            account: None,
            password: None,
            font_path: None,
            start: None,
        }
    }
}
