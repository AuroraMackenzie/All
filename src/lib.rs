use all_locale::tr;
pub mod bitmap;
pub mod catalog;
pub mod dates;
pub mod fileops;
pub mod lists;
pub mod matcher;
pub mod meta;
pub mod query;
pub mod search;

pub mod config;
#[path = "compat/frecency.rs"]
mod frecency;
#[allow(dead_code)]
#[path = "compat/git.rs"]
mod git;
#[path = "compat/mcp.rs"]
mod mcp;
pub mod server;

use std::{
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::Arc,
};
pub fn allowed(path: &Path) -> bool {
    if !path.is_absolute() || path.components().any(|p| matches!(p, std::path::Component::ParentDir)) {
        return false;
    }
    let p = path.as_os_str().as_bytes();
    fsearch::roots::contains(p) && !fsearch::walk::blocked(p) && !fsearch::volumes::updating(p)
}
pub fn start(data: &Path, p: &config::Prefs) -> Result<Arc<server::Ctx>, String> {
    let dir = config::cache_dir(data, p);
    config::mkdir(&dir)?;
    fsearch::volumes::configure(&p.roots)?;
    if p.roots.is_empty() {
        fsearch::roots::configure(&[PathBuf::from("/")])?
    } else {
        fsearch::roots::configure(&p.roots)?
    }
    let mut skip = p.exclude.clone();
    if !skip.iter().any(|p| data == p) {
        skip.push(data.to_owned())
    }
    if p.roots.iter().any(|r| skip.iter().any(|ex| r.starts_with(ex))) {
        return Err(tr!(InvalidRoot).into());
    }
    // A synthetic common ancestor avoids reading any unselected siblings.
    let home = if p.roots.len() == 1 && p.roots[0] != Path::new("/") {
        p.roots[0].to_string_lossy().into_owned()
    } else if p.roots.is_empty() || p.roots.iter().any(|p| p == Path::new("/")) {
        std::env::var("HOME").unwrap_or_else(|_| "/".into())
    } else {
        String::new()
    };
    // AppKit asks for normal macOS permission to enumerate user locations.
    // Do not exclude /Volumes or assume that every Desktop is inaccessible.
    // A denied directory becomes a marked partial total, never a silent zero.
    let engine = fsearch::Engine::start(fsearch::Options { dir: dir.clone(), home, skip: Some(skip) })?;
    Ok(server::Ctx::new(engine, &dir, p))
}
