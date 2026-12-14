//! Build a self-contained, locally signed application using only Rust and
//! the signing/validation tools supplied with macOS.
mod icon;
use all_locale::{Key, LANGUAGES, Language};
const VERSION: &str = env!("CARGO_PKG_VERSION");
const ACCESS: [(&str, Key); 5] = [
    ("NSDesktopFolderUsageDescription", Key::DesktopAccess),
    ("NSDownloadsFolderUsageDescription", Key::DownloadsAccess),
    ("NSDocumentsFolderUsageDescription", Key::DocumentsAccess),
    ("NSRemovableVolumesUsageDescription", Key::RemovableAccess),
    ("NSNetworkVolumesUsageDescription", Key::NetworkAccess),
];
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};
const PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
<key>CFBundleExecutable</key><string>All</string>
<key>CFBundleIdentifier</key><string>local.allsearch.mac</string>
<key>CFBundleShortVersionString</key><string>$VERSION</string>
<key>CFBundleVersion</key><string>110</string>
<key>CFBundleName</key><string>All</string>
<key>CFBundleDisplayName</key><string>All</string>
<key>CFBundleDevelopmentRegion</key><string>en</string>
<key>CFBundleLocalizations</key><array>$LANGUAGES</array>
<key>CFBundleIconFile</key><string>All.icns</string>
<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>LSMinimumSystemVersion</key><string>13.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSPrincipalClass</key><string>NSApplication</string>
$ACCESS
<key>NSHumanReadableCopyright</key><string>© Mackenzie Yao</string>
</dict>
</plist>"#;
fn info() -> String {
    let names = LANGUAGES.iter().map(|v| format!("<string>{}</string>", v.code())).collect::<String>();
    let access = ACCESS
        .iter()
        .map(|(key, s)| {
            let text = Language::English.text(*s).replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
            format!("<key>{key}</key><string>{text}</string>\n")
        })
        .collect::<String>();
    PLIST.replace("$VERSION", VERSION).replace("$LANGUAGES", &names).replace("$ACCESS", &access)
}
fn localize(root: &Path, resources: &Path) -> io::Result<()> {
    for lang in LANGUAGES {
        let code = lang.code();
        let dir = resources.join(format!("{code}.lproj"));
        fs::create_dir(&dir)?;
        let mut strings = String::new();
        for (key, text) in ACCESS {
            let value = lang.text(text).replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
            strings += &format!("\"{key}\" = \"{value}\";\n");
        }
        let target = dir.join("InfoPlist.strings");
        fs::write(&target, strings)?;
        call("/usr/bin/plutil", &["-lint", "-s"], &target)?;
        fs::copy(root.join(format!("docs/guides/{code}.md")), dir.join("Guide.md"))?;
    }
    Ok(())
}
fn call(program: &str, params: &[&str], target: &Path) -> io::Result<()> {
    let status = Command::new(program).args(params).arg(target).status()?;
    if !status.success() {
        return Err(io::Error::other(format!("{program} {status}")));
    }
    Ok(())
}
fn sign(p: &Path) -> io::Result<()> {
    call("/usr/bin/codesign", &["--force", "--sign", "-", "--timestamp=none"], p)
}
fn main() -> io::Result<()> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    fs::create_dir_all(root.join("work"))?;
    let here = std::env::current_exe()?;
    let bin = here.parent().unwrap();
    let stage = root.join(format!("work/package-{}", std::process::id()));
    let bundle = stage.join("All.app");
    let contents = bundle.join("Contents");
    let resources = contents.join("Resources");
    let target = root.join("All.app");
    if std::env::args().nth(1).as_deref() == Some("--icons") {
        for n in [16, 32, 64, 256, 512] {
            fs::write(root.join(format!("work/icon-{n}.png")), icon::png(n))?;
        }
        fs::write(root.join("work/All.icns"), icon::icns())?;
        return Ok(());
    }
    if !cfg!(all(target_arch = "aarch64", target_os = "macos")) {
        return Err(io::Error::other("Build natively on an arm64 Mac"));
    }
    for dir in ["MacOS", "Helpers", "Resources"] {
        fs::create_dir_all(contents.join(dir))?
    }
    fs::write(contents.join("Info.plist"), info())?;
    localize(&root, &resources)?;
    call("/usr/bin/plutil", &["-lint"], &contents.join("Info.plist"))?;
    fs::copy(bin.join("All"), contents.join("MacOS/All"))?;
    let helper = contents.join("Helpers/all-cli");
    fs::copy(bin.join("all-cli"), &helper)?;
    let pixels = fs::read(root.join("assets/All.icns"))?;
    if !pixels.starts_with(b"icns")
        || pixels.len() < 8
        || u32::from_be_bytes(pixels[4..8].try_into().unwrap()) as usize != pixels.len()
    {
        return Err(io::Error::other("Invalid All.icns"));
    }
    fs::write(resources.join("All.icns"), pixels)?;
    fs::copy(root.join("engine/LICENSE"), resources.join("FSearch-LICENSE.txt"))?;
    for name in ["LICENSE", "README.md", "docs/Compatibility.md", "docs/Notices.md", "docs/Benchmarks.md"] {
        fs::copy(root.join(name), resources.join(Path::new(name).file_name().unwrap()))?;
    }
    for p in [&helper, &contents.join("MacOS/All")] {
        if !Command::new("/usr/bin/lipo").arg(p).args(["-verify_arch", "arm64"]).status()?.success() {
            return Err(io::Error::other("Missing arm64 slice"));
        }
        let image = fs::read(p)?;
        for secret in [root.as_os_str(), &std::env::var_os("HOME").unwrap_or_default()] {
            let name = secret.as_encoded_bytes();
            if !name.is_empty() && memchr::memmem::find(&image, name).is_some() {
                return Err(io::Error::other("Private build path found. Rebuild with --remap-path-prefix."));
            }
        }
    }
    sign(&helper)?;
    sign(&bundle)?;
    call("/usr/bin/codesign", &["--verify", "--deep", "--strict", "--verbose=2"], &bundle)?;
    if target.exists() {
        if !fs::read_to_string(target.join("Contents/Info.plist"))?.contains("<string>local.allsearch.mac</string>") {
            return Err(io::Error::other("Refusing to replace a different application"));
        }
        use std::os::unix::ffi::OsStrExt;
        let a = std::ffi::CString::new(bundle.as_os_str().as_bytes()).unwrap();
        let b = std::ffi::CString::new(target.as_os_str().as_bytes()).unwrap();
        if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) } != 0 {
            return Err(io::Error::last_os_error());
        }
    } else {
        fs::rename(&bundle, &target)?
    }
    println!("Ready · {}", target.display());
    Ok(())
}
