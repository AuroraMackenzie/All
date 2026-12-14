//! Rebuild third-party notices from the exact locally resolved dependencies.
//! No network connection and no shell interpreter needed.
use serde_json::Value;
use std::{collections::BTreeMap, fs, io, path::Path, process::Command};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output = Command::new("cargo")
        .current_dir(root)
        .args(["metadata", "--offline", "--locked", "--format-version", "1"])
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    let metadata: Value = serde_json::from_slice(&output.stdout)?;
    let packages = metadata["packages"].as_array().ok_or("invalid metadata")?;
    let folder = |p: &Value| Path::new(p["manifest_path"].as_str().unwrap()).parent().unwrap().to_path_buf();
    let standard =
        fs::read_to_string(folder(packages.iter().find(|p| p["name"] == "cfg-if").unwrap()).join("LICENSE-MIT"))?;
    let terms = standard.split_once("Permission is hereby granted").ok_or("missing local MIT license")?.1;
    let mut notices = BTreeMap::<String, Vec<String>>::new();
    let mut doc = String::from(
        "# All · License and notices\n\nCopyright © 2026 Mackenzie Yao. All is free software under the GNU Affero General Public License, version 3 only (AGPL-3.0-only). It is provided without warranty. See LICENSE for the terms. [Source code](https://github.com/AuroraMackenzie/All).\n\nEach third-party component retains its original copyright and license.\n\n## FSearch\n\nThe search engine, CLI and parts of the local interfaces incorporate FSearch 0.2.2 by Noah Dunnagan, revision 4bc11cef48db33c45cff6578037cadb3a22bdd91. Modified in December 2026 for All, including volume handling, live directory totals, query execution and AppKit integration. The original MIT grant follows.\n\n~~~text\n",
    );
    doc += &fs::read_to_string(root.join("engine/LICENSE"))?;
    doc += "\n~~~\n\n## Everything\n\nAll independently implements portable search conventions described in the [voidtools search guide](https://www.voidtools.com/support/everything/searching/). No Everything binaries, original code, icons or translation files are distributed here.\n\n## Rust dependencies\n\nThis list comes from the locked Cargo metadata, including build dependencies. Where multiple licenses are offered, the selected terms are reproduced below. See the [objc2 license notes](https://github.com/madsmtm/objc2/blob/master/LICENSE.md) and [MIT notice](https://github.com/madsmtm/objc2/blob/master/LICENSE-MIT.txt).\n\n| Package | Version | Upstream license |\n|---|---|---|\n";
    for p in packages.iter().filter(|p| p["source"].is_string()) {
        let name = p["name"].as_str().unwrap();
        let version = p["version"].as_str().unwrap();
        let license = p["license"].as_str().ok_or("missing license")?;
        let path = folder(p);
        let id = format!("{name} {version}");
        doc += &format!("| [{name}](https://crates.io/crates/{name}/{version}) | {version} | {license} |\n");
        let mut insert = |body: String| {
            let text = body.lines().map(str::trim_end).collect::<Vec<_>>().join("\n");
            notices.entry(text.trim().to_owned()).or_default().push(id.clone());
        };
        if name.starts_with("objc2") || name == "dispatch2" {
            insert(format!("Copyright 2026 Mads Marquart\n\nPermission is hereby granted{terms}"));
        } else {
            let text = ["LICENSE-MIT", "LICENSE-MIT.md", "LICENSE", "LICENSE.md", "LICENSE.txt"]
                .iter()
                .find_map(|file| fs::read_to_string(path.join(file)).ok())
                .ok_or_else(|| io::Error::other(format!("No license text for {id}")))?;
            insert(text);
        }
        if license.contains("Unicode-3.0") {
            insert(fs::read_to_string(path.join("LICENSE-UNICODE"))?)
        }
    }
    let mut grouped = notices.into_iter().map(|(text, names)| (names.join(", "), text)).collect::<Vec<_>>();
    grouped.sort_unstable();
    doc += "\n## License texts\n";
    for (names, text) in &grouped {
        doc += &format!("\n### {names}\n\n~~~text\n{text}\n~~~\n")
    }
    fs::create_dir_all(root.join("docs"))?;
    fs::write(root.join("docs/Notices.md"), doc)?;
    println!("{} locked packages, {} distinct notice texts", packages.len(), grouped.len());
    Ok(())
}
