# AGENTS.md – ArtCraft Hub

This file documents the project for AI agents (and humans) working on the codebase. It describes
the architecture, data flow, key decisions, file layout and conventions so changes stay consistent.

## Project overview

ArtCraft Hub is a native installer/updater for the 16 Craft Apps supported by ArtCraft Hub
(https://getartcraft.com/apps). It targets Arch Linux / Omarchy under Wayland. It downloads the
official `linux-x86_64.tar.gz` releases from GitHub, verifies them (SHA-256 + VirusTotal + optional
GPG), installs them without root into `~/.local`, creates `.desktop` entries with high-resolution
icons, and provides an Omarchy bar widget for update notifications and upgrades.

- Language: all user-facing text is **English**.
- License: MIT.
- Author: Joscha Riedl (online handle: derfleischmann).
- Repository: https://github.com/joschariedl/artcraft-hub (private).

## Workspace layout

```
artcraft-hub/
├── Cargo.toml                  # workspace root
├── crates/
│   ├── artcraft-core/          # shared library (no UI deps)
│   ├── artcraft-hub/           # GUI (eframe/egui)
│   └── artcraftctl/            # CLI
├── plugins/
│   └── derfleischmann.artcraft/ # Omarchy bar plugin (QML)
├── assets/
│   ├── artcraft-hub.svg        # hub icon
│   └── icons/                  # embedded app icons (PNG, 256x256, padding-free)
├── scripts/
│   ├── install.sh
│   └── uninstall.sh
├── README.md
├── AGENTS.md
└── LICENSE
```

## Crates

### artcraft-core (`crates/artcraft-core`)

Shared library. No UI dependencies. Used by both GUI and CLI.

Key modules:
- `catalog.rs` – `AppDef`, `SUITE: [AppDef; 16]`, `by_id()`, `release_arch()`, `icon_paths()`.
  - 16 apps in website order (incl. AniCraft, TextureCraft, MaterialCraft). pdfcraft has stem `printcraft`.
  - Bugfix: `icon_paths()` iterates `once(id).chain(stems)` so every app has its 1024 px icon path.
- `config.rs` – `Config` (TOML, 0600). Fields: github_token, virustotal_api_key, metadata_cache_minutes,
  check_interval_minutes, require_sha256sums, install_1024_icons, keep_versions, parallel_checks,
  network_retries, verify_attestations, require_attestations, verify_signed_manifest,
  require_signed_manifest, require_gpg_signature, gpg_keyring, gpg_trusted_fingerprints,
  follow_omarchy_theme, include_beta_releases (default false), vt (VtConfig), language (default "en").
  - `vt_key()`, `github_token()` resolve env fallbacks. `metadata_ttl_secs()`, `network_attempts()`,
    `keeps_versions()`, `normalize()`.
- `paths.rs` – `Paths::from_env()`. install_root `~/.local/opt/artcraft`, bin `~/.local/bin`,
  applications `~/.local/share/applications`, icons `~/.local/share/icons`, state `~/.local/state/artcraft-hub`,
  cache `~/.cache/artcraft-hub`. `omarchy_plugin_dir()`, `lock_file()`, `window_file()` (`state_dir/window.json`),
  `omarchy_theme_file()`, `omarchy_theme_name_file()`, `omarchy_current_dir()`.
- `github.rs` – release discovery. `latest()`, `resolve()`, `resolve_conditional()` (ETag/Last-Modified),
  `resolve_tag()`, `plan_from_release()`, `plan_from_parts()` (checksum rules), `select_asset()`,
  `fetch_sums()`, `fetch_sums_bytes()`, `parse_sha256sums()`, `icon_urls()`, `valid_*` validators.
  Feed URL: `https://api.storyteller.ai/v1/craft_apps/release_info`.
  - `parse_github_releases(json, repo, include_beta)` selects the highest eligible release from
    `/releases?per_page=100`: stable semver tags with GitHub `prerelease == false`; explicit
    `-beta*` tags only when `include_beta`; drafts, RC, nightly, alpha/preview, plain tags
    flagged prerelease and non-semver/untagged tags are skipped (`release_channel`). Feed
    releases are checked with the same `allowed_by_channel`; `resolve_tag` bypasses the filter
    for an explicitly requested tag.
- `vt.rs` – `VtClient`, `VtResult`, `Verdict`, `Stats`, `VtCache`. URL-scan flow: file_report → submit_url →
  poll → url_report → hash comparison. `invalidate()`, `new()`, `check()`. Rate limiting (16s), 7-day cache.
  - `VtResult::permalink()` / `permalink_with()` link to `/gui/file/<sha256>` and `/gui/url/<base64url>`.
- `download.rs` – `fetch()`, `fetch_with_retries()`/`fetch_with_retries_cancel()` (resumable via HTTP
  Range, prefix re-hashing, cooperative cancel keeps `.part`), `fetch_bytes()`, `has_checksum()`, `part_path()`.
- `install.rs` – `extract_archive()`, `checked_relative()`, `install_archive()` (transactional),
  `activate_version()`, `activate_existing()`, `find_main_binary()`, `write_desktop_file()`,
  `build_desktop_file()`, `quote_exec()`, `copy_icons()`, `copy_extras()`, `install_highres_icon()`,
  `prune_old_versions()`, `uninstall()`.
  - TryExec is written **unquoted**. `copy_icons` copies only PNGs (SVGs size-gated <= 50 KB).
- `ops.rs` – high-level ops shared by GUI and CLI (`install_with_cancel`, `install_version_with_cancel`,
  `upgrade_all_with_cancel`; `Error::Cancelled`; `UpgradeReport.cancelled`): `check_all()`, `install()`, `install_version()`,
  `upgrade_all()`, `uninstall()`, `doctor()`, `vt_recheck()`, `open_app()`, `prune_download_cache()`,
  `version_label()`, `installed_dir()`, `pin()`, `unpin()`, `skip()`, `unskip()`, `rollback()`,
  `is_managed()`. Locking + parallel checks + trust checks integrated. Uses channel-aware cache
  helpers (`cached_release_for`, `cached_plan_for`, `store_plan_with_validators_for` with
  `cfg.include_beta_releases`) so a plan from the other channel is never reused.
- `state.rs` – `State` (installed map, cached releases with etag/last_modified/include_beta,
  checked_at, history, pins, skipped). `reconcile()` scans disk and rebuilds history.
  `scan_versions()`, `scan_installed()`, `record_history()`, `rollback_target()`, `find_version()`,
  `cached_release_for()`, `cached_plan_for()`, `store_plan_with_validators_for()`, pin/skip helpers.
- `version.rs` – `ReleaseVersion` parsing/comparison and `ReleaseChannel` classification
  (`Stable`, `Beta` for explicit `beta`/`betaN`/`beta-N` identifiers, `Other` for everything else).
- `progress.rs` – `Progress` enum (Message, Download) and `CancelToken` (shared `Arc<AtomicBool>`,
  `check()`, cancellable `sleep()`); 2 tests.
- `net.rs` – `ureq` wrapper: `agent()`, `get()`, `get_retry()` (backoff + Retry-After), `post_form()`,
  `is_retryable_status()`. `http_status_as_error(false)`.
- `error.rs` – `Error` enum (thiserror). All messages in English.
- `time.rs` – `now_unix()`, `parse_rfc3339()`.
- `lock.rs` – `OperationLock::acquire()` (non-blocking flock, `Error::Busy` on contention).
- `theme.rs` – `Theme`, `Theme::load()`, `Theme::from_toml()`, `parse_hex()`, `mix()`. Omarchy palette
  with built-in fallback.
- `trust.rs` – `TrustState`, `verify_attestations()`, `classify_attestation()`,
  `verify_manifest_signature()`, `verify_artifact_signature()`. GPG keyring support.

### artcraft-hub (`crates/artcraft-hub`)

Native GUI. eframe 0.37 + egui 0.37. Linux uses the glow/OpenGL backend (Wayland + X11 + clipboard);
the Windows build uses wgpu on Direct3D 12 with a low-latency swapchain.

- `main.rs` – `HubApp` (eframe::App). Views: Apps, Settings. Panels: top, bottom, left sidebar, central.
  - `spawn_check`, `spawn_install`, `spawn_install_all`, `spawn_upgrade`, `spawn_vt_recheck`.
  - `icons` loaded from embedded PNGs (include_bytes!) via `embedded_icon()`.
  - `icon()` renders via `painter().image()` into a fixed-size rect from a
    `(app id, physical px size)` texture cache. `icon_color_image()` resamples the
    embedded PNG on the CPU (premultiplied-alpha f32 + Lanczos3) to the exact
    physical display size (`size * pixels_per_point`, 8–512 px) before upload:
    egui-wgpu 0.37 has no mipmaps, so pre-scaling keeps edges smooth instead of
    aliasing when the 256 px source is minified (notably on Direct3D 12).
  - `local_icon()` prefers icon cache, then hicolor sizes.
  - Footer shows version number (`v{CARGO_PKG_VERSION}`).
  - Filters (All/Updates/Installed/Not installed) as count chips with an empty-state message; search
    box with Clear; keyboard shortcuts, pin/rollback/skip UI.
  - `window.rs` – remembered geometry (`window.json` in the state dir, separate from secrets):
    `Geometry { main, main_maximized, log, selected_app, filter }`, `Rect`, load/save/sanitize.
    eframe restores initial size (`main_rect()`) and, on X11/Windows, `with_position`/`with_maximized`.
    Geometry is captured from `ViewportInfo` (`outer_rect`/`inner_rect`/`maximized`) each frame,
    debounced to 600 ms. Capture only starts 800 ms after startup (`opened_at`) so transient
    launch/DPI/maximize sizes are never saved and replayed; saved in `on_exit`.
    Linux Wayland helper (`hyprland` module): Hyprland hides positions from clients, so the hub
    **honors the workspace layout (tiling / floating / scrolling)**. It never forces floating,
    centering or resizing: `restore()` returns immediately when `win.floating` is false or when
    there is no saved rectangle (first run just observes the compositor's placement). Only a
    window the compositor already mapped floating gets its saved rect restored
    (`hl.dsp.window.resize/move`, legacy `resizewindowpixel`/`movewindowpixel`) and its saved
    maximized state (`fullscreen`/legacy `fullscreenstate`). After window rules settle (150 ms and
    a re-read of `current_window()`), the helper polls `hyprctl clients -j` every 750 ms for
    floating geometry only and reports changes over `mpsc`; `snapshot()` on exit catches a final
    drag. On other Wayland compositors only the content size is persisted.
  - UI polish: pill header tabs (`nav_tab`), filter chips with counts (`filter_chip`), status badge
    next to the app name, download size/published date/pre-release channel and a link on the
    release tag, whole detail pane scrolls, Log toolbar (Copy/Clear, line count), theme reloads live
    after saving settings (`apply_visuals` + `RwLock` palette), window title shows pending updates.
  - Responsive layout: app details put Info and Security in an equal-height two-column row when
    `available_width() >= 640` (otherwise stacked). `detail_row_height` pads the shorter card via
    `ui.set_min_height`; each card returns its natural content height (cursor delta) so the next
    frame matches both boxes. Release notes always render full width below the row.
  - Settings masonry grid (`masonry_columns`, `masonry_assign`, `masonry_grid`): equal-width
    columns clamped to 1–4 by width; `masonry_assign` greedily picks the shortest column from
    estimated heights (3-column order puts VirusTotal+GitHub together, Behaviour and Advanced in
    their own columns; 2 columns balance VirusTotal+Advanced vs GitHub+Behaviour). Cards call
    `ui.set_min_width(ui.available_width())` so every card fills its column; text edits size to
    the column width.
  - Symmetric spacing: `CARD_GAP = 12.0` is used between every pair of boxes horizontally and
    vertically. `card_columns` temporarily sets `item_spacing.x = CARD_GAP` for `ui.columns` and
    restores 8 px inner spacing inside columns; `card_gap` tops up after egui's auto 8 px vertical
    spacing so each gap totals 12 px (detail row → notes, masonry cards, sidebar rows, before the
    Save buttons). Card inner margins are symmetric: `Margin::same(14)` for detail cards (and the
    VT warning) and `Margin::same(12)` for settings cards.
  - Keyboard: F5/Ctrl+R refresh, Ctrl+F search, Ctrl+U updates, Ctrl+L log, Ctrl+, settings,
    1–4 filters, Esc closes dialogs. Ctrl shortcuts read modifiers from the key event so fast input
    cannot release the modifier before the frame is processed.
  - Omarchy theme integration via `theme::Theme::load`.
  - `--version`/`--help` handled in main().
  - v0.2.0 additions: `CancelToken` (`cancel`) with a header Cancel button (`Busy::can_cancel`);
    `spawn_batch` reports `Msg::Batch` per-app progress and collects retryable IDs (`retry_ids` +
    Retry / Retry failed); scheduled checks via `next_check_at`/`check_interval` and repaint timer;
    new updates trigger `send_desktop_notification` (`notify-send` on Linux, hidden PowerShell tray
    balloon on Windows); Info card lists on-disk versions with Use & pin and Stable/Beta badges;
    release notes use `markdown_notes_ui`/`markdown_job`; security card shows GitHub digest,
    SHA256SUMS digest, artifact, cached VirusTotal result and `Copy diagnostics`
    (`diagnostic_report`, no secrets); `show_startup_error` opens a native MessageBox on Windows
    startup failure (missing Direct3D 12 adapter etc.).
  - Tests: 8 in the hub binary (`format_date`, `format_size`, masonry column count/packing,
    icon resampling, Markdown helpers, and the two `window.rs` geometry sanitize/parse tests).
- Dependencies: eframe (default_fonts, glow, wayland, x11, clipboard), egui, image (png, webp), serde, serde_json.
- Renderer is selected in `main()` behind `cfg`: `Renderer::Glow` on Linux; on Windows `Renderer::Wgpu`,
  `WgpuConfiguration.wgpu_setup` backends restricted to `Backends::DX12` and
  `SurfaceConfig::LOW_LATENCY` (AutoVsync + `desired_maximum_frame_latency = 1`, which on the DX12
  flip-model waitable-object swapchain sets `SetMaximumFrameLatency(1)`). The Windows crate enables
  `eframe` `wgpu_no_default_features` plus direct `wgpu` features `dx12`/`wgsl` only.

### artcraftctl (`crates/artcraftctl`)

CLI. clap derive. Commands: list, status, check, install (--version), upgrade, uninstall, doctor, config,
pin, unpin, skip, unskip, rollback, completions.
- `status --json` outputs schema v2 JSON used by the Omarchy plugin (pinned/skipped/rollback/versions).
- `reporter()` prints progress to stderr.

## Omarchy plugin (`plugins/derfleischmann.artcraft`)

QML bar widget. Files: `manifest.json`, `BarWidget.qml`, `ArtcraftPanel.qml`, `README.md`.

- `BarWidget.qml`: BarIconButton with paintbrush glyph `\uf1fc`. Properties: opened, updateCount, vtMissing.
  IPC handler: refresh, open, close, show, hide, toggle.
  - Imports `qs.Commons` without an alias, so use `Color.*`; `Commons.Color.*` is a ReferenceError.
- `ArtcraftPanel.qml`: KeyboardPanel. Reads `artcraftctl status --json` via Process + StdioCollector.
  - `refresh(force)` → `status` (cached) or `check` (network).
  - `upgradeAll()` / `upgradeOne(id)` → runs `artcraftctl upgrade ... --yes` in a background Process,
    captures stdout/stderr into `upgradeLog`, shows spinner + scrollable log while upgrading.
  - `openApp(id)` → launches `~/.local/bin/<id>`.
  - `openHub()` → launches `artcraft-hub` via `bar.run` and closes the popup.
  - Keyboard: `r` refresh, `o` open hub, `Enter` update all, click app name → open app.
  - Timer: 30 min polling (triggeredOnStart).
  - Footer: shortcuts hint.
- Installed to `~/.config/omarchy/plugins/derfleischmann.artcraft/`.
- Enabled in `~/.config/omarchy/shell.json` under `bar.layout.right`.

## Data flow

1. **Status check**: `artcraftctl status --json` → `ops::check_all()` → for each app: load cached plan
   (TTL 30 min) or `github::resolve()`. Reconciles installed state from disk. Outputs JSON schema v2
   (includes pinned/skipped/rollback/versions fields).
2. **Plugin polling**: Timer (30 min) → `refresh(false)` → `status --json`. If cache expired, network query.
3. **Install**: `ops::install()` → VT check (VtClient) → download (SHA-256 verified) → GPG check →
   `install::install_archive()` → extract, desktop file, symlinks, icons, prune old versions.
4. **Upgrade**: `ops::upgrade_all()` → `check_all(force=true)` → for each update_available, `install_with_plan()`.
5. **State**: `~/.local/state/artcraft-hub/state.json` (installed map + cached releases). Filesystem is
   source of truth; state adds metadata. `reconcile()` syncs.

## Security model

- Download only from `https://github.com/<repo>/releases/download/<tag>/<name>`.
- SHA-256 checked against `SHA256SUMS.txt`; `SHA256SUMS.txt` checked against GitHub asset digest.
- VirusTotal: file report → URL scan → content hash comparison. Fail-closed. No file upload.
- Optional GPG: if `.sig`/`.asc` asset exists, verify with gpg; if gpg missing, skip with note.
- No root; installs only in `~/.local`.

## Key decisions

- **egui 0.37 API**: `App::ui(&mut self, ui, frame)` not `update`. Panels use `egui::Panel::{top,bottom,left}`
  with `.show(ui, …)` and `CentralPanel::show(ui, …)`. Styles via `Context::all_styles_mut`.
- **ureq 3.5** (blocking) instead of Tokio. HTTP in background threads.
- **No Electron/webview**: native Rust.
- **Icons**: embedded WebP→PNG (256×256, padding-free) via `include_bytes!`. OS menu uses 1024 px PNGs.
  SVGs installed only if < 50 KB (clean vectors: gridcraft, wordcraft).
- **TryExec unquoted** in desktop files (GLib requires a path, not a quoted command).
- **Config 0600**, state 0644.
- **Cache pruning**: download cache keeps only the latest version per app.

## Conventions

- All user-facing text in English.
- Error messages via `thiserror` in `error.rs`, all English.
- Progress messages go through `progress::message()` / `Progress::Message`.
- CLI prints progress to stderr.
- Rust edition 2021, rust-version 1.85. Clippy clean (0 warnings).
- Tests: 51 in artcraft-core + 8 in artcraft-hub. Run `cargo test --workspace`.

## Build & install

```bash
cargo build --workspace --release
./scripts/install.sh              # builds + installs hub, ctl, plugin
./scripts/install.sh --debug       # debug build
./scripts/install.sh --no-plugin  # without Omarchy plugin
```

Uninstall: `./scripts/uninstall.sh [--apps] [--purge]`.

Release workflow: `.github/workflows/release.yml` runs on `v*` tags and only creates the release
with `gh release create <tag> --generate-notes --verify-tag` (source archives only; the Linux
workflow intentionally runs no build/test step — no Linux artifact or compilation).

## Common pitfalls

- `gh` must be authenticated for pushing (`gh auth login`).
- Omarchy plugin requires `omarchy-shell` in PATH.
- **QML is not hot-reloaded reliably.** Quickshell can keep the compiled component after a file
  edit: the bar icon stays, but the popup no longer reacts. Validate the syntax with
  `/usr/lib/qt6/bin/qmllint plugins/derfleischmann.artcraft/ArtcraftPanel.qml` (import warnings
  for `qs.*` are expected outside the shell) and run `omarchy-restart-shell` after plugin edits.
  Check `journalctl --user -n 100 | grep -i artcraft` for `Syntax error` / `ReferenceError`.
- A single extra `}` or a missing function in `ArtcraftPanel.qml` breaks the whole panel at load
  time; the bar widget still renders because it is a separate component.
- FigCraft (and others) show "no release" only on GitHub rate limit (60 req/h without token).
- **egui fonts are incomplete.** The bundled proportional stack (Ubuntu-Light, egui-icons,
  NotoEmoji, emoji-icon-font) has no glyph for `●` (U+25CF) or `→` (U+2192), so they render as
  tofu boxes in labels. Draw such symbols with the painter (`update_glyph`, `status_glyph`) or use
  ASCII (`gui_text` rewrites `→` to `->` for egui only). Covered: `⚠`, `·`, `–`, `…`, `≠`.
- The icon cache (`~/.cache/artcraft-hub/icons/`) is populated from embedded data; no network needed.
- `update-desktop-database` and `gtk-update-icon-cache` should be installed for menu integration.
- Wayland: GUI uses eframe/glow; set `LIBGL_ALWAYS_SOFTWARE=1` if GL drivers missing.
- **Window geometry:** stored in `~/.local/state/artcraft-hub/window.json` (not `config.toml`).
  On Hyprland the hub honors the workspace layout: tiling/scrolling windows are never forced
  floating, moved or resized on launch; only an already-floating window restores its saved
  position/size/maximized state via `hyprctl` (Lua dispatchers with legacy fallbacks). Other
  Wayland compositors cannot give clients a position, so only size is restored. Delete `window.json`
  to reset placement and last selection.
- `window.rs` tests and `hyprctl` integration are Linux-only at runtime; the Windows repo has the
  same module with the Hyprland helper compiled out (`cfg(target_os = "linux")`).
- The Windows-only mixed-DPI drag bug is a winit 0.30 Windows issue (`WM_DPICHANGED`); the
  Windows repo pins the `storytold/winit` backport (`[patch.crates-io]`). Linux/Wayland is not
  affected because the compositor handles placement and scaling.

## Recent changes (summary)

Version history: v0.1.0 initial · v0.1.1 plugin fix · v0.1.2 GUI glyph fix · v0.1.3 TextureCraft ·
v0.1.4 MaterialCraft · v0.1.5 GPG key handling · v0.1.6 compact settings · v0.1.7 AniCraft ·
v0.1.8 recognize RC releases · v0.1.9 remembered window geometry + UI polish ·
v0.1.10 stable/beta release channels + release workflow · v0.2.0 (unreleased) Windows wgpu/DX12 renderer.

- Initial workspace: artcraft-core, artcraft-hub (GUI), artcraftctl (CLI).
- Bugfix: `icon_paths()` now includes all apps' icons (was only pdfcraft).
- GUI adapted to egui 0.37 API.
- Omarchy plugin created and installed.
- README.md (English), LICENSE (MIT), AGENTS.md.
- Security: SHA-256 + VirusTotal URL scan + optional GPG.
- Cache pruning, VT re-check button, install-all button, open-app button.
- Icons: embedded WebP→PNG, consistent rendering, size-gated SVGs.
- Footer: version number, vertically centered.
- All text translated to English.
- Git repo initialized and pushed to https://github.com/joschariedl/artcraft-hub (private).
- Cross-process `flock` lock (`lock.rs`), transactional installs with rollback, version pinning/skip.
- Network robustness: retries/backoff, conditional requests, resumable downloads, parallel checks.
- Stronger trust anchors: signed manifest, GitHub attestations, configurable GPG keyring.
- Omarchy theme integration, GUI filters and keyboard shortcuts, plugin schema v2.
- Bugfix: the update-available marker in the app list no longer renders as a tofu box. It is now
  a painter-drawn upward arrow; `→` in the update dialog is shown as `->` inside egui.
- Added TextureCraft (3D texture painting) to the supported app suite (14 apps total).
- Added MaterialCraft (procedural materials) to the supported app suite (15 apps total).
- Added AniCraft (2D vector animation) to the supported app suite (16 apps total).
- GPG verification now warns instead of failing when the signing key is missing from the
  keyring (unless `require_gpg_signature` is set).
- Settings view is now compact (two columns) and scrollable; "Open config folder" works on
  Windows via Explorer.
- v0.1.9: added `window.rs` + `window.json` remembering main and Log window position/size,
  max state, selected app and filter. On Hyprland the workspace layout (tiling/floating/scrolling)
  is honored: no forced floating, centering or resizing on launch; saved geometry is restored
  through `hyprctl` (Lua dispatchers, legacy fallbacks) only when the compositor already maps the
  window floating. Startup geometry capture waits 800 ms to ignore transient placements (Windows,
  X11, DPI/maximize changes). UI polish: tab pills, filter counts + empty state, status badge,
  download size/published date/release link, scrollable detail pane, Log Copy/Clear, live theme
  reload, update count in the window title, Ctrl+L and Ctrl+, shortcuts, equal-height
  Info/Security boxes with full-width release notes, symmetric 12 px gaps + same padding
  everywhere, and a responsive 1–4 column masonry grid for settings. 8 hub tests.
- v0.2.0 (unreleased, not tagged/released): Windows hub switches to wgpu on Direct3D 12 with
  `SurfaceConfig::LOW_LATENCY` (AutoVsync + `desired_maximum_frame_latency = 1`); Linux stays on
  glow/OpenGL. Icon textures are CPU-resized per physical size with premultiplied Lanczos3
  resampling (no mipmaps in egui-wgpu). Added cooperative cancellation (`CancelToken`,
  downloads/VT polling), batch per-app progress + Retry/Retry failed, scheduled checks +
  desktop notifications, on-disk version history with Use & pin and Stable/Beta badges,
  Markdown release notes, richer security/VirusTotal details, Copy diagnostics, DX12 startup
  error dialog, and cleanup of Windows compiler warnings. 51 core + 8 hub = 59 tests.
- v0.1.10: stable-only release selection (RC, nightly, alpha/preview, plain prerelease-flagged
  and non-semver/untagged tags are ignored) with an opt-in Beta channel toggle in Settings /
  config `include_beta_releases` that adds only explicit `-beta*` releases; `artcraftctl config
  --include-beta true|false`; channel-scoped + tag-validated release cache; GUI forces a refresh
  when the toggle changes. 5 new core tests (51 core + 8 hub = 59 total). Added
  `.github/workflows/release.yml` (tag `v*` → source-only GitHub release with generated notes;
  no Linux build step or artifact).
