//! A disk image created under work/ and checked before publication.
//! The only non-application item visible to Finder is an Applications link.
use objc2::{
    class, msg_send,
    rc::{Allocated, Retained},
    runtime::AnyObject,
};
use objc2_foundation::NSString;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    os::unix::{
        ffi::OsStrExt,
        fs::{PermissionsExt, symlink},
    },
    path::{Path, PathBuf},
    process::Command,
};
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}
const VERSION: &str = env!("CARGO_PKG_VERSION");
const HDI: &str = "/usr/bin/hdiutil";

fn run(c: &mut Command) -> io::Result<()> {
    let result = c.status()?;
    if result.success() { Ok(()) } else { Err(io::Error::other(format!("{c:?} exited with {result}"))) }
}
fn validate(app: &Path) -> io::Result<()> {
    run(Command::new("/usr/bin/codesign").args(["--verify", "--deep", "--strict"]).arg(app))?;
    let version = Command::new(app.join("Contents/MacOS/All")).arg("--version").output()?;
    if !version.status.success() || !String::from_utf8_lossy(&version.stdout).starts_with(&format!("All {VERSION} ")) {
        return Err(io::Error::other("Wrong application version"));
    }
    let helper = Command::new(app.join("Contents/Helpers/all-cli")).arg("--version").output()?;
    if !helper.status.success() || !String::from_utf8_lossy(&helper.stdout).starts_with(&format!("all-cli {VERSION} "))
    {
        return Err(io::Error::other("Wrong CLI version"));
    }
    Ok(())
}

struct Mount(PathBuf);
impl Mount {
    fn open(file: &Path, work: &Path, readonly: bool) -> io::Result<Self> {
        // macOS rejects a custom mount point on removable storage. Ask the
        // OS for a private, non-browsable mount of this image instead. All
        // writes to the volume go into the local image created by this tool.
        let report = work.join("attached.plist");
        run(Command::new(HDI)
            .args([
                "attach",
                "-nobrowse",
                "-noautoopen",
                "-owners",
                "off",
                "-plist",
                if readonly { "-readonly" } else { "-readwrite" },
            ])
            .arg(file)
            .stdout(fs::File::create(&report)?))?;
        let output = Command::new("/usr/bin/plutil").args(["-convert", "json", "-o", "-"]).arg(report).output()?;
        let data: serde_json::Value = serde_json::from_slice(&output.stdout)?;
        let list = data["system-entities"].as_array().ok_or_else(|| io::Error::other("Missing disk image entities"))?;
        let mut points = list.iter().filter_map(|x| x["mount-point"].as_str());
        let point = points.next().ok_or_else(|| io::Error::other("Missing image mount point"))?;
        let volume = Self(PathBuf::from(point));
        if points.next().is_some() || volume.0.parent() != Some(Path::new("/Volumes")) {
            return Err(io::Error::other("Unexpected disk mount layout"));
        }
        Ok(volume)
    }
    fn close(&mut self) -> io::Result<()> {
        if !self.0.as_os_str().is_empty() {
            run(Command::new(HDI).args(["detach", "-quiet"]).arg(&self.0))?;
            self.0.clear();
        }
        Ok(())
    }
}
impl Drop for Mount {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

// Only regular payloads are allowed. Deliberately omit source extended
// attributes, Finder metadata, ACLs, resource forks and symbolic links.
fn copy_tree(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir(dst)?;
    fs::set_permissions(dst, fs::Permissions::from_mode(0o755))?;
    let mut entries = fs::read_dir(src)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(|f| f.file_name());
    for file in entries {
        let name = file.file_name();
        if name.as_bytes().starts_with(b".") {
            return Err(io::Error::other("Unexpected hidden payload"));
        }
        let new = dst.join(name);
        if file.file_type()?.is_dir() {
            copy_tree(&file.path(), &new)?;
        } else if file.file_type()?.is_file() {
            let data = fs::read(file.path())?;
            let mode = if file.metadata()?.permissions().mode() & 0o111 != 0 { 0o755 } else { 0o644 };
            fs::write(&new, data)?;
            fs::set_permissions(new, fs::Permissions::from_mode(mode))?;
        } else {
            return Err(io::Error::other("Unexpected non-file payload"));
        }
    }
    Ok(())
}
fn custom_icon(path: &Path, write: bool) -> io::Result<()> {
    let name = c"com.apple.FinderInfo";
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    let mut info = [0u8; 32];
    let read = unsafe { libc::getxattr(path.as_ptr(), name.as_ptr(), info.as_mut_ptr().cast(), info.len(), 0, 0) };
    if read < 0 && io::Error::last_os_error().raw_os_error() != Some(libc::ENOATTR) {
        return Err(io::Error::last_os_error());
    }
    if write {
        info[8] |= 0x04;
        let ok = unsafe { libc::setxattr(path.as_ptr(), name.as_ptr(), info.as_ptr().cast(), info.len(), 0, 0) };
        if ok != 0 {
            return Err(io::Error::last_os_error());
        }
    } else if info[8] & 4 == 0 {
        return Err(io::Error::other("Custom volume icon flag missing"));
    }
    Ok(())
}
fn finder_icon(file: &Path, icon: &Path) -> io::Result<()> {
    // Per-file Finder decoration is local metadata. The mounted volume icon
    // above is part of the image and survives downloads through HTTP.
    unsafe {
        let img: Allocated<AnyObject> = msg_send![class!(NSImage), alloc];
        let image: Retained<AnyObject> =
            msg_send![img,initWithContentsOfFile:&*NSString::from_str(&icon.to_string_lossy())];
        let ws: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
        let ok: bool =
            msg_send![&*ws,setIcon:&*image,forFile:&*NSString::from_str(&file.to_string_lossy()),options:0usize];
        if !ok {
            return Err(io::Error::other("Finder could not set the local disk image icon"));
        }
    }
    custom_icon(file, false)
}
fn compare_tree(source: &Path, copy: &Path) -> io::Result<()> {
    // Refuse to execute a different payload even when it has a valid local signature.
    if !fs::symlink_metadata(copy)?.is_dir() || fs::read_dir(source)?.count() != fs::read_dir(copy)?.count() {
        return Err(io::Error::other("Different app contents"));
    }
    for entry in fs::read_dir(source)? {
        let file = entry?;
        let other = copy.join(file.file_name());
        if file.file_type()?.is_dir() {
            compare_tree(&file.path(), &other)?;
        } else if !file.file_type()?.is_file()
            || !fs::symlink_metadata(&other)?.is_file()
            || fs::read(file.path())? != fs::read(other)?
        {
            return Err(io::Error::other("Unexpected app payload"));
        }
    }
    Ok(())
}

fn check(image: &Path, root: &Path, work: &Path) -> io::Result<()> {
    run(Command::new(HDI).args(["verify", "-quiet"]).arg(image))?;
    let mut volume = Mount::open(image, work, true)?;
    let mount = &volume.0;
    custom_icon(mount, false)?;
    let app = mount.join("All.app");
    compare_tree(&root.join("All.app"), &app)?;
    validate(&app)?;
    let icon = fs::read(root.join("assets/All.icns"))?;
    if fs::read(mount.join(".VolumeIcon.icns"))? != icon
        || fs::read(app.join("Contents/Resources/All.icns"))? != icon
        || fs::read_link(mount.join("Applications"))? != Path::new("/Applications")
    {
        return Err(io::Error::other("Disk image contents failed validation"));
    }
    for child in fs::read_dir(mount)? {
        let name = child?.file_name();
        if !matches!(
            name.to_str(),
            Some(
                "All.app"
                    | "Applications"
                    | ".VolumeIcon.icns"
                    | ".fseventsd"
                    | ".Trashes"
                    | ".Spotlight-V100"
                    | ".metadata_never_index"
                    | ".DocumentRevisions-V100"
                    | ".TemporaryItems"
            )
        ) {
            return Err(io::Error::other(format!("Unexpected volume item {name:?}")));
        }
    }
    let query = Command::new(app.join("Contents/MacOS/All"))
        .arg("--data")
        .arg(work.join("verification"))
        .arg("--list")
        .arg(root.join("docs/Example.json"))
        .args(["--query", "atlas", "--json"])
        .output()?;
    let rows: serde_json::Value = serde_json::from_slice(&query.stdout)?;
    if !query.status.success() || rows["count"] != 20 {
        return Err(io::Error::other("Mounted query verification failed"));
    }
    println!("Verified app signature, versions, both icons, Applications link and synthetic query");
    volume.close()
}

fn main() -> io::Result<()> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("work").join(format!("image-{}", std::process::id()));
    fs::create_dir_all(root.join("work"))?;
    fs::create_dir(&work)?;

    let name = format!("All-{VERSION}.dmg");
    let dest = root.join(&name);
    if std::env::args().nth(1).as_deref() == Some("--check") {
        let path = std::env::args_os().nth(2).map(PathBuf::from).unwrap_or(dest);
        return check(&path, &root, &work);
    }
    let app = root.join("All.app");
    let icon = root.join("assets/All.icns");
    let raw = work.join("Source.dmg");
    let temp = work.join(&name);
    validate(&app)?;
    run(Command::new(HDI)
        .args(["create", "-quiet", "-size", "64m", "-fs", "HFS+", "-volname", "All", "-nospotlight"])
        .arg(&raw))?;
    let mut volume = Mount::open(&raw, &work, false)?;
    let point = &volume.0;
    fs::write(point.join(".metadata_never_index"), [])?;
    copy_tree(&app, &point.join("All.app"))?;
    symlink("/Applications", point.join("Applications"))?;
    fs::write(point.join(".VolumeIcon.icns"), fs::read(&icon)?)?;
    custom_icon(point, true)?;
    volume.close()?;
    run(Command::new(HDI)
        .arg("convert")
        .arg(&raw)
        .args(["-quiet", "-format", "UDZO", "-imagekey", "zlib-level=9", "-o"])
        .arg(&temp))?;
    check(&temp, &root, &work)?;
    finder_icon(&temp, &icon)?;
    let checksum = format!("{:x}  {name}\n", Sha256::digest(fs::read(&temp)?));
    if dest.exists()
        && !fs::read_to_string(root.join(format!("{name}.sha256")))
            .ok()
            .is_some_and(|s| fs::read(&dest).is_ok_and(|d| s == format!("{:x}  {name}\n", Sha256::digest(d))))
    {
        return Err(io::Error::other("Existing image has no matching checksum and was left unchanged"));
    }
    fs::rename(&temp, &dest)?;
    fs::write(root.join(format!("{name}.sha256")), &checksum)?;
    fs::remove_file(raw)?;
    print!("{checksum}");
    Ok(())
}
