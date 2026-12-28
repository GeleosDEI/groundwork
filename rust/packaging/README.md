# Groundwork Debian Packaging

This directory contains the packaging script and Linux desktop integration assets for building a `.deb` package of Groundwork (`groundwork` GUI editor and `groundwork-mcp` MCP server).

## Prerequisites (Debian / Ubuntu)

Install the native build dependencies and `dpkg-dev`:

```bash
sudo apt update
sudo apt install -y \
  build-essential \
  pkg-config \
  libgtk-3-dev \
  libxkbcommon-dev \
  libfontconfig1-dev \
  dpkg-dev
```

You also need a Rust toolchain (`cargo` and `rustc`, edition 2021) installed via [rustup](https://rustup.rs/) unless you are packaging prebuilt binaries with `--skip-build`.

## Building the `.deb` Package

From `rust/packaging/`:

```bash
./build-deb.sh
```

Or from the repository root:

```bash
./rust/packaging/build-deb.sh
```

By default, the script compiles release binaries for `groundwork-app` and `groundwork-mcp`, stages the package tree, and writes `groundwork_<version>_<arch>.deb` to `rust/target/debian/`.

### CLI Flags

| Flag | Description |
|---|---|
| `--skip-build` | Skip `cargo build --release` and package existing binaries from `<target-dir>/release`. |
| `--target-dir <dir>` | Cargo target directory (defaults to `rust/target` or `$CARGO_TARGET_DIR`). |
| `--arch <arch>` | Override Debian architecture (e.g. `amd64`, `arm64`; auto-detected via `dpkg --print-architecture` or `uname -m`). |
| `--version <ver>` | Override package version (defaults to `[workspace.package].version` in `rust/Cargo.toml`). |
| `--out-dir <dir>` | Output directory for the `.deb` file (defaults to `rust/target/debian`). |
| `--no-mcp` | Exclude `groundwork-mcp` and package only the GUI editor. |
| `-h`, `--help` | Print usage information. |

### Examples

Build GUI-only package into `./dist`:

```bash
./rust/packaging/build-deb.sh --no-mcp --out-dir ./dist
```

Package prebuilt release binaries without invoking Cargo:

```bash
./rust/packaging/build-deb.sh --skip-build --target-dir rust/target --arch amd64
```

## Installed Files

| Path | Description |
|---|---|
| `/usr/bin/groundwork` | Groundwork desktop world editor |
| `/usr/bin/groundwork-mcp` | Groundwork MCP server (omitted with `--no-mcp`) |
| `/usr/share/applications/groundwork.desktop` | Freedesktop application launcher entry |
| `/usr/share/icons/hicolor/scalable/apps/groundwork.svg` | Scalable application icon |
| `/usr/share/mime/packages/groundwork.xml` | `.gwork` (`application/x-groundwork-world`) MIME registration |
| `/usr/share/doc/groundwork/copyright` | GPL-3.0-or-later license and WorldPainter attribution |

## Installing and Uninstalling

Install the generated package (using `apt` so runtime dependencies are resolved automatically):

```bash
sudo apt install ./rust/target/debian/groundwork_0.1.0_amd64.deb
```

Uninstall the package:

```bash
sudo apt remove groundwork
```

Remove the package along with any package configuration metadata:

```bash
sudo apt purge groundwork
```
