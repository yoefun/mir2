use std::io;
use std::path::{Path, PathBuf};

use crate::world::content;

mod action;
mod book;
mod dialogue;
pub use action::Outcome;
pub use book::{Book, Facts, Response};

fn read_lines(path: &Path) -> io::Result<Vec<String>> {
    let s = content::read_to_string(path)?;
    let s = s.replace("\r\n", "\n");
    let s = s.replace('\r', "\n");
    Ok(s.split_terminator('\n').map(|l| l.to_string()).collect())
}

/// 文件名可以含点（例如 Sir.Mogu），脚本包和散文件使用同一个相对路径。
pub(super) fn join_rel(base: &Path, rel: &str) -> io::Result<PathBuf> {
    let rel = rel.replace('\\', "/");
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "脚本路径必须位于 Envir 目录内");
    if rel.is_empty()
        || rel.starts_with('/')
        || rel.contains([':', '\0'])
        || rel.split('/').any(|s| {
            s.is_empty() || s == ".." || s.ends_with(' ') || (s.ends_with('.') && s != ".")
        })
    {
        return Err(invalid());
    }
    let path = base.join(rel);
    if path.is_file() && !path.canonicalize()?.starts_with(base.canonicalize()?) {
        return Err(invalid());
    }
    Ok(path)
}

pub fn script_path(base: &Path, name: &str) -> io::Result<PathBuf> {
    if name.to_ascii_lowercase().ends_with(".txt") {
        join_rel(base, name)
    } else {
        join_rel(base, &format!("{name}.txt"))
    }
}

fn directive_path(root: &Path, token: &str) -> io::Result<PathBuf> {
    let rel = token
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "缺少脚本路径方括号"))?;
    join_rel(root, rel)
}

// 无论递归引用还是宽度扩张，限制整个展开过程。缺失 INSERT 仍按 C# 复用上次插入。
#[derive(Default)]
struct Budget {
    reads: usize,
    lines: usize,
    bytes: usize,
}
impl Budget {
    fn charge(&mut self, addition: &[String]) -> io::Result<()> {
        self.reads += 1;
        self.lines += addition.len();
        self.bytes += addition.iter().map(|s| s.len()).sum::<usize>();
        if self.reads > 128 || self.lines > 65536 || self.bytes > 4 * 1024 * 1024 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "脚本展开超限，请检查循环引用",
            ));
        }
        Ok(())
    }
}

pub fn expand_script(npc_file: &Path, envir_root: &Path) -> io::Result<Vec<String>> {
    let mut lines = read_lines(npc_file)?;
    let mut budget = Budget::default();
    budget.charge(&lines)?;
    lines = parse_insert(lines, envir_root, &mut budget)?;
    lines = parse_include(lines, envir_root, &mut budget)?;
    Ok(lines)
}

fn parse_insert(
    mut lines: Vec<String>,
    envir_root: &Path,
    budget: &mut Budget,
) -> io::Result<Vec<String>> {
    let mut new_lines: Vec<String> = Vec::new();

    let mut i = 0usize;
    while i < lines.len() {
        let upper = lines[i].to_ascii_uppercase();
        if !upper.starts_with("#INSERT") {
            i += 1;
            continue;
        }

        let split: Vec<&str> = lines[i].split_whitespace().collect();
        if split.len() < 2 {
            i += 1;
            continue;
        }

        let path = directive_path(envir_root, split[1])?;

        match read_lines(&path) {
            Ok(n) => new_lines = n,
            Err(_) => {
                // Match C# behaviour: keep prior new_lines and still append it.
            }
        }

        budget.charge(&new_lines)?;
        lines.extend(new_lines.clone());
        i += 1;
    }

    lines.retain(|l| !l.to_ascii_uppercase().starts_with("#INSERT"));
    Ok(lines)
}

fn parse_include(
    mut lines: Vec<String>,
    envir_root: &Path,
    budget: &mut Budget,
) -> io::Result<Vec<String>> {
    let mut i = 0usize;
    while i < lines.len() {
        let upper = lines[i].to_ascii_uppercase();
        if !upper.starts_with("#INCLUDE") {
            i += 1;
            continue;
        }

        let split: Vec<&str> = lines[i].split_whitespace().collect();
        if split.len() < 3 {
            i += 1;
            continue;
        }

        let path = directive_path(envir_root, split[1])?;
        let page = format!("[{}]", split[2]).to_ascii_uppercase();

        let ext_lines = match read_lines(&path) {
            Ok(v) => v,
            Err(_) => {
                // C# returns empty list if include script missing.
                return Ok(Vec::new());
            }
        };

        budget.charge(&ext_lines)?;
        let mut start = false;
        let mut finish = false;
        let mut parsed: Vec<String> = Vec::new();

        for j in 0..ext_lines.len() {
            if !ext_lines[j].to_ascii_uppercase().starts_with(&page) {
                continue;
            }

            for x in (j + 1)..ext_lines.len() {
                let t = ext_lines[x].trim();
                if t == "{" {
                    start = true;
                    continue;
                }
                if t == "}" {
                    finish = true;
                    break;
                }
                parsed.push(ext_lines[x].clone());
            }
        }

        if start && finish {
            let insert_at = (i + 1).min(lines.len());
            budget.charge(&parsed)?;
            lines.splice(insert_at..insert_at, parsed);
        }

        i += 1;
    }

    lines.retain(|l| !l.to_ascii_uppercase().starts_with("#INCLUDE"));
    Ok(lines)
}
