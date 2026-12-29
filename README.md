# ArtCraft Hub

[![Latest release](https://img.shields.io/github/v/release/joschariedl/artcraft-hub?label=release)](https://github.com/joschariedl/artcraft-hub/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Platforms: Linux · Windows](https://img.shields.io/badge/platform-Linux%20%C2%B7%20Windows-2ea44f)](#requirements)

A native installer and updater for the 16 **Storytold ArtCraft Craft Apps** on Arch Linux / [Omarchy](https://omarchy.org) under Wayland and on Windows 10/11. Built in Rust with egui — no Electron, no web view.

> **Disclaimer:** ArtCraft Hub is an independent, unofficial community project and is **not affiliated with, sponsored by, or endorsed by ArtCraft or Storytold**. All product names, logos and trademarks belong to their respective owners.

ArtCraft Hub downloads the official packages straight from GitHub releases, verifies them against `SHA256SUMS.txt` **and** VirusTotal, installs them per-user (no root/admin), and adds desktop/Start Menu entries with high-resolution icons. Updates default to **stable** releases; an opt-in **Beta channel** allows explicit `-beta` builds (RC, nightly and untagged releases are never offered).

The Linux build ships three parts; the Windows build ships a single executable:

- **`artcraft-hub`** – native GUI (Rust + egui/eframe): glow/OpenGL on Linux, wgpu on Direct3D 12 on Windows
- **`artcraftctl`** – Linux CLI for status, installation, updates and diagnostics
- **`derfleischmann.artcraft`** – Omarchy bar plugin with an update badge and popup

All user-facing text is in English.

---

![ArtCraft Hub](assets/screenshot.png)

## Contents

- [The apps](#the-apps)
- [Download](#download)
- [Security model](#security-model)
- [Requirements](#requirements)
- [Installation](#installation)
- [VirusTotal key setup](#virustotal-key-setup)
- [Usage](#usage)
- [Data paths](#data-paths)
- [Configuration](#configuration)
- [How it works](#how-it-works)
- [Troubleshooting](#troubleshooting)
- [Development](#development)
- [Version history](#version-history)
- [License](#license)

---

## The apps

| App | Area | Repository |
| --- | --- | --- |
| PhotoCraft | Image editing | `storytold/photocraft` |
| VectorCraft | Vector illustration | `storytold/vectorcraft` |
| FilmCraft | Video editing, colour and sound | `storytold/filmcraft` |
| LightCraft | Photo library and RAW development | `storytold/lightcraft` |
| PdfCraft | Read, organise and protect PDFs | `storytold/pdfcraft` |
| EffectCraft | Motion graphics and VFX | `storytold/effectcraft` |
| AniCraft | 2D vector animation | `storytold/anicraft` |
| DesignCraft | Page layout and publishing | `storytold/designcraft` |
| FigCraft | Interface design and prototyping | `storytold/figcraft` |
| TextureCraft | 3D texture painting | `storytold/texturecraft` |
| MaterialCraft | Procedural materials | `storytold/materialcraft` |
| WordCraft | Word processing and document design | `storytold/wordcraft` |
| SoundCraft | Record, edit and mix audio | `storytold/soundcraft` |
| DeckCraft | Presentations and slideshows | `storytold/deckcraft` |
| CADCraft | CAD and technical drawing | `storytold/cadcraft` |
| GridCraft | Spreadsheets and data analysis | `storytold/gridcraft` |

All 16 supported apps have public releases. An app shows as "no release" only when GitHub's API limit
(60 requests/hour without a token) is reached – the release feed does not include every app,
so there is no fallback in that case. A GitHub token (settings) fixes it.

---

## Download

**Windows:** pre-built binaries are attached to the
[releases page](https://github.com/joschariedl/artcraft-hub/releases) as
`artcraft-hub-windows-vX.Y.Z.zip`. Extract `artcraft-hub.exe` and run it directly – no installation
required.

**Linux:** releases are source-only; build and install with `./scripts/install.sh` (see
[Installation](#installation)).

---

## Security model

Every install and update passes three stages. If any one fails, **nothing is installed**.

1. **Origin** – downloads only from `https://github.com/…/releases/download/…`. Asset names
   must match the expected platform pattern (`<id>-<version>-linux-<arch>.tar.gz` on Linux,
   portable `.zip` or `.msi` on Windows).
2. **Integrity (SHA-256)** – the downloaded file's hash is checked against the release's
   `SHA256SUMS.txt`. The `SHA256SUMS.txt` itself is additionally verified against the digest
   published by the GitHub API (`sha256:…`). If the two sources disagree, the install aborts
   with a hard error.
3. **Malware (VirusTotal)** – on Linux the download URL is submitted to VirusTotal for a URL
   scan; on Windows the file hash is looked up (never uploaded). Installation only happens when
   VirusTotal confirms the **content hash** matches the expected SHA-256 and **no** engine
   reports the file as `malicious` or `suspicious`.

### Why a URL scan on Linux?

The release packages are 40–200 MB, but the public VirusTotal API only accepts uploads up to
32 MB. The Linux flow uploads nothing; it hands the GitHub download URL to VirusTotal, which
fetches the file itself and computes the SHA-256. The hub compares that hash with the expected
one, so a redirected or substituted file cannot slip through.

### Transactional installs and rollback

Installs are transactional: a previous version directory is moved aside, the new tree is
activated, and any failure restores the previous version. The hub keeps the active plus
`keep_versions - 1` older versions on disk (`artcraftctl rollback <id>` or the GUI **Use & pin**
/ **Roll back** buttons can switch back without re-downloading; rollback pins that version).
Apps can be pinned (`pin`/`unpin`) to disable automatic updates, and a release can be skipped
(`skip`/`unskip`).

### Optional trust anchors

Beyond checksums, the hub can verify additional anchors (all optional, configurable in
settings; missing anchors are a warning unless the corresponding `require_*` flag is set):

- **Signed `SHA256SUMS.txt`** – a detached `.sig`/`.asc` over the checksum list, verified
  with GPG (optionally against a dedicated keyring and a trusted-fingerprint list).
- **GitHub/Sigstore provenance attestations** – verified with `gh attestation verify`.
- **GPG signature of the archive** – verified when a `.sig`/`.asc` is published next to it.

### Fail-closed

- Without a VirusTotal key, installs and updates are **locked**. The GUI and the bar-plugin popup
  explain this.
- Unknown or not-yet-finished results count as rejection. This can only be overridden deliberately
  via `vt.allow_unknown = true` (`artcraftctl config --allow-unknown true`) – not recommended.
- VirusTotal results are cached per SHA-256 for 7 days. This protects the quota (public API:
  4 requests/minute, 500/day) and makes repeated checks fast.

### What the hub does *not* do

- No root/admin privileges; Linux installs stay in `~/.local`, Windows installs stay in the user
  profile (`%LOCALAPPDATA%\ArtCraft`).
- No background auto-update: installs always start on explicit user action.
- No telemetry. Network access goes only to GitHub, `api.storyteller.ai` (metadata fallback)
  and – with a key configured – `www.virustotal.com`.

---

## Requirements

**Linux**
- Arch Linux or Omarchy (tested with Omarchy 4.0.6, Hyprland 0.56+), Wayland
- Rust 1.85 or newer (`rustup` recommended) – only for building
- `git`, `python3` (used by the install script), optionally `desktop-file-utils` and
  `gtk-update-icon-cache`
- A free [VirusTotal API key](https://www.virustotal.com/gui/my-apikey)

**Windows**
- Windows 10 or 11 (x86_64)
- A Direct3D 12 capable GPU with a current driver (the GUI renders with wgpu on Direct3D 12)
- Rust 1.85 or newer – only for building from source
- A free [VirusTotal API key](https://www.virustotal.com/gui/my-apikey)

The Linux GUI uses eframe/glow (OpenGL) under Wayland; no X11, web view or Electron is needed.
The Windows GUI is a single self-contained `.exe` using wgpu/Direct3D 12.

---

## Installation

### Linux

```bash
git clone https://github.com/joschariedl/artcraft-hub.git
cd artcraft-hub
./scripts/install.sh
```

The script builds the workspace in release mode and installs:

| File | Destination |
| --- | --- |
| `artcraft-hub` | `~/.local/bin/artcraft-hub` |
| `artcraftctl` | `~/.local/bin/artcraftctl` |
| Hub icon | `~/.local/share/icons/hicolor/scalable/apps/artcraft-hub.svg` |
| Menu entry | `~/.local/share/applications/artcraft-hub.desktop` |
| Bar plugin | `~/.config/omarchy/plugins/derfleischmann.artcraft/` |

Options:

```bash
./scripts/install.sh --debug        # debug build
./scripts/install.sh --no-plugin    # without the Omarchy plugin
./scripts/install.sh --no-enable    # copy the plugin but do not add it to the bar
```

Uninstall:

```bash
./scripts/uninstall.sh            # only hub, CLI, icon, desktop file and plugin
./scripts/uninstall.sh --apps     # additionally all installed ArtCraft apps
./scripts/uninstall.sh --purge    # additionally configuration, status and caches
```

### Windows

Download `artcraft-hub-windows-vX.Y.Z.zip` from the
[releases page](https://github.com/joschariedl/artcraft-hub/releases), extract
`artcraft-hub.exe`, and run it directly.

Build from source:

```powershell
git clone https://github.com/joschariedl/artcraft-hub.git
cd artcraft-hub
cargo build -p artcraft-hub --release
```

The resulting `target\release\artcraft-hub.exe` runs directly. `artcraftctl` and the Omarchy plugin
are Linux-only components.

---

## VirusTotal key setup

**Linux CLI:**

```bash
artcraftctl config --set-vt-key <YOUR_KEY>
```

The key is stored in `~/.config/artcraft-hub/config.toml` with mode `0600`. Alternatively it can
be provided via the `VIRUSTOTAL_API_KEY` environment variable; the GUI offers a field under
**Settings**. Check with `artcraftctl doctor`.

**Windows:** open **Settings** in the hub, paste the key into the VirusTotal field, and save.

---

## Usage

### GUI

```bash
artcraft-hub          # Linux
artcraft-hub.exe      # Windows
```

The UI shows all 16 supported apps with icon, installed version and the latest available version.

- **Install / Update / Reinstall** – downloads, verifies (SHA-256 + VirusTotal) and installs.
  An upward arrow on the right edge of a row marks a pending update.
- **Stable releases by default** – only plain stable semver releases are considered. Release
  candidates (`-rc`), nightly builds, alpha/preview tags and untagged/non-semver releases are
  ignored. The **Beta channel** toggle in Settings (`artcraftctl config --include-beta true` on
  Linux) additionally allows explicit `-beta` releases (`-beta`, `-beta.1`, `-beta2`); RC, nightly
  and untagged builds are still never offered. Stable/Beta badges appear in the app header,
  sidebar, update dialog and version list.
- **Cancel & retry** – a `Cancel` button stops a running download/install (partial downloads
  resume on retry). Failed apps get a `Retry` button and `Retry failed (N)`; batch operations show
  per-app progress (`Updating PhotoCraft (2/5) …`).
- **Scheduled checks & notifications** – while the hub is open it re-checks every
  `check_interval_minutes`; newly discovered updates raise an in-app toast plus a desktop
  notification (`notify-send` on Linux, a tray balloon on Windows).
- **Versions & channels** – the app details list every version on disk with **Use & pin**, show
  the release channel, and keep the previous-version rollback button.
- **Release notes & diagnostics** – release notes render as Markdown; the security card shows
  GitHub digest / SHA256SUMS details, cached VirusTotal result, artifact name/size and a
  **Copy diagnostics** button (no secrets).
- **Remove** – removes the program, symlinks, desktop file and icons (Windows: Start Menu entry).
- **Refresh** – forces a network query instead of the 30-minute cache.
- **Remembers its place** – the main window and the floating Log window reopen at the saved
  position and size; the selected app and sidebar filter are restored too. On Hyprland (Omarchy)
  the hub **honors the workspace layout** (tiling/floating/scrolling): only a window the
  compositor already maps floating restores its saved rectangle through `hyprctl`. On X11/Windows
  the native window rectangle is used; other Wayland compositors restore size only. A short
  startup guard keeps transient launch/DPI/maximize sizes from being saved.
- **Log window** – floating log with **Copy** and **Clear**; drag/resize it and it reopens where
  you put it.
- **Frosted Glass UI** – a translucent glass design system: a deep gradient backdrop with soft
  accent glows shows through every semi-transparent panel and card. Cards use 16 px rounded
  corners, hairline glass borders and soft deep shadows; buttons, chips, badges, tabs and input
  fields use layered translucent fills with accent-tinted active states, and the selected app row
  gets an accent bar. The design is built entirely from the active Omarchy theme tokens, so it
  follows light and dark Omarchy themes automatically.
- **Responsive layout** – Info and Security are equal-height boxes side by side with full-width
  Release notes below; Settings cards flow into a responsive 1–4 column masonry grid. Every box
  has the same 14 px gap and symmetric inner padding.
- **Filters & search** – filter chips with live counts, search box, keyboard shortcuts (`F5` or
  `Ctrl+R` refresh, `Ctrl+F` search, `Ctrl+U` updates, `Ctrl+L` log, `Ctrl+,` settings,
  `1`–`4` filters, `Esc` close dialogs).
- **Disclaimer in the app** – a small “Unofficial · not affiliated with ArtCraft” note sits at the
  bottom of the sidebar, and Settings states that ArtCraft Hub is an independent community project
  not affiliated with or endorsed by ArtCraft or Storytold (also shown on the note’s tooltip).
- **Theme** – follows the active Omarchy theme automatically on Linux and applies changes
  immediately when saved (the frosted-glass surfaces, contrast-safe primary-button text and
  backdrop glows are all derived from the live theme colours).

### CLI (Linux)

```bash
artcraftctl list                 # table of all apps and versions
artcraftctl status               # compact status (cache, ~0 s)
artcraftctl status --refresh     # status with network query
artcraftctl check                # look for updates
artcraftctl install gridcraft    # install one app
artcraftctl install gridcraft --version v0.13.0   # install and pin a specific version
artcraftctl upgrade --all        # update all apps
artcraftctl upgrade photocraft   # update one app
artcraftctl uninstall deckcraft  # remove one app
artcraftctl pin gridcraft        # pin to the current version
artcraftctl unpin gridcraft      # allow updates again
artcraftctl skip gridcraft       # skip the latest release
artcraftctl unskip gridcraft     # stop skipping
artcraftctl rollback gridcraft   # roll back to the previous version
artcraftctl completions bash     # print shell completions
artcraftctl doctor               # check environment and keys
artcraftctl config --show        # show current configuration
artcraftctl config --include-beta true   # also offer explicit -beta releases
```

Useful flags: `--json` for machine-readable output (`list`, `status`, `check`, `doctor`),
`-y/--yes` to skip the confirmation, `--force` to reinstall the latest version,
`--refresh` to ignore the metadata cache.

### Omarchy bar plugin (Linux)

The plugin sits in the right bar section (paintbrush icon). It shows a dot and highlight once
updates are available; the tooltip names the count.

| Action | Effect |
| --- | --- |
| Left click | open/close popup |
| Middle click | open popup directly |
| `r` in popup | re-check |
| `o` in popup | start ArtCraft Hub |
| `Enter` in popup | update all |
| click an app name | open the installed app |

Manual control:

```bash
omarchy plugin list
omarchy plugin enable derfleischmann.artcraft right
omarchy plugin disable derfleischmann.artcraft
omarchy-shell derfleischmann.artcraft open
omarchy-shell derfleischmann.artcraft close
```

---

## Data paths

### Linux

| Content | Path |
| --- | --- |
| Configuration (0600) | `~/.config/artcraft-hub/config.toml` |
| Status / installed versions | `~/.local/state/artcraft-hub/state.json` |
| Window position/size, last selection | `~/.local/state/artcraft-hub/window.json` |
| VirusTotal cache | `~/.local/state/artcraft-hub/virustotal-cache.json` |
| Downloads, icons | `~/.cache/artcraft-hub/` |
| Installed apps | `~/.local/opt/artcraft/<id>/<version>/` |
| Launchers | `~/.local/bin/<id>` (symlink to the active version) |
| Menu entries | `~/.local/share/applications/ai.storyteller.<id>.desktop` |
| Icons | `~/.local/share/icons/hicolor/…/apps/ai.storyteller.<id>.png` |

### Windows

| Content | Path |
| --- | --- |
| Configuration | `%APPDATA%\artcraft-hub\config.toml` |
| Status / installed versions | `%LOCALAPPDATA%\artcraft-hub\state\artcraft-hub\state.json` |
| Window position/size, last selection | `%LOCALAPPDATA%\artcraft-hub\state\artcraft-hub\window.json` |
| VirusTotal cache | `%LOCALAPPDATA%\artcraft-hub\state\artcraft-hub\virustotal-cache.json` |
| Downloads, cache | `%LOCALAPPDATA%\artcraft-hub\` |
| Installed apps | `%LOCALAPPDATA%\ArtCraft\<id>\<version>\` |
| Stable launchers | `%LOCALAPPDATA%\ArtCraft\bin\<id>` (junction to the active version) |
| Start Menu entries | `%APPDATA%\Microsoft\Windows\Start Menu\Programs\ArtCraft\` |

---

## Configuration

Linux: `~/.config/artcraft-hub/config.toml` (mode `0600`). Windows:
`%APPDATA%\artcraft-hub\config.toml`.

| Key | Default | Meaning |
| --- | --- | --- |
| `github_token` | `""` | Optional; raises the GitHub limit from 60 to 5,000 requests/hour |
| `virustotal_api_key` | `""` | Required for installs (or `VIRUSTOTAL_API_KEY`) |
| `metadata_cache_minutes` | `30` | Lifetime of release metadata |
| `check_interval_minutes` | `60` | Automatic check interval while the hub is open / plugin polling |
| `require_sha256sums` | `true` | Reject releases without `SHA256SUMS.txt` |
| `install_1024_icons` | `true` | Also install the 1024 px PNG from the app repository |
| `language` | `en` | UI language |
| `keep_versions` | `2` | Versions kept per app (active + rollback targets) |
| `parallel_checks` | `4` | Parallel release lookups during status checks |
| `network_retries` | `3` | Network attempts including the first one |
| `follow_omarchy_theme` | `true` | Follow the active Omarchy theme in the GUI (Linux) |
| `include_beta_releases` | `false` | Also offer explicit `-beta` releases; RC/nightly/untagged are never offered |
| `verify_attestations` | `true` | Verify GitHub/Sigstore attestations when present |
| `require_attestations` | `false` | Fail when a release has no attestation |
| `verify_signed_manifest` | `true` | Verify a detached signature over `SHA256SUMS.txt` |
| `require_signed_manifest` | `false` | Fail when `SHA256SUMS.txt` is not signed |
| `require_gpg_signature` | `false` | Fail when an archive has no GPG signature |
| `gpg_keyring` | `""` | Dedicated GPG keyring (empty = default) |
| `gpg_trusted_fingerprints` | `[]` | Trusted signer fingerprints (empty = any valid) |
| `vt.min_interval_seconds` | `16` | Minimum spacing between VirusTotal requests |
| `vt.cache_days` | `7` | Lifetime of a VirusTotal result |
| `vt.poll_seconds` | `20` | Wait between status polls of a URL scan |
| `vt.max_polls` | `15` | Maximum number of status polls |
| `vt.allow_unknown` | `false` | Allow unclear results (**not recommended**) |

On Linux the key, GitHub token, `allow_unknown` and `include_beta_releases` can be changed via
`artcraftctl config`; on Windows (and everything else on Linux) use the hub's **Settings** tab or
edit the file.

---

## How it works

**Release discovery.** Primarily via the GitHub API (the full release list). Selection is
channel-aware: by default only stable semver releases not flagged as pre-releases count; release
candidates, nightly/alpha builds, non-semver/untagged tags and plain tags flagged `prerelease` are
ignored. When `include_beta_releases` / the **Beta channel** setting is enabled, releases whose
tag explicitly contains a `beta` pre-release identifier are also eligible. Cached release plans
are scoped to the channel and validated, so toggling beta never reuses stale results. As a
fallback – for example when the API quota is exhausted – the hub queries
`https://api.storyteller.ai/v1/craft_apps/release_info` once for all apps. Downloads and
`SHA256SUMS.txt` always come directly from GitHub.

**Renderers.** Linux uses eframe/egui with the **glow** backend (OpenGL via glutin). Windows uses
**wgpu** on **Direct3D 12 only** with a low-latency swapchain (`SurfaceConfig::LOW_LATENCY`:
AutoVsync + `desired_maximum_frame_latency = 1`, backed by a waitable-object flip-model DXGI
swapchain). App icons are pre-scaled per physical pixel size with premultiplied-alpha Lanczos3
resampling so they stay smooth without GPU mipmaps.

**Installation.** Linux extracts the verified `tar.gz` transactionally into
`~/.local/opt/artcraft/<id>/<version>/`, links binaries in `~/.local/bin`, writes a `.desktop` file
and installs hicolor icons. Windows extracts the portable zip/MSI per-user, creates a stable
per-app directory junction under `%LOCALAPPDATA%\ArtCraft\bin\<id>` (so file associations and
shortcuts survive upgrades), and adds a Start Menu shortcut. On both platforms a failed activation
rolls back to the previous version.

**Status.** `artcraftctl status` on Linux reads local status and cached metadata, so the call is
essentially free for the bar plugin. `--refresh` or `check` force a network query.

**Performance.** Parallel release checks share one pooled HTTP agent (reusing TLS connections across
apps) and pull work from a shared queue so a slow app never stalls a worker. The Hyprland geometry
monitor polls quickly only while the window is focused and backs off when idle. The frosted-glass
backdrop mesh and palette snapshot are cached per theme/window size, and the detail pane avoids
cloning the selected app status every frame.

**Screenshots.** `artcraft-hub --screenshot <PATH>` renders a deterministic demo UI (default dark
theme, PhotoCraft selected, all apps installed, cached VirusTotal result) and writes a PNG without
touching config, state or the network. The release workflow runs it under Xvfb, uploads the
screenshot as an artifact, and commits the refreshed `assets/screenshot.png` into the `release`
branch before creating the draft release, so the README screenshot stays current on every
release.

---

## Troubleshooting

**"VirusTotal key missing" / installs locked.**
Linux: `artcraftctl config --set-vt-key <KEY>`, then `artcraftctl doctor`. Windows/Linux GUI: open
**Settings** and save a key.

**"VirusTotal quota exhausted" or HTTP 429.**
The public API allows 4 requests/minute and 500/day. The hub throttles itself to one request
every 16 seconds and caches results for 7 days. When testing frequently, wait or use your own key.

**"Hash mismatch" / hash conflict.**
The file differs from `SHA256SUMS.txt` or from the GitHub asset digest. This can be a broken
download – retry. If it persists, do not install and report the release in the app repository.

**"No release" for FigCraft (or other apps).**
Usually a reached GitHub API limit (60 requests/hour without a token). The release feed does not
contain every app, so there is no fallback. Set a GitHub token in **Settings** (or
`artcraftctl config --set-github-token <TOKEN>` on Linux) or wait.

**App does not appear in the Linux menu.**
Run `update-desktop-database ~/.local/share/applications` and
`gtk-update-icon-cache -f ~/.local/share/icons/hicolor`. Check that `~/.local/bin` is on `PATH`
and that the desktop file exists under `~/.local/share/applications/`.

**Plugin shows "artcraftctl returned no valid response".**
`~/.local/bin/artcraftctl` is missing or not executable. Re-run `./scripts/install.sh` and verify
with `artcraftctl doctor`.

**Plugin not in the bar.**
Check `omarchy plugin list`; activate with
`omarchy plugin enable derfleischmann.artcraft right`. The position can then be moved in
`~/.config/omarchy/shell.json` under `bar.layout.right`.

**Plugin icon is visible but the popup does not react.**
A QML error or stale compiled plugin can leave the icon in place while the panel fails to load.
Restart the shell with `omarchy-restart-shell` and check
`journalctl --user -n 100 | grep -i artcraft` for `Syntax error` or `ReferenceError`.

**Linux GUI does not start under Wayland.**
Check `WAYLAND_DISPLAY` (`echo $WAYLAND_DISPLAY`). The Linux GUI uses eframe/glow (OpenGL); on
systems without suitable GL drivers try `LIBGL_ALWAYS_SOFTWARE=1 artcraft-hub`.

**Windows GUI does not start.**
The Windows build renders with wgpu on Direct3D 12 and needs a Direct3D 12 capable GPU with a
current driver. On startup failure the hub shows a native error dialog explaining that Direct3D 12
is required. OpenGL/software GL compatibility is not used on Windows.

**Windows app does not appear in the Start Menu.**
Check that the shortcut exists under
`%APPDATA%\Microsoft\Windows\Start Menu\Programs\ArtCraft` and re-run the install.

---

## Development

```bash
cargo build --workspace --release    # Linux workspace (core, hub, ctl)
cargo test --workspace               # tests (51 in artcraft-core, 8 in artcraft-hub)
cargo clippy --workspace --all-targets

cargo test -p artcraft-core -p artcraft-hub --locked   # Windows CI test set
cargo build -p artcraft-hub --release --locked         # Windows hub only
```

**Branching and release model:** `main` is the protected stable branch; `dev` is where development
happens (pushing to `dev` runs no CI); `release` is an unprotected staging branch. When the next
version is ready, bump `Cargo.toml` on `dev` and manually run **Release** (`.github/workflows/release.yml`)
from `dev` with a confirm value and a descriptive title. CI validates `main` and `release` are
ancestors of `dev`, runs Linux + Windows tests, builds `artcraft-hub.exe` →
`artcraft-hub-windows-vX.Y.Z.zip` and `artcraft-hub` + `artcraftctl` →
`artcraft-hub-linux-vX.Y.Z.tar.gz`, fast-forwards `release` to the tested commit, and creates a
**draft** GitHub release with the descriptive title `vX.Y.Z – <your title>`, generated notes and
both binaries. Review and merge `release` into `main` via a protected PR, then publish the draft
release and fast-forward `dev` and `release` to the new `main` before the next dev cycle. Nothing
is built on ordinary pushes.

Layout:

```
crates/artcraft-core/   catalogue, GitHub, VirusTotal, download, installation, status
  src/install/          unix.rs (tar.gz/.desktop/icons) + windows.rs (portable zip/MSI, links)
crates/artcraft-hub/    GUI (eframe/egui): glow on Linux, wgpu/DX12 on Windows
crates/artcraftctl/     Linux CLI
plugins/                Omarchy bar plugin (QML)
assets/                 Hub icon (.svg/.ico), app icons, screenshot
scripts/                install.sh, uninstall.sh (Linux)
.github/workflows/      Release (manual dev dispatch → tests, release, draft release)
```

The core logic is free of UI dependencies and is shared by GUI and CLI through
`ops::{check_all, install, upgrade_all, uninstall, doctor}`. Platform-specific code is selected
with `cfg(target_os = "windows")` / `cfg(unix)`; the Windows build pins a patched winit
(mixed-DPI drag fix) via `[patch.crates-io]` in `Cargo.toml`.

---

## Version history

- **v0.3.0** – Frosted Glass UI redesign built from the live Omarchy theme tokens (gradient backdrop with soft glows, translucent panels/cards/controls, rounded 16 px cards with deep shadows); wording pass across the UI; visible independence disclaimer in the sidebar and Settings (not affiliated with ArtCraft or Storytold); performance work (shared HTTP agent, work-stealing release checks, adaptive Hyprland polling, cached backdrop/palette, no per-frame status clone); keyboard focus rings/accessibility labels for tabs, chips and app rows; light/dark glass contrast tests.
- **v0.2.0** – Windows renderer moved to wgpu on Direct3D 12 with a low-latency swapchain; Linux keeps glow/OpenGL. App icons are pre-scaled per physical pixel size with high-quality premultiplied-alpha resampling. Cancel/retry with per-app batch progress, scheduled checks + desktop notifications, full on-disk version list with Use & pin and Stable/Beta badges, Markdown release notes, richer security/VirusTotal details, Copy diagnostics, and a startup error dialog for missing Direct3D 12 support. Linux and Windows sources merged into this single repository.
- **v0.1.10** – Stable-only updates by default with an opt-in **Beta channel** (explicit `-beta` releases only; RC, nightly, alpha and untagged builds are ignored); channel-scoped release cache; Windows 11 mixed-DPI multi-monitor drag fix (pinned winit backport); automated tag release workflow.
- **v0.1.9** – Remember main and Log window positions/sizes; Hyprland honors the workspace layout (tiling/floating/scrolling); equal-height Info/Security boxes with full-width release notes; responsive 1–4 column masonry grid for Settings cards; symmetric 12 px gaps and padding; UI polish (counts, badges, richer app details, live theme reload, shortcuts).
- **v0.1.8** – Recognize pre-release (RC) versions as latest (superseded by stable-only selection in v0.1.10).
- **v0.1.7** – Linux: add AniCraft (2D vector animation; 16 apps). Windows: stable per-app junctions so file associations survive upgrades.
- **v0.1.6** – Compact, scrollable settings view; open config folder works on Windows. Windows: add AniCraft.
- **v0.1.5** – GPG verification warns instead of failing when the signing key is missing. Windows: compact settings view.
- **v0.1.4** – Linux: add MaterialCraft (procedural materials; 15 apps). Windows: GPG signing-key warning.
- **v0.1.3** – Linux: add TextureCraft (3D texture painting; 14 apps). Windows: installs go to `%LOCALAPPDATA%\ArtCraft`; Start Menu shortcut named after the app.
- **v0.1.2** – Linux: update-available marker drawn as an arrow instead of a tofu box. Windows: portable-zip layout handling; hidden PowerShell; no console popup.
- **v0.1.1** – Linux: fix unresponsive Omarchy bar plugin. Windows: GUI subsystem (no console window); embedded icon.
- **v0.1.0** – Initial Linux release; first Windows build.

## License

MIT – see `LICENSE`. Copyright (c) 2026 Joscha Riedl.

ArtCraft itself is a product of Storytold; this project is not
officially affiliated with it and installs only the official release packages.
