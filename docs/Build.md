# Build All 1.1.0

Build natively on an arm64 Mac running macOS 13 or later. Use the macOS SDK, Xcode Command Line Tools and a Rust toolchain for `aarch64-apple-darwin`. The release was tested with Rust 1.100.1. All application, test and packaging code is written in Rust. The build calls the native macOS frameworks and system utilities. The icon is included as `assets/All.icns`.

## Create All.app and the disk image

Run these commands in the project root using zsh or bash. The path remapping keeps home directories and source paths out of the shipped executables. The separator is the ASCII unit separator required by Cargo.

```sh
mkdir -p work/tmp
export TMPDIR="$PWD/work/tmp"
export MACOSX_DEPLOYMENT_TARGET=13.0
export CARGO_TARGET_DIR="$PWD/target"
sep=$'\x1f'
export CARGO_ENCODED_RUSTFLAGS="-C${sep}target-cpu=apple-m1${sep}--remap-path-prefix=$PWD=/all${sep}--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/all/work/cargo${sep}--remap-path-prefix=$HOME=/user"
cargo build --release --locked --bins
target/release/bundle
codesign --verify --deep --strict --verbose=2 All.app
target/release/dmg
shasum -a 256 -c All-1.1.0.dmg.sha256
```

Cargo downloads the locked dependencies on the first build. With a populated cache, add `--offline` to Cargo commands. The bundler checks the executable architecture and build paths, includes all ten language resources, signs locally and verifies the result. If replacing its own previous app it swaps directories and retains the old bundle in `work/`. The package contains no personal index.

The image builder uses `hdiutil` to create a temporary disk image under `work/`. macOS mounts the image briefly without opening Finder. The builder writes the app, Applications link and icon into that image. It detaches the writable image, compresses it and remounts the result read-only. It compares the files with the local app, checks the icon and signature, and queries the example list. The final files are `All-1.1.0.dmg` and `All-1.1.0.dmg.sha256`. A matching copy of the local app is required for `target/release/dmg --check`. The mounted volume and app icons travel inside the image. Finder’s custom icon for the DMG file itself is local metadata that may be lost on download.

The distribution uses ad hoc signatures. Apple has not notarized it. A local signature verifies integrity without identifying a Developer ID. You can inspect the source and build it on your own Mac.

## Verify without searching your Mac

```sh
All.app/Contents/MacOS/All --version
All.app/Contents/Helpers/all-cli --version
All.app/Contents/MacOS/All --data "$PWD/work/example" --list "$PWD/docs/Example.json" --query atlas --json
cargo fmt --all -- --check
cargo test --locked
cargo test --locked --manifest-path engine/Cargo.toml
cargo test --locked --manifest-path engine/Cargo.toml --example lab
cargo test --locked --manifest-path locale/Cargo.toml
cargo test --locked --release --test disk -- --ignored --nocapture
target/release/verify 1000000 --typing
```

The list query should return 20 rows. The last two commands exercise real temporary directories and a deterministic million-file fixture, respectively. See [benchmarks](Benchmarks.md) for the larger workloads. Use `cargo clippy --all-targets --locked -- -D warnings` for static checks, repeating with each nested manifest.

## Check volume changes

With `All.app` in the project root, the optional [drive check](../examples/drive_check.rs) mounts temporary HFS+ disk images using `hdiutil`. It reads the system mount table to test automatic discovery. The app itself runs with explicit roots inside the images and separate settings in `work/`. The test detaches its volumes and removes its own fixture on success.

```sh
cargo run --locked --example drive_check -- --test-images
```

The check starts with two mounted volumes. A five-byte file has two hard links under overlapping roots. A second volume holds seven bytes. Both links must be searchable while the total remains 12 bytes. Extending the shared file to 12 bytes raises the total to 19. The test ejects the second volume, attaches a different image under its old name, reconnects the original and finally ejects both. It verifies paths, online roots and sizes after each change. This exercises actual macOS mounts. Physical cable removal and hardware failures remain untested.

The [archive benchmark](Archives.md) and this drive check are additional tools on `main`. They use the search implementation shipped in 1.1.0.

## Maintenance

- `target/release/notices` regenerates the dependency notices from Cargo metadata and local license texts. Inspect changes before shipping.
- `target/release/profile --help` describes an optional profile-guided optimization experiment. It requires `llvm-profdata` compatible with the Rust compiler. By default training uses synthetic inputs and the engine source. Snapshots and document reading are opt-in. Keep all private snapshots, query sets and profiles local.
- The app and CLI ship together. A Rust installation is only needed to build the source. See the [search guide](Guide.md) and [compatibility notes](Compatibility.md) for runtime behavior.
