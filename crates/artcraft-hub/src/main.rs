#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
//! ArtCraft Hub – a native installer/updater for the Craft Apps.
//!
//! No web view, no Electron: egui/eframe render the whole UI. Every install is
//! verified against the release's `SHA256SUMS.txt` and VirusTotal before a
//! single byte is extracted.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Layout, Margin, RichText, Sense,
    Stroke, Vec2,
};

use artcraft_core::catalog::{self};
use artcraft_core::github::ReleasePlan;
use artcraft_core::config::Config;
use artcraft_core::ops::{self, AppStatus};
use artcraft_core::paths::Paths;
use artcraft_core::progress::{CancelToken, Progress};
use artcraft_core::vt::{self, VtCache};

use artcraft_core::theme::Theme;
use artcraft_core::version::{ReleaseChannel, ReleaseVersion};
use std::sync::OnceLock;

mod window;

#[derive(Clone, Copy)]
struct Palette {
    dark: bool,
    bg: Color32,
    raw_card: Color32,
    /// Translucent frosted-glass surfaces derived from the Omarchy theme.
    panel: Color32,
    card: Color32,
    card_hover: Color32,
    border: Color32,
    text: Color32,
    muted: Color32,
    accent: Color32,
    ok: Color32,
    warn: Color32,
    bad: Color32,
    on_accent: Color32,
    window: Color32,
    row: Color32,
    row_selected: Color32,
    line: Color32,
    input: Color32,
    chip: Color32,
    chip_hover: Color32,
    chip_active: Color32,
    tab_active: Color32,
    btn: Color32,
    btn_hover: Color32,
    btn_border: Color32,
    primary: Color32,
    primary_border: Color32,
    glass_shadow: Color32,
}

fn mix_color(a: Color32, b: Color32, amount: f32) -> Color32 {
    let amount = amount.clamp(0.0, 1.0);
    let blend = |x: u8, y: u8| {
        (x as f32 + (y as f32 - x as f32) * amount).round().clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(blend(a.r(), b.r()), blend(a.g(), b.g()), blend(a.b(), b.b()))
}

fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

fn relative_luminance(c: [u8; 3]) -> f32 {
    let channel = |v: u8| {
        let x = v as f32 / 255.0;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(c[0]) + 0.7152 * channel(c[1]) + 0.0722 * channel(c[2])
}

impl Palette {
    fn from_theme(theme: &Theme) -> Self {
        let to = |c: [u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
        let bg = to(theme.background);
        let raw_panel = to(theme.panel);
        let raw_card = to(theme.card);
        let text = to(theme.text);
        let muted = to(theme.muted);
        let accent = to(theme.accent);
        let ok = to(theme.ok);
        let warn = to(theme.warn);
        let bad = to(theme.bad);
        let dark = theme.dark;
        // Low-alpha washes over the theme surfaces give the frosted-glass look
        // in egui (which has no backdrop blur): the gradient backdrop and the
        // blurred-glow colour show through every layer.
        let wash = |base: Color32, other: Color32, t: f32, a: u8| {
            with_alpha(mix_color(base, other, t), a)
        };
        // Pick whichever candidate text colour has the higher contrast
        // against the accent, instead of a fixed brightness threshold.
        let accent_luminance = relative_luminance(theme.accent);
        let contrast = |a: f32, b: f32| (a.max(b) + 0.05) / (a.min(b) + 0.05);
        let dark_contrast = contrast(accent_luminance, relative_luminance([8, 17, 15]));
        let light_contrast = contrast(accent_luminance, relative_luminance([250, 250, 252]));
        let on_accent = if dark_contrast >= light_contrast {
            Color32::from_rgb(8, 17, 15)
        } else {
            Color32::from_rgb(250, 250, 252)
        };
        let glass_panel = wash(raw_panel, text, 0.025, 162);
        let glass_window = wash(raw_panel, text, 0.035, 238);
        let glass_card = wash(raw_card, text, 0.055, 196);
        let glass_card_hover = wash(raw_card, text, 0.10, 210);
        let glass_row = wash(raw_panel, text, 0.045, 150);
        let glass_row_selected = wash(raw_card, accent, 0.16, 205);
        let glass_border = wash(raw_card, text, 0.12, 160);
        let glass_line = wash(raw_panel, text, 0.10, 150);
        let glass_input = wash(raw_card, text, 0.05, 135);
        let glass_chip = wash(raw_card, text, 0.05, 140);
        let glass_chip_hover = wash(raw_card, text, 0.09, 165);
        let glass_chip_active = wash(raw_card, accent, 0.22, 205);
        let glass_tab_active = wash(raw_card, text, 0.10, 155);
        let glass_btn = wash(raw_card, text, 0.07, 150);
        let glass_btn_hover = wash(raw_card, text, 0.12, 178);
        let glass_btn_border = wash(raw_card, text, 0.15, 175);
        let glass_primary = with_alpha(accent, 225);
        let glass_primary_border = wash(accent, text, 0.22, 215);
        let glass_shadow = if dark {
            Color32::from_black_alpha(78)
        } else {
            Color32::from_black_alpha(34)
        };
        Self {
            dark,
            bg,
            raw_card,
            panel: glass_panel,
            card: glass_card,
            card_hover: glass_card_hover,
            border: glass_border,
            text,
            muted,
            accent,
            ok,
            warn,
            bad,
            on_accent,
            window: glass_window,
            row: glass_row,
            row_selected: glass_row_selected,
            line: glass_line,
            input: glass_input,
            chip: glass_chip,
            chip_hover: glass_chip_hover,
            chip_active: glass_chip_active,
            tab_active: glass_tab_active,
            btn: glass_btn,
            btn_hover: glass_btn_hover,
            btn_border: glass_btn_border,
            primary: glass_primary,
            primary_border: glass_primary_border,
            glass_shadow,
        }
    }
}

static PALETTE: OnceLock<RwLock<Palette>> = OnceLock::new();
static PALETTE_GENERATION: AtomicU32 = AtomicU32::new(1);

thread_local! {
    static PALETTE_CACHE: Cell<Option<(u32, Palette)>> = const { Cell::new(None) };
}

fn palette_lock() -> &'static RwLock<Palette> {
    PALETTE.get_or_init(|| RwLock::new(Palette::from_theme(&Theme::default())))
}

/// Returns the current palette. The per-thread cache avoids taking the lock
/// on every colour accessor call; `set_palette` bumps the generation so all
/// threads pick up live theme changes on their next read.
fn palette() -> Palette {
    let generation = PALETTE_GENERATION.load(Ordering::Acquire);
    PALETTE_CACHE.with(|cache| {
        if let Some((cached_generation, cached)) = cache.get() {
            if cached_generation == generation {
                return cached;
            }
        }
        let fresh = *palette_lock().read().unwrap_or_else(|e| e.into_inner());
        cache.set(Some((generation, fresh)));
        fresh
    })
}

fn set_palette(theme: &Theme) {
    *palette_lock().write().unwrap_or_else(|e| e.into_inner()) = Palette::from_theme(theme);
    PALETTE_GENERATION.fetch_add(1, Ordering::Release);
}

fn bg() -> Color32 { palette().bg }
fn panel() -> Color32 { palette().panel }
fn card() -> Color32 { palette().card }
fn card_hover() -> Color32 { palette().card_hover }
fn border() -> Color32 { palette().border }
fn text() -> Color32 { palette().text }
fn muted() -> Color32 { palette().muted }
fn accent() -> Color32 { palette().accent }
fn ok() -> Color32 { palette().ok }
fn warn() -> Color32 { palette().warn }
fn bad() -> Color32 { palette().bad }
fn on_accent() -> Color32 { palette().on_accent }
fn window_bg() -> Color32 { palette().window }
fn line() -> Color32 { palette().line }
fn input_bg() -> Color32 { palette().input }
fn primary_fill() -> Color32 { palette().primary }
fn primary_stroke() -> Stroke { Stroke::new(1.0, palette().primary_border) }

fn row_bg(selected: bool) -> Color32 {
    if selected { palette().row_selected } else { palette().row }
}

fn row_stroke(selected: bool) -> Stroke {
    if selected {
        Stroke::new(1.0, with_alpha(accent(), 140))
    } else {
        Stroke::new(1.0, border())
    }
}

fn card_shadow() -> egui::Shadow {
    egui::Shadow {
        offset: [0, 12],
        blur: 34,
        spread: 0,
        color: palette().glass_shadow,
    }
}

fn soft_shadow() -> egui::Shadow {
    egui::Shadow {
        offset: [0, 4],
        blur: 16,
        spread: 0,
        color: palette().glass_shadow,
    }
}

/// Shared frosted-glass card frame: translucent fill, 16 px radius, hairline
/// border and a soft deep shadow.
fn glass_card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(card())
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::same(14))
        .stroke(Stroke::new(1.0, border()))
        .shadow(card_shadow())
}

fn input_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(input_bg())
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(10, 6))
        .stroke(Stroke::new(1.0, border()))
}

fn tinted_glass(color: Color32, amount: f32, alpha: u8) -> Color32 {
    with_alpha(mix_color(palette().raw_card, color, amount), alpha)
}

/// Paints the frosted-glass backdrop: a deep diagonal base with two soft
/// radial glows (accent top-right, cool blue bottom-left) that show through
/// every translucent panel and card while still following the Omarchy theme.
fn paint_backdrop(painter: &egui::Painter, rect: egui::Rect) {
    let p = palette();
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    // Cache the mesh across frames; it only changes when the theme or the
    // window rectangle changes.
    let mut key: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in [
        p.dark as u8,
        p.bg.r(), p.bg.g(), p.bg.b(),
        p.raw_card.r(), p.raw_card.g(), p.raw_card.b(),
        p.accent.r(), p.accent.g(), p.accent.b(),
    ] {
        key ^= byte as u64;
        key = key.wrapping_mul(0x100_0000_01b3);
    }
    static BACKDROP_CACHE: std::sync::Mutex<
        Option<(u64, egui::Rect, Arc<egui::Mesh>)>,
    > = std::sync::Mutex::new(None);
    let mut cache = BACKDROP_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((cached_key, cached_rect, mesh)) = cache.as_ref() {
        if *cached_key == key && *cached_rect == rect {
            painter.add(egui::Shape::mesh(Arc::clone(mesh)));
            return;
        }
    }
    let base_top = if p.dark {
        mix_color(p.bg, p.raw_card, 0.30)
    } else {
        mix_color(p.bg, p.raw_card, 0.55)
    };
    let base_bottom = if p.dark {
        mix_color(p.bg, Color32::from_rgb(5, 8, 13), 0.35)
    } else {
        mix_color(p.bg, p.raw_card, 0.20)
    };
    let second_glow = if p.dark {
        Color32::from_rgb(72, 120, 255)
    } else {
        mix_color(p.accent, Color32::from_rgb(120, 160, 255), 0.55)
    };
    let accent_strength = if p.dark { 0.24 } else { 0.15 };
    let second_strength = if p.dark { 0.20 } else { 0.09 };

    let cols = 32usize;
    let rows = 20usize;
    let mut mesh = egui::Mesh::default();
    for iy in 0..=rows {
        let ty = iy as f32 / rows as f32;
        for ix in 0..=cols {
            let tx = ix as f32 / cols as f32;
            let x = rect.left() + tx * rect.width();
            let y = rect.top() + ty * rect.height();
            let mut color = mix_color(base_top, base_bottom, ty);

            let dx = (tx - 0.82) / 0.62;
            let dy = (ty + 0.08) / 0.52;
            let falloff = (1.0 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
            color = mix_color(color, p.accent, falloff.powf(1.8) * accent_strength);

            let dx = (tx - 0.08) / 0.58;
            let dy = (ty - 1.08) / 0.50;
            let falloff = (1.0 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
            color = mix_color(color, second_glow, falloff.powf(1.8) * second_strength);

            mesh.colored_vertex(egui::Pos2::new(x, y), color);
        }
    }
    for iy in 0..rows {
        for ix in 0..cols {
            let i = (iy * (cols + 1) + ix) as u32;
            let below = i + (cols as u32 + 1);
            mesh.add_triangle(i, i + 1, below);
            mesh.add_triangle(i + 1, below + 1, below);
        }
    }
    let mesh = Arc::new(mesh);
    painter.add(egui::Shape::mesh(Arc::clone(&mesh)));
    *cache = Some((key, rect, mesh));
}

/// Applies the current palette to egui's visuals and text styles. Called on
/// startup and again when the settings are saved so theme changes apply live.
fn apply_visuals(ctx: &egui::Context) {
    let p = palette();
    let mut visuals = if p.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.panel_fill = bg();
    visuals.window_fill = window_bg();
    visuals.window_stroke = Stroke::new(1.0, border());
    visuals.window_corner_radius = CornerRadius::same(16);
    visuals.window_shadow = card_shadow();
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.popup_shadow = soft_shadow();
    visuals.extreme_bg_color = input_bg();
    visuals.faint_bg_color = card();
    visuals.code_bg_color = input_bg();
    visuals.override_text_color = Some(text());
    visuals.hyperlink_color = accent();
    visuals.selection.bg_fill = with_alpha(accent(), 72);
    visuals.selection.stroke = Stroke::new(1.0, accent());
    visuals.widgets.noninteractive.bg_fill = card();
    visuals.widgets.noninteractive.weak_bg_fill = card();
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, line());
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, text());
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(12);
    visuals.widgets.inactive.bg_fill = p.btn;
    visuals.widgets.inactive.weak_bg_fill = p.btn;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.btn_border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(10);
    visuals.widgets.hovered.bg_fill = p.btn_hover;
    visuals.widgets.hovered.weak_bg_fill = p.btn_hover;
    visuals.widgets.hovered.bg_stroke =
        Stroke::new(1.0, with_alpha(mix_color(p.btn_border, p.accent, 0.35), 195));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(10);
    visuals.widgets.active.bg_fill = p.chip_active;
    visuals.widgets.active.weak_bg_fill = p.chip_active;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, with_alpha(p.accent, 160));
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.active.corner_radius = CornerRadius::same(10);
    visuals.widgets.open.bg_fill = p.card_hover;
    visuals.widgets.open.weak_bg_fill = p.card_hover;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, p.btn_border);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.open.corner_radius = CornerRadius::same(10);
    ctx.set_visuals(visuals);

    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        style.spacing.button_padding = Vec2::new(12.0, 7.0);
        style.spacing.scroll = egui::style::ScrollStyle::floating();
        style.spacing.scroll.bar_width = 8.0;
        style.spacing.scroll.floating_width = 6.0;
        style.text_styles.insert(
            egui::TextStyle::Heading,
            FontId::new(22.0, egui::FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Body,
            FontId::new(14.0, egui::FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Button,
            FontId::new(14.0, egui::FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Small,
            FontId::new(11.5, egui::FontFamily::Proportional),
        );
    });
}

fn main() -> eframe::Result<()> {
    let mut args = std::env::args().skip(1);
    let mut screenshot_path: Option<PathBuf> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-V" | "--version" => {
                println!("artcraft-hub {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "-h" | "--help" => {
                println!(
                    "ArtCraft Hub {}\n\nUsage: artcraft-hub [--screenshot <PATH>]\n\nInstalls and updates the ArtCraft Craft Apps from a native UI.\n\n  -h, --help              This help\n  -V, --version           Print version\n      --screenshot <PATH> Write a deterministic demo UI screenshot to PATH and exit (docs/CI)",
                    env!("CARGO_PKG_VERSION")
                );
                return Ok(());
            }
            "--screenshot" => {
                let Some(path) = args.next() else {
                    eprintln!("--screenshot requires a destination path");
                    std::process::exit(2);
                };
                screenshot_path = Some(PathBuf::from(path));
            }
            _ => {
                std::process::exit(2);
            }
        }
    }

    let screenshot_mode = screenshot_path.is_some();
    let paths = Paths::from_env();
    let geometry = if screenshot_mode {
        window::Geometry::default()
    } else {
        window::Geometry::load(&paths)
    };
    let main_rect = geometry.main_rect();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("ArtCraft Hub")
        .with_inner_size(if screenshot_mode {
            [1680.0, 1230.0]
        } else {
            main_rect.size()
        })
        .with_min_inner_size([window::MIN_WIDTH, window::MIN_HEIGHT])
        .with_app_id("artcraft-hub");
    if geometry.main.is_some() && !screenshot_mode {
        viewport = viewport.with_position(main_rect.position());
    }
    // Hyprland restores the maximized state itself after floating the window.
    if !screenshot_mode && geometry.main_maximized && !window::hyprland_active() {
        viewport = viewport.with_maximized(true);
    }

    let mut options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    #[cfg(target_os = "windows")]
    {
        // Windows: wgpu on Direct3D 12 with a low-latency swapchain. The DX12
        // swapchain is a flip-model waitable-object swapchain; `LOW_LATENCY`
        // asks for AutoVsync plus desired_maximum_frame_latency = 1, so wgpu
        // calls SetMaximumFrameLatency(1) on it.
        options.renderer = eframe::Renderer::Wgpu;
        let mut wgpu = eframe::WgpuConfiguration::default();
        wgpu.surface = eframe::SurfaceConfig::LOW_LATENCY;
        if let eframe::egui_wgpu::WgpuSetup::CreateNew(ref mut setup) = wgpu.wgpu_setup {
            setup.instance_descriptor.backends = eframe::wgpu::Backends::DX12;
        }
        options.wgpu_options = wgpu;
    }
    #[cfg(not(target_os = "windows"))]
    {
        // Linux keeps the glow/OpenGL backend.
        options.renderer = eframe::Renderer::Glow;
    }
    let result = eframe::run_native(
        "artcraft-hub",
        options,
        Box::new(move |cc| Ok(Box::new(HubApp::new(cc, paths, geometry, screenshot_path)))),
    );
    if let Err(error) = &result {
        #[allow(unused_mut)]
        let mut message = format!("ArtCraft Hub could not start.\n\n{error}");
        #[cfg(target_os = "windows")]
        message.push_str(
            "\n\nThe Windows build renders with wgpu on Direct3D 12.\nMake sure a Direct3D 12 capable GPU and an up-to-date graphics driver are available.",
        );
        show_startup_error(&message);
    }
    result
}

/// Surfaces a startup failure even though the Windows build has no console.
fn show_startup_error(message: &str) {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let title: Vec<u16> = "ArtCraft Hub"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let body: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                body.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        eprintln!("{message}");
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Apps,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Filter {
    #[default]
    All,
    Updates,
    Installed,
    NotInstalled,
}

impl Filter {
    fn label(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Updates => "Updates",
            Filter::Installed => "Installed",
            Filter::NotInstalled => "Not installed",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Filter::All => "all",
            Filter::Updates => "updates",
            Filter::Installed => "installed",
            Filter::NotInstalled => "not_installed",
        }
    }

    fn from_key(key: Option<&str>) -> Self {
        match key {
            Some("updates") => Filter::Updates,
            Some("installed") => Filter::Installed,
            Some("not_installed") => Filter::NotInstalled,
            _ => Filter::All,
        }
    }

    fn count(self, statuses: &[AppStatus]) -> usize {
        statuses.iter().filter(|s| matches_filter(s, self)).count()
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Busy {
    Check,
    Install(String),
    InstallAll,
    Upgrade,
    RetryFailed,
}

impl Busy {
    fn label(&self) -> String {
        match self {
            Busy::Check => "Checking releases …".into(),
            Busy::Install(name) => format!("Installing {name} …"),
            Busy::InstallAll => "Installing apps …".into(),
            Busy::Upgrade => "Updating apps …".into(),
            Busy::RetryFailed => "Retrying failed apps …".into(),
        }
    }

    fn can_cancel(&self) -> bool {
        matches!(
            self,
            Busy::Install(_) | Busy::InstallAll | Busy::Upgrade | Busy::RetryFailed
        )
    }
}

struct BatchInfo {
    verb: String,
    index: usize,
    total: usize,
    name: String,
}

enum Msg {
    Status(Vec<AppStatus>),
    Progress(Progress),
    Batch {
        verb: String,
        index: usize,
        total: usize,
        name: String,
    },
    Done {
        text: String,
        ok: bool,
        failed: Vec<String>,
        cancelled: bool,
    },
}

struct SettingsDraft {
    vt_key: String,
    github_token: String,
    allow_unknown: bool,
    install_1024: bool,
    require_sums: bool,
    check_interval: u64,
    keep_versions: u64,
    parallel_checks: u64,
    network_retries: u64,
    follow_omarchy_theme: bool,
    include_beta_releases: bool,
    require_attestations: bool,
    require_signed_manifest: bool,
    require_gpg_signature: bool,
    gpg_keyring: String,
    gpg_trusted_fingerprints: String,
}

impl SettingsDraft {
    fn from_config(cfg: &Config) -> Self {
        Self {
            vt_key: cfg.virustotal_api_key.clone(),
            github_token: cfg.github_token.clone(),
            allow_unknown: cfg.vt.allow_unknown,
            install_1024: cfg.install_1024_icons,
            require_sums: cfg.require_sha256sums,
            check_interval: cfg.check_interval_minutes,
            keep_versions: cfg.keep_versions,
            parallel_checks: cfg.parallel_checks,
            network_retries: cfg.network_retries,
            follow_omarchy_theme: cfg.follow_omarchy_theme,
            include_beta_releases: cfg.include_beta_releases,
            require_attestations: cfg.require_attestations,
            require_signed_manifest: cfg.require_signed_manifest,
            require_gpg_signature: cfg.require_gpg_signature,
            gpg_keyring: cfg.gpg_keyring.clone(),
            gpg_trusted_fingerprints: cfg.gpg_trusted_fingerprints.join(", "),
        }
    }

    fn apply(&self, cfg: &mut Config) {
        cfg.virustotal_api_key = self.vt_key.trim().to_string();
        cfg.github_token = self.github_token.trim().to_string();
        cfg.vt.allow_unknown = self.allow_unknown;
        cfg.install_1024_icons = self.install_1024;
        cfg.require_sha256sums = self.require_sums;
        cfg.check_interval_minutes = self.check_interval.clamp(5, 24 * 60);
        cfg.keep_versions = self.keep_versions;
        cfg.parallel_checks = self.parallel_checks;
        cfg.network_retries = self.network_retries;
        cfg.follow_omarchy_theme = self.follow_omarchy_theme;
        cfg.include_beta_releases = self.include_beta_releases;
        cfg.require_attestations = self.require_attestations;
        cfg.require_signed_manifest = self.require_signed_manifest;
        cfg.require_gpg_signature = self.require_gpg_signature;
        cfg.gpg_keyring = self.gpg_keyring.trim().to_string();
        cfg.gpg_trusted_fingerprints = self
            .gpg_trusted_fingerprints
            .split([',', '\n', ';'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
    }
}

struct HubApp {
    paths: Paths,
    cfg: Config,
    statuses: Vec<AppStatus>,
    selected: Option<String>,
    view: View,
    busy: Option<Busy>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    icons_started: bool,
    log: Vec<String>,
    download: Option<(u64, Option<u64>)>,
    search: String,
    show_updates: bool,
    auto_opened_updates: bool,
    update_selection: HashMap<String, bool>,
    settings: SettingsDraft,
    toast: Option<(String, bool, Instant)>,
    confirm_uninstall: Option<String>,
    show_log: bool,
    vt_cache: VtCache,
    filter: Filter,
    focus_search: bool,
    geometry: window::Geometry,
    saved_geometry: window::Geometry,
    last_geometry_save: Option<Instant>,
    hypr_rx: Option<Receiver<window::WindowState>>,
    hypr_active: bool,
    window_focused: Arc<AtomicBool>,
    scroll_to_top: bool,
    last_title: String,
    detail_row_height: f32,
    opened_at: Instant,
    cancel: Option<CancelToken>,
    batch: Option<BatchInfo>,
    retry_ids: Vec<String>,
    next_check_at: Instant,
    update_ids_seen: HashSet<String>,
    statuses_seen: bool,
    screenshot_path: Option<PathBuf>,
    screenshot_requested: bool,
}

impl HubApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        paths: Paths,
        geometry: window::Geometry,
        screenshot_path: Option<PathBuf>,
    ) -> Self {
        let screenshot = screenshot_path.is_some();
        if !screenshot {
            let _ = paths.ensure();
        }
        let cfg = if screenshot {
            Config {
                virustotal_api_key: "screenshot-demo".to_string(),
                follow_omarchy_theme: false,
                ..Config::default()
            }
        } else {
            Config::load(&paths).unwrap_or_default()
        };
        let theme = if screenshot {
            // Deterministic default dark frosted-glass look for docs and CI.
            Theme::default()
        } else if cfg.follow_omarchy_theme {
            Theme::load(&paths)
        } else {
            Theme::default()
        };
        set_palette(&theme);
        apply_visuals(&cc.egui_ctx);
        if screenshot {
            cc.egui_ctx.set_zoom_factor(1.5);
        }
        let (tx, rx) = channel();
        let window_focused = Arc::new(AtomicBool::new(true));
        let hypr_rx = if screenshot {
            None
        } else {
            window::spawn_monitor(
                &geometry,
                &cc.egui_ctx,
                Arc::clone(&window_focused),
            )
        };
        let filter = if screenshot {
            Filter::All
        } else {
            Filter::from_key(geometry.filter.as_deref())
        };
        let next_check_at = Instant::now() + check_interval(&cfg);
        let statuses = if screenshot {
            demo_statuses()
        } else {
            Vec::new()
        };
        let vt_cache = if screenshot {
            demo_vt_cache()
        } else {
            VtCache::load(&paths)
        };
        let selected = if screenshot {
            Some("photocraft".to_string())
        } else {
            geometry.selected_app.clone()
        };

        Self {
            settings: SettingsDraft::from_config(&cfg),
            vt_cache,
            paths,
            cfg,
            statuses,
            selected,
            view: View::Apps,
            busy: None,
            tx,
            rx,
            icons_started: screenshot,
            log: Vec::new(),
            download: None,
            search: String::new(),
            show_updates: false,
            auto_opened_updates: false,
            update_selection: HashMap::new(),
            toast: None,
            confirm_uninstall: None,
            show_log: false,
            filter,
            focus_search: false,
            saved_geometry: geometry.clone(),
            geometry,
            last_geometry_save: None,
            hypr_active: hypr_rx.is_some(),
            hypr_rx,
            window_focused,
            scroll_to_top: false,
            last_title: String::new(),
            detail_row_height: 0.0,
            opened_at: Instant::now(),
            cancel: None,
            batch: None,
            retry_ids: Vec::new(),
            next_check_at,
            update_ids_seen: HashSet::new(),
            statuses_seen: false,
            screenshot_path,
            screenshot_requested: false,
        }
    }

    // -----------------------------------------------------------------------
    // Remembered window geometry
    // -----------------------------------------------------------------------

    fn apply_window_state(&mut self, state: window::WindowState) {
        if let Some(rect) = state.rect {
            if rect.width >= window::MIN_WIDTH && rect.height >= window::MIN_HEIGHT {
                self.geometry.main = Some(rect);
            }
        }
        self.geometry.main_maximized = state.maximized;
    }

    /// Reads the native window rectangle (Windows / X11) or falls back to the
    /// content size on Wayland compositors without a position helper.
    fn capture_geometry(&mut self, ctx: &egui::Context) {
        let (outer, inner, maximized, minimized, fullscreen, viewport) = ctx.input(|i| {
            let vp = i.viewport();
            (
                vp.outer_rect,
                vp.inner_rect,
                vp.maximized,
                vp.minimized,
                vp.fullscreen,
                i.viewport_rect(),
            )
        });
        let size = inner.map(|r| r.size()).unwrap_or_else(|| viewport.size());
        let maximized = maximized == Some(true);
        let minimized = minimized == Some(true);
        let fullscreen = fullscreen == Some(true);

        if let Some(outer) = outer {
            if !maximized && !minimized && !fullscreen && size.x > 0.0 && size.y > 0.0 {
                let rect = window::Rect::new(outer.min.x, outer.min.y, size.x, size.y);
                if Some(rect) != self.geometry.main {
                    self.geometry.main = Some(rect);
                }
            }
            self.geometry.main_maximized = maximized;
        } else if size.x >= window::MIN_WIDTH && size.y >= window::MIN_HEIGHT {
            // Wayland without Hyprland: only the size is known to the client.
            let (x, y) = self
                .geometry
                .main
                .map(|r| (r.x, r.y))
                .unwrap_or((0.0, 0.0));
            let rect = window::Rect::new(x, y, size.x, size.y);
            if Some(rect) != self.geometry.main {
                self.geometry.main = Some(rect);
            }
        }
    }

    fn persist_geometry(&mut self, ctx: &egui::Context) {
        if self.geometry == self.saved_geometry {
            return;
        }
        let due = self
            .last_geometry_save
            .is_none_or(|at| at.elapsed() >= Duration::from_millis(600));
        if due {
            self.geometry.save(&self.paths);
            self.saved_geometry = self.geometry.clone();
            self.last_geometry_save = Some(Instant::now());
        } else {
            // Make sure the final position of a drag is written once the user
            // stops moving the window.
            ctx.request_repaint_after(Duration::from_millis(450));
        }
    }

    fn busy_text(&self) -> String {
        if let Some(batch) = &self.batch {
            format!(
                "{} {} ({}/{}) …",
                batch.verb, batch.name, batch.index, batch.total
            )
        } else if let Some(busy) = &self.busy {
            busy.label()
        } else {
            String::new()
        }
    }

    // -----------------------------------------------------------------------
    // Background work
    // -----------------------------------------------------------------------

    fn spawn_check(&mut self, ctx: &egui::Context, force: bool) {
        if self.busy.is_some() {
            self.toast("Please wait, another task is already running.", false);
            return;
        }
        self.busy = Some(Busy::Check);
        self.download = None;
        self.cancel = None;
        self.batch = None;
        self.next_check_at = Instant::now() + check_interval(&self.cfg);
        let tx = self.tx.clone();
        let paths = self.paths.clone();
        let cfg = self.cfg.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let report = |event: Progress| {
                let _ = tx.send(Msg::Progress(event));
                ctx.request_repaint();
            };
            let statuses = ops::check_all(&paths, &cfg, force, &report);
            let _ = tx.send(Msg::Status(statuses));
            ctx.request_repaint();
        });
    }

    fn spawn_install(&mut self, ctx: &egui::Context, id: String) {
        if self.busy.is_some() {
            return;
        }
        let name = catalog::by_id(&id)
            .map(|a| a.name.to_string())
            .unwrap_or_else(|| id.clone());
        self.busy = Some(Busy::Install(name.clone()));
        self.download = None;
        self.log.clear();
        self.batch = None;
        self.retry_ids.clear();
        let cancel = CancelToken::new();
        self.cancel = Some(cancel.clone());

        let tx = self.tx.clone();
        let paths = self.paths.clone();
        let cfg = self.cfg.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let report = |event: Progress| {
                let _ = tx.send(Msg::Progress(event));
                ctx.request_repaint();
            };
            let (text, ok, failed, cancelled) =
                match ops::install_with_cancel(&id, &paths, &cfg, false, &cancel, &report) {
                    Ok(outcome) => {
                        let mut text = format!(
                            "{} {} installed successfully.",
                            name, outcome.version
                        );
                        if let Some(vt) = &outcome.vt {
                            text.push_str(&format!(" VirusTotal: {}.", vt.verdict.label()));
                        } else if outcome.already_installed {
                            text = format!("{} {} is already installed.", name, outcome.version);
                        }
                        (text, true, Vec::new(), false)
                    }
                    Err(artcraft_core::Error::Cancelled) => (
                        format!("{name}: installation cancelled."),
                        false,
                        Vec::new(),
                        true,
                    ),
                    Err(error) => (format!("{name}: {error}"), false, vec![id.clone()], false),
                };
            let _ = tx.send(Msg::Done {
                text,
                ok,
                failed,
                cancelled,
            });
            ctx.request_repaint();
        });
    }

    /// Shared implementation for multi-app operations: reports per-app progress
    /// (`Msg::Batch`), supports cancellation and collects retryable failures.
    fn spawn_batch(
        &mut self,
        ctx: &egui::Context,
        ids: Vec<String>,
        busy: Busy,
        verb: &'static str,
        done_noun: &'static str,
    ) {
        if self.busy.is_some() || ids.is_empty() {
            return;
        }
        self.busy = Some(busy);
        self.download = None;
        self.log.clear();
        self.batch = None;
        self.retry_ids.clear();
        let cancel = CancelToken::new();
        self.cancel = Some(cancel.clone());

        let tx = self.tx.clone();
        let paths = self.paths.clone();
        let cfg = self.cfg.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let report = |event: Progress| {
                let _ = tx.send(Msg::Progress(event));
                ctx.request_repaint();
            };
            let total = ids.len();
            let mut succeeded = 0usize;
            let mut failures = Vec::new();
            let mut failed_ids = Vec::new();
            let mut cancelled = false;
            for (index, id) in ids.iter().enumerate() {
                if cancel.is_cancelled() {
                    cancelled = true;
                    break;
                }
                let name = catalog::by_id(id)
                    .map(|a| a.name.to_string())
                    .unwrap_or_else(|| id.clone());
                let _ = tx.send(Msg::Batch {
                    verb: verb.to_string(),
                    index: index + 1,
                    total,
                    name: name.clone(),
                });
                ctx.request_repaint();
                match ops::install_with_cancel(id, &paths, &cfg, false, &cancel, &report) {
                    Ok(_) => succeeded += 1,
                    Err(artcraft_core::Error::Cancelled) => {
                        cancelled = true;
                        break;
                    }
                    Err(error) => {
                        failed_ids.push(id.clone());
                        failures.push(format!("{name}: {error}"));
                    }
                }
            }
            let unit = if total == 1 { "app" } else { "apps" };
            let mut text = if cancelled {
                format!("Cancelled after {succeeded} of {total} {unit} {done_noun}.")
            } else {
                format!("{succeeded} of {total} {unit} {done_noun}.")
            };
            if !failures.is_empty() {
                text.push_str(" Failed: ");
                text.push_str(&failures.join(" · "));
            }
            let _ = tx.send(Msg::Done {
                text,
                ok: failures.is_empty() && !cancelled,
                failed: failed_ids,
                cancelled,
            });
            ctx.request_repaint();
        });
    }

    fn spawn_upgrade(&mut self, ctx: &egui::Context, ids: Vec<String>) {
        self.spawn_batch(ctx, ids, Busy::Upgrade, "Updating", "updated");
    }

    fn spawn_install_all(&mut self, ctx: &egui::Context) {
        let ids: Vec<String> = self
            .statuses
            .iter()
            .filter(|s| s.installed_version.is_none() && s.plan.is_some())
            .map(|s| s.id.clone())
            .collect();
        self.spawn_batch(ctx, ids, Busy::InstallAll, "Installing", "installed");
    }

    fn spawn_retry_failed(&mut self, ctx: &egui::Context) {
        let ids = self.retry_ids.clone();
        self.spawn_batch(ctx, ids, Busy::RetryFailed, "Retrying", "installed");
    }

    fn spawn_rollback(
        &mut self,
        ctx: &egui::Context,
        id: String,
        target: Option<String>,
    ) {
        if self.busy.is_some() {
            return;
        }
        let name = catalog::by_id(&id)
            .map(|a| a.name.to_string())
            .unwrap_or_else(|| id.clone());
        self.busy = Some(Busy::Install(name.clone()));
        self.download = None;
        self.log.clear();
        self.batch = None;
        self.retry_ids.clear();
        self.cancel = None;

        let tx = self.tx.clone();
        let paths = self.paths.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let progress = |event: Progress| {
                let _ = tx.send(Msg::Progress(event));
                ctx.request_repaint();
            };
            match ops::rollback(&id, target.as_deref(), &paths, &progress) {
                Ok(outcome) => {
                    let _ = tx.send(Msg::Done {
                        text: format!(
                            "{} {} is active and pinned.",
                            name, outcome.version
                        ),
                        ok: true,
                        failed: Vec::new(),
                        cancelled: false,
                    });
                }
                Err(error) => {
                    let _ = tx.send(Msg::Done {
                        text: format!("{name}: {error}"),
                        ok: false,
                        failed: vec![id.clone()],
                        cancelled: false,
                    });
                }
            }
            ctx.request_repaint();
        });
    }

    fn spawn_vt_recheck(&mut self, ctx: &egui::Context, id: String) {
        if self.busy.is_some() {
            return;
        }
        let name = catalog::by_id(&id)
            .map(|a| a.name.to_string())
            .unwrap_or_else(|| id.clone());
        self.busy = Some(Busy::Check);
        self.download = None;
        self.cancel = None;
        self.batch = None;
        self.log.clear();

        let tx = self.tx.clone();
        let paths = self.paths.clone();
        let cfg = self.cfg.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let report = |event: Progress| {
                let _ = tx.send(Msg::Progress(event));
                ctx.request_repaint();
            };
            let (text, ok) = match ops::vt_recheck(&id, &paths, &cfg, &report) {
                Ok(vt) => {
                    let text = format!(
                        "VirusTotal re-check for {name}: {} ({} of {} engines).",
                        vt.verdict.label(),
                        vt.stats.bad(),
                        vt.stats.total()
                    );
                    (
                        text,
                        vt.verdict != artcraft_core::vt::Verdict::Blocked,
                    )
                }
                Err(error) => (format!("{name}: {error}"), false),
            };
            let _ = tx.send(Msg::Done {
                text,
                ok,
                failed: Vec::new(),
                cancelled: false,
            });
            ctx.request_repaint();
        });
    }

    // -----------------------------------------------------------------------
    // Message handling
    // -----------------------------------------------------------------------

    fn drain(&mut self, ctx: &egui::Context) {
        let mut needs_check = false;
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Status(statuses) => {
                    self.busy = None;
                    self.download = None;
                    self.cancel = None;
                    self.batch = None;
                    let errors = statuses.iter().filter(|s| s.error.is_some()).count();
                    self.statuses = statuses;
                    let selection_exists = self
                        .selected
                        .as_ref()
                        .is_some_and(|id| self.statuses.iter().any(|s| &s.id == id));
                    if !selection_exists {
                        self.selected = self.statuses.first().map(|s| s.id.clone());
                    }
                    if self.geometry.selected_app != self.selected {
                        self.geometry.selected_app = self.selected.clone();
                    }
                    for status in &self.statuses {
                        if status.update_available {
                            self.update_selection
                                .entry(status.id.clone())
                                .or_insert(true);
                        }
                    }
                    if errors > 0 {
                        let unit = if errors == 1 { "app" } else { "apps" };
                        self.push_log(format!("{errors} {unit} could not be checked."));
                    } else {
                        self.push_log("Release check complete.".to_string());
                    }

                    // Notify (in-app + desktop) when updates appear that were
                    // not already known from an earlier check. The initial
                    // startup check just seeds the set (the update dialog
                    // opens automatically for it).
                    let updates: Vec<(String, String)> = self
                        .statuses
                        .iter()
                        .filter(|s| s.update_available)
                        .map(|s| (s.id.clone(), s.name.clone()))
                        .collect();
                    if self.statuses_seen {
                        let new: Vec<&(String, String)> = updates
                            .iter()
                            .filter(|(id, _)| !self.update_ids_seen.contains(id))
                            .collect();
                        if !new.is_empty() {
                            let names: Vec<&str> =
                                new.iter().map(|(_, name)| name.as_str()).collect();
                            let message = if names.len() == 1 {
                                format!("Update available: {}", names[0])
                            } else {
                                format!("{} updates available: {}", names.len(), names.join(", "))
                            };
                            self.push_log(message.clone());
                            self.toast(message.clone(), true);
                            send_desktop_notification("ArtCraft Hub", &message);
                        }
                    }
                    self.update_ids_seen = updates.into_iter().map(|(id, _)| id).collect();
                    self.statuses_seen = true;

                    if !self.auto_opened_updates
                        && self.statuses.iter().any(|s| s.update_available)
                    {
                        self.show_updates = true;
                        self.auto_opened_updates = true;
                    }
                }
                Msg::Batch {
                    verb,
                    index,
                    total,
                    name,
                } => {
                    self.push_log(format!("{} {} ({index}/{total}) …", verb, name));
                    self.batch = Some(BatchInfo {
                        verb,
                        index,
                        total,
                        name,
                    });
                }
                Msg::Progress(Progress::Message(text)) => self.push_log(text),
                Msg::Progress(Progress::Download { received, total }) => {
                    self.download = Some((received, total));
                }
                Msg::Done {
                    text,
                    ok,
                    failed,
                    cancelled,
                } => {
                    self.busy = None;
                    self.download = None;
                    self.cancel = None;
                    self.batch = None;
                    self.retry_ids = failed;
                    self.vt_cache = VtCache::load(&self.paths);
                    self.push_log(text.clone());
                    self.toast(text, ok && !cancelled);
                    needs_check = true;
                }
                // (icons are loaded synchronously from embedded data)
            }
        }
        if needs_check {
            self.spawn_check(ctx, false);
        }
    }

    fn push_log(&mut self, text: String) {
        if text.trim().is_empty() {
            return;
        }
        self.log.push(text);
        if self.log.len() > 400 {
            self.log.drain(..self.log.len() - 400);
        }
    }

    fn toast(&mut self, text: impl Into<String>, ok: bool) {
        self.toast = Some((text.into(), ok, Instant::now()));
    }

    // -----------------------------------------------------------------------
    // UI
    // -----------------------------------------------------------------------

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::Panel::top("top")
            .frame(
                egui::Frame::new()
                    .fill(panel())
                    .inner_margin(Margin::symmetric(18, 12))
                    .stroke(Stroke::new(1.0, line())),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("ArtCraft")
                            .size(24.0)
                            .strong()
                            .color(text()),
                    );
                    ui.label(
                        RichText::new("HUB")
                            .size(20.0)
                            .strong()
                            .color(accent()),
                    );
                    ui.add_space(24.0);
                    if nav_tab(ui, "Apps", self.view == View::Apps) {
                        self.view = View::Apps;
                    }
                    if nav_tab(ui, "Settings", self.view == View::Settings) {
                        self.view = View::Settings;
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(busy) = &self.busy {
                            if busy.can_cancel() {
                                if let Some(cancel) = &self.cancel {
                                    let cancelling = cancel.is_cancelled();
                                    if ui
                                        .add_enabled(
                                            !cancelling,
                                            egui::Button::new(RichText::new(if cancelling {
                                                "Cancelling …"
                                            } else {
                                                "Cancel"
                                            })
                                            .color(text())),
                                        )
                                        .on_hover_text("Stop the current download/installation")
                                        .clicked()
                                    {
                                        cancel.cancel();
                                    }
                                }
                            }
                            ui.add(egui::Spinner::new().size(16.0).color(accent()));
                            ui.label(RichText::new(self.busy_text()).color(muted()));
                        } else {
                            if !self.retry_ids.is_empty()
                                && ui
                                    .button(format!("Retry failed ({})", self.retry_ids.len()))
                                    .on_hover_text("Retry the apps that failed in the last operation")
                                    .clicked()
                            {
                                self.spawn_retry_failed(&ctx);
                            }
                            let updates = self
                                .statuses
                                .iter()
                                .filter(|s| s.update_available)
                                .count();
                            if updates > 0
                                && ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(updates_label(updates))
                                                .color(on_accent())
                                                .strong(),
                                        )
                                        .fill(primary_fill())
                                        .stroke(primary_stroke())
                                        .corner_radius(CornerRadius::same(10)),
                                    )
                                    .on_hover_text("Review and install available updates (Ctrl+U)")
                                    .clicked()
                            {
                                self.show_updates = true;
                            }
                            let not_installed = self
                                .statuses
                                .iter()
                                .filter(|s| s.installed_version.is_none() && s.plan.is_some())
                                .count();
                            if not_installed > 0
                                && ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(format!("Install all ({not_installed})"))
                                                .color(on_accent())
                                                .strong(),
                                        )
                                        .fill(primary_fill())
                                        .stroke(primary_stroke())
                                        .corner_radius(CornerRadius::same(10)),
                                    )
                                    .clicked()
                            {
                                self.spawn_install_all(&ctx);
                            }
                            if ui
                                .button("Refresh")
                                .on_hover_text("Check all apps for updates (F5)")
                                .clicked()
                            {
                                self.spawn_check(&ctx, true);
                            }
                        }
                    });
                });
            });
    }

    fn bottom_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("bottom")
            .frame(
                egui::Frame::new()
                    .fill(panel())
                    .inner_margin(Margin::symmetric(18, 8))
                    .stroke(Stroke::new(1.0, line())),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    if self.busy.is_some() {
                        if let Some((received, total)) = self.download {
                            let fraction = total
                                .filter(|t| *t > 0)
                                .map(|t| received as f32 / t as f32)
                                .unwrap_or(0.0);
                            ui.add(
                                egui::ProgressBar::new(fraction)
                                    .desired_width(220.0)
                                    .corner_radius(CornerRadius::same(4))
                                    .fill(accent()),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{:.1} / {:.1} MB",
                                    received as f64 / 1_048_576.0,
                                    total.unwrap_or(0) as f64 / 1_048_576.0
                                ))
                                .small()
                                .color(muted()),
                            );
                            let text = self.busy_text();
                            if !text.is_empty() {
                                ui.label(RichText::new(text).small().color(muted()));
                            }
                        } else {
                            let text = self.busy_text();
                            ui.label(
                                RichText::new(if text.is_empty() { "Working …".into() } else { text })
                                    .color(muted()),
                            );
                        }
                    } else if let Some(last) = self.log.last() {
                        ui.label(
                            RichText::new(truncate(last, 110))
                                .small()
                                .color(muted()),
                        );
                    } else {
                        ui.label(RichText::new("Ready.").small().color(muted()));
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                                .small()
                                .color(muted()),
                        );
                        if ui
                            .selectable_label(
                                self.show_log,
                                RichText::new("Log").small().color(text()),
                            )
                            .clicked()
                        {
                            self.show_log = !self.show_log;
                        }
                        let vt = if self.cfg.vt_key().is_some() {
                            RichText::new("VirusTotal active").small().color(ok())
                        } else {
                            RichText::new("VirusTotal key not set").small().color(bad())
                        };
                        ui.label(vt);
                    });
                });
            });
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("apps")
            .exact_size(330.0)
            .frame(
                egui::Frame::new()
                    .fill(panel())
                    .inner_margin(Margin::symmetric(12, 12))
                    .stroke(Stroke::new(1.0, line())),
            )
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for filter in [Filter::All, Filter::Updates, Filter::Installed, Filter::NotInstalled] {
                        let label = format!("{} {}", filter.label(), filter.count(&self.statuses));
                        if filter_chip(ui, &label, self.filter == filter) {
                            self.filter = filter;
                            self.geometry.filter = Some(filter.key().to_string());
                        }
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let available = ui.available_width();
                    let width = if self.search.is_empty() {
                        available
                    } else {
                        (available - 58.0).max(80.0)
                    };
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.search)
                            .id_source("search")
                            .hint_text("Search apps …")
                            .frame(input_frame())
                            .desired_width(width),
                    );
                    if self.focus_search {
                        response.request_focus();
                        self.focus_search = false;
                    }
                    if !self.search.is_empty() && ui.small_button("Clear").clicked() {
                        self.search.clear();
                    }
                });
                ui.add_space(4.0);

                let search = self.search.trim().to_lowercase();
                let mut clicked = None;
                let list_height = (ui.available_height() - 24.0).max(90.0);
                egui::ScrollArea::vertical()
                    .max_height(list_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let mut shown = 0usize;
                        for status in &self.statuses {
                            if !matches_filter(status, self.filter) {
                                continue;
                            }
                            if !search.is_empty()
                                && !status.name.to_lowercase().contains(&search)
                                && !status.id.contains(&search)
                            {
                                continue;
                            }
                            shown += 1;
                            let selected = self.selected.as_deref() == Some(&status.id);
                            let frame = egui::Frame::new()
                                .fill(row_bg(selected))
                                .corner_radius(CornerRadius::same(12))
                                .inner_margin(Margin::symmetric(10, 8))
                                .stroke(row_stroke(selected));
                            let row = frame
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        self.icon(ui, status, 38.0);
                                        ui.add_space(4.0);
                                        ui.vertical(|ui| {
                                            ui.label(
                                                RichText::new(&status.name)
                                                    .strong()
                                                    .color(text()),
                                            );
                                            let (text, color) = side_status(status);
                                            ui.label(
                                                RichText::new(truncate(&text, 30))
                                                    .small()
                                                    .color(color),
                                            );
                                        });
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if status.update_available {
                                                    update_glyph(ui);
                                                } else if status.installed_version.is_some()
                                                {
                                                    status_glyph(ui, true);
                                                }
                                            },
                                        );
                                    });
                                })
                                .response;
                            let row = row.interact(Sense::click());
                            row.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::Role::Button,
                                    true,
                                    selected,
                                    &status.name,
                                )
                            });
                            if selected {
                                let rect = row.rect;
                                let bar = egui::Rect::from_min_size(
                                    rect.left_top() + Vec2::new(0.0, 7.0),
                                    Vec2::new(3.0, (rect.height() - 14.0).max(4.0)),
                                );
                                ui.painter().rect_filled(bar, CornerRadius::same(2), accent());
                            }
                            if row.has_focus() {
                                ui.painter().rect_stroke(
                                    row.rect,
                                    CornerRadius::same(12),
                                    Stroke::new(2.0, accent()),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            if row.clicked() {
                                clicked = Some(status.id.clone());
                            }
                            card_gap(ui);
                        }
                        if shown == 0 {
                            ui.add_space(16.0);
                            ui.vertical_centered(|ui| {
                                let message = if self.statuses.is_empty() {
                                    "Checking releases …"
                                } else if !search.is_empty() {
                                    "No apps match your search."
                                } else {
                                    "No apps match this filter."
                                };
                                ui.label(RichText::new(message).small().color(muted()));
                            });
                        }
                    });
                ui.add_space(2.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("Unofficial · not affiliated with ArtCraft")
                            .small()
                            .color(muted()),
                    )
                    .on_hover_text(
                        "ArtCraft Hub is an independent community project and is not affiliated with or endorsed by ArtCraft or Storytold.",
                    );
                });
                if let Some(id) = clicked {
                    if self.selected.as_deref() != Some(&id) {
                        self.scroll_to_top = true;
                    }
                    self.geometry.selected_app = Some(id.clone());
                    self.selected = Some(id);
                    self.view = View::Apps;
                }
            });
    }

    fn icon(&self, ui: &mut egui::Ui, status: &AppStatus, size: f32) {
        // Cache per (app, physical pixel size). egui-wgpu 0.37 has no mipmaps,
        // so sampling a 256 px source texture down to e.g. 28–92 px aliases
        // and can show jagged edges (especially on the Direct3D 12 backend).
        // Pre-scaling on the CPU at the exact physical size keeps the GPU
        // sample close to 1:1 with linear filtering.
        static ICON_CACHE: std::sync::Mutex<
            Option<HashMap<(String, u32), egui::TextureHandle>>,
        > = std::sync::Mutex::new(None);
        let ppp = ui.ctx().pixels_per_point().max(1.0);
        let px = ((size * ppp).round() as u32).clamp(8, 512);

        let texture = {
            let mut cache = ICON_CACHE.lock().unwrap();
            if cache.is_none() {
                *cache = Some(HashMap::new());
            }
            let cache = cache.as_mut().unwrap();
            let key = (status.id.clone(), px);
            if !cache.contains_key(&key) {
                // Prefer the embedded, padding-free icons (always available).
                let source = if let Some(bytes) = embedded_icon(&status.id) {
                    image::load_from_memory(bytes).ok()
                } else {
                    let bundle = catalog::by_id(&status.id)
                        .map(|a| a.bundle_id())
                        .unwrap_or_default();
                    local_icon(&self.paths, &status.id, &bundle)
                        .and_then(|path| std::fs::read(path).ok())
                        .and_then(|bytes| image::load_from_memory(&bytes).ok())
                };
                if let Some(image) = source {
                    let texture = ui.ctx().load_texture(
                        format!("icon-{}-{px}", status.id),
                        icon_color_image(&image, px),
                        egui::TextureOptions::LINEAR,
                    );
                    cache.insert(key.clone(), texture);
                }
            }
            cache.get(&key).cloned()
        };
        if let Some(texture) = texture {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
            ui.painter().image(
                texture.id(),
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            let (response, painter) =
                ui.allocate_painter(Vec2::splat(size), Sense::hover());
            let rect = response.rect;
            let color = Color32::from_rgb(
                status.color[0],
                status.color[1],
                status.color[2],
            );
            painter.circle_filled(rect.center(), size / 2.0, color.linear_multiply(0.85));
            let initial = status.name.chars().next().unwrap_or('?');
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                initial,
                FontId::proportional(size * 0.42),
                Color32::WHITE,
            );
        }
    }

    fn central(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(Margin::symmetric(24, 18)),
            )
            .show(ui, |ui| {
                if self.view == View::Settings {
                    self.settings_view(ui);
                    return;
                }
                let reset_scroll = std::mem::take(&mut self.scroll_to_top);
                let mut scroll = egui::ScrollArea::vertical()
                    .id_salt("detail-scroll")
                    .auto_shrink([false, false]);
                if reset_scroll {
                    scroll = scroll.vertical_scroll_offset(0.0);
                }
                scroll.show(ui, |ui| {
                    if self.cfg.vt_key().is_none() {
                        egui::Frame::new()
                            .fill(tinted_glass(bad(), 0.16, 205))
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(Margin::same(14))
                            .stroke(Stroke::new(1.0, with_alpha(bad(), 115)))
                            .shadow(soft_shadow())
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("⚠").color(bad()).strong());
                                    ui.label(
                                        RichText::new(
                                            "No VirusTotal API key configured. Installs are locked until a key is set.",
                                        )
                                        .color(text()),
                                    );
                                    if ui.button("Open Settings").clicked() {
                                        self.view = View::Settings;
                                    }
                                });
                            });
                        card_gap(ui);
                    }

                    // Move the list out temporarily so the selected status can
                    // be borrowed while calling &mut self helpers — avoids
                    // cloning the whole AppStatus (plan, notes, versions) each frame.
                    let statuses = std::mem::take(&mut self.statuses);
                    let Some(status) = statuses
                        .iter()
                        .find(|s| Some(&s.id) == self.selected.as_ref())
                    else {
                        self.statuses = statuses;
                        ui.centered_and_justified(|ui| {
                            if self.busy.is_some() {
                                ui.add(egui::Spinner::new().size(28.0).color(accent()));
                            } else {
                                ui.label(RichText::new("No app selected.").color(muted()));
                            }
                        });
                        return;
                    };

                    let app = catalog::by_id(&status.id);
                    ui.horizontal(|ui| {
                        self.icon(ui, status, 92.0);
                        ui.add_space(10.0);
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(&status.name)
                                        .size(28.0)
                                        .strong()
                                        .color(text()),
                                );
                                let (label, color) = status_pill(status);
                                status_badge(ui, label, color);
                                if let Some((label, color)) = release_channel_badge(status) {
                                    mini_badge(ui, label, color);
                                }
                            });
                            ui.label(
                                RichText::new(&status.tagline)
                                    .size(14.5)
                                    .color(muted()),
                            );
                            if let Some(app) = app {
                                ui.hyperlink_to(
                                    RichText::new("getartcraft.com").small().color(accent()),
                                    app.website(),
                                );
                            }
                        });
                    });

                    card_gap(ui);
                    self.action_row(ui, status, &ctx);
                    card_gap(ui);

                    // Info and Security share a row of equal-height boxes when
                    // there is room; Release notes stay full-width below them.
                    if ui.available_width() >= 640.0 {
                        let target = self.detail_row_height;
                        let mut info_height = 0.0;
                        let mut security_height = 0.0;
                        card_columns(ui, 2, |cols| {
                            info_height = self.info_card(&mut cols[0], status, target, &ctx);
                            security_height = self.security_card(&mut cols[1], status, target);
                        });
                        let wanted = info_height.max(security_height);
                        if (wanted - self.detail_row_height).abs() > 0.5 {
                            self.detail_row_height = wanted;
                            ctx.request_repaint();
                        }
                    } else {
                        self.info_card(ui, status, 0.0, &ctx);
                        card_gap(ui);
                        self.security_card(ui, status, 0.0);
                    }
                    card_gap(ui);
                    self.release_notes_card(ui, status);
                    self.statuses = statuses;
                });
            });
    }

    fn release_notes_card(&self, ui: &mut egui::Ui, status: &AppStatus) {
        glass_card_frame()
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(RichText::new("Release notes").strong().color(text()));
                ui.add_space(4.0);
                let notes = status
                    .plan
                    .as_ref()
                    .map(|p| p.notes.trim())
                    .filter(|n| !n.is_empty())
                    .unwrap_or("No release notes available.");
                egui::ScrollArea::vertical()
                    .id_salt("notes")
                    .max_height(240.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        markdown_notes_ui(ui, &truncate(notes, 6000));
                    });
            });
    }

    fn action_row(&mut self, ui: &mut egui::Ui, status: &AppStatus, ctx: &egui::Context) {
        let busy = self.busy.is_some();
        ui.horizontal_wrapped(|ui| {
            let install_label = if status.installed_version.is_none() {
                "Install"
            } else if status.update_available {
                "Update"
            } else {
                "Reinstall"
            };
            let enabled = !busy && status.plan.is_some() && self.cfg.vt_key().is_some();
            if ui
                .add_enabled(
                    enabled,
                    egui::Button::new(
                        RichText::new(install_label).strong().color(on_accent()),
                    )
                    .fill(primary_fill())
                    .stroke(primary_stroke())
                    .corner_radius(CornerRadius::same(10))
                    .min_size(Vec2::new(140.0, 34.0)),
                )
                .clicked()
            {
                self.spawn_install(ctx, status.id.clone());
            }

            if !busy
                && self.retry_ids.iter().any(|id| id == &status.id)
                && ui
                    .add(
                        egui::Button::new(RichText::new("Retry").color(text()))
                            .corner_radius(CornerRadius::same(10))
                            .min_size(Vec2::new(80.0, 34.0)),
                    )
                    .on_hover_text("Retry this app after the failure")
                    .clicked()
            {
                self.spawn_install(ctx, status.id.clone());
            }

            if status.installed_version.is_some()
                && ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(RichText::new("Open").color(text()))
                            .corner_radius(CornerRadius::same(10))
                            .min_size(Vec2::new(90.0, 34.0)),
                    )
                    .clicked()
            {
                match ops::open_app(&status.id, &self.paths) {
                    Ok(()) => self.toast(format!("Opened {}.", status.name), true),
                    Err(error) => self.toast(format!("Could not open {}: {error}", status.name), false),
                }
            }

            if status.installed_version.is_some()
                && ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(RichText::new("Remove").color(bad()))
                            .corner_radius(CornerRadius::same(10))
                            .min_size(Vec2::new(120.0, 34.0)),
                    )
                    .clicked()
            {
                self.confirm_uninstall = Some(status.id.clone());
            }

            if status.installed_version.is_some()
                && ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(
                            RichText::new(if status.pinned { "Unpin" } else { "Pin" }).color(text()),
                        )
                        .corner_radius(CornerRadius::same(10))
                        .min_size(Vec2::new(90.0, 34.0)),
                    )
                    .clicked()
            {
                let id = status.id.clone();
                let ctx = ctx.clone();
                if status.pinned {
                    match ops::unpin(&id, &self.paths) {
                        Ok(_) => self.toast(format!("{} can be updated again.", status.name), true),
                        Err(error) => self.toast(format!("Unpin failed: {error}"), false),
                    }
                } else {
                    match ops::pin(&id, None, &self.paths) {
                        Ok(tag) => self.toast(format!("{} pinned to {tag}.", status.name), true),
                        Err(error) => self.toast(format!("Pin failed: {error}"), false),
                    }
                }
                self.spawn_check(&ctx, false);
            }

            if status.installed_version.is_some()
                && status.rollback_version.is_some()
                && ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(RichText::new(format!(
                            "Roll back to {}",
                            status.rollback_version.as_deref().unwrap_or("?")
                        ))
                        .color(text()))
                        .corner_radius(CornerRadius::same(10))
                        .min_size(Vec2::new(140.0, 34.0)),
                    )
                    .clicked()
            {
                self.spawn_rollback(
                    ctx,
                    status.id.clone(),
                    status.rollback_version.clone(),
                );
            }

            if status.update_available || status.skipped {
                let label = if status.skipped {
                    "Don't skip"
                } else {
                    "Skip this version"
                };
                if ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(RichText::new(label).color(text()))
                            .corner_radius(CornerRadius::same(10))
                            .min_size(Vec2::new(130.0, 34.0)),
                    )
                    .clicked()
                {
                    let id = status.id.clone();
                    let ctx = ctx.clone();
                    if status.skipped {
                        match ops::unskip(&id, &self.paths) {
                            Ok(_) => self.toast("Version is no longer skipped.", true),
                            Err(error) => self.toast(format!("Unskip failed: {error}"), false),
                        }
                    } else if let Some(tag) = &status.latest_tag {
                        match ops::skip(&id, Some(tag), &self.paths) {
                            Ok(_) => self.toast(format!("{tag} skipped."), true),
                            Err(error) => self.toast(format!("Skip failed: {error}"), false),
                        }
                    }
                    self.spawn_check(&ctx, false);
                }
            }

            if status.plan.is_some() && self.cfg.vt_key().is_none() {
                ui.label(
                    RichText::new("VirusTotal key required")
                        .small()
                        .color(warn()),
                );
            }
        });
        if let Some(error) = &status.error {
            ui.add_space(4.0);
            ui.label(RichText::new(format!("Note: {error}")).small().color(warn()));
        }
    }

    /// Renders the app's facts card. Returns the natural content height so the
    /// caller can match it with the Security card; `min_inner_height` pads the
    /// frame to that shared height.
    fn info_card(
        &mut self,
        ui: &mut egui::Ui,
        status: &AppStatus,
        min_inner_height: f32,
        ctx: &egui::Context,
    ) -> f32 {
        let plan = status.plan.as_ref();
        let busy = self.busy.is_some();
        let mut activate: Option<String> = None;
        let height = glass_card_frame()
            .show(ui, |ui| {
                let top = ui.cursor().min.y;
                ui.set_min_width(ui.available_width());
                if min_inner_height > 0.0 {
                    ui.set_min_height(min_inner_height);
                }
                egui::Grid::new("info")
                    .num_columns(2)
                    .spacing([18.0, 7.0])
                    .show(ui, |ui| {
                        row(ui, "Installed", status.installed_version.as_deref().unwrap_or("–"), text());
                        row(
                            ui,
                            "Latest version",
                            status.latest_version.as_deref().unwrap_or("–"),
                            if status.update_available { warn() } else { text() },
                        );
                        ui.label(RichText::new("Release").color(muted()));
                        match (status.latest_tag.as_deref(), plan.map(|p| p.release_url.as_str())) {
                            (Some(tag), Some(url)) => {
                                ui.hyperlink_to(RichText::new(tag).color(muted()), url)
                                    .on_hover_text("Open this release on GitHub");
                            }
                            (Some(tag), None) => {
                                ui.label(RichText::new(tag).color(muted()));
                            }
                            (None, _) => {
                                ui.label(RichText::new("–").color(muted()));
                            }
                        }
                        ui.end_row();
                        if let Some(size) = plan.map(|p| p.asset_size).filter(|size| *size > 0) {
                            row(ui, "Download", &format_size(size), text());
                        }
                        if let Some(published) = plan.and_then(|p| p.published_at) {
                            row(ui, "Published", &format_date(published), muted());
                        }
                        if let Some(plan) = plan {
                            let channel = ReleaseVersion::parse(&plan.tag).channel();
                            let (label, color) = if channel == ReleaseChannel::Beta {
                                ("Beta", warn())
                            } else if channel == ReleaseChannel::Stable && !plan.prerelease {
                                ("Stable", ok())
                            } else {
                                ("Pre-release", warn())
                            };
                            row(ui, "Channel", label, color);
                        }
                        if status.pinned {
                            row(
                                ui,
                                "Pin",
                                status.pinned_tag.as_deref().unwrap_or("pinned"),
                                accent(),
                            );
                        }
                        if status.skipped {
                            row(ui, "Skipped", "latest release skipped", warn());
                        }
                        if let Some(version) = &status.rollback_version {
                            row(ui, "Rollback", version, muted());
                        }
                        if !status.versions.is_empty() {
                            ui.label(RichText::new("Versions").color(muted()));
                            ui.vertical(|ui| {
                                for version in &status.versions {
                                    let active = status.installed_version.as_deref()
                                        == Some(version.as_str());
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(version).color(
                                            if active { ok() } else { text() },
                                        ));
                                        if ReleaseVersion::parse(version).channel()
                                            == ReleaseChannel::Beta
                                        {
                                            mini_badge(ui, "Beta", warn());
                                        }
                                        if active {
                                            ui.label(
                                                RichText::new("active").small().color(ok()),
                                            );
                                        } else if ui
                                            .add_enabled(
                                                !busy,
                                                egui::Button::new(
                                                    RichText::new("Use & pin").small(),
                                                ),
                                            )
                                            .on_hover_text(
                                                "Activate this version and pin the app to it",
                                            )
                                            .clicked()
                                        {
                                            activate = Some(version.clone());
                                        }
                                    });
                                }
                            });
                            ui.end_row();
                        }
                        let sha = status
                            .latest_sha256
                            .as_deref()
                            .map(|s| format!("{}…", &s[..16.min(s.len())]))
                            .unwrap_or_else(|| "–".into());
                        ui.label(RichText::new("SHA-256").color(muted()));
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(sha).monospace().color(text()));
                            if let Some(sha) = &status.latest_sha256 {
                                if ui.small_button("copy").clicked() {
                                    ui.ctx().copy_text(sha.clone());
                                }
                            }
                        });
                        ui.end_row();
                    });
                ui.cursor().min.y - top
            })
            .inner;
        if let Some(version) = activate {
            self.spawn_rollback(ctx, status.id.clone(), Some(version));
        }
        height
    }

    fn diagnostic_report(&self, status: &AppStatus) -> String {
        let mut out = String::new();
        out.push_str(&format!("ArtCraft Hub {}\n", env!("CARGO_PKG_VERSION")));
        out.push_str(&format!(
            "OS: {} / {}\n",
            std::env::consts::OS,
            std::env::consts::ARCH
        ));
        out.push_str(&format!("App: {} ({})\n", status.name, status.id));
        out.push_str(&format!(
            "Installed: {}\n",
            status.installed_version.as_deref().unwrap_or("-")
        ));
        out.push_str(&format!(
            "Latest: {} ({})\n",
            status.latest_version.as_deref().unwrap_or("-"),
            status.latest_tag.as_deref().unwrap_or("-")
        ));
        out.push_str(&format!(
            "Update available: {}; pinned: {}; skipped: {}\n",
            status.update_available, status.pinned, status.skipped
        ));
        if !status.versions.is_empty() {
            out.push_str(&format!("Versions on disk: {}\n", status.versions.join(", ")));
        }
        if let Some(plan) = &status.plan {
            out.push_str(&format!("Release URL: {}\n", plan.release_url));
            out.push_str(&format!(
                "Asset: {} ({} bytes)\n",
                plan.asset_name, plan.asset_size
            ));
            out.push_str(&format!("SHA-256: {}\n", plan.sha256));
            if let Some(sums) = &plan.sums_sha256 {
                out.push_str(&format!("SHA256SUMS.txt digest: {sums}\n"));
            }
            if let Some(api) = &plan.api_sha256 {
                out.push_str(&format!("GitHub asset digest: {api}\n"));
            }
            out.push_str(&format!("Pre-release flag: {}\n", plan.prerelease));
        }
        if let Some(error) = &status.error {
            out.push_str(&format!("Error: {error}\n"));
        }
        out.push_str(&format!(
            "VirusTotal key: {}; GitHub token: {}; beta channel: {}\n",
            if self.cfg.vt_key().is_some() { "configured" } else { "missing" },
            if self.cfg.github_token().is_some() { "configured" } else { "missing" },
            if self.cfg.include_beta_releases { "on" } else { "off" }
        ));
        out.push_str(&format!(
            "Require SHA256SUMS: {}; require attestations: {}; require GPG: {}\n",
            self.cfg.require_sha256sums,
            self.cfg.require_attestations,
            self.cfg.require_gpg_signature
        ));
        out.push_str(&format!("Config: {}\n", self.paths.config_file().display()));
        out.push_str(&format!("State: {}\n", self.paths.state_file().display()));
        if !self.log.is_empty() {
            out.push_str("Recent log:\n");
            for line in self.log.iter().rev().take(25).rev() {
                out.push_str("  ");
                out.push_str(line);
                out.push('\n');
            }
        }
        out
    }

    fn security_card(&mut self, ui: &mut egui::Ui, status: &AppStatus, min_inner_height: f32) -> f32 {
        let plan = status.plan.as_ref();
        let vt_cached = status
            .latest_sha256
            .as_deref()
            .and_then(|sha| self.vt_cache.entries.get(&sha.to_ascii_lowercase()))
            .map(|result| {
                (
                    result.verdict,
                    result.stats.bad(),
                    result.stats.total(),
                    result.checked_at,
                )
            });
        glass_card_frame()
            .show(ui, |ui| {
                let top = ui.cursor().min.y;
                ui.set_min_width(ui.available_width());
                if min_inner_height > 0.0 {
                    ui.set_min_height(min_inner_height);
                }
                ui.label(RichText::new("Security check").strong().color(text()));
                ui.add_space(2.0);
                check_line(
                    ui,
                    true,
                    "SHA-256 against the release SHA256SUMS.txt (GitHub digest as cross-check)",
                );
                check_line(
                    ui,
                    self.cfg.vt_key().is_some(),
                    if self.cfg.vt_key().is_some() {
                        "VirusTotal: file report and URL scan, content-hash verification"
                    } else {
                        "VirusTotal: no API key configured – installs locked"
                    },
                );
                check_line(
                    ui,
                    true,
                    if cfg!(target_os = "windows") {
                        "No admin rights required; installs only into %LOCALAPPDATA%"
                    } else {
                        "No root required; installs only into ~/.local"
                    },
                );

                if let Some(plan) = plan {
                    match plan.api_sha256.as_deref() {
                        Some(api) if api.eq_ignore_ascii_case(&plan.sha256) => info_line(
                            ui,
                            ok(),
                            "GitHub asset digest matches SHA256SUMS.txt",
                        ),
                        Some(_) => info_line(
                            ui,
                            bad(),
                            "GitHub asset digest disagrees with SHA256SUMS.txt",
                        ),
                        None => info_line(
                            ui,
                            muted(),
                            "GitHub asset digest not published (SHA256SUMS.txt checked on its own)",
                        ),
                    }
                    if let Some(sums) = &plan.sums_sha256 {
                        ui.label(
                            RichText::new(format!(
                                "SHA256SUMS.txt digest: {}…",
                                &sums[..16.min(sums.len())]
                            ))
                            .small()
                            .color(muted()),
                        );
                    }
                    if !plan.asset_name.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "Artifact: {} ({})",
                                plan.asset_name,
                                format_size(plan.asset_size)
                            ))
                            .small()
                            .color(muted()),
                        );
                    }
                }

                if let Some((verdict, bad_count, total, checked_at)) = vt_cached {
                    let color = match verdict {
                        artcraft_core::vt::Verdict::Clean => ok(),
                        artcraft_core::vt::Verdict::Blocked => bad(),
                        artcraft_core::vt::Verdict::Unknown => warn(),
                    };
                    info_line(
                        ui,
                        color,
                        &format!(
                            "VirusTotal cached result: {} ({} of {} engines, checked {})",
                            verdict.label(),
                            bad_count,
                            total,
                            format_date(checked_at)
                        ),
                    );
                }

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if self.cfg.vt_key().is_some() {
                        if let Some(sha) = &status.latest_sha256 {
                            let url = self
                                .vt_cache
                                .entries
                                .get(&sha.to_ascii_lowercase())
                                .map(|result| {
                                    result.permalink_with(
                                        status.plan.as_ref().map(|plan| plan.asset_url.as_str()),
                                    )
                                })
                                .unwrap_or_else(|| vt::file_report_permalink(sha));
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("VirusTotal report").small().color(accent()),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                open_url(&url);
                            }
                        }
                        let busy = self.busy.is_some();
                        let ctx = ui.ctx().clone();
                        let id = status.id.clone();
                        if ui
                            .add_enabled(!busy, egui::Button::new("Re-check VirusTotal").small())
                            .clicked()
                        {
                            self.spawn_vt_recheck(&ctx, id);
                        }
                    }
                    if ui
                        .add(egui::Button::new("Copy diagnostics").small())
                        .on_hover_text("Copy app details, verification data and the recent log (contains no secrets)")
                        .clicked()
                    {
                        let report = self.diagnostic_report(status);
                        ui.ctx().copy_text(report);
                        self.toast("Diagnostic report copied to the clipboard.", true);
                    }
                });
                ui.cursor().min.y - top
            })
            .inner
    }

    fn settings_view(&mut self, ui: &mut egui::Ui) {
        ui.heading("Settings");
        ui.label(
            RichText::new(if cfg!(target_os = "windows") {
                "Configuration is stored at %APPDATA%\\artcraft-hub\\config.toml."
            } else {
                "Configuration is stored at ~/.config/artcraft-hub/config.toml (mode 0600)."
            })
            .small()
            .color(muted()),
        );
        ui.label(
            RichText::new(
                "ArtCraft Hub is an independent community project and is not affiliated with or endorsed by ArtCraft or Storytold.",
            )
            .small()
            .color(muted()),
        );
        ui.add_space(8.0);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let columns = masonry_columns(ui.available_width(), 300.0, 4);
                // Three columns balance best when the small GitHub card sits
                // below the small VirusTotal card.
                let order: Vec<(SettingsCard, f32)> = if columns == 3 {
                    vec![
                        (SettingsCard::VirusTotal, 130.0),
                        (SettingsCard::Behaviour, 250.0),
                        (SettingsCard::Advanced, 270.0),
                        (SettingsCard::GitHub, 120.0),
                    ]
                } else {
                    vec![
                        (SettingsCard::VirusTotal, 130.0),
                        (SettingsCard::GitHub, 120.0),
                        (SettingsCard::Behaviour, 250.0),
                        (SettingsCard::Advanced, 270.0),
                    ]
                };
                let buckets = masonry_assign(&order, columns);
                masonry_grid(ui, &buckets, |ui, tile| match tile {
                    SettingsCard::VirusTotal => {
                        glass_card_frame().inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.label(RichText::new("VirusTotal").strong().color(text()));
                                ui.label(
                                    RichText::new(
                                        "The public API allows 4 requests per minute and 500 per day.",
                                    )
                                    .small()
                                    .color(muted()),
                                );
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    let edit_width = (ui.available_width() - 96.0).max(140.0);
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.settings.vt_key)
                                            .password(true)
                                            .hint_text("VirusTotal API key")
                                            .frame(input_frame())
                                            .desired_width(edit_width),
                                    );
                                    if ui.button("Create key").clicked() {
                                        open_url("https://www.virustotal.com/gui/my-apikey");
                                    }
                                });
                            });
                    }
                    SettingsCard::GitHub => {
                        glass_card_frame().inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.label(RichText::new("GitHub").strong().color(text()));
                                ui.label(
                                    RichText::new(
                                        "Optional. Raises the API limit from 60 to 5,000 requests per hour.",
                                    )
                                    .small()
                                    .color(muted()),
                                );
                                ui.add_space(4.0);
                                let width = ui.available_width();
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.settings.github_token)
                                        .password(true)
                                        .hint_text("GitHub token (optional)")
                                        .frame(input_frame())
                                        .desired_width(width),
                                );
                            });
                    }
                    SettingsCard::Behaviour => {
                        glass_card_frame().inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.label(RichText::new("Behaviour").strong().color(text()));
                                ui.checkbox(&mut self.settings.require_sums, "Require SHA256SUMS.txt");
                                ui.checkbox(&mut self.settings.install_1024, "Install 1024 px icon");
                                ui.checkbox(
                                    &mut self.settings.follow_omarchy_theme,
                                    if cfg!(target_os = "windows") {
                                        "Follow theme"
                                    } else {
                                        "Follow Omarchy theme"
                                    },
                                );
                                ui.checkbox(&mut self.settings.include_beta_releases, "Beta channel");
                                ui.label(
                                    RichText::new(
                                        "Also offer explicit -beta releases. RC, nightly and untagged builds are ignored.",
                                    )
                                    .small()
                                    .color(muted()),
                                );
                                ui.horizontal(|ui| {
                                    ui.label("Check interval:");
                                    ui.add(egui::DragValue::new(&mut self.settings.check_interval).range(5..=1440).suffix(" min"));
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Versions kept:");
                                    ui.add(egui::DragValue::new(&mut self.settings.keep_versions).range(1..=10));
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Parallel checks:");
                                    ui.add(egui::DragValue::new(&mut self.settings.parallel_checks).range(1..=8));
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Network attempts:");
                                    ui.add(egui::DragValue::new(&mut self.settings.network_retries).range(1..=6));
                                });
                            });
                    }
                    SettingsCard::Advanced => {
                        egui::Frame::new()
                            .fill(tinted_glass(warn(), 0.10, 205))
                            .corner_radius(CornerRadius::same(16))
                            .inner_margin(Margin::same(12))
                            .stroke(Stroke::new(1.0, with_alpha(warn(), 110)))
                            .shadow(card_shadow())
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.label(RichText::new("Advanced").strong().color(warn()));
                                ui.checkbox(&mut self.settings.allow_unknown, "Allow unclear VirusTotal results");
                                ui.label(RichText::new("Not recommended.").small().color(muted()));
                                ui.add_space(4.0);
                                ui.label(RichText::new("Trust anchors").strong().color(text()));
                                ui.checkbox(&mut self.settings.require_attestations, "Require attestations");
                                ui.checkbox(&mut self.settings.require_signed_manifest, "Require signed manifest");
                                ui.checkbox(&mut self.settings.require_gpg_signature, "Require GPG signature");
                                let width = ui.available_width();
                                ui.add(egui::TextEdit::singleline(&mut self.settings.gpg_keyring).hint_text("GPG keyring path (empty = default)").desired_width(width));
                                ui.add(egui::TextEdit::singleline(&mut self.settings.gpg_trusted_fingerprints).hint_text("Trusted GPG fingerprints").desired_width(width));
                            });
                    }
                });

                card_gap(ui);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Save").strong().color(on_accent()))
                                .fill(primary_fill())
                                .stroke(primary_stroke())
                                .corner_radius(CornerRadius::same(10))
                                .min_size(Vec2::new(130.0, 34.0)),
                        )
                        .clicked()
                    {
                        let channel_changed =
                            self.settings.include_beta_releases != self.cfg.include_beta_releases;
                        self.settings.apply(&mut self.cfg);
                        match self.cfg.save(&self.paths) {
                            Ok(()) => {
                                // Apply theme changes immediately, without a restart.
                                let theme = if self.cfg.follow_omarchy_theme {
                                    Theme::load(&self.paths)
                                } else {
                                    Theme::default()
                                };
                                set_palette(&theme);
                                apply_visuals(ui.ctx());
                                ui.ctx().request_repaint();
                                self.next_check_at =
                                    Instant::now() + check_interval(&self.cfg);
                                self.toast("Settings saved.", true);
                                self.spawn_check(ui.ctx(), channel_changed);
                            }
                            Err(error) => self.toast(format!("Saving failed: {error}"), false),
                        }
                    }
                    if ui.button("Open config folder").clicked() {
                        open_url(&format!("file://{}", self.paths.config_dir.display()));
                    }
                    if ui.button("Reset").clicked() {
                        self.settings = SettingsDraft::from_config(&self.cfg);
                    }
                });
            });
    }

    fn update_window(&mut self, ctx: &egui::Context) {
        if !self.show_updates {
            return;
        }
        let updates: Vec<AppStatus> = self
            .statuses
            .iter()
            .filter(|s| s.update_available)
            .cloned()
            .collect();
        if updates.is_empty() {
            self.show_updates = false;
            return;
        }
        let mut open = true;
        egui::Window::new("Updates available")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(520.0)
            .open(&mut open)
            .frame(
                egui::Frame::new()
                    .fill(window_bg())
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::same(18))
                    .stroke(Stroke::new(1.0, border()))
                    .shadow(card_shadow()),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(if updates.len() == 1 {
                        "1 app can be updated.".to_string()
                    } else {
                        format!("{} apps can be updated.", updates.len())
                    })
                    .color(text()),
                );
                ui.label(
                    RichText::new("Every update is verified with SHA-256 and VirusTotal.")
                        .small()
                        .color(muted()),
                );
                ui.add_space(8.0);
                for status in &updates {
                    let mut checked = self
                        .update_selection
                        .get(&status.id)
                        .copied()
                        .unwrap_or(true);
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut checked, "");
                        self.icon(ui, status, 28.0);
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&status.name).strong());
                                if let Some((label, color)) = release_channel_badge(status) {
                                    mini_badge(ui, label, color);
                                }
                            });
                            ui.label(
                                RichText::new(gui_text(ops::version_label(
                                    status.installed_version.as_deref(),
                                    status.latest_version.as_deref(),
                                )))
                                .small()
                                .color(muted()),
                            );
                        });
                    });
                    self.update_selection.insert(status.id.clone(), checked);
                    ui.add_space(2.0);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Select all").clicked() {
                        for status in &updates {
                            self.update_selection.insert(status.id.clone(), true);
                        }
                    }
                    if ui.button("Select none").clicked() {
                        for status in &updates {
                            self.update_selection.insert(status.id.clone(), false);
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let selected: Vec<String> = updates
                            .iter()
                            .filter(|s| {
                                self.update_selection
                                    .get(&s.id)
                                    .copied()
                                    .unwrap_or(true)
                            })
                            .map(|s| s.id.clone())
                            .collect();
                        let enabled = !selected.is_empty() && self.busy.is_none();
                        if ui
                            .add_enabled(
                                enabled,
                                egui::Button::new(
                                    RichText::new(format!(
                                        "Update now ({})",
                                        selected.len()
                                    ))
                                    .strong()
                                    .color(on_accent()),
                                )
                                .fill(primary_fill())
                                .stroke(primary_stroke())
                                .corner_radius(CornerRadius::same(10)),
                            )
                            .clicked()
                        {
                            self.show_updates = false;
                            self.spawn_upgrade(ctx, selected);
                        }
                        if ui.button("Later").clicked() {
                            self.show_updates = false;
                        }
                    });
                });
            });
        if !open {
            self.show_updates = false;
        }
    }

    fn uninstall_window(&mut self, ctx: &egui::Context) {
        let Some(id) = self.confirm_uninstall.clone() else {
            return;
        };
        let name = catalog::by_id(&id)
            .map(|a| a.name.to_string())
            .unwrap_or_else(|| id.clone());
        let mut open = true;
        egui::Window::new("Remove app")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(format!(
                    "{name} will be removed from ~/.local/opt/artcraft. App settings are kept."
                ));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Remove").color(Color32::WHITE))
                                .fill(with_alpha(bad(), 220))
                                .stroke(Stroke::new(1.0, with_alpha(bad(), 240)))
                                .corner_radius(CornerRadius::same(10)),
                        )
                        .clicked()
                    {
                        match ops::uninstall(&id, &self.paths) {
                            Ok(removed) => {
                                self.toast(
                                    if removed {
                                        format!("{name} was removed.")
                                    } else {
                                        format!("{name} was not installed.")
                                    },
                                    true,
                                );
                                self.spawn_check(ctx, false);
                            }
                            Err(error) => {
                                self.toast(format!("Removal failed: {error}"), false)
                            }
                        }
                        self.confirm_uninstall = None;
                    }
                    if ui.button("Cancel").clicked() {
                        self.confirm_uninstall = None;
                    }
                });
            });
        if !open {
            self.confirm_uninstall = None;
        }
    }

    fn log_window(&mut self, ctx: &egui::Context) {
        if !self.show_log {
            return;
        }
        let screen = ctx.input(|i| i.viewport_rect());
        let rect = self.geometry.log.unwrap_or_else(|| {
            let width = window::LOG_DEFAULT_WIDTH
                .min((screen.width() - 40.0).max(window::LOG_MIN_WIDTH));
            let height = window::LOG_DEFAULT_HEIGHT
                .min((screen.height() - 40.0).max(window::LOG_MIN_HEIGHT));
            window::Rect::new(
                (screen.width() - width - 24.0).max(12.0),
                (screen.height() - height - 24.0).max(12.0),
                width,
                height,
            )
        });
        let mut open = true;
        let response = egui::Window::new("Log")
            .id(egui::Id::unique("artcraft-log-window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_pos(rect.position())
            .default_size(rect.size())
            .min_size([window::LOG_MIN_WIDTH, window::LOG_MIN_HEIGHT])
            .frame(
                egui::Frame::new()
                    .fill(window_bg())
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::same(14))
                    .stroke(Stroke::new(1.0, border()))
                    .shadow(card_shadow()),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let count = self.log.len();
                    ui.label(
                        RichText::new(if count == 1 {
                            "1 line".to_string()
                        } else {
                            format!("{count} lines")
                        })
                        .small()
                        .color(muted()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                !self.log.is_empty(),
                                egui::Button::new(RichText::new("Clear").small().color(text())),
                            )
                            .clicked()
                        {
                            self.log.clear();
                        }
                        if ui
                            .add_enabled(
                                !self.log.is_empty(),
                                egui::Button::new(RichText::new("Copy").small().color(text())),
                            )
                            .clicked()
                        {
                            ui.ctx().copy_text(self.log.join("\n"));
                            self.toast("Log copied to the clipboard.", true);
                        }
                    });
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("log-scroll")
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.log.is_empty() {
                            ui.label(
                                RichText::new("No log messages yet.")
                                    .small()
                                    .color(muted()),
                            );
                        }
                        for line in &self.log {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(line)
                                        .monospace()
                                        .size(12.0)
                                        .color(muted()),
                                )
                                .wrap(),
                            );
                        }
                    });
            });
        if let Some(response) = response {
            let r = response.response.rect;
            if r.width() >= window::LOG_MIN_WIDTH && r.height() >= window::LOG_MIN_HEIGHT {
                let rect = window::Rect::new(r.min.x, r.min.y, r.width(), r.height());
                if self.geometry.log != Some(rect) {
                    self.geometry.log = Some(rect);
                }
            }
        }
        self.show_log = open;
    }

    fn toast_layer(&mut self, ctx: &egui::Context) {
        let Some((text, ok, at)) = self.toast.clone() else {
            return;
        };
        if at.elapsed() > Duration::from_secs(8) {
            self.toast = None;
            return;
        }
        egui::Area::new(egui::Id::unique("artcraft-toast"))
            .anchor(Align2::CENTER_BOTTOM, [0.0, -54.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(if ok {
                        tinted_glass(palette().ok, 0.20, 232)
                    } else {
                        tinted_glass(bad(), 0.20, 232)
                    })
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::symmetric(16, 10))
                    .stroke(Stroke::new(
                        1.0,
                        with_alpha(if ok { palette().ok } else { palette().bad }, 120),
                    ))
                    .shadow(soft_shadow())
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(truncate(&text, 160))
                                .color(if ok { palette().ok } else { palette().bad }),
                        );
                    });
            });
        ctx.request_repaint_after(Duration::from_millis(400));
    }
}

impl HubApp {
    fn save_geometry_on_exit(&mut self) {
        if self.screenshot_path.is_some() {
            return;
        }
        // Take one last reading so a drag right before closing is not lost.
        if self.hypr_active {
            if let Some(state) = window::snapshot() {
                self.apply_window_state(state);
            }
        }
        self.geometry.save(&self.paths);
    }
}

impl eframe::App for HubApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        paint_backdrop(ui.painter(), ui.max_rect());
        let ctx = ui.ctx().clone();
        self.window_focused
            .store(ctx.input(|i| i.focused), Ordering::Relaxed);
        self.drain(&ctx);

        // Geometry reported by the Hyprland helper (Wayland has no native
        // window position, so the helper observes it via hyprctl).
        let hypr_states: Vec<window::WindowState> = self
            .hypr_rx
            .as_ref()
            .map(|rx| rx.try_iter().collect())
            .unwrap_or_default();
        for state in hypr_states {
            self.apply_window_state(state);
        }

        if self.screenshot_path.is_none() {
            if !self.icons_started {
                self.icons_started = true;
                self.spawn_check(&ctx, false);
            }

            // Scheduled periodic release check while the hub is open.
            if self.busy.is_none() {
                let now = Instant::now();
                if now >= self.next_check_at {
                    self.spawn_check(&ctx, true);
                } else {
                    ctx.request_repaint_after(
                        self.next_check_at
                            .saturating_duration_since(now)
                            .min(Duration::from_secs(60)),
                    );
                }
            }
        }

        // Keyboard shortcuts.
        let wants_keyboard = ctx.egui_wants_keyboard_input();
        let mut refresh = false;
        let mut toggle_updates = false;
        let mut toggle_log = false;
        let mut toggle_settings = false;
        let mut focus_search = false;
        let mut close_windows = false;
        let mut filter_set: Option<Filter> = None;
        ctx.input(|i| {
            let ctrl = |key: egui::Key| {
                i.events.iter().any(|event| match event {
                    egui::Event::Key {
                        key: pressed_key,
                        pressed: true,
                        modifiers,
                        ..
                    } => *pressed_key == key && modifiers.ctrl,
                    _ => false,
                })
            };
            if i.key_pressed(egui::Key::F5) || ctrl(egui::Key::R) {
                refresh = true;
            }
            if ctrl(egui::Key::F) {
                focus_search = true;
            }
            if ctrl(egui::Key::U) {
                toggle_updates = true;
            }
            if ctrl(egui::Key::L) {
                toggle_log = true;
            }
            if ctrl(egui::Key::Comma) {
                toggle_settings = true;
            }
            if i.key_pressed(egui::Key::Escape) {
                close_windows = true;
            }
            if !i.modifiers.ctrl && !i.modifiers.alt && !wants_keyboard {
                if i.key_pressed(egui::Key::Num1) {
                    filter_set = Some(Filter::All);
                }
                if i.key_pressed(egui::Key::Num2) {
                    filter_set = Some(Filter::Updates);
                }
                if i.key_pressed(egui::Key::Num3) {
                    filter_set = Some(Filter::Installed);
                }
                if i.key_pressed(egui::Key::Num4) {
                    filter_set = Some(Filter::NotInstalled);
                }
            }
        });
        if refresh {
            self.spawn_check(&ctx, true);
        }
        if focus_search {
            self.focus_search = true;
        }
        if toggle_updates {
            self.show_updates = !self.show_updates;
        }
        if toggle_log {
            self.show_log = !self.show_log;
        }
        if toggle_settings {
            self.view = if self.view == View::Settings {
                View::Apps
            } else {
                View::Settings
            };
        }
        if close_windows {
            self.show_updates = false;
            self.show_log = false;
            self.confirm_uninstall = None;
        }
        if let Some(filter) = filter_set {
            self.filter = filter;
            self.geometry.filter = Some(filter.key().to_string());
        }

        // Reflect pending updates in the window title.
        let updates = self
            .statuses
            .iter()
            .filter(|s| s.update_available)
            .count();
        let title = match updates {
            0 => "ArtCraft Hub".to_string(),
            1 => "ArtCraft Hub – 1 update".to_string(),
            n => format!("ArtCraft Hub – {n} updates"),
        };
        if self.last_title != title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }

        self.top_bar(ui);
        self.bottom_bar(ui);
        self.sidebar(ui);
        self.central(ui);

        self.update_window(&ctx);
        self.uninstall_window(&ctx);
        self.log_window(&ctx);
        self.toast_layer(&ctx);

        if let Some(path) = self.screenshot_path.clone() {
            if !self.screenshot_requested {
                // Let the window map/settle and the layout stabilise first.
                if self.opened_at.elapsed() < Duration::from_millis(700) {
                    ctx.request_repaint_after(Duration::from_millis(80));
                    return;
                }
                self.screenshot_requested = true;
                ctx.request_screenshot(move |image| {
                        let mut rgba = Vec::with_capacity(image.size[0] * image.size[1] * 4);
                        for pixel in &image.pixels {
                            let [r, g, b, a] = pixel.to_srgba_unmultiplied();
                            rgba.extend_from_slice(&[r, g, b, a]);
                        }
                        match image::save_buffer(
                            &path,
                            &rgba,
                            image.size[0] as u32,
                            image.size[1] as u32,
                            image::ColorType::Rgba8,
                        ) {
                            Ok(()) => {
                                eprintln!("Wrote screenshot to {}", path.display());
                                std::process::exit(0);
                            }
                            Err(error) => {
                                eprintln!("Failed to write screenshot: {error}");
                                std::process::exit(1);
                            }
                        }
                    });
            }
            return;
        }

        // Wait briefly before recording geometry: the OS/compositor may
        // report transient sizes while initial placement, the maximized state
        // or DPI scaling settles. Saving those would replay as odd resizing
        // on the next launch.
        if !self.hypr_active && self.opened_at.elapsed() >= Duration::from_millis(800) {
            self.capture_geometry(&ctx);
        }
        self.persist_geometry(&ctx);
    }

    #[cfg(not(target_os = "windows"))]
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_geometry_on_exit();
    }

    #[cfg(target_os = "windows")]
    fn on_exit(&mut self) {
        self.save_geometry_on_exit();
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Deterministic demo data used by `--screenshot` so README screenshots are
/// reproducible without network access or local installation state.
fn demo_statuses() -> Vec<AppStatus> {
    const PHOTO_SHA: &str =
        "b4fe2594df1481a3c2d4e6f8091a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c";
    const SUMS_SHA: &str =
        "9e3f1a2b4c5d6e7f80112233445566778899aabbccddeeff0011223344556677";
    const NOTES: &str = r#"## What's Changed

- Smaller app icon tiles and smoother scaling on high-DPI displays.
- Faster background release checks with fewer GitHub API calls.
- SHA-256 checksum and VirusTotal verification remain mandatory.

[Full Changelog](https://github.com/storytold/photocraft/compare/v0.24.5...v0.24.6)
"#;
    let versions: [(&str, &str); 16] = [
        ("photocraft", "0.24.6"),
        ("vectorcraft", "0.12.2"),
        ("filmcraft", "0.9.1"),
        ("lightcraft", "0.7.4"),
        ("pdfcraft", "0.6.0"),
        ("effectcraft", "0.11.0"),
        ("anicraft", "0.8.3"),
        ("designcraft", "0.7.2"),
        ("figcraft", "0.5.0"),
        ("texturecraft", "0.4.1"),
        ("materialcraft", "0.3.2"),
        ("wordcraft", "0.6.4"),
        ("soundcraft", "0.5.1"),
        ("deckcraft", "0.4.0"),
        ("cadcraft", "0.3.1"),
        ("gridcraft", "0.8.0"),
    ];
    catalog::SUITE
        .iter()
        .map(|app| {
            let version = versions
                .iter()
                .find(|(id, _)| *id == app.id)
                .map(|(_, v)| *v)
                .unwrap_or("1.0.0");
            let photo = app.id == "photocraft";
            let plan = photo.then(|| ReleasePlan {
                app_id: app.id.to_string(),
                tag: "v0.24.6".to_string(),
                version: "0.24.6".to_string(),
                asset_name: "photocraft-0.24.6-linux-x86_64.tar.gz".to_string(),
                asset_url: "https://github.com/storytold/photocraft/releases/download/v0.24.6/photocraft-0.24.6-linux-x86_64.tar.gz".to_string(),
                asset_size: 208_247_193,
                sha256: PHOTO_SHA.to_string(),
                sums_sha256: Some(SUMS_SHA.to_string()),
                api_sha256: Some(PHOTO_SHA.to_string()),
                release_url: "https://github.com/storytold/photocraft/releases/tag/v0.24.6".to_string(),
                published_at: Some(1_796_860_800),
                notes: NOTES.to_string(),
                prerelease: false,
            });
            AppStatus {
                id: app.id.to_string(),
                name: app.name.to_string(),
                tagline: app.tagline.to_string(),
                color: app.color,
                installed_version: Some(version.to_string()),
                latest_version: Some(version.to_string()),
                latest_tag: Some(format!("v{version}")),
                latest_sha256: photo.then(|| PHOTO_SHA.to_string()),
                update_available: false,
                not_installed: false,
                pinned: false,
                pinned_tag: None,
                skipped: false,
                rollback_version: photo.then(|| "0.24.3".to_string()),
                versions: if photo {
                    vec!["0.24.6".to_string(), "0.24.3".to_string()]
                } else {
                    vec![version.to_string()]
                },
                error: None,
                plan,
            }
        })
        .collect()
}

fn demo_vt_cache() -> VtCache {
    let mut cache = VtCache::default();
    let sha = "b4fe2594df1481a3c2d4e6f8091a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c";
    cache.entries.insert(
        sha.to_string(),
        vt::VtResult {
            sha256: sha.to_string(),
            verdict: vt::Verdict::Clean,
            stats: vt::Stats {
                malicious: 0,
                suspicious: 0,
                harmless: 56,
                undetected: 16,
                timeout: 0,
            },
            checked_at: 1_796_981_400,
            source: "file-report".to_string(),
            detail: "0 of 72 engines detected this file".to_string(),
            url: None,
        },
    );
    cache
}

fn check_interval(cfg: &Config) -> Duration {
    Duration::from_secs(cfg.check_interval_minutes.clamp(1, 24 * 60) * 60)
}

/// Best-effort desktop notification for newly discovered updates.
fn send_desktop_notification(title: &str, body: &str) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let script = "Add-Type -AssemblyName System.Windows.Forms; Add-Type -AssemblyName System.Drawing; $n = New-Object System.Windows.Forms.NotifyIcon; $n.Icon = [System.Drawing.SystemIcons]::Information; $n.BalloonTipTitle = $env:ARTCRAFT_HUB_TITLE; $n.BalloonTipText = $env:ARTCRAFT_HUB_BODY; $n.Visible = $true; $n.ShowBalloonTip(5000); Start-Sleep -Seconds 6; $n.Dispose()";
        let _ = std::process::Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", script])
            .env("ARTCRAFT_HUB_TITLE", title)
            .env("ARTCRAFT_HUB_BODY", body)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = std::process::Command::new("notify-send")
            .args(["--app-name=ArtCraft Hub", title, body])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

fn row(ui: &mut egui::Ui, label: &str, value: &str, color: Color32) {
    ui.label(RichText::new(label).color(muted()));
    ui.label(RichText::new(value).color(color));
    ui.end_row();
}

/// Gap between cards, both horizontally and vertically.
const CARD_GAP: f32 = 14.0;

#[derive(Clone, Copy)]
enum SettingsCard {
    VirusTotal,
    GitHub,
    Behaviour,
    Advanced,
}

/// Picks how many equal-width masonry columns fit in `available_width`.
fn masonry_columns(available_width: f32, min_column_width: f32, max_columns: usize) -> usize {
    let columns =
        ((available_width + CARD_GAP) / (min_column_width + CARD_GAP)).floor() as usize;
    columns.clamp(1, max_columns.max(1))
}

/// Adds exactly the remaining space needed to reach `CARD_GAP` after a widget
/// (egui has already inserted `item_spacing.y` after the previous widget).
fn card_gap(ui: &mut egui::Ui) {
    let extra = (CARD_GAP - ui.spacing().item_spacing.y).max(0.0);
    if extra > 0.0 {
        ui.add_space(extra);
    }
}

/// Like `ui.columns`, but with `CARD_GAP` between columns and normal inner
/// item spacing inside each column (so card contents stay compact).
fn card_columns(
    ui: &mut egui::Ui,
    columns: usize,
    add_contents: impl FnOnce(&mut [egui::Ui]),
) {
    let spacing = ui.spacing().item_spacing;
    ui.spacing_mut().item_spacing.x = CARD_GAP;
    ui.columns(columns, |cols| {
        for col in cols.iter_mut() {
            col.spacing_mut().item_spacing.x = spacing.x;
        }
        add_contents(cols);
    });
    ui.spacing_mut().item_spacing = spacing;
}

/// Packs cards into columns, always adding the next card to the currently
/// shortest column (`weight` is an estimated card height; the exact text
/// wrapping may differ slightly, which only shifts the balance a little).
fn masonry_assign<T: Copy>(order: &[(T, f32)], columns: usize) -> Vec<Vec<T>> {
    let columns = columns.max(1);
    let mut heights = vec![0.0f32; columns];
    let mut buckets: Vec<Vec<T>> = (0..columns).map(|_| Vec::new()).collect();
    for &(card, weight) in order {
        let column = heights
            .iter()
            .enumerate()
            .min_by(|(i, a), (j, b)| a.total_cmp(b).then_with(|| i.cmp(j)))
            .map(|(index, _)| index)
            .unwrap_or(0);
        heights[column] += weight + CARD_GAP;
        buckets[column].push(card);
    }
    buckets
}

/// Renders equal-width columns whose cards keep their natural heights, like a
/// masonry grid. Cards should stretch to the column width themselves.
fn masonry_grid<T: Copy>(
    ui: &mut egui::Ui,
    buckets: &[Vec<T>],
    mut add_card: impl FnMut(&mut egui::Ui, T),
) {
    let columns = buckets.len().max(1);
    card_columns(ui, columns, |cols| {
        for (col, cards) in cols.iter_mut().zip(buckets.iter()) {
            col.vertical(|ui| {
                for (index, &card) in cards.iter().enumerate() {
                    if index > 0 {
                        card_gap(ui);
                    }
                    add_card(ui, card);
                }
            });
        }
    });
}

/// Pill-style header tab. Returns true when clicked.
fn nav_tab(ui: &mut egui::Ui, label: &str, active: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(88.0, 32.0), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), active, label)
    });
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, CornerRadius::same(10), palette().tab_active);
        painter.rect_stroke(
            rect,
            CornerRadius::same(10),
            Stroke::new(1.0, border()),
            egui::StrokeKind::Inside,
        );
    } else if response.hovered() {
        painter.rect_filled(rect, CornerRadius::same(10), card_hover());
        painter.rect_stroke(
            rect,
            CornerRadius::same(10),
            Stroke::new(1.0, border()),
            egui::StrokeKind::Inside,
        );
    }
    let font = egui::TextStyle::Button.resolve(ui.style());
    let color = if active || response.hovered() {
        text()
    } else {
        muted()
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font,
        color,
    );
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            CornerRadius::same(10),
            Stroke::new(2.0, accent()),
            egui::StrokeKind::Inside,
        );
    }
    response.clicked()
}

/// Compact sidebar filter chip with a count. Returns true when clicked.
fn filter_chip(ui: &mut egui::Ui, label: &str, active: bool) -> bool {
    let measure = ui
        .painter()
        .layout_no_wrap(label.to_string(), FontId::proportional(12.0), Color32::WHITE);
    let size = Vec2::new(measure.size().x + 18.0, 26.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), active, label)
    });
    let painter = ui.painter();
    let (fill, text_color, stroke) = if active {
        (
            palette().chip_active,
            accent(),
            Stroke::new(1.0, with_alpha(accent(), 140)),
        )
    } else if response.hovered() {
        (
            palette().chip_hover,
            text(),
            Stroke::new(1.0, border()),
        )
    } else {
        (
            palette().chip,
            muted(),
            Stroke::new(1.0, border()),
        )
    };
    painter.rect_filled(rect, CornerRadius::same(13), fill);
    if stroke != Stroke::NONE {
        painter.rect_stroke(rect, CornerRadius::same(13), stroke, egui::StrokeKind::Inside);
    }
    let galley = painter.layout_no_wrap(label.to_string(), FontId::proportional(12.0), text_color);
    painter.galley(rect.center() - galley.size() / 2.0, galley, Color32::WHITE);
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            CornerRadius::same(13),
            Stroke::new(2.0, accent()),
            egui::StrokeKind::Inside,
        );
    }
    response.clicked()
}

fn updates_label(count: usize) -> String {
    if count == 1 {
        "1 update".to_string()
    } else {
        format!("{count} updates")
    }
}

/// Short status label shown next to the selected app's name.
fn status_pill(status: &AppStatus) -> (&'static str, Color32) {
    if status.pinned {
        ("Pinned", accent())
    } else if status.skipped {
        ("Skipped", muted())
    } else if status.update_available {
        ("Update available", warn())
    } else if status.installed_version.is_some() {
        ("Installed", ok())
    } else if status.latest_version.is_some() {
        ("Not installed", muted())
    } else {
        ("Unknown", muted())
    }
}

fn status_badge(ui: &mut egui::Ui, label: &str, color: Color32) {
    let fill = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 40);
    let stroke = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 112);
    egui::Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(20))
        .inner_margin(Margin::symmetric(10, 4))
        .stroke(Stroke::new(1.0, stroke))
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(11.5).strong().color(color));
        });
}

/// Small pill used for channel markers next to names/versions.
fn mini_badge(ui: &mut egui::Ui, label: &str, color: Color32) {
    let fill = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 36);
    let stroke = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 108);
    egui::Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(6, 2))
        .stroke(Stroke::new(1.0, stroke))
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(10.0).strong().color(color));
        });
}

/// Channel badge for the latest known release: Stable, Beta or Pre-release.
fn release_channel_badge(status: &AppStatus) -> Option<(&'static str, Color32)> {
    let tag = status.latest_tag.as_deref()?;
    let flagged_pre = status.plan.as_ref().is_some_and(|plan| plan.prerelease);
    Some(match ReleaseVersion::parse(tag).channel() {
        ReleaseChannel::Beta => ("Beta", warn()),
        ReleaseChannel::Stable if !flagged_pre => ("Stable", ok()),
        _ => ("Pre-release", warn()),
    })
}

fn info_line(ui: &mut egui::Ui, color: Color32, text: &str) {
    ui.horizontal_wrapped(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 3.0, color);
        ui.label(RichText::new(text).small().color(muted()));
    });
}

/// Small Markdown renderer for GitHub release notes: headings, bullets,
/// inline code, bold/italic and `[text](url)` links (shown as styled text),
/// plus fenced code blocks. Deliberately dependency-free.
fn markdown_notes_ui(ui: &mut egui::Ui, notes: &str) {
    let max_width = ui.available_width();
    let mut in_code = false;
    let mut first = true;
    for raw in notes.lines() {
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            let job = markdown_job(line, 11.5, false, Color32::from_gray(210), max_width, true);
            ui.add(egui::Label::new(job).wrap());
            first = false;
            continue;
        }
        if trimmed.is_empty() {
            if !first {
                ui.add_space(4.0);
            }
            continue;
        }
        if is_markdown_rule(trimmed) {
            ui.separator();
            first = false;
            continue;
        }
        if let Some((level, title)) = markdown_heading(trimmed) {
            if !first {
                ui.add_space(5.0);
            }
            let size = match level {
                1 => 15.5,
                2 => 14.0,
                _ => 13.0,
            };
            let job = markdown_job(title, size, true, text(), max_width, false);
            ui.add(egui::Label::new(job).wrap());
            first = false;
            continue;
        }
        let content = if let Some(rest) = stripped_list_item(trimmed) {
            format!("– {rest}")
        } else if let Some(rest) = trimmed.strip_prefix("> ") {
            format!("│ {rest}")
        } else {
            trimmed.to_string()
        };
        let job = markdown_job(&content, 12.5, false, muted(), max_width, false);
        ui.add(egui::Label::new(job).wrap());
        first = false;
    }
}

fn is_markdown_rule(line: &str) -> bool {
    let t = line.trim();
    t.len() >= 3 && (t.chars().all(|c| c == '-') || t.chars().all(|c| c == '*') || t.chars().all(|c| c == '_'))
}

fn markdown_heading(line: &str) -> Option<(usize, &str)> {
    let hashes = line.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&hashes) {
        let rest = line[hashes..].trim_start();
        if line[hashes..].starts_with(' ') || line[hashes..].is_empty() {
            return Some((hashes, rest));
        }
    }
    None
}

fn stripped_list_item(line: &str) -> Option<&str> {
    for marker in ["- ", "* ", "+ "] {
        if let Some(rest) = line.strip_prefix(marker) {
            return Some(rest);
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn markdown_job(
    text: &str,
    size: f32,
    heading: bool,
    color: Color32,
    max_width: f32,
    code_block: bool,
) -> egui::text::LayoutJob {
    use egui::text::{LayoutJob, TextFormat};

    fn flush(
        job: &mut LayoutJob,
        plain: &mut String,
        size: f32,
        color: Color32,
        bold: bool,
        italic: bool,
        code: bool,
        code_block: bool,
    ) {
        if plain.is_empty() {
            return;
        }
        let font_id = if code || code_block {
            FontId::monospace((size - 0.5).max(10.0))
        } else {
            FontId::proportional(size)
        };
        job.append(
            plain,
            0.0,
            TextFormat {
                font_id,
                color,
                italics: italic,
                underline: if code && !code_block {
                    Stroke::new(1.0, color.linear_multiply(0.7))
                } else {
                    Stroke::NONE
                },
                ..Default::default()
            },
        );
        plain.clear();
        let _ = bold;
    }

    let mut job = LayoutJob::default();
    job.wrap.max_width = max_width;
    if code_block {
        job.append(
            text,
            0.0,
            TextFormat {
                font_id: FontId::monospace(size),
                color,
                ..Default::default()
            },
        );
        return job;
    }

    let bytes = text.as_bytes();
    let mut plain = String::new();
    let mut bold = heading;
    let mut italic = false;
    let mut code = false;
    let mut i = 0;
    while i < bytes.len() {
        let rest = &text[i..];
        if rest.starts_with("**") {
            flush(&mut job, &mut plain, size, color, bold, italic, code, false);
            bold = !bold;
            i += 2;
            continue;
        }
        if rest.starts_with('`') {
            flush(&mut job, &mut plain, size, color, bold, italic, code, false);
            code = !code;
            i += 1;
            continue;
        }
        if rest.starts_with('[') {
            if let Some(close) = rest.find("](") {
                let after = &rest[close + 2..];
                if let Some(end) = after.find(')') {
                    flush(&mut job, &mut plain, size, color, bold, italic, code, false);
                    let label = &rest[1..close];
                    let url = &after[..end];
                    let mut label_text = label.to_string();
                    if label_text == url {
                        label_text = url.to_string();
                    }
                    job.append(
                        &label_text,
                        0.0,
                        TextFormat {
                            font_id: FontId::proportional(size),
                            color: accent(),
                            underline: Stroke::new(1.0, accent()),
                            italics: italic,
                            ..Default::default()
                        },
                    );
                    i += close + 2 + end + 1;
                    continue;
                }
            }
        }
        if rest.starts_with('*') && !code {
            flush(&mut job, &mut plain, size, color, bold, italic, code, false);
            italic = !italic;
            i += 1;
            continue;
        }
        let ch = rest.chars().next().unwrap();
        plain.push(ch);
        i += ch.len_utf8();
    }
    flush(&mut job, &mut plain, size, color, bold, italic, code, false);
    job
}

fn format_size(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let bytes = bytes as f64;
    if bytes >= MB {
        format!("{:.1} MB", bytes / MB)
    } else {
        format!("{:.0} KB", bytes / 1024.0)
    }
}

/// Formats a Unix timestamp as a UTC date (`YYYY-MM-DD`). The project avoids
/// a full date/time dependency, so the civil-date conversion is done locally.
fn format_date(unix: i64) -> String {
    let (year, month, day) = civil_from_days(unix.div_euclid(86_400));
    format!("{year:04}-{month:02}-{day:02}")
}

/// Howard Hinnant's `civil_from_days` algorithm.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { year + 1 } else { year }, month as u32, day as u32)
}

fn check_line(ui: &mut egui::Ui, ok: bool, text: &str) {
    ui.horizontal_wrapped(|ui| {
        status_glyph(ui, ok);
        ui.label(RichText::new(text).small().color(muted()));
    });
}

/// Small upward arrow for "update available". Drawn with the painter because the
/// bundled egui fonts do not contain U+25CF (●) and render it as a tofu box.
fn update_glyph(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let color = warn();
    let stroke = Stroke::new(2.0, color);
    let c = rect.center();
    painter.line_segment([c + Vec2::new(0.0, 5.0), c + Vec2::new(0.0, -5.0)], stroke);
    painter.line_segment([c + Vec2::new(-4.0, -1.0), c + Vec2::new(0.0, -5.0)], stroke);
    painter.line_segment([c + Vec2::new(4.0, -1.0), c + Vec2::new(0.0, -5.0)], stroke);
}

fn status_glyph(ui: &mut egui::Ui, ok: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let color = if ok { palette().ok } else { palette().bad };
    let c = rect.center();
    painter.circle_filled(c, 7.0, with_alpha(color, 44));
    if ok {
        painter.line_segment([c + Vec2::new(-4.0, 0.5), c + Vec2::new(-1.2, 3.5)], Stroke::new(1.8, color));
        painter.line_segment([c + Vec2::new(-1.2, 3.5), c + Vec2::new(4.2, -3.0)], Stroke::new(1.8, color));
    } else {
        painter.line_segment([c + Vec2::new(-3.4, -3.4), c + Vec2::new(3.4, 3.4)], Stroke::new(1.8, color));
        painter.line_segment([c + Vec2::new(-3.4, 3.4), c + Vec2::new(3.4, -3.4)], Stroke::new(1.8, color));
    }
}

fn matches_filter(status: &AppStatus, filter: Filter) -> bool {
    match filter {
        Filter::All => true,
        Filter::Updates => status.update_available,
        Filter::Installed => status.installed_version.is_some(),
        Filter::NotInstalled => status.installed_version.is_none(),
    }
}

fn side_status(status: &AppStatus) -> (String, Color32) {
    if status.pinned {
        return (
            format!(
                "Pinned to {}",
                status.pinned_tag.as_deref().unwrap_or("?")
            ),
            accent(),
        );
    }
    if status.skipped {
        return ("Latest release skipped".into(), muted());
    }
    let beta_suffix = if status
        .latest_tag
        .as_deref()
        .is_some_and(|tag| ReleaseVersion::parse(tag).channel() == ReleaseChannel::Beta)
    {
        " · beta"
    } else {
        ""
    };
    if status.update_available {
        (
            format!(
                "Update {} to {}{beta_suffix}",
                status.installed_version.as_deref().unwrap_or("?"),
                status.latest_version.as_deref().unwrap_or("?")
            ),
            warn(),
        )
    } else if let Some(version) = &status.installed_version {
        (format!("Installed {version}{beta_suffix}"), ok())
    } else if let Some(error) = &status.error {
        if error.contains("No release") {
            ("No release yet".into(), muted())
        } else {
            ("Check failed".into(), muted())
        }
    } else if let Some(latest) = &status.latest_version {
        (format!("Not installed · {latest}{beta_suffix}"), muted())
    } else {
        ("Unknown".into(), muted())
    }
}

/// Replaces glyphs that egui's bundled proportional fonts lack. U+2192 (→) is
/// only present in the monospace fallback, so it renders as a box in labels.
fn gui_text(text: String) -> String {
    text.replace('→', "->")
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    text.chars()
        .take(max.saturating_sub(1))
        .collect::<String>()
        + "…"
}

fn open_url(url: &str) {
    #[cfg(target_os = "windows")]
    {
        if url.starts_with("https://") {
            let _ = std::process::Command::new("cmd")
                .args(["/C", "start", "", url])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
            return;
        }
        if let Some(path) = url.strip_prefix("file://") {
            let _ = std::process::Command::new("explorer")
                .arg(path)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
            return;
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if url.starts_with("https://") || url.starts_with("file://") {
            let _ = std::process::Command::new("xdg-open")
                .arg(url)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
        }
    }
}

/// High-quality icon resampling for egui's texture pipeline.
///
/// Resamples in premultiplied-alpha float space with Lanczos3 so transparent
/// edges don't pick up dark halos, then converts back to straight-alpha u8
/// for `ColorImage`. Rendering the result at the target physical pixel size
/// avoids the aliasing/jagged edges caused by GPU minification without mipmaps.
fn icon_color_image(image: &image::DynamicImage, pixels: u32) -> egui::ColorImage {
    let rgba = image.to_rgba32f();
    let premult = image::ImageBuffer::from_fn(rgba.width(), rgba.height(), |x, y| {
        let p = rgba.get_pixel(x, y);
        let a = p[3].clamp(0.0, 1.0);
        image::Rgba([
            p[0].clamp(0.0, 1.0) * a,
            p[1].clamp(0.0, 1.0) * a,
            p[2].clamp(0.0, 1.0) * a,
            a,
        ])
    });
    let resized = image::imageops::resize(
        &premult,
        pixels,
        pixels,
        image::imageops::FilterType::Lanczos3,
    );
    let mut raw = Vec::with_capacity((pixels * pixels * 4) as usize);
    for p in resized.pixels() {
        let a = p[3].clamp(0.0, 1.0);
        let (r, g, b) = if a > 0.0 {
            (
                p[0].clamp(0.0, 1.0) / a,
                p[1].clamp(0.0, 1.0) / a,
                p[2].clamp(0.0, 1.0) / a,
            )
        } else {
            (0.0, 0.0, 0.0)
        };
        raw.extend_from_slice(&[
            (r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (b.clamp(0.0, 1.0) * 255.0).round() as u8,
            (a * 255.0).round() as u8,
        ]);
    }
    egui::ColorImage::from_rgba_unmultiplied([pixels as usize, pixels as usize], &raw)
}

/// Returns the icon bytes embedded in the binary (padding-free WebP, converted
/// to PNG at build time). These are always available, even offline.
fn embedded_icon(id: &str) -> Option<&'static [u8]> {
    match id {
        "photocraft" => Some(include_bytes!("../../../assets/icons/photocraft.png")),
        "vectorcraft" => Some(include_bytes!("../../../assets/icons/vectorcraft.png")),
        "filmcraft" => Some(include_bytes!("../../../assets/icons/filmcraft.png")),
        "lightcraft" => Some(include_bytes!("../../../assets/icons/lightcraft.png")),
        "pdfcraft" => Some(include_bytes!("../../../assets/icons/pdfcraft.png")),
        "effectcraft" => Some(include_bytes!("../../../assets/icons/effectcraft.png")),
        "anicraft" => Some(include_bytes!("../../../assets/icons/anicraft.png")),
        "designcraft" => Some(include_bytes!("../../../assets/icons/designcraft.png")),
        "figcraft" => Some(include_bytes!("../../../assets/icons/figcraft.png")),
        "texturecraft" => Some(include_bytes!("../../../assets/icons/texturecraft.png")),
        "materialcraft" => Some(include_bytes!("../../../assets/icons/materialcraft.png")),
        "wordcraft" => Some(include_bytes!("../../../assets/icons/wordcraft.png")),
        "soundcraft" => Some(include_bytes!("../../../assets/icons/soundcraft.png")),
        "deckcraft" => Some(include_bytes!("../../../assets/icons/deckcraft.png")),
        "cadcraft" => Some(include_bytes!("../../../assets/icons/cadcraft.png")),
        "gridcraft" => Some(include_bytes!("../../../assets/icons/gridcraft.png")),
        _ => None,
    }
}

/// Finds an icon that is already on disk: installed hicolor theme, the app's
/// version directory, or the hub's own cache.
fn local_icon(paths: &Paths, id: &str, bundle: &str) -> Option<PathBuf> {
    // Prefer the padding-free cached WebP (saved as PNG) over the hicolor PNGs.
    let cached = paths.icon_cache_dir().join(format!("{id}.png"));
    if cached.is_file() {
        return Some(cached);
    }
    let sizes = ["1024x1024", "512x512", "256x256", "128x128", "64x64"];
    for size in sizes {
        let candidate = paths
            .icons_dir
            .join("hicolor")
            .join(size)
            .join("apps")
            .join(format!("{bundle}.png"));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let root = paths.app_dir(id);
    let mut versions: Vec<PathBuf> = std::fs::read_dir(&root)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    versions.sort();
    versions.reverse();
    for version in versions {
        for size in sizes {
            let candidate = version
                .join("share/icons/hicolor")
                .join(size)
                .join("apps")
                .join(format!("{bundle}.png"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_dates_in_utc() {
        assert_eq!(format_date(0), "1970-01-01");
        assert_eq!(format_date(1_791_540_000), "2026-10-09");
    }

    #[test]
    fn formats_download_sizes() {
        assert_eq!(format_size(512 * 1024), "512 KB");
        assert_eq!(format_size(5 * 1024 * 1024), "5.0 MB");
    }

    #[test]
    fn masonry_column_counts_follow_width() {
        assert_eq!(masonry_columns(500.0, 320.0, 3), 1);
        assert_eq!(masonry_columns(700.0, 320.0, 3), 2);
        assert_eq!(masonry_columns(1000.0, 320.0, 3), 3);
        assert_eq!(masonry_columns(1500.0, 300.0, 4), 4);
    }

    #[test]
    fn masonry_packs_shortest_column_first() {
        let buckets = masonry_assign(
            &[('a', 130.0), ('b', 120.0), ('c', 250.0), ('d', 270.0)],
            2,
        );
        assert_eq!(buckets[0], vec!['a', 'd']);
        assert_eq!(buckets[1], vec!['b', 'c']);
    }

    #[test]
    fn parses_markdown_headings_bullets_and_rules() {
        assert_eq!(markdown_heading("## What's Changed"), Some((2, "What's Changed")));
        assert_eq!(markdown_heading("### Fixes"), Some((3, "Fixes")));
        assert_eq!(markdown_heading("#hashtag"), None);
        assert_eq!(stripped_list_item("* item"), Some("item"));
        assert_eq!(stripped_list_item("- item"), Some("item"));
        assert_eq!(stripped_list_item("+ item"), Some("item"));
        assert_eq!(stripped_list_item("plain"), None);
        assert!(is_markdown_rule("---"));
        assert!(!is_markdown_rule("--"));
    }

    #[test]
    fn icon_resampling_produces_requested_size() {
        let source = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            64,
            64,
            image::Rgba([200, 40, 20, 255]),
        ));
        let icon = icon_color_image(&source, 23);
        assert_eq!(icon.size, [23, 23]);
        assert!(icon.pixels.iter().all(|p| p.a() == 255));
    }

    #[test]
    fn demo_statuses_are_consistent_for_screenshots() {
        let statuses = demo_statuses();
        assert_eq!(statuses.len(), 16);
        assert!(statuses.iter().all(|s| s.installed_version.is_some()));
        let photo = statuses.iter().find(|s| s.id == "photocraft").unwrap();
        assert_eq!(photo.installed_version.as_deref(), Some("0.24.6"));
        assert_eq!(
            photo.versions,
            vec!["0.24.6".to_string(), "0.24.3".to_string()]
        );
        let plan = photo.plan.as_ref().unwrap();
        assert_eq!(plan.sha256.len(), 64);
        assert!(plan.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(plan.api_sha256.as_deref(), Some(plan.sha256.as_str()));
        assert_eq!(demo_vt_cache().entries.len(), 1);
    }

    #[test]
    fn glass_palette_stays_legible_for_dark_and_light_themes() {
        let contrast = |a: Color32, b: Color32| {
            let la = relative_luminance([a.r(), a.g(), a.b()]);
            let lb = relative_luminance([b.r(), b.g(), b.b()]);
            (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
        };

        let dark = Palette::from_theme(&Theme::default());
        assert!(dark.dark);
        assert!(contrast(dark.on_accent, dark.accent) >= 4.5);
        for surface in [dark.panel, dark.card, dark.row, dark.input, dark.primary] {
            assert!(surface.a() < 255, "glass surface should be translucent");
        }

        let light_theme = Theme::from_toml(
            "mode = \"light\"\nbackground = \"#eff1f5\"\nforeground = \"#4c4f69\"\naccent = \"#8839ef\"\ndark_background = \"#e6e9ef\"\nlighter_background = \"#ffffff\"\ngreen = \"#40a02b\"\nyellow = \"#fe640b\"\nred = \"#d20f39\"\n",
            Some("catppuccin-latte".into()),
        );
        let light = Palette::from_theme(&light_theme);
        assert!(!light.dark);
        assert!(contrast(light.on_accent, light.accent) >= 4.5);
        let [cr, cg, cb, ca] = light.card.to_srgba_unmultiplied();
        let card_over_bg = mix_color(light.bg, Color32::from_rgb(cr, cg, cb), ca as f32 / 255.0);
        assert!(contrast(light.text, card_over_bg) >= 7.0);

        // Bright and dark accents both pick the higher-contrast label colour.
        for accent in ["#40d0b4", "#8839ef", "#facc15", "#1e3a8a"] {
            let theme =
                Theme::from_toml(&format!("mode = \"dark\"\naccent = \"{accent}\"\n"), None);
            let palette = Palette::from_theme(&theme);
            assert!(
                contrast(palette.on_accent, palette.accent) >= 4.5,
                "accent {accent} has too little button-label contrast"
            );
        }
    }
}
