use std::fs;
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct ServerConfig {
    pub listen_addr: SocketAddr,
    pub accounts_db_path: PathBuf,
    pub server_mirdb_path: PathBuf,
    #[serde(default)]
    pub content_pack_path: Option<PathBuf>,
    pub maps_path: PathBuf,
    #[serde(default = "default_routes_path")]
    pub routes_path: PathBuf,
    #[serde(default = "default_drops_path")]
    pub drops_path: PathBuf,
    #[serde(default = "default_recipes_path")]
    pub recipes_path: PathBuf,
    #[serde(default = "default_spawn_multiplier")]
    pub spawn_multiplier: u16,
    #[serde(default = "default_respawn_base_spawn_rate_minutes")]
    pub respawn_base_spawn_rate_minutes: u8,
    #[serde(default = "default_drop_rate")]
    pub drop_rate: f32,
    #[serde(default = "default_teleport_to_npc_cost")]
    pub teleport_to_npc_cost: i32,
    #[serde(default = "default_game_master_effect")]
    pub game_master_effect: bool,
    #[serde(default = "default_safe_zone_border")]
    pub safe_zone_border: bool,
    #[serde(default = "default_safe_zone_healing")]
    pub safe_zone_healing: bool,
    #[serde(default)]
    pub log_filter: Option<String>,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    /// Maximum concurrent connections allowed per IP address. Mirrors
    /// C# Settings.MaxIP. A value of 0 disables the per-IP limit.
    #[serde(default = "default_max_ip")]
    pub max_ip: u16,
    /// Number of seconds to temporarily block an IP when it exceeds max_ip,
    /// mirroring C# Settings.IPBlockSeconds. A value of 0 falls back to 1.
    #[serde(default = "default_ip_block_seconds")]
    pub ip_block_seconds: u64,
}

fn default_timeout_ms() -> u64 {
    10_000
}

fn default_max_ip() -> u16 {
    5
}

fn default_ip_block_seconds() -> u64 {
    5
}

fn default_spawn_multiplier() -> u16 {
    1
}

fn default_respawn_base_spawn_rate_minutes() -> u8 {
    20
}

fn default_routes_path() -> PathBuf {
    PathBuf::from("./Envir/Routes")
}

fn default_drops_path() -> PathBuf {
    PathBuf::from("./Envir/Drops")
}

fn default_drop_rate() -> f32 {
    1.0
}

fn default_teleport_to_npc_cost() -> i32 {
    3000
}

fn default_recipes_path() -> PathBuf {
    PathBuf::from("./Envir/Recipe")
}

fn default_game_master_effect() -> bool {
    true
}

fn default_safe_zone_border() -> bool {
    true
}

fn default_safe_zone_healing() -> bool {
    false
}

/// 从仓库根目录、Rust 工作区或发行包启动时选择同一份配置。显式指定的路径优先。
pub fn config_path() -> io::Result<PathBuf> {
    let mut args=std::env::args_os().skip(1);
    if let Some(flag)=args.next(){
        if flag=="--config"{
            if let Some(file)=args.next().filter(|_|args.next().is_none()){
                return Ok(PathBuf::from(file));
            }
        }
        return Err(io::Error::new(io::ErrorKind::InvalidInput,"用法：crystal-server-bin [--config 路径]"));
    }
    if let Some(path)=std::env::var_os("MIR2_SERVER_CONFIG"){return Ok(path.into());}
    for file in ["server.toml","RustServer/server.toml"]{
        if Path::new(file).is_file(){return Ok(file.into());}
    }
    let exe=std::env::current_exe()?;
    exe.ancestors().skip(1).take(4).map(|p|p.join("server.toml")).find(|p|p.is_file())
        .ok_or_else(||io::Error::new(io::ErrorKind::NotFound,"未找到 server.toml，请使用 --config 指定路径"))
}

fn resolve_paths(cfg:&mut ServerConfig,base:&Path){
    // 只有源码树中的默认同名资源才回退至已有 C# 调试数据，账号库始终属于配置目录。
    let dev=base.file_name().is_some_and(|s|s=="RustServer")&&base.join("Cargo.toml").is_file();
    let sibling=base.parent().unwrap_or(base).join("Build/Server/Debug");
    let resolve=|p:&Path,default:&str|{
        let local=base.join(p);
        if dev&&!local.exists()&&p==Path::new(default)&&sibling.join(p).exists(){sibling.join(p)}
        else{local}
    };
    cfg.maps_path=resolve(&cfg.maps_path,"./Maps");
    cfg.server_mirdb_path=resolve(&cfg.server_mirdb_path,"./Server.MirDB");
    cfg.routes_path=resolve(&cfg.routes_path,"./Envir/Routes");
    cfg.drops_path=resolve(&cfg.drops_path,"./Envir/Drops");
    cfg.recipes_path=resolve(&cfg.recipes_path,"./Envir/Recipe");
    cfg.accounts_db_path=base.join(&cfg.accounts_db_path);
    if let Some(pack)=&mut cfg.content_pack_path{*pack=base.join(&*pack);}
}

pub fn load_server_config<P: AsRef<Path>>(path: P) -> io::Result<ServerConfig> {
    let path=std::path::absolute(path.as_ref())?;
    let text = fs::read_to_string(&path)?;
    let mut cfg: ServerConfig = toml::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| {
        io::Error::new(io::ErrorKind::InvalidData, format!("failed to parse server config: {e}"))
    })?;
    resolve_paths(&mut cfg,path.parent().unwrap_or_else(||Path::new(".")));
    Ok(cfg)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn custom_config_keeps_accounts_and_content_together(){
        let mut cfg:ServerConfig=toml::from_str(include_str!("../../server.toml")).unwrap();
        let base=std::env::temp_dir().join("mir2-config-test");
        cfg.content_pack_path=Some("data.pack".into());
        cfg.maps_path=base.join("other-maps");
        resolve_paths(&mut cfg,&base);
        assert_eq!(cfg.accounts_db_path,base.join("data/accounts.sqlite3"));
        assert_eq!(cfg.maps_path,base.join("other-maps"));
        assert_eq!(cfg.routes_path,base.join("Envir/Routes"));
        assert_eq!(cfg.content_pack_path,Some(base.join("data.pack")));
    }
}
