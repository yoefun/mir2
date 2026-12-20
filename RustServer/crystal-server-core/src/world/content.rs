use std::fs;
use std::io;
use std::path::{Path,PathBuf};
use std::sync::{Arc, RwLock,OnceLock};

use once_cell::sync::Lazy;

use crystal_content_pack::{ContentPack, PackError};

static CONTENT_PACK: Lazy<RwLock<Option<Arc<ContentPack>>>> = Lazy::new(|| RwLock::new(None));
static DATA_ROOT:OnceLock<PathBuf>=OnceLock::new();

/// 在第一个 Lazy 配置初始化之前设置，不改变当前进程的工作目录。
pub fn set_server_root(root:PathBuf)->io::Result<()>{
    DATA_ROOT.set(root).map_err(|_|io::Error::new(io::ErrorKind::AlreadyExists,"服务端资源目录已经初始化"))
}

fn resolve(path:&Path,base:Option<&Path>)->PathBuf{
    let rel=path.strip_prefix(".").unwrap_or(path);
    if let Some(root)=base.filter(|_|rel.starts_with("Configs")||rel.starts_with("Envir")){
        return root.join(rel)
    }
    path.to_owned()
}

fn pack_error_to_io(e: PackError) -> io::Error {
    io::Error::new(io::ErrorKind::Other, format!("content pack error: {:?}", e))
}

fn normalize_pack_path(path: &Path) -> Option<String> {
    let mut s = path.to_string_lossy().replace('\\', "/");

    if let Some(stripped) = s.strip_prefix("./") {
        s = stripped.to_string();
    }
    if let Some(stripped) = s.strip_prefix("/") {
        s = stripped.to_string();
    }

    let lower = s.to_ascii_lowercase();

    if lower.ends_with("server.mirdb") {
        return Some("Server.MirDB".to_string());
    }
    for marker in ["/configs/", "/envir/", "/maps/"] {
        if let Some(pos) = lower.find(marker) {
            // Keep the directory name (Configs/..., Envir/..., Maps/...).
            let start = pos + 1;
            return Some(s[start..].to_string());
        }
    }

    // For the common case where the caller passes a relative path like
    // "Configs/Setup.ini" or "Maps/0.map".
    if lower.starts_with("configs/") || lower.starts_with("envir/") || lower.starts_with("maps/") {
        return Some(s);
    }

    None
}

pub fn set_content_pack(pack: Option<Arc<ContentPack>>) {
    let mut guard = CONTENT_PACK.write().unwrap();
    *guard = pack;
}

pub fn load_content_pack<P: AsRef<Path>>(path: P) -> io::Result<()> {
    let pack = ContentPack::open(path).map_err(pack_error_to_io)?;
    set_content_pack(Some(Arc::new(pack)));
    Ok(())
}

pub fn has_content_pack() -> bool {
    CONTENT_PACK.read().unwrap().is_some()
}

pub fn list_pack_paths_with_prefix(prefix: &str) -> Vec<String> {
    let mut p = prefix.replace('\\', "/");

    if let Some(stripped) = p.strip_prefix("./") {
        p = stripped.to_string();
    }
    if let Some(stripped) = p.strip_prefix("/") {
        p = stripped.to_string();
    }
    if !p.ends_with('/') {
        p.push('/');
    }

    let p_lower = p.to_ascii_lowercase();

    let guard = CONTENT_PACK.read().unwrap();
    let Some(pack) = guard.as_ref() else {
        return Vec::new();
    };

    let mut out: Vec<String> = pack
        .manifest()
        .entries
        .iter()
        .map(|e| e.path.clone())
        .filter(|path| path.to_ascii_lowercase().starts_with(&p_lower))
        .collect();

    out.sort_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()));
    out
 }

pub fn exists(path: &Path) -> bool {
    if let Some(key) = normalize_pack_path(path) {
        if CONTENT_PACK.read().unwrap().as_ref().is_some_and(|p| p.contains(&key)) {
            return true;
        }
    }
    resolve(path, DATA_ROOT.get().map(PathBuf::as_path)).is_file()
}

pub fn read_bytes(path: &Path) -> io::Result<Vec<u8>> {
    if let Some(pack_path) = normalize_pack_path(path) {
        if let Some(pack) = CONTENT_PACK.read().unwrap().as_ref() {
            if pack.contains(&pack_path) {
                return pack.read_bytes(&pack_path, true).map_err(pack_error_to_io);
            }
        }
    }

    fs::read(resolve(path,DATA_ROOT.get().map(PathBuf::as_path)))
}

pub fn read_to_string(path: &Path) -> io::Result<String> {
    decode_text(&read_bytes(path)?)
}

/// C# 导出的 UTF-8、带 BOM 的 Unicode 和旧中文服的 GBK 文本共享同一路径。
pub fn decode_text(bytes:&[u8])->io::Result<String>{
    let invalid=||io::Error::new(io::ErrorKind::InvalidData,"无法识别的文本编码或内容损坏");
    if let Some((enc,n))=encoding_rs::Encoding::for_bom(bytes) {
        return enc.decode_without_bom_handling_and_without_replacement(&bytes[n..])
            .map(|s|s.into_owned()).ok_or_else(invalid)
    }
    if let Ok(text)=std::str::from_utf8(bytes){return Ok(text.to_owned());}
    encoding_rs::GBK.decode_without_bom_handling_and_without_replacement(bytes)
        .map(|s|s.into_owned()).ok_or_else(invalid)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn utf8_gbk_and_unicode_do_not_corrupt_script_ids(){
        for bytes in [&b"\xef\xbb\xbf[@MAIN]\n\xe4\xb8\xad\xe6\x96\x87"[..],b"[@MAIN]\n\xd6\xd0\xce\xc4","[@MAIN]\n中文".as_bytes()]{
            assert_eq!(decode_text(bytes).unwrap(),"[@MAIN]\n中文");
        }
        assert_eq!(decode_text(&[255,254,45,78,135,101]).unwrap(),"中文");
        assert!(decode_text(&[0xef,0xbb,0xbf,0xff]).is_err());
        assert!(decode_text(&[0x81]).is_err());
    }
    #[test]
    fn ini_uses_content_root_and_explicit_paths_stay_local(){
        let root=Path::new("testdata");
        assert_eq!(resolve(Path::new("./Configs/BaseStats.ini"),Some(root)),root.join("Configs/BaseStats.ini"));
        assert_eq!(resolve(Path::new("other/0.map"),Some(root)),Path::new("other/0.map"));
    }
}
