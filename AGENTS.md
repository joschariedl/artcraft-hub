# AGENTS.md – ArtCraft Hub

This file documents the project for AI agents (and humans) working on the codebase. It describes
the architecture, data flow, platform differences, key decisions, file layout and conventions so
changes stay consistent.

## Project overview

ArtCraft Hub is a native installer/updater for the 16 Craft Apps supported by ArtCraft Hub
(https://getartcraft.com/apps). One repository builds both platforms:

- **Linux / Arch / Omarchy under Wayland:** GUI (eframe/egui with the glow/OpenGL backend),
  `artcraftctl` CLI, and the `derfleischmann.artcraft` Omarchy bar plugin. Installs without root
  into `~/.local`.
- **Windows 10/11 (x86_64):** single self-contained `artcraft-hub.exe` (eframe/egui with
  wgpu on Direct3D 12 only, low-latency swapchain). Installs per-user into
  `%LOCALAPPDATA%\ArtCraft`.

- Language: all user-facing text is **English**.
- License: MIT.
- Author: Joscha Riedl (online handle: derfleischmann).
- Repository: https://github.com/joschariedl/artcraft-hub (public).

## Workspace layout

```
artcraft-hub/
├── Cargo.toml                  # workspace root (core + hub + Linux CLI, winit patch)
├── crates/
│   ├── artcraft-core/          # shared library (no UI deps)
│   │   └── src/install/        # mod.rs routes unix.rs / windows.rs
│   ├── artcraft-hub/           # GUI (eframe/egui) for Linux + Windows
│   │   ├── build.rs            # Windows winres icon (no-op elsewhere)
│   │   └── src/window.rs       # window geometry + Hyprland helper (cfg linux)
│   └── artcraftctl/            # Linux CLI (not shipped on Windows)
├── plugins/derfleischmann.artcraft/ # Omarchy bar plugin (QML)
├── assets/
│   ├── artcraft-hub.svg/.ico   # hub icons (ico compiled into Windows exe)
│   ├── screenshot.png
│   └── icons/                  # embedded app icons (PNG, 256×256, padding-free)
├── scripts/                    # install.sh, uninstall.sh (Linux)
├── .github/workflows/          # Release (manual dev dispatch → tests, release, draft release)
├── README.md
├── AGENTS.md
└── LICENSE
```

## Crates

### artcraft-core (`crates/artcraft-core`)

Shared library. No UI dependencies. Used by GUI and CLI.

- `catalog.rs` – `AppDef`, `SUITE: [AppDef; 16]`, `by_id()`, `release_arch()`, `icon_paths()`.
  16 apps in website order (incl. AniCraft, TextureCraft, MaterialCraft); pdfcraft has stem
  `printcraft`.
- `config.rs` – `Config` (TOML, 0600 on Unix). Fields: github_token, virustotal_api_key,
  metadata_cache_minutes, check_interval_minutes, require_sha256sums, install_1024_icons,
  keep_versions, parallel_checks, network_retries, verify_attestations, require_attestations,
  verify_signed_manifest, require_signed_manifest, require_gpg_signature, gpg_keyring,
  gpg_trusted_fingerprints, follow_omarchy_theme, include_beta_releases (default false), vt
  (VtConfig), language (default "en"). On Unix `save()` uses `.mode(0o600)`; on Windows
  permissions are skipped.
- `paths.rs` – `Paths::from_env()` with platform cfg:
  - Linux: config `~/.config/artcraft-hub`, state `~/.local/state/artcraft-hub`, cache
    `~/.cache/artcraft-hub`, install root `~/.local/opt/artcraft`, bin `~/.local/bin`,
    applications `~/.local/share/applications`. `window_file()` = `state_dir/window.json`.
  - Windows: config `%APPDATA%\artcraft-hub`, install root `%LOCALAPPDATA%\ArtCraft`, bin
    `%LOCALAPPDATA%\ArtCraft\bin`, Start Menu `%APPDATA%\Microsoft\Windows\Start Menu\Programs\ArtCraft`;
    `dirs::state_dir()` is `None`, so state/cache live under
    `%LOCALAPPDATA%\artcraft-hub\state\artcraft-hub` and `%LOCALAPPDATA%\artcraft-hub`.
  - `desktop_file()`: `.desktop` on Linux, `.lnk` on Windows.
- `github.rs` – release discovery. `latest()`, `resolve()`, `resolve_conditional()`
  (ETag/Last-Modified), `resolve_tag()`, `plan_from_release()`, `plan_from_parts()`,
  `select_asset()` (Windows: portable zip/msi; Unix: tar.gz), `fetch_sums()`,
  `parse_sha256sums()`, `icon_urls()`, validators. Feed URL:
  `https://api.storyteller.ai/v1/craft_apps/release_info`.
  - `parse_github_releases(json, repo, include_beta)` selects the highest eligible release from
    `/releases?per_page=100`: plain stable semver not flagged `prerelease`; explicit `-beta*`
    tags only when `include_beta`; drafts, RC/nightly/alpha/preview, plain prerelease-flagged
    and non-semver/untagged tags are skipped (`release_channel`). Feed releases go through the
    same `allowed_by_channel`; `resolve_tag` bypasses the filter for an explicitly requested tag.
- `version.rs` – `ReleaseVersion` parsing/comparison and `ReleaseChannel` classification
  (`Stable`, `Beta` for explicit `beta`/`betaN`/`beta-N` identifiers, `Other` otherwise).
- `progress.rs` – `Progress` enum (Message, Download), `ProgressFn`, and `CancelToken`
  (shared `Arc<AtomicBool>`, `check()`, cancellable `sleep()`); 2 tests.
- `download.rs` – `fetch()`, `fetch_with_retries()` / `fetch_with_retries_cancel()` (resumable
  HTTP Range, prefix re-hashing; cooperative cancel keeps `.part`), `fetch_bytes()`,
  `has_checksum()`, `part_path()`.
- `vt.rs` – `VtClient`, `VtResult`, `Verdict`, `Stats`, `VtCache`. `check()` wraps
  `check_with_cancel()`; URL-scan flow on Linux (file_report → submit_url → cancellable poll →
  url_report → hash comparison), hash lookup on Windows. Rate limiting (16s), 7-day cache.
- `install/mod.rs` – `#[cfg(target_os = "windows")] mod windows; else mod unix; pub use *`.
  - `unix.rs`: `extract_archive()`, `install_archive()` (transactional), `activate_version()`,
    `activate_existing()`, `write_desktop_file()`, `copy_icons()`, `install_highres_icon()`,
    `prune_old_versions()`, `uninstall()`. TryExec unquoted; SVGs size-gated <= 50 KB.
  - `windows.rs`: portable-zip extraction via PowerShell, `%LOCALAPPDATA%\ArtCraft` layout,
    stable per-app directory junction `bin\<id>` (file associations survive upgrades), Start
    Menu `.lnk`, rollback, uninstall.
- `ops.rs` – high-level ops shared by GUI and CLI: `check_all()`, `install()`,
  `install_with_cancel()`, `install_version()`, `install_version_with_cancel()`,
  `upgrade_all()`, `upgrade_all_with_cancel()` (`Error::Cancelled`,
  `UpgradeReport.cancelled`), `uninstall()`, `doctor()`, `vt_recheck()`, `open_app()` (Windows
  stable junction lookup), `pin()`, `unpin()`, `skip()`, `unskip()`, `rollback()`. Uses
  channel-aware cache helpers (`cached_release_for`, `cached_plan_for`,
  `store_plan_with_validators_for`) keyed by `cfg.include_beta_releases`.
- `state.rs` – `State` (installed map, cached releases with etag/last_modified/include_beta,
  checked_at, history, pins, skipped). `CachedRelease`; `cached_release_for()` also re-validates
  tags so stale nightly/RC/untagged plans are ignored. `scan_versions()` (Windows recognizes
  `.exe` dirs), `reconcile()`, `record_history()`, `rollback_target()`, `write_atomic()`.
- `lock.rs` – `OperationLock::acquire()`: non-blocking `flock` on Unix; no-op on Windows.
- `trust.rs` – `TrustState`, `verify_attestations()`, `classify_attestation()`,
  `verify_manifest_signature()`, `verify_artifact_signature()`, GPG keyring support.
- `theme.rs` – Omarchy palette load with built-in fallback.
- `net.rs` – ureq wrapper: `agent()`, `get()`, `get_retry()` (backoff + Retry-After),
  `post_form()`, `is_retryable_status()`.
- `error.rs` – `Error` enum (thiserror), includes `Cancelled`. All messages in English.
- `time.rs` – `now_unix()`, `parse_rfc3339()`.

### artcraft-hub (`crates/artcraft-hub`)

Native GUI. eframe 0.37 + egui 0.37.

- **Renderer** (configured in `main()` behind `cfg`):
  - Windows: `Renderer::Wgpu`, `WgpuConfiguration.wgpu_setup` backends restricted to
    `Backends::DX12`, `SurfaceConfig::LOW_LATENCY` (`AutoVsync` +
    `desired_maximum_frame_latency = 1`). DX12 uses a flip-model
    `DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT` swapchain; wgpu calls
    `SetMaximumFrameLatency(1)`. Windows Cargo deps: `eframe` with
    `default_fonts`, `clipboard`, `wgpu_no_default_features`; direct `wgpu` features
    `dx12`/`wgsl`; `windows-sys` for the startup error dialog; `winres` (Windows build-dep).
  - Linux: `Renderer::Glow` (OpenGL), `eframe` features `default_fonts`, `clipboard`, `glow`,
    `wayland`, `x11`.
  - `on_exit` signature is cfg'd: `fn on_exit(&mut self)` on wgpu/Windows,
    `fn on_exit(&mut self, _gl)` on glow/Linux; both call `save_geometry_on_exit()`.
- `main.rs` – `HubApp` (eframe::App). Views: Apps, Settings. Panels: top, bottom, left sidebar,
  central. CLI: `-h/--help`, `-V/--version`, `--screenshot <PATH>` (deterministic demo UI
  rendered to a 1680×1230 PNG via `ViewportCommand::Screenshot` and exit; forces default dark
  theme, demo statuses/VT cache, zoom 1.5, skips checks/geometry/network/writes; waits 700 ms
  for the window to settle; used by docs and CI).
  - Background work: `spawn_check`, `spawn_install`, `spawn_batch` (used by
    `spawn_upgrade`, `spawn_install_all`, `spawn_retry_failed`), `spawn_rollback`,
    `spawn_vt_recheck`. `Msg::{Status, Progress, Batch, Done{text, ok, failed, cancelled}}`.
  - **Cancel/retry:** `CancelToken` stored in `HubApp.cancel`; header Cancel button when
    `Busy::can_cancel()`; `retry_ids` powers per-app Retry + `Retry failed (N)`; batch sends
    `Msg::Batch` and `busy_text()` shows `Updating PhotoCraft (2/5) …`.
  - **Scheduled checks + notifications:** `next_check_at` (`check_interval(cfg)`), repaint timer
    in `ui()`; first status seeds `update_ids_seen`; newly discovered updates toast + log +
    `send_desktop_notification()` (`notify-send` on Linux; hidden PowerShell
    `System.Windows.Forms.NotifyIcon` balloon on Windows).
  - **Window geometry:** `window.rs` – `Geometry { main, main_maximized, log, selected_app,
    filter }`, `Rect`, load/save/sanitize (`window.json`). Geometry captured from `ViewportInfo`
    after an 800 ms startup guard, debounced 600 ms, saved in `on_exit`. Hyprland helper
    (`hyprland` module, cfg linux): honors workspace layout (tiling/floating/scrolling); never
    forces floating/moves/resizes a tiled window; restores saved rect/maximize via `hyprctl`
    (Lua dispatchers + legacy fallbacks) only when the window is already floating; polls
    `hyprctl clients -j` every 750 ms; `snapshot()` on exit.
  - **Log window:** `Id::unique("artcraft-log-window")`, geometry persisted; Copy/Clear/line
    count.
  - **Responsive layout:** Info + Security equal-height two-column row (`detail_row_height`
    from measured natural heights, stacked under 640 px) + full-width Release notes below.
    Settings uses `masonry_columns` / `masonry_assign` / `masonry_grid` (1–4 equal-width
    columns, shortest-column-first). `CARD_GAP = 14.0`; `card_columns` sets column gap,
    `card_gap` tops up vertical spacing; symmetric `Margin::same(14)` detail / `same(12)`
    settings. Detail and settings boxes use `glass_card_frame()` (16 px radius, translucent
    fill, hairline border, soft deep shadow).
  - **Versions & channels:** Info card lists every on-disk version with Use & pin
    (`spawn_rollback(id, Some(version))`); Stable/Beta/Pre-release badges in header, sidebar
    (` · beta`), update dialog, version list and info rows.
  - **Icons:** `icon()` caches textures by `(app id, physical px size)`; `icon_color_image()`
    resamples the embedded PNG on CPU (premultiplied-alpha f32 + Lanczos3) to
    `round(size * pixels_per_point)` (8–512 px). `egui-wgpu` 0.37 has no mipmaps, so this keeps
    edges smooth on DX12.
  - **Release notes:** `markdown_notes_ui()` + `markdown_job()` render headings, bullets,
    bold/italic, inline code, code fences, horizontal rules and styled links (dependency-free).
  - **Security card / diagnostics:** GitHub asset digest cross-check, SHA256SUMS digest,
    artifact name/size, cached VirusTotal result (verdict/engines/date), links/recheck, and
    `diagnostic_report()` → **Copy diagnostics** (no secrets: config presence booleans + paths +
    recent log).
  - **Startup errors:** `show_startup_error()` opens a native `MessageBoxW` on Windows when
    `run_native` fails (e.g. no Direct3D 12 adapter); prints to stderr elsewhere.
  - **Frosted Glass UI:** `Palette::from_theme` derives translucent glass tokens from the active
    Omarchy theme (panel/card/row/border/input/chip/tab/button/primary washes, glass shadows,
    contrast-safe `on_accent`). `paint_backdrop()` draws a full-window gradient mesh with accent
    and cool-blue radial glows behind the panels; central panel fill is transparent and panels
    use translucent fills. `glass_card_frame()` = 16 px radius + hairline border + `card_shadow()`;
    `input_frame()` styles text fields; `nav_tab` uses a neutral glass pill; `filter_chip` uses
    accent-tinted glass when active; selected sidebar rows use a translucent accent fill, accent
    border and a 3 px accent bar; `status_badge`/`mini_badge`, warning banner, Advanced settings
    card and toast use tinted glass; `apply_visuals` maps all widget states + floating scroll
    bars, and `window_bg()` styles dialogs with the same glass language. Light Omarchy themes
    stay readable via theme-derived blends instead of hard-coded whites.
  - **Theme:** live reload after saving settings; `RwLock` palette in `OnceLock` (`set_palette`,
    `apply_visuals`).
  - **Wording & disclaimer:** UI copy is English, sentence case, with proper singular/plural
    (`N app(s)` avoided in batch results and check errors). The sidebar footer always shows
    “Unofficial · not affiliated with ArtCraft” (hover tooltip + Settings subtitle: independent
    community project, not affiliated with or endorsed by ArtCraft or Storytold). Keep this
    disclaimer visible in the UI and at the top of README.md; the app is not an official
    ArtCraft/Storytold product.
  - **Keyboard:** F5/Ctrl+R refresh, Ctrl+F search, Ctrl+U updates, Ctrl+L log, Ctrl+, settings,
    1–4 filters, Esc closes dialogs. Ctrl shortcuts read modifiers from key events.
  - **Fonts:** bundled egui fonts lack `●`/`→`; use painter glyphs (`update_glyph`,
    `status_glyph`) and `gui_text()`; `–`, `·`, `…`, `⚠`, `≠` are available.
  - **Performance:** `net::github_agent()` is a `OnceLock` shared `ureq::Agent` (45 s) used by all
    GitHub metadata/checksum requests so parallel checks reuse connections/TLS; `ops::run_checks`
    uses `run_ordered` — an `AtomicUsize` shared work queue across up to `parallel_checks`
    workers returning results in input order. Hyprland monitor polls every 750 ms while focused
    (`Arc<AtomicBool>` updated each frame from `ctx.input(|i| i.focused)`) and every 2500 ms when
    unfocused; exit `snapshot()` still saves the final rectangle. `paint_backdrop` caches the
    gradient mesh (`Arc<Mesh>`) keyed by theme colours + rect; `palette()` uses a thread-local
    cache invalidated by `PALETTE_GENERATION` (`AtomicU32`); `central()` temporarily moves
    `self.statuses` out (restoring before returning) so the selected `AppStatus` is borrowed, not
    cloned every frame; `VtCache` reloads only after mutating operations (`Msg::Done`), not on
    every status check.
  - **Accessibility:** `nav_tab`, `filter_chip` and sidebar app rows are focusable
    (`Sense::click()`) and expose `WidgetInfo::selected(Role::Button, …)`; focused controls draw
    an accent focus ring. Enter/Space activation comes from egui's `Response::clicked()`.
  - **Tests:** 10 in the hub binary (date/size formatting, masonry column count/packing, icon
    resampling, Markdown helpers, window geometry sanitize/parse, dark/light glass palette
    contrast & translucency, demo screenshot data). Core has 52 including `run_ordered`
    ordering/load test.
- `build.rs` – on Windows compiles `assets/artcraft-hub.ico` via `winres`; no-op elsewhere.
- **Windows 11 mixed-DPI drag fix:** `[patch.crates-io] winit = { git =
  "https://github.com/storytold/winit.git", rev = "b357a3328792acc8e409d421c07c37ac0192fd08" }`
  (single backport commit on v0.30.13, applies Windows' suggested `WM_DPICHANGED` rect). Do not
  remove until eframe/winit has the fix; Linux is unaffected.
- `artcraftctl` (Linux-only CLI): clap derive. Commands: list, status, check, install
  (--version), upgrade, uninstall, doctor, config, pin, unpin, skip, unskip, rollback,
  completions. `status --json` schema v2 for the Omarchy plugin. `config --include-beta
  true|false`.

## Omarchy plugin (`plugins/derfleischmann.artcraft`)

QML bar widget: `manifest.json`, `BarWidget.qml`, `ArtcraftPanel.qml`, `README.md`.
- `BarWidget.qml`: BarIconButton paintbrush glyph, properties opened/updateCount/vtMissing;
  IPC refresh/open/close/show/hide/toggle; imports `qs.Commons` without alias → use `Color.*`.
- `ArtcraftPanel.qml`: KeyboardPanel; reads `artcraftctl status --json`; refresh(force),
  upgradeAll/upgradeOne, openApp, openHub; keyboard r/o/Enter; 30 min timer.
- Installed to `~/.config/omarchy/plugins/derfleischmann.artcraft/`; enabled in
  `~/.config/omarchy/shell.json`. QML is not hot-reloaded reliably: validate with `qmllint` and
  run `omarchy-restart-shell`; check `journalctl --user -n 100 | grep -i artcraft`.

## Data flow

1. **Status check:** `artcraftctl status --json` or hub `spawn_check` → `ops::check_all()` →
   channel-aware cache or `github::resolve_conditional()`; reconcile installed state.
2. **Install:** `ops::install_with_cancel()` → VT check (cancellable) → manifest/attestation
   checks → resumable download (SHA-256) → transactional `install::install_archive()` →
   desktop/Start Menu entry, icons, prune old versions.
3. **Upgrade/batch:** GUI `spawn_batch()` loops `ops::install_with_cancel()` per app with
   per-app progress, cancel between/during apps, retryable failures. CLI `upgrade_all` uses
   `upgrade_all_with_cancel()`.
4. **State:** `state.json` (installed map, channel-scoped cached releases, history, pins,
   skipped). Filesystem is source of truth; `reconcile()` syncs. Geometry in `window.json`.

## Security model

- Download only from `https://github.com/<repo>/releases/download/<tag>/<name>`.
- SHA-256 checked against `SHA256SUMS.txt`; checksum list cross-checked against GitHub asset
  digest; mismatch is a hard error.
- VirusTotal fail-closed; Linux URL scan, Windows hash lookup; 7-day cache.
- Optional GPG/attestation checks; missing signing key is a warning unless
  `require_gpg_signature` is set.
- No root/admin; Linux `~/.local`, Windows `%LOCALAPPDATA%\ArtCraft`.

## Key decisions

- **Native Rust/egui**, no Electron/webview; blocking ureq in background threads.
- **Platform renderers:** Windows wgpu/DX12 (low-latency swapchain, DX12-only, no glow); Linux
  glow/OpenGL. Do not enable `glow` on Windows or `wgpu` on Linux.
- **Icons:** embedded PNGs, CPU pre-scaled per physical size (premultiplied Lanczos3) because
  egui-wgpu has no mipmaps.
- **Stable/beta channels:** stable semver + not prerelease by default; opt-in explicit `-beta*`
  only; RC/nightly/alpha/untagged never; cache scoped + tag-validated.
- **Cancellation:** cooperative `CancelToken` through download/VT/install; cancelled downloads
  keep `.part` for resume.
- **Windows specifics:** portable zip/MSI, PowerShell extraction/shortcuts, stable per-app
  junctions, Start Menu shortcuts, `winres` icon, Windows-only `build.rs`.
- **Branching and release model:** `main` (protected) = last released stable source; `dev` =
  development (no CI on push); `release` = unprotected staging branch. Manual
  `workflow_dispatch` on `dev` (`.github/workflows/release.yml`) validates `main`/`release` are
  ancestors of `dev` and `v<version>` is unused, runs Windows + Linux tests, builds:
  `artcraft-hub-windows-v<tag>.zip` (`artcraft-hub.exe`) and
  `artcraft-hub-linux-v<tag>.tar.gz` (`artcraft-hub` + `artcraftctl`), captures the README
  screenshot under Xvfb via `--screenshot`, and in `stage` refreshes `assets/screenshot.png`
  (committing it on top of the tested dev commit when it changed), fast-forwards `release`, and
  creates a **draft** release titled `v<version> – <descriptive title>` with generated notes +
  both assets. Human step: merge `release` → `main` via protected PR, publish the draft (tag
  created), then fast-forward `dev`/`release` to `main` for the next cycle. `build.yml` is
  removed — no push-triggered CI. Requires `workflow_dispatch` inputs `confirm` (`publish`) and
  `title`; drafted release must not already exist.
- **Window geometry:** `state_dir/window.json`, 800 ms startup guard; Hyprland honors workspace
  layout; Windows/X11 native rectangle; PowerShell/notify-send notifications.
- **Tests:** 52 in artcraft-core + 10 in artcraft-hub = 62. Run `cargo test --workspace` on Linux
  or `cargo test -p artcraft-core -p artcraft-hub --locked` on Windows.

## Build & run

```bash
# Linux
cargo build --workspace --release
./scripts/install.sh              # build + install hub, ctl, plugin
./scripts/install.sh --debug
./scripts/install.sh --no-plugin

# Windows (from source)
cargo build -p artcraft-hub --release --locked

# Tests / lint
cargo test --workspace
cargo clippy --workspace --all-targets
```

Uninstall (Linux): `./scripts/uninstall.sh [--apps] [--purge]`.

## Common pitfalls

- `gh` must be authenticated for pushing (`gh auth login`).
- Omarchy plugin requires `omarchy-shell` in PATH; QML not hot-reloaded.
- FigCraft (and others) show "no release" only on GitHub rate limit.
- egui fonts incomplete: draw `●`/`→` with painter or ASCII (`gui_text`).
- The icon cache (`~/.cache/artcraft-hub/icons/`) is embedded-data populated; no network needed.
- `update-desktop-database` / `gtk-update-icon-cache` for Linux menu integration.
- Wayland: eframe/glow; set `LIBGL_ALWAYS_SOFTWARE=1` if GL drivers missing.
- Window geometry: delete `window.json` (state dir, next to `state.json`) to reset placement and
  last selection.
- Do not drop the `[patch.crates-io] winit` pin unless the resolved winit includes the
  `WM_DPICHANGED` suggested-rect fix; winit 0.30.13 from crates.io does not.
- Nightly/untagged/RC releases from Storytold repositories are deliberately filtered out; check
  `ReleaseVersion::channel()` and the GitHub `prerelease` flag before changing selection code.
- Windows rendering requires Direct3D 12; `LIBGL_ALWAYS_SOFTWARE` is irrelevant on Windows.
- `artcraftctl` is Linux-only; do not add it to the Windows build/release targets.
- The release workflow builds **both** artifacts: `artcraft-hub-windows-v<tag>.zip` and
  `artcraft-hub-linux-v<tag>.tar.gz` (`artcraft-hub` + `artcraftctl`); keep both in `release.yml`.

## Recent changes (summary)

Version history: v0.1.0 initial · v0.1.10 stable/beta channels + release workflow ·
v0.2.0 Windows wgpu/DX12 renderer + monorepo merge · v0.3.0 frosted glass UI +
wording/disclaimer + performance/accessibility pass. Workspace version is **0.3.0**
(latest published tag: `v0.3.0`).

- **Post-v0.3.0 dev:** `--screenshot <PATH>` deterministic demo mode; release workflow captures
  the screenshot under Xvfb and commits the refreshed `assets/screenshot.png` to `release`
  before the draft release; README screenshot updated to the frosted-glass UI.
- **v0.3.0:** Frosted Glass UI (gradient backdrop, translucent glass tokens from
  Omarchy theme, 16 px cards, shadows, accent chips/rows, floating scrollbars), wording pass +
  independence disclaimer (sidebar footer/tooltip, Settings subtitle; README top),
  performance optimizations (shared GitHub HTTP agent, work-stealing `run_ordered`, adaptive
  Hyprland polling, cached backdrop/palette mesh, no per-frame `AppStatus` clone, VtCache reload
  only on mutations), custom-widget accessibility/focus rings, glass palette contrast tests.
- Initial workspace: artcraft-core, artcraft-hub (GUI), artcraftctl (CLI); Linux/Windows merged
  into this single repository (Windows repo deleted).
- **v0.2.0:** Windows renderer → wgpu on Direct3D 12 with low-latency swapchain
  (`SurfaceConfig::LOW_LATENCY`, DX12-only); Linux stays glow/OpenGL. Icon textures CPU-resized
  per physical size with premultiplied Lanczos3. Cooperative cancellation (`CancelToken`,
  downloads/VT polling), header Cancel, Retry/Retry failed + per-app batch progress,
  scheduled checks + notify-send/PowerShell notifications, on-disk version list with Use & pin
  and Stable/Beta badges, Markdown release notes, richer security/VirusTotal details + Copy
  diagnostics, DX12 startup error dialog, Windows warning cleanup, unified repo layout/workflows.
- **v0.1.10:** stable-only selection (RC/nightly/alpha/untagged ignored), opt-in explicit `-beta`
  Beta channel, channel-scoped cache, Windows 11 mixed-DPI drag fix (patched winit), automated
  release workflow.
- **v0.1.9:** window geometry (`window.rs`/`window.json`), Hyprland workspace-layout honoring,
  equal-height Info/Security boxes + full-width notes, masonry settings grid, symmetric 12 px
  gaps, log Copy/Clear, live theme reload, shortcuts.
- Earlier: additions (TextureCraft 0.1.3, MaterialCraft 0.1.4, AniCraft 0.1.7),
  GPG missing-key warning, compact scrollable settings, Windows file-association junctions,
  secure download pipeline (SHA-256 + VirusTotal + optional GPG/attestations), cross-process lock.
