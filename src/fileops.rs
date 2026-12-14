use all_locale::tr;
use regex::Regex;
use std::{
    collections::HashSet,
    ffi::CString,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};
pub fn rename_one(from: &Path, to: &Path) -> Result<(), String> {
    if from == to {
        return Ok(());
    }
    let a = CString::new(from.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    let b = CString::new(to.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    let ok = unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_EXCL) };
    if ok != 0 {
        return Err(format!("{} → {} · {}", from.display(), to.display(), std::io::Error::last_os_error()));
    }
    Ok(())
}
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && !matches!(name, "." | "..") && !name.contains(['\0', '/']) && name.len() <= 255
}
pub fn rename_plan(paths: &[PathBuf], pattern: &str, replacement: &str) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    if pattern.is_empty() {
        return Err(tr!(PatternMissing).into());
    }
    let re = Regex::new(pattern).map_err(|e| e.to_string())?;
    let mut names = HashSet::new();
    let mut out = Vec::new();
    for (i, p) in paths.iter().enumerate() {
        if paths.iter().any(|f| f != p && p.starts_with(f)) {
            return Err(tr!(SeparateRename).into());
        }
        let old = p.file_name().and_then(|v| v.to_str()).ok_or(tr!(NameUnreadable))?;
        let fmt = replacement.replace("{n}", &(i + 1).to_string());
        let name = re.replace_all(old, fmt.as_str());
        if name == old {
            continue;
        }
        if !valid_name(&name) {
            return Err(tr!(FileNameInvalid, name));
        }
        let dest = p.with_file_name(&*name);
        if !names.insert(dest.clone()) || dest.symlink_metadata().is_ok() {
            return Err(tr!(RenameConflict, dest.display()));
        }
        out.push((p.clone(), dest));
    }
    Ok(out)
}
pub fn batch(plan: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    for (i, (a, b)) in plan.iter().enumerate() {
        if let Err(e) = rename_one(a, b) {
            let mut failed = vec![];
            for (a, b) in plan[..i].iter().rev() {
                if let Err(e) = rename_one(b, a) {
                    failed.push(e)
                }
            }
            if failed.is_empty() {
                return Err(tr!(RolledBack, e, i));
            }
            return Err(tr!(RollbackFailed, e, failed.join("\n")));
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn safe() {
        for s in [".", "..", "/", "a/b", "a\0b", ""] {
            assert!(!valid_name(s))
        }
        assert!(valid_name("报告.txt"));
        assert!(rename_plan(&["one.rs".into(), "two.rs".into()], "^.+$", "same.txt").is_err())
    }
}
