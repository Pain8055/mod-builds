//! Starling FPS Boost — client-only Android performance & Safe Chunks mod for Starling 0.9.2.
//!
//! Uses only real, documented `sunrise-mod-api` controls (`RenderControlsChange`,
//! `VanillaVideoOptionsChange`, `set_session_clouds`, `framerate_limit`, and
//! `client_frame_stats`). Works in singleplayer and on any multiplayer server with zero
//! server install and zero packets sent.

#![deny(unsafe_code)]

use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use mod_api::text::TextClick;
use mod_api::{
    self, ClientFrameStats, ClientGraphicsOptions, ClientHost, ClientTickPreEvent, CloudStatus,
    Command, CommandArgumentValue, CommandInvocation, EntityCullingOption, FramerateLimitEvent,
    GpuCullingOption, Hooks, Host, LeafCullingOption, ParticleCullingOption,
    RegisterClientCommandsEvent, Registrar, RegistrationContext, RenderControlsChange,
    RenderControlsState, SettingError, SettingKey, SettingSpec, Text, TextHover,
    VanillaVideoOptionsChange,
};

const CAT_GENERAL: &str = "starling_fps_boost.settings.general";

const GOLD: &str = "gold";
const AQUA: &str = "aqua";
const GREEN: &str = "green";
const YELLOW: &str = "yellow";
const GRAY: &str = "gray";
const RED: &str = "red";
const WHITE: &str = "white";

const UNLIMITED_FPS: i32 = 260;

static PLAYER_CAP: AtomicI32 = AtomicI32::new(0);
static BEST_FPS: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Preset {
    Off = 0,
    Balanced = 1,
    MaxFps = 2,
    SafeChunks = 3,
}

impl Preset {
    fn from_choice(choice: u32) -> Self {
        match choice {
            1 => Self::Balanced,
            2 => Self::MaxFps,
            3 => Self::SafeChunks,
            _ => Self::Off,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Balanced => "Balanced",
            Self::MaxFps => "Max FPS",
            Self::SafeChunks => "Safe Chunks",
        }
    }
}

#[derive(Default)]
struct RuntimeState {
    /// Original renderer state saved right before the first preset runs.
    original: Option<RenderControlsState>,
    /// Override set via `/fps balanced|max|safe|off` (takes precedence over menu until menu changes).
    cmd_preset: Option<Preset>,
    /// Last preset choice read from Options -> Mods so flipping it clears `cmd_preset`.
    last_menu_preset: Option<u32>,
    /// Last applied preset + resolution scale signature.
    applied_sig: Option<(Preset, u16)>,
    /// Override set via `/fps cap on|off`.
    cmd_lift_cap: Option<bool>,
    last_menu_lift: Option<bool>,
    /// Override set via `/fps hud on|off`.
    cmd_hud: Option<bool>,
    last_menu_hud: Option<bool>,
    /// Override set via `/fps scale <n>`.
    cmd_scale: Option<u16>,
    last_menu_scale: Option<u16>,
    /// Tick counter for periodic settings sync & 1 Hz HUD update.
    ticks: u64,
    /// Last FPS readout shown.
    last_fps: u32,
    last_frame_ms: f32,
}

#[derive(Default)]
struct StarlingFpsBoost {
    preset: OnceLock<SettingKey>,
    lift_cap: OnceLock<SettingKey>,
    res_scale: OnceLock<SettingKey>,
    fps_hud: OnceLock<SettingKey>,
    state: std::sync::Arc<Mutex<RuntimeState>>,
}

fn remember(slot: &OnceLock<SettingKey>, registered: Result<SettingKey, SettingError>) {
    if let Ok(key) = registered {
        let _ = slot.set(key);
    }
}

fn lit(text: impl Into<String>) -> Text {
    Text::literal(text.into())
}

fn colored(mut text: Text, color: &str) -> Text {
    text.style.color = Some(color.to_string());
    text
}

fn bold(mut text: Text, color: &str) -> Text {
    text.style.color = Some(color.to_string());
    text.style.bold = Some(true);
    text
}

fn button(label: &str, command: &str, color: &str) -> Text {
    let mut text = lit(format!("[{label}]"));
    text.style.color = Some(color.to_string());
    text.style.bold = Some(true);
    text.style.click = Some(TextClick::RunCommand(command.to_string()));
    text.style.hover = Some(TextHover::Text(Box::new(lit(command.to_string()))));
    text
}

fn join_buttons(items: &[(&str, &str, &str)]) -> Text {
    let mut line = lit("");
    for (i, (label, cmd, color)) in items.iter().enumerate() {
        if i > 0 {
            line = line.append(lit(" "));
        }
        line = line.append(button(label, cmd, color));
    }
    line
}

fn lock(m: &Mutex<RuntimeState>) -> std::sync::MutexGuard<'_, RuntimeState> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Pure helper: converts the player's `max_fps` option into a positive frame cap (260 = unlimited).
fn ceiling_from_setting(max_fps: u32) -> i32 {
    if max_fps == 0 || max_fps >= UNLIMITED_FPS as u32 {
        UNLIMITED_FPS
    } else {
        max_fps as i32
    }
}

/// Pure helper: only lift positive limits that sit below the player's own Max Framerate.
/// Leaves `0` (skipped frame) and negative/equal/higher values untouched.
fn lifts_the_cap(current_limit: i32, player_cap: i32) -> bool {
    current_limit > 0 && player_cap > current_limit && current_limit >= 60
}

fn whole_fps(stats: Option<ClientFrameStats>) -> Option<u32> {
    let fps = stats?.fps;
    if fps.is_finite() && fps >= 1.0 {
        Some(fps as u32)
    } else {
        None
    }
}

fn clamp_scale(v: i32) -> u16 {
    v.clamp(50, 100) as u16
}

fn clamp_dist(v: i32) -> u8 {
    v.clamp(2, 32) as u8
}

/// Builds the sparse `RenderControlsChange` for a preset (never touches unrelated HDR/audio fields).
fn preset_change(preset: Preset, res_scale: u16, original: Option<&RenderControlsState>) -> RenderControlsChange {
    let scale = clamp_scale(res_scale as i32);
    match preset {
        Preset::Off => {
            let mut change = RenderControlsChange::default();
            if let Some(o) = original {
                change.sky = Some(o.sky);
                change.fog = Some(o.fog);
                change.weather = Some(o.weather);
                change.animated_textures = Some(o.animated_textures);
                change.resolution_scale = Some(o.resolution_scale);
                change.chunk_updates = Some(o.chunk_updates);
                change.upload_budget_kib = Some(o.upload_budget_kib);
                change.cave_culling = Some(o.cave_culling);
                change.gpu_culling = Some(o.gpu_culling);
                change.entity_culling = Some(o.entity_culling);
                change.particle_culling = Some(o.particle_culling);
                change.leaf_culling = Some(o.leaf_culling);
                change.opaque_ice = Some(o.opaque_ice);
                change.cache_shulker_boxes = Some(o.cache_shulker_boxes);
                change.cache_signs = Some(o.cache_signs);
                change.cache_decorated_pots = Some(o.cache_decorated_pots);
                change.cache_bells = Some(o.cache_bells);
                change.cache_chests = Some(o.cache_chests);
                change.cache_banners = Some(o.cache_banners);
                change.cache_copper_golem_statues = Some(o.cache_copper_golem_statues);
                change.translucent_batching = Some(o.translucent_batching);
                change.dynamic_lights = Some(o.dynamic_lights);
                change.hide_block_particles = Some(o.hide_block_particles);
            }
            change
        }
        Preset::Balanced => {
            let mut change = RenderControlsChange::default();
            change.cave_culling = Some(true);
            change.entity_culling = Some(EntityCullingOption::Asynchronous);
            change.particle_culling = Some(ParticleCullingOption::Asynchronous);
            change.leaf_culling = Some(LeafCullingOption::Hollow);
            change.cache_shulker_boxes = Some(true);
            change.cache_signs = Some(true);
            change.cache_decorated_pots = Some(true);
            change.cache_bells = Some(true);
            change.cache_chests = Some(true);
            change.cache_banners = Some(true);
            change.cache_copper_golem_statues = Some(true);
            change.dynamic_lights = Some(false);
            change.resolution_scale = Some(scale);
            change
        }
        Preset::MaxFps => {
            let mut change = RenderControlsChange::default();
            change.cave_culling = Some(true);
            change.entity_culling = Some(EntityCullingOption::Asynchronous);
            change.particle_culling = Some(ParticleCullingOption::Asynchronous);
            change.leaf_culling = Some(LeafCullingOption::Solid);
            change.opaque_ice = Some(true);
            change.animated_textures = Some(false);
            change.fog = Some(false);
            change.weather = Some(false);
            change.hide_block_particles = Some(true);
            change.chunk_updates = Some(2);
            change.upload_budget_kib = Some(512);
            change.cache_shulker_boxes = Some(true);
            change.cache_signs = Some(true);
            change.cache_decorated_pots = Some(true);
            change.cache_bells = Some(true);
            change.cache_chests = Some(true);
            change.cache_banners = Some(true);
            change.cache_copper_golem_statues = Some(true);
            change.dynamic_lights = Some(false);
            change.resolution_scale = Some(scale);
            change
        }
        Preset::SafeChunks => {
            let mut change = RenderControlsChange::default();
            change.gpu_culling = Some(GpuCullingOption::Off);
            change.translucent_batching = Some(false);
            change.chunk_updates = Some(2);
            change.upload_budget_kib = Some(512);
            change.cave_culling = Some(true);
            change.animated_textures = Some(false);
            change.entity_culling = Some(EntityCullingOption::Off);
            change.particle_culling = Some(ParticleCullingOption::Off);
            change.resolution_scale = Some(scale);
            change
        }
    }
}

fn apply_preset(host: &mut dyn ClientHost, state: &Mutex<RuntimeState>, preset: Preset, scale: u16) {
    let current = host.render_controls();
    let original = {
        let mut st = lock(state);
        if preset != Preset::Off && st.original.is_none() {
            st.original = Some(current);
        }
        st.applied_sig = Some((preset, scale));
        st.original
    };
    let change = preset_change(preset, scale, original.as_ref());
    host.apply_render_controls(&change);
    match preset {
        Preset::MaxFps => host.set_session_clouds(Some(CloudStatus::Off)),
        Preset::Off => host.set_session_clouds(None),
        _ => {}
    }
}

fn read_cap(host: &dyn ClientHost, lift: bool) -> i32 {
    if !lift {
        return 0;
    }
    let opts: ClientGraphicsOptions = host.graphics_options();
    ceiling_from_setting(opts.max_fps)
}

fn print_panel(host: &mut dyn ClientHost, state: &Mutex<RuntimeState>) {
    let rc = host.render_controls();
    let gfx = host.graphics_options();
    let clouds = host.cloud_status();
    let (preset_name, fps, ms, best, lift, hud) = {
        let st = lock(state);
        let p = st.cmd_preset.or_else(|| st.last_menu_preset.map(Preset::from_choice)).unwrap_or(Preset::Balanced);
        (
            p.label(),
            st.last_fps,
            st.last_frame_ms,
            BEST_FPS.load(Ordering::Relaxed),
            st.cmd_lift_cap.or(st.last_menu_lift).unwrap_or(true),
            st.cmd_hud.or(st.last_menu_hud).unwrap_or(false),
        )
    };
    let _ = host.chat_line(bold(lit("=== Starling FPS Boost 0.1.0 ==="), GOLD));
    let _ = host.chat_line(
        colored(lit(format!("FPS: {fps} ({ms:.1} ms, best {best})")), GREEN)
            .append(colored(lit(format!("  |  Preset: {preset_name}")), AQUA)),
    );
    let _ = host.chat_line(colored(
        lit(format!(
            "Dist: {} ch  |  Scale: {}%  |  GPU Cull: {:?}  |  Leaves: {:?}",
            gfx.render_distance, rc.resolution_scale, rc.gpu_culling, rc.leaf_culling
        )),
        GRAY,
    ));
    let _ = host.chat_line(colored(
        lit(format!(
            "Sky: {}  |  Fog: {}  |  Clouds: {:?}  |  AnimTex: {}  |  CapLift: {}  |  HUD: {}",
            on_off(rc.sky),
            on_off(rc.fog),
            clouds,
            on_off(rc.animated_textures),
            on_off(lift),
            on_off(hud),
        )),
        GRAY,
    ));
    let _ = host.chat_line(join_buttons(&[
        ("Balanced", "/fps balanced", GREEN),
        ("Max FPS", "/fps max", YELLOW),
        ("Safe Chunks", "/fps safe", AQUA),
        ("Reset", "/fps reset", RED),
    ]));
    let _ = host.chat_line(join_buttons(&[
        ("Sky Off", "/fps sky off", WHITE),
        ("Sky On", "/fps sky on", WHITE),
        ("Fog Off", "/fps fog off", WHITE),
        ("HUD On/Off", if hud { "/fps hud off" } else { "/fps hud on" }, WHITE),
        ("Sky Fix", "/fps skyfix", GOLD),
    ]));
}

fn print_skyfix(host: &mut dyn ClientHost) {
    let _ = host.chat_line(bold(lit("=== Fix: Corrupted Blocks in Sky ==="), GOLD));
    let _ = host.chat_line(colored(
        lit("1. Tap [Safe Chunks] (/fps safe) — turns off GPU culling, translucent batching & caps chunk upload bursts."),
        WHITE,
    ));
    let _ = host.chat_line(colored(
        lit("2. Tap [Sky Off] (/fps sky off) to test if the sky pass is glitching on your GPU driver."),
        WHITE,
    ));
    let _ = host.chat_line(colored(
        lit("3. In Starling Launcher > Graphics: try switching Vulkan <-> OpenGL ES, and turn OFF Mali Fast Terrain / Submit Thread."),
        WHITE,
    ));
    let _ = host.chat_line(colored(
        lit("4. Keep Render Distance at 8-12 chunks on mobile GPUs (high distances overflow older mobile drivers)."),
        GRAY,
    ));
    let _ = host.chat_line(join_buttons(&[
        ("Safe Chunks", "/fps safe", AQUA),
        ("Sky Off", "/fps sky off", YELLOW),
        ("Dist 8", "/fps dist 8", GREEN),
        ("Dist 12", "/fps dist 12", GREEN),
    ]));
}

fn on_off(b: bool) -> &'static str {
    if b { "ON" } else { "OFF" }
}

fn run_fps_cmd(
    state: &std::sync::Arc<Mutex<RuntimeState>>,
    host: &mut dyn ClientHost,
    cmd: &CommandInvocation,
    action: &str,
) -> Option<i32> {
    match action {
        "panel" | "stats" => {
            print_panel(host, state);
        }
        "skyfix" => {
            print_skyfix(host);
        }
        "balanced" | "max" | "safe" | "off" => {
            let preset = match action {
                "balanced" => Preset::Balanced,
                "max" => Preset::MaxFps,
                "safe" => Preset::SafeChunks,
                _ => Preset::Off,
            };
            let scale = {
                let mut st = lock(state);
                st.cmd_preset = Some(preset);
                if preset == Preset::MaxFps && st.cmd_scale.is_none() && st.last_menu_scale.unwrap_or(100) == 100 {
                    st.cmd_scale = Some(75);
                }
                st.cmd_scale.or(st.last_menu_scale).unwrap_or(100)
            };
            apply_preset(host, state, preset, scale);
            let msg = match preset {
                Preset::Off => "Restored your original graphics settings.".to_string(),
                Preset::Balanced => format!("Applied Balanced preset (scale {scale}%)."),
                Preset::MaxFps => format!("Applied Max FPS preset (scale {scale}%, clouds OFF, fog/weather OFF)."),
                Preset::SafeChunks => "Applied Safe Chunks preset (GPU culling OFF, chunk bursts capped).".to_string(),
            };
            let _ = host.chat_line(colored(lit(format!("[FPS] {msg}")), GREEN));
        }
        "sky" => {
            let on = matches!(arg_str(cmd, "mode"), Some("on"));
            let mut change = RenderControlsChange::default();
            change.sky = Some(on);
            host.apply_render_controls(&change);
            let _ = host.chat_line(colored(lit(format!("[FPS] Sky: {}", on_off(on))), AQUA));
        }
        "fog" => {
            let on = matches!(arg_str(cmd, "mode"), Some("on"));
            let mut change = RenderControlsChange::default();
            change.fog = Some(on);
            host.apply_render_controls(&change);
            let _ = host.chat_line(colored(lit(format!("[FPS] Fog: {}", on_off(on))), AQUA));
        }
        "clouds" => {
            let status = match arg_str(cmd, "mode") {
                Some("fast") => CloudStatus::Fast,
                Some("fancy") => CloudStatus::Fancy,
                _ => CloudStatus::Off,
            };
            host.set_session_clouds(Some(status));
            let _ = host.chat_line(colored(lit(format!("[FPS] Clouds (session): {status:?}")), AQUA));
        }
        "cap" => {
            let on = matches!(arg_str(cmd, "mode"), Some("on"));
            {
                let mut st = lock(state);
                st.cmd_lift_cap = Some(on);
            }
            PLAYER_CAP.store(read_cap(host, on), Ordering::Relaxed);
            let _ = host.chat_line(colored(lit(format!("[FPS] 60 FPS cap lift: {}", on_off(on))), AQUA));
        }
        "hud" => {
            let on = matches!(arg_str(cmd, "mode"), Some("on"));
            {
                let mut st = lock(state);
                st.cmd_hud = Some(on);
            }
            let _ = host.chat_line(colored(lit(format!("[FPS] Live FPS bar: {}", on_off(on))), AQUA));
        }
        "scale" => {
            if let Some(CommandArgumentValue::Integer(n)) = cmd.argument("value") {
                let s = clamp_scale(*n);
                {
                    let mut st = lock(state);
                    st.cmd_scale = Some(s);
                }
                let mut change = RenderControlsChange::default();
                change.resolution_scale = Some(s);
                host.apply_render_controls(&change);
                let _ = host.chat_line(colored(lit(format!("[FPS] Render scale set to {s}%.")), GREEN));
            }
        }
        "dist" => {
            if let Some(CommandArgumentValue::Integer(n)) = cmd.argument("value") {
                let d = clamp_dist(*n);
                let mut change = VanillaVideoOptionsChange::default();
                change.render_distance = Some(d);
                host.apply_vanilla_video_options(&change);
                let _ = host.chat_line(colored(lit(format!("[FPS] Render distance set to {d} chunks.")), GREEN));
            }
        }
        _ => print_panel(host, state),
    }
    Some(1)
}

fn arg_str<'a>(cmd: &'a CommandInvocation, name: &str) -> Option<&'a str> {
    match cmd.argument(name) {
        Some(CommandArgumentValue::String(s)) => Some(s.as_str()),
        _ => None,
    }
}

#[mod_api::sunrise_mod]
impl Hooks for StarlingFpsBoost {
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        remember(
            &self.preset,
            r.register_setting(
                SettingSpec::choice(
                    "preset",
                    "starling_fps_boost.settings.preset",
                    [
                        "starling_fps_boost.settings.preset.off",
                        "starling_fps_boost.settings.preset.balanced",
                        "starling_fps_boost.settings.preset.max",
                        "starling_fps_boost.settings.preset.safe",
                    ],
                    Preset::Balanced as usize,
                )
                .tooltip("starling_fps_boost.settings.preset.tooltip"),
            ),
        );
        let _ = r.categorize_setting("preset", CAT_GENERAL);

        remember(
            &self.lift_cap,
            r.register_setting(
                SettingSpec::toggle("lift_cap", "starling_fps_boost.settings.lift_cap", true)
                    .tooltip("starling_fps_boost.settings.lift_cap.tooltip"),
            ),
        );
        let _ = r.categorize_setting("lift_cap", CAT_GENERAL);

        remember(
            &self.res_scale,
            r.register_setting(
                SettingSpec::range(
                    "res_scale",
                    "starling_fps_boost.settings.res_scale",
                    50.0,
                    100.0,
                    5.0,
                    100.0,
                )
                .tooltip("starling_fps_boost.settings.res_scale.tooltip"),
            ),
        );
        let _ = r.categorize_setting("res_scale", CAT_GENERAL);

        remember(
            &self.fps_hud,
            r.register_setting(
                SettingSpec::toggle("fps_hud", "starling_fps_boost.settings.fps_hud", false)
                    .tooltip("starling_fps_boost.settings.fps_hud.tooltip"),
            ),
        );
        let _ = r.categorize_setting("fps_hud", CAT_GENERAL);
    }

    fn register_client_commands(&self, _: &mut dyn ClientHost, ev: &mut RegisterClientCommandsEvent<'_>) {
        for (usage, action) in [
            ("fps", "panel"),
            ("fps stats", "stats"),
            ("fps skyfix", "skyfix"),
            ("fps balanced", "balanced"),
            ("fps max", "max"),
            ("fps safe", "safe"),
            ("fps off", "off"),
            ("fps reset", "off"),
            ("fps sky <mode:word>", "sky"),
            ("fps fog <mode:word>", "fog"),
            ("fps clouds <mode:word>", "clouds"),
            ("fps cap <mode:word>", "cap"),
            ("fps hud <mode:word>", "hud"),
            ("fps scale <value:integer(50,100)>", "scale"),
            ("fps dist <value:integer(2,32)>", "dist"),
        ] {
            let st = std::sync::Arc::clone(&self.state);
            ev.commands.push(
                Command::new(usage).executes_client(move |host, cmd| run_fps_cmd(&st, host, cmd, action)),
            );
        }
    }

    fn client_tick_pre(&self, host: &mut dyn ClientHost, _: &mut ClientTickPreEvent) {
        let menu_preset = self
            .preset
            .get()
            .and_then(|&k| host.setting_choice(k).ok())
            .unwrap_or(Preset::Balanced as u32);
        let menu_lift = self
            .lift_cap
            .get()
            .and_then(|&k| host.setting_bool(k).ok())
            .unwrap_or(true);
        let menu_scale = self
            .res_scale
            .get()
            .and_then(|&k| host.setting_f64(k).ok())
            .filter(|v| v.is_finite())
            .map(|v| clamp_scale(v.round() as i32))
            .unwrap_or(100);
        let menu_hud = self
            .fps_hud
            .get()
            .and_then(|&k| host.setting_bool(k).ok())
            .unwrap_or(false);

        let stats = host.client_session().client_frame_stats();
        let fps_now = whole_fps(stats).unwrap_or(0);
        let ms_now = stats
            .and_then(|s| s.frame_time_ns)
            .map(|ns| (ns as f64 / 1_000_000.0) as f32)
            .unwrap_or(0.0);

        if fps_now > 0 {
            let mut best = BEST_FPS.load(Ordering::Relaxed);
            while fps_now > best {
                match BEST_FPS.compare_exchange_weak(
                    best,
                    fps_now,
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => break,
                    Err(seen) => best = seen,
                }
            }
        }

        let (apply_now, effective_lift, show_hud, ticks_now) = {
            let mut st = lock(&self.state);
            st.ticks = st.ticks.wrapping_add(1);
            if fps_now > 0 {
                st.last_fps = fps_now;
                st.last_frame_ms = ms_now;
            }
            if st.last_menu_preset != Some(menu_preset) {
                st.last_menu_preset = Some(menu_preset);
                st.cmd_preset = None;
            }
            if st.last_menu_lift != Some(menu_lift) {
                st.last_menu_lift = Some(menu_lift);
                st.cmd_lift_cap = None;
            }
            if st.last_menu_scale != Some(menu_scale) {
                st.last_menu_scale = Some(menu_scale);
                st.cmd_scale = None;
            }
            if st.last_menu_hud != Some(menu_hud) {
                st.last_menu_hud = Some(menu_hud);
                st.cmd_hud = None;
            }
            let preset = st.cmd_preset.unwrap_or_else(|| Preset::from_choice(menu_preset));
            let scale = st.cmd_scale.unwrap_or(menu_scale);
            let want_apply = st.applied_sig != Some((preset, scale));
            let lift = st.cmd_lift_cap.unwrap_or(menu_lift);
            let hud = st.cmd_hud.unwrap_or(menu_hud);
            (want_apply.then_some((preset, scale)), lift, hud, st.ticks)
        };

        PLAYER_CAP.store(read_cap(host, effective_lift), Ordering::Relaxed);

        if let Some((preset, scale)) = apply_now {
            apply_preset(host, &self.state, preset, scale);
        }

        if show_hud && ticks_now % 20 == 0 && fps_now > 0 {
            let rc = host.render_controls();
            let dist = host.graphics_options().render_distance;
            let bar = colored(
                lit(format!("FPS: {fps_now} | {ms_now:.1}ms | {dist}ch | {}%", rc.resolution_scale)),
                if fps_now >= 50 { GREEN } else if fps_now >= 30 { YELLOW } else { RED },
            );
            let _ = host.set_overlay_message(bar, false);
        }
    }

    fn framerate_limit(&self, _: &dyn ClientHost, event: &mut FramerateLimitEvent) {
        let cap = PLAYER_CAP.load(Ordering::Relaxed);
        if lifts_the_cap(event.limit, cap) {
            event.limit = cap;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cap_lift_respects_skipped_and_throttled_frames() {
        assert!(!lifts_the_cap(0, 120));
        assert!(!lifts_the_cap(30, 120)); // battery/idle throttle stays intact
        assert!(lifts_the_cap(60, 120));
        assert!(!lifts_the_cap(120, 120));
        assert_eq!(ceiling_from_setting(0), UNLIMITED_FPS);
        assert_eq!(ceiling_from_setting(120), 120);
    }

    #[test]
    fn presets_set_expected_controls() {
        let bal = preset_change(Preset::Balanced, 100, None);
        assert_eq!(bal.leaf_culling, Some(LeafCullingOption::Hollow));
        assert_eq!(bal.entity_culling, Some(EntityCullingOption::Asynchronous));
        assert_eq!(bal.cache_chests, Some(true));

        let safe = preset_change(Preset::SafeChunks, 100, None);
        assert_eq!(safe.gpu_culling, Some(GpuCullingOption::Off));
        assert_eq!(safe.translucent_batching, Some(false));
        assert_eq!(safe.chunk_updates, Some(2));
    }

    #[test]
    fn clamps_scale_and_dist() {
        assert_eq!(clamp_scale(10), 50);
        assert_eq!(clamp_scale(150), 100);
        assert_eq!(clamp_dist(1), 2);
        assert_eq!(clamp_dist(99), 32);
    }
}
