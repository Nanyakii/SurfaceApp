//! Interactive real-time 3D Surface Book 3 hardware visualization (v0.4.2)!
//! Features:
//! - Hierarchical assembly & subdivided depth-sort (zero key/logo bleed across lid/base).
//! - Refined GTX 1660 Ti X-Ray internals (fitted PCB, die + brushed IHS, 6x GDDR6 VRAM,
//!   twin sculpted copper heatpipes, dual circular 7-blade spinning fans, dual-cell battery).
//! - Crisp distance-invariant keyboard keycaps synced to `KeyboardLedState` (visible even at level 0).
//! - Hold-to-lock keyboard for cleaning (~0.85s hold with circular ring, trembling padlock,
//!   spring bounce, particle burst, soft chime via core, and instant unlock button).
//! - PROCHOT rear-vent fire embers + rising smoke puffs.
//! - Cooling Mode ("Modo Esfriar") descending translucent 3D ice block decoupled from camera zoom.
//! - Live desktop projection (including Steam Wallpaper Engine) via 8x6 perspective-subdivided Mesh.

use crate::theme::Palette;
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use surfaceapp_core::kbd_led::KeyboardLedState;

#[derive(Clone, Copy, Debug)]
struct V3 {
    x: f32,
    y: f32,
    z: f32,
}

impl V3 {
    const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
    fn cross(self, o: Self) -> Self {
        Self::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    fn len(self) -> f32 {
        (self.x * self.x + self.y * self.y + self.z * self.z)
            .sqrt()
            .max(1e-6)
    }
    fn norm(self) -> Self {
        let l = self.len();
        Self::new(self.x / l, self.y / l, self.z / l)
    }
    fn rot_x(self, a: f32) -> Self {
        let (s, c) = a.sin_cos();
        Self::new(self.x, self.y * c - self.z * s, self.y * s + self.z * c)
    }
    fn rot_y(self, a: f32) -> Self {
        let (s, c) = a.sin_cos();
        Self::new(self.x * c + self.z * s, self.y, -self.x * s + self.z * c)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ViewPreset {
    Hero,
    DetachPreview,
    StudioMode,
    BackLogo,
    XrayGtx,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum RenderGroup {
    BaseShell,
    BaseInteriorXRay,
    KeyboardRecessAndKeys,
    HingeAssembly,
    ClipboardChassis,
    ClipboardFrontScreen,
    ClipboardBackLogo,
    EffectsOverlay,
}

struct LockParticle {
    offset: Vec2,
    vel: Vec2,
    life: f32,
    max_life: f32,
    size: f32,
    color: Color32,
}

pub struct Surface3DState {
    pub yaw: f32,
    pub pitch: f32,
    pub target_yaw: f32,
    pub target_pitch: f32,
    pub zoom: f32,
    pub detach_anim: f32,
    pub studio_anim: f32,
    pub screen_dim_anim: f32,
    pub ice_drop_anim: f32,
    pub fan_phase: f32,
    pub anim_time: f32,
    pub preview_detach: bool,
    pub studio_mode: bool,
    pub xray_gtx: bool,
    pub auto_rotate: bool,
    pub preset: ViewPreset,
    pub last_rect: Option<Rect>,

    // Keyboard cleaning hold-to-lock + padlock FX state
    kbd_hold_progress: f32,
    kbd_hold_active: bool,
    kbd_hold_fired: bool,
    kbd_press_origin: Option<Pos2>,
    kbd_screen_rect: Option<Rect>,
    lock_bounce_timer: f32,
    last_locked_observed: Option<bool>,
    lock_particles: Vec<LockParticle>,

    // Action flags consumed by SurfaceGuiApp
    pub toggle_kbd_lock_requested: bool,
    pub unlock_kbd_requested: bool,
    pub studio_guard_blocked: bool,
    pub front_screen_visible: bool,

    // Reusable per-frame geometry buffers (avoids repeated heap allocations)
    quads_buf: Vec<Quad3D>,
    items_buf: Vec<DrawItem>,
}

impl Default for Surface3DState {
    fn default() -> Self {
        Self {
            yaw: -0.45,
            pitch: 0.34,
            target_yaw: -0.45,
            target_pitch: 0.34,
            zoom: 0.92,
            detach_anim: 0.0,
            studio_anim: 0.0,
            screen_dim_anim: 0.0,
            ice_drop_anim: 0.0,
            fan_phase: 0.0,
            anim_time: 0.0,
            preview_detach: false,
            studio_mode: false,
            xray_gtx: false,
            auto_rotate: false,
            preset: ViewPreset::Hero,
            last_rect: None,
            kbd_hold_progress: 0.0,
            kbd_hold_active: false,
            kbd_hold_fired: false,
            kbd_press_origin: None,
            kbd_screen_rect: None,
            lock_bounce_timer: 0.0,
            last_locked_observed: None,
            lock_particles: Vec::new(),
            toggle_kbd_lock_requested: false,
            unlock_kbd_requested: false,
            studio_guard_blocked: false,
            front_screen_visible: true,
            quads_buf: Vec::with_capacity(640),
            items_buf: Vec::with_capacity(640),
        }
    }
}

impl Surface3DState {
    pub fn is_front_screen_visible(&self) -> bool {
        self.front_screen_visible
    }
    pub fn is_pointer_inside(&self, ctx: &egui::Context) -> bool {
        self.last_rect
            .is_some_and(|r| ctx.input(|i| i.pointer.hover_pos().is_some_and(|p| r.contains(p))))
    }

    fn spawn_lock_particles(&mut self, locked: bool) {
        self.lock_particles.clear();
        for i in 0..22 {
            let ang = (i as f32 / 22.0) * std::f32::consts::TAU + (i as f32 * 0.17);
            let spd = 55.0 + ((i * 37) % 70) as f32;
            let color = if locked {
                match i % 3 {
                    0 => Color32::from_rgb(76, 194, 255),
                    1 => Color32::from_rgb(248, 198, 72),
                    _ => Color32::from_rgb(220, 240, 255),
                }
            } else {
                match i % 3 {
                    0 => Color32::from_rgb(84, 214, 128),
                    1 => Color32::from_rgb(76, 194, 255),
                    _ => Color32::from_rgb(230, 250, 240),
                }
            };
            self.lock_particles.push(LockParticle {
                offset: Vec2::new(ang.cos() * 8.0, ang.sin() * 8.0),
                vel: Vec2::new(ang.cos() * spd, ang.sin() * spd - 14.0),
                life: 0.0,
                max_life: 0.55 + ((i % 4) as f32) * 0.09,
                size: 2.4 + ((i % 3) as f32) * 1.1,
                color,
            });
        }
    }
}

pub struct Surface3DTelemetry<'a> {
    pub gtx_active: bool,
    pub gtx_disabled: bool,
    pub gtx_detached: bool,
    pub gtx_problem: bool,
    pub gtx_temp_c: Option<u32>,
    pub cpu_mhz: u32,
    pub turbo_capped: bool,
    pub cooling_active: bool,
    pub pixels_off: bool,
    pub boost_active: bool,
    pub prochot_active: bool,
    pub safe_studio_guard: bool,
    pub kbd_led: KeyboardLedState,
    pub kbd_cleaning_locked: bool,
    pub desktop_tex_id: Option<egui::TextureId>,
    pub tablet_bat_pct: u32,
    pub base_bat_pct: u32,
    pub ac_online: bool,
    pub status_label: &'a str,
}

struct Quad3D {
    pts: [V3; 4],
    color: Color32,
    stroke: Option<Color32>,
    specular: f32,
    emissive: f32,
    double_sided: bool,
    group: RenderGroup,
    sub_order: u8,
    micro_bias: f32,
    is_key: bool,
}

enum DrawPayload {
    Poly {
        pts: [Pos2; 4],
        fill: Color32,
        stroke: Stroke,
    },
    Mesh(egui::Mesh),
}

struct DrawItem {
    assembly_bucket: u8,
    group_order: u8,
    sub_order: u8,
    depth: f32,
    payload: DrawPayload,
}

impl Surface3DState {
    pub fn apply_preset(&mut self, preset: ViewPreset) {
        self.preset = preset;
        match preset {
            ViewPreset::Hero => {
                self.target_yaw = -0.45;
                self.target_pitch = 0.34;
                self.preview_detach = false;
                self.studio_mode = false;
                self.xray_gtx = false;
                self.auto_rotate = false;
            }
            ViewPreset::DetachPreview => {
                self.target_yaw = -0.68;
                self.target_pitch = 0.24;
                self.preview_detach = true;
                self.studio_mode = false;
                self.xray_gtx = false;
                self.auto_rotate = false;
            }
            ViewPreset::StudioMode => {
                self.target_yaw = -0.55;
                self.target_pitch = 0.46;
                self.preview_detach = false;
                self.studio_mode = true;
                self.xray_gtx = false;
                self.auto_rotate = true;
            }
            ViewPreset::BackLogo => {
                self.target_yaw = 2.65;
                self.target_pitch = 0.22;
                self.preview_detach = false;
                self.studio_mode = false;
                self.xray_gtx = false;
                self.auto_rotate = false;
            }
            ViewPreset::XrayGtx => {
                self.target_yaw = -0.35;
                self.target_pitch = 0.58;
                self.preview_detach = false;
                self.studio_mode = false;
                self.xray_gtx = true;
                self.auto_rotate = true;
            }
        }
    }

    pub fn draw(&mut self, ui: &mut Ui, p: &Palette, tel: &Surface3DTelemetry<'_>, height: f32) {
        let avail_w = ui.available_width().max(320.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(avail_w, height), Sense::click_and_drag());
        self.last_rect = Some(rect);

        let dt = ui.input(|i| i.stable_dt).min(0.05);
        self.anim_time += dt;

        // Observe lock transitions to trigger bounce + particle burst
        if let Some(prev_locked) = self.last_locked_observed {
            if prev_locked != tel.kbd_cleaning_locked {
                self.lock_bounce_timer = 1.0;
                self.spawn_lock_particles(tel.kbd_cleaning_locked);
            }
        }
        self.last_locked_observed = Some(tel.kbd_cleaning_locked);

        if self.lock_bounce_timer > 0.0 {
            self.lock_bounce_timer = (self.lock_bounce_timer - dt * 1.45).max(0.0);
        }
        for part in &mut self.lock_particles {
            part.life += dt;
            part.offset += part.vel * dt;
            part.vel *= 1.0 - (dt * 3.8).min(0.45);
        }
        self.lock_particles.retain(|pt| pt.life < pt.max_life);

        // Enforce safe Studio Guard if GTX becomes detached or enters Problem state
        if tel.safe_studio_guard && (tel.gtx_detached || tel.gtx_problem) && self.studio_mode {
            self.studio_mode = false;
            if self.preset == ViewPreset::StudioMode {
                self.preset = ViewPreset::Hero;
            }
        }

        // Hold-to-lock keyboard for cleaning (~0.85s hold inside keyboard region, decoupled from orbit drag)
        let pointer_pos = ui.input(|i| i.pointer.interact_pos());
        let primary_down = ui.input(|i| i.pointer.primary_down());
        if primary_down && (resp.is_pointer_button_down_on() || self.kbd_hold_active) {
            if let Some(pos) = pointer_pos {
                if !self.kbd_hold_active {
                    let over_kbd = self
                        .kbd_screen_rect
                        .is_some_and(|kr| kr.expand(14.0).contains(pos));
                    if over_kbd {
                        self.kbd_hold_active = true;
                        self.kbd_hold_fired = false;
                        self.kbd_hold_progress = 0.0;
                        self.kbd_press_origin = Some(pos);
                    }
                } else if !self.kbd_hold_fired {
                    let drift = self
                        .kbd_press_origin
                        .map(|o| (pos - o).length())
                        .unwrap_or(0.0);
                    if drift > 10.0 {
                        // User started orbiting -> cancel hold cleanly
                        self.kbd_hold_active = false;
                        self.kbd_hold_progress = 0.0;
                        self.kbd_press_origin = None;
                    } else {
                        self.kbd_hold_progress = (self.kbd_hold_progress + dt / 0.85).min(1.0);
                        if self.kbd_hold_progress >= 1.0 {
                            self.kbd_hold_fired = true;
                            self.toggle_kbd_lock_requested = true;
                        }
                    }
                }
            }
        } else {
            self.kbd_hold_active = false;
            self.kbd_hold_fired = false;
            self.kbd_hold_progress = 0.0;
            self.kbd_press_origin = None;
        }

        // Interactive camera drag & scroll zoom (strictly decoupled from Esfriar/ice animations!)
        if resp.dragged() {
            let d = resp.drag_delta();
            if !self.kbd_hold_active || d.length() > 3.5 {
                self.auto_rotate = false;
                self.target_yaw += d.x * 0.011;
                self.target_pitch = (self.target_pitch + d.y * 0.009).clamp(-0.35, 1.18);
                self.yaw = self.target_yaw;
                self.pitch = self.target_pitch;
            }
        }
        if resp.double_clicked() {
            self.apply_preset(ViewPreset::Hero);
        }
        if resp.hovered() {
            ui.input_mut(|i| {
                let scroll = i.raw_scroll_delta.y;
                if scroll.abs() > 0.1 {
                    self.zoom = (self.zoom + scroll * 0.0012).clamp(0.72, 1.50);
                    i.raw_scroll_delta = Vec2::ZERO;
                    i.smooth_scroll_delta = Vec2::ZERO;
                }
            });
        }

        if self.auto_rotate {
            self.target_yaw += dt * 0.22;
        }

        let fan_speed = if tel.cooling_active {
            12.0
        } else if tel.boost_active {
            8.2
        } else if tel.gtx_active {
            4.2
        } else {
            1.4
        };
        if self.xray_gtx || tel.cooling_active {
            self.fan_phase = (self.fan_phase + dt * fan_speed) % std::f32::consts::TAU;
        }

        let smooth = (dt * 7.5).min(1.0);
        self.yaw += (self.target_yaw - self.yaw) * smooth;
        self.pitch += (self.target_pitch - self.pitch) * smooth;

        let target_detach = if tel.gtx_detached || self.preview_detach {
            1.0
        } else {
            0.0
        };
        self.detach_anim += (target_detach - self.detach_anim) * (dt * 6.0).min(1.0);

        let target_studio = if self.studio_mode && !tel.gtx_detached && !self.preview_detach {
            1.0
        } else {
            0.0
        };
        self.studio_anim += (target_studio - self.studio_anim) * (dt * 5.2).min(1.0);

        let target_dim = if tel.pixels_off { 1.0 } else { 0.0 };
        self.screen_dim_anim += (target_dim - self.screen_dim_anim) * (dt * 8.0).min(1.0);

        let target_ice = if tel.cooling_active { 1.0 } else { 0.0 };
        let ice_rate = if tel.cooling_active { 2.4 } else { 3.8 };
        self.ice_drop_anim += (target_ice - self.ice_drop_anim) * (dt * ice_rate).min(1.0);

        let transitioning = self.kbd_hold_active
            || self.lock_bounce_timer > 0.005
            || !self.lock_particles.is_empty()
            || (self.yaw - self.target_yaw).abs() > 0.002
            || (self.pitch - self.target_pitch).abs() > 0.002
            || (self.detach_anim - target_detach).abs() > 0.003
            || (self.studio_anim - target_studio).abs() > 0.003
            || (self.screen_dim_anim - target_dim).abs() > 0.005
            || (self.ice_drop_anim - target_ice).abs() > 0.004;
        let ambient_anim = self.auto_rotate
            || self.xray_gtx
            || tel.cooling_active
            || tel.prochot_active
            || tel.kbd_cleaning_locked;

        let minimized = ui.ctx().input(|i| i.viewport().minimized).unwrap_or(false);
        if !minimized {
            if transitioning {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
            } else if ambient_anim {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(55));
            }
        }

        let painter = ui.painter_at(rect);

        // 1. Minimalist Wintoys-style studio stage backdrop + reactive ambient glow
        let bg_top = if crate::windows_transparency_enabled() {
            if p.dark {
                Color32::from_rgba_unmultiplied(18, 21, 28, 206)
            } else {
                Color32::from_rgba_unmultiplied(238, 241, 247, 218)
            }
        } else if p.dark {
            Color32::from_rgb(18, 21, 28)
        } else {
            Color32::from_rgb(238, 241, 247)
        };
        painter.rect_filled(rect, CornerRadius::same(10), p.bg_card);

        let glow_color = if tel.prochot_active {
            Color32::from_rgba_unmultiplied(255, 118, 48, if p.dark { 32 } else { 24 })
        } else if tel.cooling_active {
            Color32::from_rgba_unmultiplied(68, 208, 240, if p.dark { 30 } else { 24 })
        } else if tel.pixels_off {
            Color32::from_rgba_unmultiplied(110, 120, 150, if p.dark { 14 } else { 12 })
        } else if tel.boost_active {
            Color32::from_rgba_unmultiplied(76, 194, 255, if p.dark { 28 } else { 22 })
        } else if tel.gtx_active {
            Color32::from_rgba_unmultiplied(52, 156, 255, if p.dark { 22 } else { 18 })
        } else if tel.gtx_detached {
            Color32::from_rgba_unmultiplied(150, 165, 195, if p.dark { 18 } else { 14 })
        } else {
            Color32::from_rgba_unmultiplied(248, 184, 64, if p.dark { 24 } else { 18 })
        };
        let stage_center = Pos2::new(rect.center().x, rect.center().y + 28.0);
        let base_a = glow_color.a() as f32;
        let max_rad = rect.height().min(rect.width()) * 0.56;
        for step in 0..9 {
            let t = 1.0 - (step as f32 / 9.0);
            let rad = max_rad * (0.22 + 0.78 * t);
            let a = ((base_a * 0.20) * (1.15 - t * 0.65)).clamp(2.0, 24.0) as u8;
            let c = Color32::from_rgba_unmultiplied(
                glow_color.r(),
                glow_color.g(),
                glow_color.b(),
                a,
            );
            painter.circle_filled(stage_center, rad, c);
        }

        // Studio floor contact shadow
        let shadow_y = stage_center.y + rect.height() * 0.255;
        let shadow_w = rect.width().min(480.0) * 0.36 * self.zoom;
        let shadow_h = shadow_w * 0.19;
        for layer in 0..6 {
            let frac = 1.0 - (layer as f32 / 6.0);
            let sw = shadow_w * (0.58 + 0.48 * frac);
            let sh = shadow_h * (0.52 + 0.52 * frac);
            let srect = Rect::from_center_size(
                Pos2::new(stage_center.x, shadow_y),
                Vec2::new(sw * 2.0, sh * 2.0),
            );
            let alpha = if p.dark {
                (14.0 * (1.25 - frac * 0.65)) as u8
            } else {
                (7.0 * (1.25 - frac * 0.65)) as u8
            };
            painter.rect_filled(
                srect,
                CornerRadius::same(sh.max(2.0) as u8),
                Color32::from_rgba_unmultiplied(0, 0, 0, alpha),
            );
        }
        if tel.cooling_active {
            let halo_rect = Rect::from_center_size(
                Pos2::new(stage_center.x, shadow_y),
                Vec2::new(shadow_w * 2.06, shadow_h * 2.06),
            );
            painter.rect_stroke(
                halo_rect,
                CornerRadius::same((shadow_h + 3.0) as u8),
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(68, 208, 240, 52)),
                egui::StrokeKind::Middle,
            );
        }

        // 2. Assemble 3D Surface Book 3 geometry with hierarchical groups (reuse buffer)
        let mut quads = std::mem::take(&mut self.quads_buf);
        quads.clear();

        let gtx_glow = if tel.cooling_active {
            Color32::from_rgb(50, 215, 250)
        } else if tel.gtx_active {
            Color32::from_rgb(48, 218, 118)
        } else if tel.gtx_disabled {
            Color32::from_rgb(255, 178, 56)
        } else {
            Color32::from_rgb(95, 105, 122)
        };

        let silver_top = if self.xray_gtx {
            Color32::from_rgba_unmultiplied(180, 192, 210, 42)
        } else {
            Color32::from_rgb(208, 214, 224)
        };
        let silver_side = if self.xray_gtx {
            Color32::from_rgba_unmultiplied(146, 155, 170, 145)
        } else {
            Color32::from_rgb(168, 175, 188)
        };
        let silver_lid = Color32::from_rgb(214, 220, 230);
        let bezel_black = Color32::from_rgb(16, 18, 24);

        // --- A. KEYBOARD BASE (clean un-subdivided shell with hierarchical group ordering!) ---
        let bw = 1.56;
        let bd = 1.11;
        let bh = 0.13;
        add_base_shell(
            &mut quads,
            V3::new(0.0, -0.52, 0.10),
            V3::new(bw, bh * 0.5, bd),
            silver_top,
            silver_side,
            0.58,
            self.xray_gtx,
        );

        // Side I/O Ports: shifted higher up onto the upper sidewall (`cy = -0.52 + bh * 0.16`)
        let port_y = -0.52 + bh * 0.16;
        let port_col = Color32::from_rgb(30, 34, 44);
        for pz in [-0.45_f32, -0.18, 0.14] {
            let half_z = if pz > 0.0 { 0.11 } else { 0.075 };
            add_flat_rect_x(
                &mut quads,
                -bw - 0.004,
                port_y,
                pz,
                0.016,
                half_z,
                false,
                port_col,
                RenderGroup::BaseShell,
                1,
                0.002,
            );
        }
        // Right side: USB-C + Surface Connect magnetic slot
        add_flat_rect_x(
            &mut quads,
            bw + 0.004,
            port_y,
            -0.32,
            0.014,
            0.055,
            true,
            port_col,
            RenderGroup::BaseShell,
            1,
            0.002,
        );
        add_flat_rect_x(
            &mut quads,
            bw + 0.004,
            port_y,
            0.06,
            0.016,
            0.13,
            true,
            Color32::from_rgb(24, 28, 36),
            RenderGroup::BaseShell,
            1,
            0.002,
        );

        // Keyboard deck recess & backlit keys (subdivided recess + LED-synced visible keys!)
        let deck_y = -0.52 + bh * 0.5 + 0.004;
        let key_alpha = if self.xray_gtx { 48 } else { 255 };
        let recess_col = if self.xray_gtx {
            Color32::from_rgba_unmultiplied(28, 32, 42, 34)
        } else {
            Color32::from_rgb(18, 21, 28)
        };
        let recess_stroke = if self.xray_gtx {
            Some(Color32::from_rgba_unmultiplied(110, 124, 148, 80))
        } else {
            Some(Color32::from_rgb(82, 92, 110))
        };

        if self.studio_anim < 0.72 || self.xray_gtx {
            // Single clean keyboard deck recess (hierarchical group ordering eliminates grid seams & key overdraw)
            add_flat_rect_y(
                &mut quads,
                0.0,
                deck_y,
                -0.08,
                1.34,
                0.54,
                recess_col,
                recess_stroke,
                0.15,
                0.0,
                RenderGroup::KeyboardRecessAndKeys,
                0,
                0.0,
            );

            // Keycap styling synced to KeyboardLedState (always legible even when level == 0!)
            let led_on = tel.kbd_led.is_on;
            let led_b = tel.kbd_led.brightness_factor();
            let key_fill = if self.xray_gtx {
                Color32::from_rgba_unmultiplied(24, 28, 38, key_alpha)
            } else if led_on {
                Color32::from_rgb(22, 26, 35)
            } else {
                // Distinct dark-slate keycap when LEDs are OFF for crisp contrast
                Color32::from_rgb(40, 46, 58)
            };
            let key_stroke = if self.xray_gtx {
                Some(Color32::from_rgba_unmultiplied(110, 130, 165, 90))
            } else if led_on {
                let r = (108.0 + 125.0 * led_b) as u8;
                let g = (172.0 + 75.0 * led_b) as u8;
                let b = 255u8;
                let a = (145.0 + 110.0 * led_b) as u8;
                Some(Color32::from_rgba_unmultiplied(r, g, b, a))
            } else {
                Some(Color32::from_rgb(106, 118, 140))
            };
            let key_emissive = if led_on && !self.xray_gtx {
                0.18 + 0.34 * led_b
            } else {
                0.0
            };

            for row in 0..5 {
                let rz = -0.52 + (row as f32) * 0.215;
                let span = 2.52_f32;
                let gap = 0.036_f32;
                if row == 4 {
                    // Explicit non-overlapping bottom row weights (spacebar centered at col 3)
                    let weights: [f32; 7] = [1.0, 1.0, 1.0, 3.6, 1.0, 1.0, 1.0];
                    let total_w: f32 = weights.iter().sum();
                    let usable = span - gap * (weights.len() as f32 - 1.0);
                    let mut cursor = -span * 0.5;
                    for &w_rel in &weights {
                        let key_w = usable * (w_rel / total_w);
                        let kx = cursor + key_w * 0.5;
                        let kw = key_w * 0.5;
                        cursor += key_w + gap;
                        quads.push(Quad3D {
                            pts: [
                                V3::new(kx - kw, deck_y + 0.008, rz + 0.075),
                                V3::new(kx + kw, deck_y + 0.008, rz + 0.075),
                                V3::new(kx + kw, deck_y + 0.008, rz - 0.075),
                                V3::new(kx - kw, deck_y + 0.008, rz - 0.075),
                            ],
                            color: key_fill,
                            stroke: key_stroke,
                            specular: 0.26,
                            emissive: key_emissive,
                            double_sided: false,
                            group: RenderGroup::KeyboardRecessAndKeys,
                            sub_order: 2,
                            micro_bias: 0.003,
                            is_key: true,
                        });
                    }
                    continue;
                }
                let cols = 12usize;
                let step = span / (cols as f32);
                for col in 0..cols {
                    let kx = -span * 0.5 + step * (col as f32 + 0.5);
                    let kw = step * 0.41;
                    quads.push(Quad3D {
                        pts: [
                            V3::new(kx - kw, deck_y + 0.008, rz + 0.075),
                            V3::new(kx + kw, deck_y + 0.008, rz + 0.075),
                            V3::new(kx + kw, deck_y + 0.008, rz - 0.075),
                            V3::new(kx - kw, deck_y + 0.008, rz - 0.075),
                        ],
                        color: key_fill,
                        stroke: key_stroke,
                        specular: 0.26,
                        emissive: key_emissive,
                        double_sided: false,
                        group: RenderGroup::KeyboardRecessAndKeys,
                        sub_order: 2,
                        micro_bias: 0.003,
                        is_key: true,
                    });
                }
            }

            // Glass Precision Trackpad
            add_flat_rect_y(
                &mut quads,
                0.0,
                deck_y + 0.004,
                0.80,
                0.46,
                0.27,
                Color32::from_rgba_unmultiplied(
                    186,
                    194,
                    206,
                    if self.xray_gtx { 48 } else { 255 },
                ),
                Some(Color32::from_rgba_unmultiplied(
                    125,
                    134,
                    148,
                    if self.xray_gtx { 90 } else { 220 },
                )),
                0.68,
                0.0,
                RenderGroup::KeyboardRecessAndKeys,
                1,
                0.002,
            );
        }

        // --- A2. INTERNAL GTX 1660 TI X-RAY (strictly fitted inside base bounds!) ---
        let gtx_y = -0.52 + if self.xray_gtx { 0.012 } else { -0.01 };
        if self.xray_gtx {
            // Clean emerald-slate PCB strictly inside base bounds (x in [-1.22, 1.22], z in [-0.72, 0.40])
            add_flat_rect_y(
                &mut quads,
                0.0,
                gtx_y,
                -0.16,
                1.22,
                0.56,
                Color32::from_rgb(16, 42, 36),
                Some(Color32::from_rgba_unmultiplied(46, 178, 108, 95)),
                0.28,
                0.14,
                RenderGroup::BaseInteriorXRay,
                0,
                0.0,
            );

            // Dual-cell Li-Po battery pack in front palm-rest cavity (strictly inside base z <= 1.05)
            for bx in [-0.62_f32, 0.62] {
                add_box_grouped(
                    &mut quads,
                    V3::new(bx, gtx_y + 0.016, 0.68),
                    V3::new(0.54, 0.014, 0.25),
                    Color32::from_rgb(44, 126, 214),
                    Color32::from_rgb(28, 82, 152),
                    0.48,
                    false,
                    RenderGroup::BaseInteriorXRay,
                    1,
                );
            }
            // Battery BMS bridge bar
            add_box_grouped(
                &mut quads,
                V3::new(0.0, gtx_y + 0.018, 0.68),
                V3::new(0.10, 0.010, 0.14),
                Color32::from_rgb(64, 72, 88),
                Color32::from_rgb(38, 44, 56),
                0.4,
                false,
                RenderGroup::BaseInteriorXRay,
                1,
            );

            // GTX 1660 Ti substrate + brushed IHS + glowing GPU die
            add_box_grouped(
                &mut quads,
                V3::new(-0.18, gtx_y + 0.016, -0.10),
                V3::new(0.27, 0.010, 0.23),
                Color32::from_rgb(26, 36, 44),
                Color32::from_rgb(18, 24, 30),
                0.4,
                false,
                RenderGroup::BaseInteriorXRay,
                1,
            );
            add_box_grouped(
                &mut quads,
                V3::new(-0.18, gtx_y + 0.025, -0.10),
                V3::new(0.20, 0.008, 0.17),
                Color32::from_rgb(176, 186, 200),
                Color32::from_rgb(118, 128, 142),
                0.88,
                false,
                RenderGroup::BaseInteriorXRay,
                2,
            );
            add_box_grouped(
                &mut quads,
                V3::new(-0.18, gtx_y + 0.032, -0.10),
                V3::new(0.11, 0.006, 0.095),
                gtx_glow,
                Color32::from_rgb(20, 120, 68),
                0.95,
                false,
                RenderGroup::BaseInteriorXRay,
                3,
            );

            // 6 GDDR6 VRAM modules framing the GPU package
            for (vx, vz) in [
                (-0.52, -0.22),
                (-0.52, 0.02),
                (-0.28, 0.19),
                (-0.06, 0.19),
                (0.15, -0.20),
                (0.15, 0.02),
            ] {
                add_box_grouped(
                    &mut quads,
                    V3::new(vx, gtx_y + 0.015, vz),
                    V3::new(0.058, 0.010, 0.050),
                    Color32::from_rgb(42, 48, 60),
                    Color32::from_rgb(24, 28, 36),
                    0.45,
                    false,
                    RenderGroup::BaseInteriorXRay,
                    1,
                );
            }

            // Twin sculpted multi-segment copper heatpipes linking GTX coldplate to BOTH fans
            let pipe_hi = Color32::from_rgb(232, 144, 80);
            let pipe_lo = Color32::from_rgb(168, 96, 46);
            // Primary rear heatpipe bridging left fan <-> coldplate <-> right fan
            for (cx, cz, hx, hz) in [
                (-0.54, -0.34, 0.36, 0.036),
                (0.02, -0.30, 0.24, 0.036),
                (0.54, -0.34, 0.34, 0.036),
            ] {
                add_box_grouped(
                    &mut quads,
                    V3::new(cx, gtx_y + 0.024, cz),
                    V3::new(hx, 0.010, hz),
                    pipe_hi,
                    pipe_lo,
                    0.85,
                    false,
                    RenderGroup::BaseInteriorXRay,
                    2,
                );
            }
            // Secondary parallel heatpipe
            for (cx, cz, hx, hz) in [
                (-0.50, -0.23, 0.34, 0.028),
                (0.04, -0.21, 0.22, 0.028),
                (0.52, -0.23, 0.32, 0.028),
            ] {
                add_box_grouped(
                    &mut quads,
                    V3::new(cx, gtx_y + 0.020, cz),
                    V3::new(hx, 0.009, hz),
                    Color32::from_rgb(214, 128, 70),
                    pipe_lo,
                    0.80,
                    false,
                    RenderGroup::BaseInteriorXRay,
                    2,
                );
            }

            // Rear exhaust fin stacks behind each fan
            for fx in [-0.88_f32, 0.88] {
                add_box_grouped(
                    &mut quads,
                    V3::new(fx, gtx_y + 0.020, -0.66),
                    V3::new(0.24, 0.014, 0.06),
                    Color32::from_rgb(138, 148, 165),
                    Color32::from_rgb(86, 94, 108),
                    0.65,
                    false,
                    RenderGroup::BaseInteriorXRay,
                    2,
                );
            }

            // Dual circular multi-blade spinning cooling fans (NEVER hidden behind PCB!)
            let fan_col = if tel.cooling_active {
                Color32::from_rgb(68, 224, 255)
            } else {
                Color32::from_rgb(176, 192, 214)
            };
            for fx in [-0.88_f32, 0.88] {
                add_circular_fan_y(
                    &mut quads,
                    fx,
                    gtx_y + 0.032,
                    -0.36,
                    0.24,
                    self.fan_phase * if fx < 0.0 { 1.0 } else { -1.0 },
                    fan_col,
                );
            }
        }

        // --- B. DYNAMIC FULCRUM HINGE (5 iconic sculpted ribs!) ---
        let hinge_z = -0.96;
        let hinge_y = -0.44;
        for seg in 0..5 {
            let t = seg as f32 / 4.0;
            let sy = hinge_y + t * 0.16;
            let sz = hinge_z - (t * 0.14).sin() * 0.22;
            let shade = (182.0 + t * 22.0) as u8;
            add_box_grouped(
                &mut quads,
                V3::new(0.0, sy, sz),
                V3::new(1.36, 0.028, 0.065),
                Color32::from_rgb(shade, shade + 4, shade + 10),
                Color32::from_rgb(138, 145, 158),
                0.7,
                false,
                RenderGroup::HingeAssembly,
                0,
            );
        }

        // Muscle-Wire / Surface Connect Golden Latch Pins (revealed during detach OR mid-studio flip!)
        let studio_lift = (self.studio_anim * std::f32::consts::PI).sin() * 0.55;
        if self.detach_anim > 0.05 || studio_lift > 0.12 {
            let pin_color = if tel.gtx_detached {
                Color32::from_rgb(160, 175, 198)
            } else {
                Color32::from_rgb(245, 200, 90)
            };
            for px in [-0.72_f32, 0.0, 0.72] {
                let pw = if px == 0.0 { 0.14 } else { 0.06 };
                add_box_grouped(
                    &mut quads,
                    V3::new(px, hinge_y + 0.22, hinge_z - 0.03),
                    V3::new(pw, 0.065, 0.02),
                    pin_color,
                    Color32::from_rgb(185, 140, 48),
                    0.8,
                    false,
                    RenderGroup::HingeAssembly,
                    1,
                );
            }
        }

        // --- C. DETACHABLE CLIPBOARD (TABLET DISPLAY, subdivided front/back!) ---
        let st = self.studio_anim;
        let lid_tilt = -0.24 * (1.0 - st) + 1.66 * st;
        let lid_flip_y = st * std::f32::consts::PI;
        let lift = self.detach_anim * 0.72 + studio_lift + st * 0.14;
        let pivot = V3::new(0.0, hinge_y + 0.19 + lift, hinge_z - 0.04);
        let screen_w = 1.56;
        let screen_h = 2.08;
        let screen_thick = 0.085;

        let xform_lid = |local: V3| -> V3 {
            let r = local.rot_y(lid_flip_y).rot_x(lid_tilt);
            r.add(pivot)
        };

        // Clipboard chassis box (clean single faces; hierarchical assembly ordering prevents key bleed & grid seams)
        add_lid_chassis(
            &mut quads,
            V3::new(0.0, screen_h * 0.5, 0.0),
            V3::new(screen_w, screen_h * 0.5, screen_thick * 0.5),
            silver_lid,
            silver_side,
            0.64,
            &xform_lid,
        );

        // Front glossy black bezel glass
        let fz = screen_thick * 0.5 + 0.004;
        add_quad_xform(
            &mut quads,
            [
                V3::new(-screen_w + 0.03, 0.04, fz),
                V3::new(screen_w - 0.03, 0.04, fz),
                V3::new(screen_w - 0.03, screen_h - 0.04, fz),
                V3::new(-screen_w + 0.03, screen_h - 0.04, fz),
            ],
            bezel_black,
            None,
            0.78,
            0.0,
            RenderGroup::ClipboardFrontScreen,
            0,
            0.001,
            &xform_lid,
        );

        // Screen Canvas (off-black glass when Pixels Off, or backdrop behind live desktop Mesh)
        let sz = fz + 0.003;
        let dim = self.screen_dim_anim;
        let base_scr = if tel.cooling_active {
            Color32::from_rgb(10, 44, 72)
        } else if tel.turbo_capped {
            Color32::from_rgb(20, 32, 62)
        } else {
            Color32::from_rgb(14, 42, 96)
        };
        let scr_bg = crate::theme::lerp_color(base_scr, Color32::from_rgb(6, 7, 10), dim);
        add_quad_xform(
            &mut quads,
            [
                V3::new(-screen_w + 0.11, 0.13, sz),
                V3::new(screen_w - 0.11, 0.13, sz),
                V3::new(screen_w - 0.11, screen_h - 0.13, sz),
                V3::new(-screen_w + 0.11, screen_h - 0.13, sz),
            ],
            scr_bg,
            None,
            0.25 + dim * 0.65,
            (0.55 * (1.0 - dim)).max(0.02),
            RenderGroup::ClipboardFrontScreen,
            1,
            0.002,
            &xform_lid,
        );

        // Fallback Bloom Ribbon & Taskbar when live desktop texture hasn't arrived yet
        if tel.desktop_tex_id.is_none() && dim < 0.96 {
            let vis = 1.0 - dim;
            let wave_shift = (self.anim_time * 0.8).sin() * 0.04;
            let bloom_c1 = if tel.cooling_active {
                Color32::from_rgba_unmultiplied(40, 200, 245, (195.0 * vis) as u8)
            } else if tel.boost_active {
                Color32::from_rgba_unmultiplied(46, 178, 255, (215.0 * vis) as u8)
            } else {
                Color32::from_rgba_unmultiplied(46, 152, 255, (200.0 * vis) as u8)
            };
            let bloom_c2 = if tel.cooling_active {
                Color32::from_rgba_unmultiplied(150, 240, 255, (220.0 * vis) as u8)
            } else {
                Color32::from_rgba_unmultiplied(115, 208, 255, (225.0 * vis) as u8)
            };

            add_quad_xform(
                &mut quads,
                [
                    V3::new(-0.92, 0.45 + wave_shift, sz + 0.003),
                    V3::new(0.85, 0.72 - wave_shift, sz + 0.003),
                    V3::new(0.62, 1.56 + wave_shift, sz + 0.003),
                    V3::new(-0.74, 1.38 - wave_shift, sz + 0.003),
                ],
                bloom_c1,
                None,
                0.2,
                0.85 * vis,
                RenderGroup::ClipboardFrontScreen,
                2,
                0.003,
                &xform_lid,
            );
            add_quad_xform(
                &mut quads,
                [
                    V3::new(-0.56, 0.62 - wave_shift, sz + 0.005),
                    V3::new(0.58, 0.80 + wave_shift, sz + 0.005),
                    V3::new(0.36, 1.40 - wave_shift, sz + 0.005),
                    V3::new(-0.42, 1.24 + wave_shift, sz + 0.005),
                ],
                bloom_c2,
                None,
                0.2,
                0.90 * vis,
                RenderGroup::ClipboardFrontScreen,
                2,
                0.0035,
                &xform_lid,
            );

            add_quad_xform(
                &mut quads,
                [
                    V3::new(-0.78, 0.17, sz + 0.007),
                    V3::new(0.78, 0.17, sz + 0.007),
                    V3::new(0.78, 0.29, sz + 0.007),
                    V3::new(-0.78, 0.29, sz + 0.007),
                ],
                Color32::from_rgba_unmultiplied(16, 22, 36, (225.0 * vis) as u8),
                Some(Color32::from_rgba_unmultiplied(255, 255, 255, (75.0 * vis) as u8)),
                0.1,
                0.65 * vis,
                RenderGroup::ClipboardFrontScreen,
                3,
                0.004,
                &xform_lid,
            );
            add_windows_logo_3d(
                &mut quads,
                0.0,
                0.23,
                sz + 0.009,
                0.068,
                true,
                [
                    Color32::from_rgba_unmultiplied(95, 210, 255, (255.0 * vis) as u8),
                    Color32::from_rgba_unmultiplied(56, 178, 255, (255.0 * vis) as u8),
                    Color32::from_rgba_unmultiplied(38, 152, 248, (255.0 * vis) as u8),
                    Color32::from_rgba_unmultiplied(20, 126, 232, (255.0 * vis) as u8),
                ],
                0.95 * vis,
                RenderGroup::ClipboardFrontScreen,
                4,
                0.004,
                &xform_lid,
            );
        }

        // --- D. CHROME WINDOWS 11 LOGO ON THE BACK OF THE SURFACE BOOK LID! ---
        let bz = -screen_thick * 0.5 - 0.004;
        add_windows_logo_3d(
            &mut quads,
            0.0,
            screen_h * 0.52,
            bz,
            0.38,
            false,
            [
                Color32::from_rgb(56, 138, 224),
                Color32::from_rgb(44, 120, 206),
                Color32::from_rgb(34, 102, 188),
                Color32::from_rgb(26, 86, 168),
            ],
            0.72,
            RenderGroup::ClipboardBackLogo,
            0,
            0.002,
            &xform_lid,
        );

        // --- E. COOLING MODE DESCENDING TRANSLUCENT 3D ICE BLOCK (DECOUPLED FROM ZOOM!) ---
        if self.ice_drop_anim > 0.01 {
            let ease = 1.0 - (1.0 - self.ice_drop_anim).powi(3);
            let ice_y_off = (1.0 - ease) * 2.15;
            let bob = if self.ice_drop_anim > 0.92 {
                (self.anim_time * 2.1).sin() * 0.025
            } else {
                0.0
            };
            let ice_a = (ease * 98.0).clamp(8.0, 102.0) as u8;
            let ice_top = Color32::from_rgba_unmultiplied(180, 242, 255, ice_a);
            let ice_side = Color32::from_rgba_unmultiplied(108, 214, 248, ice_a.saturating_sub(14));
            let ice_c = V3::new(0.0, -0.24 + ice_y_off + bob, 0.06);
            add_box_grouped(
                &mut quads,
                ice_c,
                V3::new(1.42, 0.22, 0.92),
                ice_top,
                ice_side,
                0.96,
                true,
                RenderGroup::EffectsOverlay,
                0,
            );
            // Faceted crystal crown on top of the ice block
            add_box_grouped(
                &mut quads,
                V3::new(-0.34, ice_c.y + 0.25, 0.02),
                V3::new(0.56, 0.07, 0.44),
                Color32::from_rgba_unmultiplied(210, 248, 255, ice_a),
                ice_side,
                0.98,
                true,
                RenderGroup::EffectsOverlay,
                1,
            );
        }

        // 3. Project, Shade, Hierarchically Depth-Sort & Paint!
        let cam_dist = 6.15 / self.zoom;
        let fov = rect.height().min(rect.width() * 0.85) * 1.48;
        let light_dir = V3::new(-0.45, 0.78, 0.62).norm();
        let rim_dir = V3::new(0.65, 0.35, -0.70).norm();

        let base_top_n = V3::new(0.0, 1.0, 0.0).rot_y(self.yaw).rot_x(self.pitch);
        let base_c_cam = V3::new(0.0, -0.52, 0.10).rot_y(self.yaw).rot_x(self.pitch);
        let base_view = V3::new(-base_c_cam.x, -base_c_cam.y, cam_dist - base_c_cam.z).norm();
        let base_top_visible = base_top_n.dot(base_view) > 0.0;
        let lid_c_cam = xform_lid(V3::new(0.0, screen_h * 0.5, 0.0))
            .rot_y(self.yaw)
            .rot_x(self.pitch);
        let lid_p0 = xform_lid(V3::new(-0.5, 0.2, 0.0)).rot_y(self.yaw).rot_x(self.pitch);
        let lid_p1 = xform_lid(V3::new(0.5, 0.2, 0.0)).rot_y(self.yaw).rot_x(self.pitch);
        let lid_p2 = xform_lid(V3::new(-0.5, screen_h - 0.2, 0.0)).rot_y(self.yaw).rot_x(self.pitch);
        let lid_front_n = lid_p1.sub(lid_p0).cross(lid_p2.sub(lid_p0)).norm();
        let lid_view = V3::new(-lid_c_cam.x, -lid_c_cam.y, cam_dist - lid_c_cam.z).norm();
        let lid_front_facing = lid_front_n.dot(lid_view) > 0.035;
        self.front_screen_visible = lid_front_facing;

        let mut items = std::mem::take(&mut self.items_buf);
        items.clear();
        let mut kbd_min_x = f32::INFINITY;
        let mut kbd_min_y = f32::INFINITY;
        let mut kbd_max_x = f32::NEG_INFINITY;
        let mut kbd_max_y = f32::NEG_INFINITY;

        // Hierarchical rigid-assembly ordering: Base / Hinge / Lid / EffectsOverlay
        let (base_bucket, hinge_bucket, lid_bucket) = if self.studio_anim > 0.72 {
            if base_top_visible {
                (0u8, 1u8, 2u8)
            } else {
                (2u8, 1u8, 0u8)
            }
        } else if !lid_front_facing && lid_c_cam.z >= base_c_cam.z {
            // Back view (e.g. BackLogo): Base further -> Hinge -> Lid closer
            (0u8, 1u8, 2u8)
        } else {
            // Front/Hero view (including steep pitch=1.0 top-down): Lid further -> Hinge -> Base closer
            (2u8, 1u8, 0u8)
        };

        let assembly_and_group_for = |g: RenderGroup| -> (u8, u8) {
            match g {
                RenderGroup::BaseShell => (base_bucket, 0),
                RenderGroup::BaseInteriorXRay => (base_bucket, 1),
                RenderGroup::KeyboardRecessAndKeys => (base_bucket, 2),
                RenderGroup::HingeAssembly => (hinge_bucket, 0),
                RenderGroup::ClipboardChassis => (lid_bucket, 0),
                RenderGroup::ClipboardFrontScreen => (lid_bucket, 1),
                RenderGroup::ClipboardBackLogo => (lid_bucket, 2),
                RenderGroup::EffectsOverlay => (3, 0),
            }
        };

        for q in &quads {
            if q.group == RenderGroup::KeyboardRecessAndKeys && !base_top_visible && !self.xray_gtx {
                continue;
            }
            let mut cam_pts = [V3::new(0.0, 0.0, 0.0); 4];
            for (i, &v) in q.pts.iter().enumerate() {
                cam_pts[i] = v.rot_y(self.yaw).rot_x(self.pitch);
            }

            let e1 = cam_pts[1].sub(cam_pts[0]);
            let e2 = cam_pts[2].sub(cam_pts[0]);
            let n = e1.cross(e2).norm();

            let center = V3::new(
                (cam_pts[0].x + cam_pts[1].x + cam_pts[2].x + cam_pts[3].x) * 0.25,
                (cam_pts[0].y + cam_pts[1].y + cam_pts[2].y + cam_pts[3].y) * 0.25,
                (cam_pts[0].z + cam_pts[1].z + cam_pts[2].z + cam_pts[3].z) * 0.25,
            );
            let view_dir = V3::new(-center.x, -center.y, cam_dist - center.z).norm();
            let ndotv = n.dot(view_dir);
            if !q.double_sided && ndotv <= 0.035 {
                continue;
            }
            let n_use = if ndotv < 0.0 {
                V3::new(-n.x, -n.y, -n.z)
            } else {
                n
            };

            let diff = n_use.dot(light_dir).max(0.0);
            let rim = n_use.dot(rim_dir).max(0.0) * 0.28;
            let half_v = light_dir.add(view_dir).norm();
            let spec = n_use.dot(half_v).max(0.0).powf(22.0) * q.specular * 0.65;
            let lum = (0.42 + diff * 0.56 + rim).max(q.emissive);

            let shade_ch = |ch: u8| -> u8 {
                (ch as f32 * lum + spec * 255.0).clamp(0.0, 255.0) as u8
            };
            let fill = Color32::from_rgba_unmultiplied(
                shade_ch(q.color.r()),
                shade_ch(q.color.g()),
                shade_ch(q.color.b()),
                q.color.a(),
            );

            let mut screen_pts = [Pos2::ZERO; 4];
            let mut ok = true;
            for (i, pt) in cam_pts.iter().enumerate() {
                let dz = cam_dist - pt.z;
                if dz <= 0.3 {
                    ok = false;
                    break;
                }
                let scale = fov / dz;
                screen_pts[i] = Pos2::new(
                    stage_center.x + pt.x * scale,
                    stage_center.y - pt.y * scale,
                );
            }
            if !ok {
                continue;
            }

            if q.group == RenderGroup::KeyboardRecessAndKeys && q.is_key {
                for sp in &screen_pts {
                    kbd_min_x = kbd_min_x.min(sp.x);
                    kbd_min_y = kbd_min_y.min(sp.y);
                    kbd_max_x = kbd_max_x.max(sp.x);
                    kbd_max_y = kbd_max_y.max(sp.y);
                }
            }

            let area2 = (screen_pts[1].x - screen_pts[0].x) * (screen_pts[2].y - screen_pts[0].y)
                - (screen_pts[1].y - screen_pts[0].y) * (screen_pts[2].x - screen_pts[0].x)
                + (screen_pts[2].x - screen_pts[0].x) * (screen_pts[3].y - screen_pts[0].y)
                - (screen_pts[2].y - screen_pts[0].y) * (screen_pts[3].x - screen_pts[0].x);
            let min_area = if q.is_key { 0.12 } else { 1.5 };
            if area2.abs() < min_area {
                continue;
            }

            let stroke = match q.stroke {
                Some(sc) if q.is_key => Stroke::new(0.85_f32, sc),
                Some(sc) if area2.abs() >= 14.0 => Stroke::new(0.8_f32, sc),
                _ => Stroke::NONE,
            };

            let eff_sub = if q.group == RenderGroup::BaseInteriorXRay && !base_top_visible {
                5u8.saturating_sub(q.sub_order)
            } else {
                q.sub_order
            };

            let (assembly_bucket, group_order) = assembly_and_group_for(q.group);
            items.push(DrawItem {
                assembly_bucket,
                group_order,
                sub_order: eff_sub,
                depth: center.z + q.micro_bias,
                payload: DrawPayload::Poly {
                    pts: screen_pts,
                    fill,
                    stroke,
                },
            });
        }

        // Update keyboard bounding rect for Hold-to-Lock + padlock placement
        if kbd_min_x.is_finite() && kbd_max_x > kbd_min_x {
            self.kbd_screen_rect = Some(Rect::from_min_max(
                Pos2::new(kbd_min_x, kbd_min_y),
                Pos2::new(kbd_max_x, kbd_max_y),
            ));
        } else {
            self.kbd_screen_rect = None;
        }

        // 3B. Live Desktop Projection (8x6 perspective-subdivided Mesh) inside ClipboardFrontScreen!
        if let Some(tex_id) = tel.desktop_tex_id {
            if dim < 0.96 {
                let vis = (1.0 - dim).clamp(0.0, 1.0);
                let x0 = -screen_w + 0.11;
                let x1 = screen_w - 0.11;
                let y_bot = 0.13;
                let y_top = screen_h - 0.13;
                let mz = sz + 0.005;

                let p0 = xform_lid(V3::new(x0, y_bot, mz)).rot_y(self.yaw).rot_x(self.pitch);
                let p1 = xform_lid(V3::new(x1, y_bot, mz)).rot_y(self.yaw).rot_x(self.pitch);
                let p2 = xform_lid(V3::new(x0, y_top, mz)).rot_y(self.yaw).rot_x(self.pitch);
                let sn = p1.sub(p0).cross(p2.sub(p0)).norm();
                let sc = V3::new(
                    (p0.x + p1.x + p2.x) / 3.0,
                    (p0.y + p1.y + p2.y) / 3.0,
                    (p0.z + p1.z + p2.z) / 3.0,
                );
                let sv = V3::new(-sc.x, -sc.y, cam_dist - sc.z).norm();
                let sndotv = sn.dot(sv);
                if sndotv > 0.035 {
                    let sdiff = sn.dot(light_dir).max(0.0);
                    let tint_v = ((226.0 + 29.0 * sdiff) * vis).clamp(0.0, 255.0) as u8;
                    let tint = Color32::from_rgba_unmultiplied(
                        tint_v,
                        tint_v,
                        tint_v,
                        (255.0 * vis) as u8,
                    );

                    const NX: usize = 8;
                    const NY: usize = 6;
                    let mut mesh = egui::Mesh::with_texture(tex_id);
                    let mut mesh_ok = true;
                    let mut depth_sum = 0.0_f32;
                    let mut depth_cnt = 0.0_f32;

                    for iy in 0..=NY {
                        let v_frac = iy as f32 / NY as f32;
                        let ly = y_top + (y_bot - y_top) * v_frac;
                        for ix in 0..=NX {
                            let u_frac = ix as f32 / NX as f32;
                            let lx = x0 + (x1 - x0) * u_frac;
                            let pt = xform_lid(V3::new(lx, ly, mz))
                                .rot_y(self.yaw)
                                .rot_x(self.pitch);
                            let dz = cam_dist - pt.z;
                            if dz <= 0.3 {
                                mesh_ok = false;
                                break;
                            }
                            let scale = fov / dz;
                            let spos = Pos2::new(
                                stage_center.x + pt.x * scale,
                                stage_center.y - pt.y * scale,
                            );
                            mesh.vertices.push(egui::epaint::Vertex {
                                pos: spos,
                                uv: Pos2::new(u_frac, v_frac),
                                color: tint,
                            });
                            depth_sum += pt.z;
                            depth_cnt += 1.0;
                        }
                        if !mesh_ok {
                            break;
                        }
                    }

                    if mesh_ok && depth_cnt > 0.0 {
                        let stride = (NX + 1) as u32;
                        for iy in 0..NY as u32 {
                            for ix in 0..NX as u32 {
                                let tl = iy * stride + ix;
                                let tr = tl + 1;
                                let bl = (iy + 1) * stride + ix;
                                let br = bl + 1;
                                mesh.add_triangle(tl, tr, bl);
                                mesh.add_triangle(tr, br, bl);
                            }
                        }
                        let (assembly_bucket, group_order) =
                            assembly_and_group_for(RenderGroup::ClipboardFrontScreen);
                        items.push(DrawItem {
                            assembly_bucket,
                            group_order,
                            sub_order: 2,
                            depth: (depth_sum / depth_cnt) + 0.004,
                            payload: DrawPayload::Mesh(mesh),
                        });
                    }
                }
            }
        }

        items.sort_by(|a, b| {
            a.assembly_bucket
                .cmp(&b.assembly_bucket)
                .then_with(|| a.group_order.cmp(&b.group_order))
                .then_with(|| a.sub_order.cmp(&b.sub_order))
                .then_with(|| {
                    a.depth
                        .partial_cmp(&b.depth)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        });

        for item in items.drain(..) {
            match item.payload {
                DrawPayload::Poly { pts, fill, stroke } => {
                    painter.add(Shape::convex_polygon(pts.to_vec(), fill, stroke));
                }
                DrawPayload::Mesh(mesh) => {
                    painter.add(Shape::mesh(mesh));
                }
            }
        }
        self.quads_buf = quads;
        self.items_buf = items;

        // 3C. PROCHOT Fire Embers & Rising Smoke Puffs from rear hinge vents
        if tel.prochot_active {
            for (vent_idx, vx) in [-0.78_f32, 0.78].iter().enumerate() {
                let vent_cam = V3::new(*vx, hinge_y + 0.12, hinge_z - 0.10)
                    .rot_y(self.yaw)
                    .rot_x(self.pitch);
                let dz = cam_dist - vent_cam.z;
                if dz > 0.3 {
                    let scale = fov / dz;
                    let anchor = Pos2::new(
                        stage_center.x + vent_cam.x * scale,
                        stage_center.y - vent_cam.y * scale,
                    );
                    // Rising gray smoke puffs
                    for k in 0..7 {
                        let phase = (self.anim_time * 0.75 + k as f32 * 0.19 + vent_idx as f32 * 0.31) % 1.0;
                        let sx = anchor.x + (phase * 5.0 + k as f32).sin() * (8.0 + phase * 10.0);
                        let sy = anchor.y - phase * 92.0;
                        let rad = 5.5 + phase * 11.0;
                        let a = ((1.0 - phase).powf(1.2) * 105.0) as u8;
                        painter.circle_filled(
                            Pos2::new(sx, sy),
                            rad,
                            Color32::from_rgba_unmultiplied(128, 134, 146, a),
                        );
                    }
                    // Hot orange/amber fire embers
                    for k in 0..6 {
                        let phase = (self.anim_time * 1.45 + k as f32 * 0.23 + vent_idx as f32 * 0.47) % 1.0;
                        let ex = anchor.x + (phase * 9.0 + k as f32 * 2.0).sin() * 11.0;
                        let ey = anchor.y - phase * 46.0;
                        let rad = (3.4 * (1.0 - phase * 0.5)).max(1.2);
                        let a = ((1.0 - phase) * 235.0) as u8;
                        let col = if k % 2 == 0 {
                            Color32::from_rgba_unmultiplied(255, 118, 34, a)
                        } else {
                            Color32::from_rgba_unmultiplied(255, 198, 56, a)
                        };
                        painter.circle_filled(Pos2::new(ex, ey), rad, col);
                    }
                }
            }
        }

        // 3D. Cool-mode gentle arctic airflow + frost shimmer particles
        if tel.cooling_active {
            for k in 0..9 {
                let phase = (self.anim_time * 0.9 + k as f32 * 0.37) % 1.0;
                let px = stage_center.x
                    + ((k as f32 - 4.0) * 24.0)
                    + (phase * 4.5 + k as f32).sin() * 8.0;
                let py = stage_center.y + 16.0 - phase * 112.0;
                let alpha = ((1.0 - (phase - 0.5).abs() * 2.0).clamp(0.0, 1.0) * 145.0) as u8;
                painter.circle_filled(
                    Pos2::new(px, py),
                    2.2 + (1.0 - phase) * 1.5,
                    Color32::from_rgba_unmultiplied(115, 236, 255, alpha),
                );
            }
        }

        // 3E. Keyboard Hold-to-Lock Progress Ring + Smooth Trembling Padlock + Spring Bounce + Particles
        let kbd_center = self
            .kbd_screen_rect
            .map(|kr| kr.center())
            .unwrap_or(Pos2::new(stage_center.x, stage_center.y + 34.0));

        if self.kbd_hold_active && !self.kbd_hold_fired && self.kbd_hold_progress > 0.02 {
            let ring_center = pointer_pos.unwrap_or(kbd_center);
            let ring_r = 22.0_f32;
            painter.circle_stroke(
                ring_center,
                ring_r,
                Stroke::new(3.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 45)),
            );
            let steps = ((self.kbd_hold_progress * 36.0).ceil() as usize).max(2);
            let mut arc_pts = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let frac = (i as f32 / steps as f32) * self.kbd_hold_progress;
                let ang = -std::f32::consts::FRAC_PI_2 + frac * std::f32::consts::TAU;
                arc_pts.push(Pos2::new(
                    ring_center.x + ang.cos() * ring_r,
                    ring_center.y + ang.sin() * ring_r,
                ));
            }
            let arc_col = if tel.kbd_cleaning_locked { p.green } else { p.accent };
            painter.add(Shape::line(arc_pts, Stroke::new(3.2_f32, arc_col)));
            painter.text(
                Pos2::new(ring_center.x, ring_center.y + 32.0),
                egui::Align2::CENTER_TOP,
                if tel.kbd_cleaning_locked {
                    "Soltando teclado..."
                } else {
                    "Travando p/ limpeza..."
                },
                egui::FontId::proportional(11.0),
                p.text_primary,
            );
        }

        // Particle burst near padlock
        for pt in &self.lock_particles {
            let t = (pt.life / pt.max_life).clamp(0.0, 1.0);
            let a = ((1.0 - t) * 240.0) as u8;
            let col = Color32::from_rgba_unmultiplied(pt.color.r(), pt.color.g(), pt.color.b(), a);
            painter.circle_filled(kbd_center + pt.offset, pt.size * (1.0 - t * 0.4), col);
        }

        // Smooth trembling padlock over keyboard when locked (or fading bounce right after unlock)
        if tel.kbd_cleaning_locked || self.lock_bounce_timer > 0.02 {
            let vis = if tel.kbd_cleaning_locked {
                1.0
            } else {
                self.lock_bounce_timer
            };
            let t_b = 1.0 - self.lock_bounce_timer;
            let spring_scale = if self.lock_bounce_timer > 0.0 {
                1.0 + 0.34 * (-t_b * 6.5).exp() * (t_b * 24.0).sin()
            } else {
                1.0 + (self.anim_time * 3.5).sin() * 0.03
            };
            let tremble_amp = if tel.kbd_cleaning_locked {
                2.2 + self.lock_bounce_timer * 4.5
            } else {
                self.lock_bounce_timer * 3.0
            };
            let tx = (self.anim_time * 38.0).sin() * tremble_amp;
            let ty = (self.anim_time * 31.0).cos() * tremble_amp * 0.65;
            let lock_c = Pos2::new(kbd_center.x + tx, kbd_center.y + ty);
            draw_padlock_badge(&painter, lock_c, spring_scale, tel.kbd_cleaning_locked, vis);
        }

        // 4. Minimal corner HUD overlays
        let logo_rect =
            Rect::from_min_size(Pos2::new(rect.left() + 16.0, rect.top() + 14.0), Vec2::splat(16.0));
        crate::theme::draw_windows_logo(&painter, logo_rect, p.dark);
        let title_galley = painter.layout_no_wrap(
            "Surface Book 3".to_string(),
            egui::FontId::proportional(13.5),
            p.text_primary,
        );
        let title_w = title_galley.size().x;
        let hud_right = format!(
            "CPU {:.2} GHz  ·  GTX {}{}",
            tel.cpu_mhz as f32 / 1000.0,
            tel.status_label,
            tel.gtx_temp_c
                .map(|t| format!(" {t}°C"))
                .unwrap_or_default()
        );
        let right_galley = painter.layout_no_wrap(
            hud_right.clone(),
            egui::FontId::proportional(11.5),
            p.text_secondary,
        );
        let right_w = right_galley.size().x;
        let hud_left_clip = Rect::from_min_max(
            Pos2::new(rect.left() + 36.0, rect.top() + 6.0),
            Pos2::new((rect.right() - right_w - 28.0).max(rect.left() + 80.0), rect.top() + 38.0),
        );
        let hud_left_p = painter.with_clip_rect(hud_left_clip);
        hud_left_p.text(
            Pos2::new(rect.left() + 40.0, rect.top() + 22.0),
            egui::Align2::LEFT_CENTER,
            "Surface Book 3",
            egui::FontId::proportional(13.5),
            p.text_primary,
        );

        let (mode_tag, mode_col) = if tel.prochot_active {
            ("PROCHOT · Quente", p.red)
        } else if tel.kbd_cleaning_locked {
            ("Teclado Travado (Limpeza)", p.amber)
        } else if tel.cooling_active {
            ("Modo Esfriar", p.cyan)
        } else if tel.pixels_off {
            ("Pixels Apagados", p.text_muted)
        } else if tel.boost_active {
            ("Modo Boost", p.green)
        } else {
            ("Ao vivo 3D", p.text_muted)
        };
        hud_left_p.text(
            Pos2::new(rect.left() + 40.0 + title_w + 8.0, rect.top() + 22.0),
            egui::Align2::LEFT_CENTER,
            format!("·  {mode_tag}"),
            egui::FontId::proportional(11.5),
            mode_col,
        );

        painter.text(
            Pos2::new(rect.right() - 16.0, rect.top() + 22.0),
            egui::Align2::RIGHT_CENTER,
            hud_right,
            egui::FontId::proportional(11.5),
            if tel.prochot_active {
                p.red
            } else if tel.cooling_active {
                p.cyan
            } else if tel.turbo_capped {
                p.amber
            } else {
                p.text_secondary
            },
        );

        let hint = format!(
            "Tela {}% · Base {}% ({})  ·  Arraste p/ girar · Role p/ zoom · Segure no teclado p/ limpar",
            tel.tablet_bat_pct,
            tel.base_bat_pct,
            if tel.ac_online { "Tomada" } else { "Bateria" }
        );
        let hint_clip = Rect::from_min_max(
            Pos2::new(rect.left() + 12.0, rect.bottom() - 26.0),
            Pos2::new((rect.right() - 12.0).max(rect.left() + 60.0), rect.bottom() - 2.0),
        );
        painter.with_clip_rect(hint_clip).text(
            Pos2::new(rect.left() + 16.0, rect.bottom() - 14.0),
            egui::Align2::LEFT_CENTER,
            hint,
            egui::FontId::proportional(10.6),
            p.text_muted,
        );

        painter.rect_stroke(
            rect,
            CornerRadius::same(13),
            Stroke::new(1.0_f32, p.border),
            egui::StrokeKind::Inside,
        );

        // 5. Minimalist Wintoys-style animation preset pill bar beneath the 3D stage
        ui.add_space(7.0);
        ui.horizontal_wrapped(|ui| {
            let mut preset_btn = |label: &str, active: bool| -> bool {
                let btn = egui::Button::new(
                    egui::RichText::new(label)
                        .size(11.8)
                        .color(if active { p.accent } else { p.text_secondary }),
                )
                .fill(if active { p.accent_soft } else { p.bg_card })
                .stroke(Stroke::new(
                    1.0_f32,
                    if active {
                        Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 145)
                    } else {
                        p.border
                    },
                ))
                .corner_radius(CornerRadius::same(14));
                ui.add(btn).clicked()
            };

            if preset_btn(
                "Laptop 3D",
                self.preset == ViewPreset::Hero
                    && !self.preview_detach
                    && !self.studio_mode
                    && !self.xray_gtx,
            ) {
                self.apply_preset(ViewPreset::Hero);
            }
            if preset_btn(
                if self.preview_detach {
                    "Encaixar Tela"
                } else {
                    "Soltar Tela"
                },
                self.preview_detach,
            ) {
                if self.preview_detach {
                    self.apply_preset(ViewPreset::Hero);
                } else {
                    self.studio_mode = false;
                    self.preview_detach = true;
                    self.preset = ViewPreset::DetachPreview;
                    self.target_yaw = -0.68;
                    self.target_pitch = 0.24;
                    self.auto_rotate = false;
                }
            }
            if preset_btn("Modo Estúdio", self.studio_mode) {
                if !self.studio_mode
                    && tel.safe_studio_guard
                    && (tel.gtx_detached || tel.gtx_problem)
                {
                    self.studio_guard_blocked = true;
                } else if self.studio_mode {
                    self.apply_preset(ViewPreset::Hero);
                } else {
                    self.preview_detach = false;
                    self.xray_gtx = false;
                    self.studio_mode = true;
                    self.preset = ViewPreset::StudioMode;
                    self.target_yaw = -0.55;
                    self.target_pitch = 0.46;
                    self.auto_rotate = true;
                }
            }
            if preset_btn("Logo Tampa", self.preset == ViewPreset::BackLogo) {
                self.apply_preset(ViewPreset::BackLogo);
            }
            if preset_btn("Raio-X GTX", self.xray_gtx) {
                if self.xray_gtx {
                    self.apply_preset(ViewPreset::Hero);
                } else {
                    self.studio_mode = false;
                    self.preview_detach = false;
                    self.xray_gtx = true;
                    self.preset = ViewPreset::XrayGtx;
                    self.target_pitch = 0.58;
                }
            }
            if preset_btn(
                if self.auto_rotate {
                    "Pausar Giro"
                } else {
                    "Auto-Girar"
                },
                self.auto_rotate,
            ) {
                self.auto_rotate = !self.auto_rotate;
            }

            if tel.kbd_cleaning_locked {
                let ubtn = egui::Button::new(
                    egui::RichText::new("Destravar Teclado")
                        .size(11.8)
                        .strong()
                        .color(p.amber),
                )
                .fill(p.amber_soft)
                .stroke(Stroke::new(1.0_f32, p.amber))
                .corner_radius(CornerRadius::same(14));
                if ui
                    .add(ubtn)
                    .on_hover_text("Libera o teclado imediatamente após a limpeza.")
                    .clicked()
                {
                    self.unlock_kbd_requested = true;
                }
            }
        });
    }
}

fn draw_padlock_badge(
    painter: &egui::Painter,
    center: Pos2,
    scale: f32,
    locked: bool,
    vis: f32,
) {
    let a = (235.0 * vis).clamp(0.0, 255.0) as u8;
    let body_w = 28.0 * scale;
    let body_h = 22.0 * scale;
    let halo_r = 26.0 * scale;
    let accent = if locked {
        Color32::from_rgba_unmultiplied(248, 184, 64, a)
    } else {
        Color32::from_rgba_unmultiplied(84, 214, 128, a)
    };
    let halo = if locked {
        Color32::from_rgba_unmultiplied(248, 184, 64, (45.0 * vis) as u8)
    } else {
        Color32::from_rgba_unmultiplied(84, 214, 128, (45.0 * vis) as u8)
    };
    painter.circle_filled(center, halo_r, halo);
    painter.circle_stroke(center, halo_r, Stroke::new(1.2_f32, accent));

    // Shackle arc
    let shackle_r = 8.5 * scale;
    let shackle_c = Pos2::new(center.x, center.y - body_h * 0.34);
    let mut shackle_pts = Vec::with_capacity(13);
    for i in 0..=12 {
        let ang = std::f32::consts::PI + (i as f32 / 12.0) * std::f32::consts::PI;
        let lift = if locked { 0.0 } else { -3.5 * scale };
        shackle_pts.push(Pos2::new(
            shackle_c.x + ang.cos() * shackle_r,
            shackle_c.y + ang.sin() * shackle_r + lift,
        ));
    }
    painter.add(Shape::line(shackle_pts, Stroke::new(2.8_f32 * scale, accent)));

    // Body
    let body = Rect::from_center_size(
        Pos2::new(center.x, center.y + 4.5 * scale),
        Vec2::new(body_w, body_h),
    );
    painter.rect_filled(
        body,
        CornerRadius::same((5.0 * scale) as u8),
        Color32::from_rgba_unmultiplied(24, 28, 36, a),
    );
    painter.rect_stroke(
        body,
        CornerRadius::same((5.0 * scale) as u8),
        Stroke::new(1.8_f32 * scale, accent),
        egui::StrokeKind::Inside,
    );
    // Keyhole dot
    painter.circle_filled(Pos2::new(body.center().x, body.center().y - 1.0), 2.5 * scale, accent);
    painter.line_segment(
        [
            Pos2::new(body.center().x, body.center().y),
            Pos2::new(body.center().x, body.center().y + 5.0 * scale),
        ],
        Stroke::new(2.0_f32 * scale, accent),
    );
}

/// Circular 16-sided fan shroud + metallic hub + 7 swept blades (strictly above PCB in `BaseInteriorXRay`!).
#[allow(clippy::too_many_arguments)]
fn add_circular_fan_y(
    out: &mut Vec<Quad3D>,
    cx: f32,
    y: f32,
    cz: f32,
    radius: f32,
    phase: f32,
    blade_color: Color32,
) {
    // Circular shroud (no radial spoke strokes!) + thin 16-segment outer ring
    let segments = 8usize;
    let shroud_col = Color32::from_rgb(18, 22, 30);
    let ring_col = Color32::from_rgba_unmultiplied(
        blade_color.r(),
        blade_color.g(),
        blade_color.b(),
        145,
    );
    for s in 0..segments {
        let a0 = (s as f32 / segments as f32) * std::f32::consts::TAU;
        let a1 = ((s + 1) as f32 / segments as f32) * std::f32::consts::TAU;
        let amid = (a0 + a1) * 0.5;
        let r_in = radius * 0.14;
        out.push(Quad3D {
            pts: [
                V3::new(cx + a0.cos() * r_in, y - 0.002, cz + a0.sin() * r_in),
                V3::new(cx + a0.cos() * radius, y - 0.002, cz + a0.sin() * radius),
                V3::new(cx + amid.cos() * radius, y - 0.002, cz + amid.sin() * radius),
                V3::new(cx + a1.cos() * radius, y - 0.002, cz + a1.sin() * radius),
            ],
            color: shroud_col,
            stroke: None,
            specular: 0.3,
            emissive: 0.1,
            double_sided: true,
            group: RenderGroup::BaseInteriorXRay,
            sub_order: 4,
            micro_bias: 0.001,
            is_key: false,
        });
    }
    let ring_segs = 16usize;
    let r_ring_in = radius * 0.94;
    let r_ring_out = radius * 1.02;
    for s in 0..ring_segs {
        let a0 = (s as f32 / ring_segs as f32) * std::f32::consts::TAU;
        let a1 = ((s + 1) as f32 / ring_segs as f32) * std::f32::consts::TAU;
        out.push(Quad3D {
            pts: [
                V3::new(cx + a0.cos() * r_ring_in, y - 0.001, cz + a0.sin() * r_ring_in),
                V3::new(cx + a0.cos() * r_ring_out, y - 0.001, cz + a0.sin() * r_ring_out),
                V3::new(cx + a1.cos() * r_ring_out, y - 0.001, cz + a1.sin() * r_ring_out),
                V3::new(cx + a1.cos() * r_ring_in, y - 0.001, cz + a1.sin() * r_ring_in),
            ],
            color: ring_col,
            stroke: None,
            specular: 0.4,
            emissive: 0.25,
            double_sided: true,
            group: RenderGroup::BaseInteriorXRay,
            sub_order: 4,
            micro_bias: 0.002,
            is_key: false,
        });
    }

    // 7 swept turbine blades
    for b in 0..7 {
        let a = phase + (b as f32) * (std::f32::consts::TAU / 7.0);
        let (s, c) = a.sin_cos();
        let (s2, c2) = (a + 0.18).sin_cos();
        let perp_x = -s * radius * 0.16;
        let perp_z = c * radius * 0.16;
        let tip_x = cx + c2 * radius * 0.88;
        let tip_z = cz + s2 * radius * 0.88;
        out.push(Quad3D {
            pts: [
                V3::new(cx - perp_x * 0.40, y + 0.004, cz - perp_z * 0.40),
                V3::new(cx + perp_x * 0.40, y + 0.004, cz + perp_z * 0.40),
                V3::new(tip_x + perp_x * 0.85, y + 0.004, tip_z + perp_z * 0.85),
                V3::new(tip_x - perp_x * 0.85, y + 0.004, tip_z - perp_z * 0.85),
            ],
            color: blade_color,
            stroke: None,
            specular: 0.78,
            emissive: 0.35,
            double_sided: true,
            group: RenderGroup::BaseInteriorXRay,
            sub_order: 5,
            micro_bias: 0.002,
            is_key: false,
        });
    }

    // Center hub cap
    add_flat_rect_y(
        out,
        cx,
        y + 0.007,
        cz,
        radius * 0.22,
        radius * 0.22,
        Color32::from_rgb(200, 210, 224),
        None,
        0.9,
        0.2,
        RenderGroup::BaseInteriorXRay,
        5,
        0.003,
    );
}

#[allow(clippy::too_many_arguments)]
fn add_base_shell(
    out: &mut Vec<Quad3D>,
    c: V3,
    h: V3,
    top_color: Color32,
    side_color: Color32,
    spec: f32,
    xray: bool,
) {
    let x0 = c.x - h.x;
    let x1 = c.x + h.x;
    let y0 = c.y - h.y;
    let y1 = c.y + h.y;
    let z0 = c.z - h.z;
    let z1 = c.z + h.z;

    if !xray {
        add_flat_rect_y(
            out,
            c.x,
            y1,
            c.z,
            h.x,
            h.z,
            top_color,
            None,
            spec,
            0.0,
            RenderGroup::BaseShell,
            0,
            0.0,
        );
    }

    // Bottom, Front (+Z), Back (-Z), Right (+X), Left (-X) single clean faces
    let faces = [
        ([V3::new(x0, y0, z0), V3::new(x1, y0, z0), V3::new(x1, y0, z1), V3::new(x0, y0, z1)], side_color),
        ([V3::new(x0, y0, z1), V3::new(x1, y0, z1), V3::new(x1, y1, z1), V3::new(x0, y1, z1)], side_color),
        ([V3::new(x1, y0, z0), V3::new(x0, y0, z0), V3::new(x0, y1, z0), V3::new(x1, y1, z0)], side_color),
        ([V3::new(x1, y0, z1), V3::new(x1, y0, z0), V3::new(x1, y1, z0), V3::new(x1, y1, z1)], side_color),
        ([V3::new(x0, y0, z0), V3::new(x0, y0, z1), V3::new(x0, y1, z1), V3::new(x0, y1, z0)], side_color),
    ];
    for (pts, col) in faces {
        out.push(Quad3D {
            pts,
            color: col,
            stroke: None,
            specular: spec,
            emissive: 0.0,
            double_sided: xray,
            group: RenderGroup::BaseShell,
            sub_order: 0,
            micro_bias: 0.0,
            is_key: false,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn add_lid_chassis(
    out: &mut Vec<Quad3D>,
    c: V3,
    h: V3,
    face_color: Color32,
    side_color: Color32,
    spec: f32,
    xform: &impl Fn(V3) -> V3,
) {
    let x0 = c.x - h.x;
    let x1 = c.x + h.x;
    let y0 = c.y - h.y;
    let y1 = c.y + h.y;
    let z0 = c.z - h.z;
    let z1 = c.z + h.z;

    let faces = [
        // Front (+Z) and Back (-Z) single flat faces (zero grid seams!)
        ([V3::new(x0, y0, z1), V3::new(x1, y0, z1), V3::new(x1, y1, z1), V3::new(x0, y1, z1)], face_color),
        ([V3::new(x1, y0, z0), V3::new(x0, y0, z0), V3::new(x0, y1, z0), V3::new(x1, y1, z0)], face_color),
        // Top, Bottom, Right, Left edge walls
        ([V3::new(x0, y1, z1), V3::new(x1, y1, z1), V3::new(x1, y1, z0), V3::new(x0, y1, z0)], side_color),
        ([V3::new(x0, y0, z0), V3::new(x1, y0, z0), V3::new(x1, y0, z1), V3::new(x0, y0, z1)], side_color),
        ([V3::new(x1, y0, z1), V3::new(x1, y0, z0), V3::new(x1, y1, z0), V3::new(x1, y1, z1)], side_color),
        ([V3::new(x0, y0, z0), V3::new(x0, y0, z1), V3::new(x0, y1, z1), V3::new(x0, y1, z0)], side_color),
    ];
    for (pts, col) in faces {
        out.push(Quad3D {
            pts: [xform(pts[0]), xform(pts[1]), xform(pts[2]), xform(pts[3])],
            color: col,
            stroke: None,
            specular: spec,
            emissive: 0.0,
            double_sided: false,
            group: RenderGroup::ClipboardChassis,
            sub_order: 0,
            micro_bias: 0.0,
            is_key: false,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn add_box_grouped(
    out: &mut Vec<Quad3D>,
    c: V3,
    h: V3,
    top_color: Color32,
    side_color: Color32,
    spec: f32,
    double_sided: bool,
    group: RenderGroup,
    sub_order: u8,
) {
    let x0 = c.x - h.x;
    let x1 = c.x + h.x;
    let y0 = c.y - h.y;
    let y1 = c.y + h.y;
    let z0 = c.z - h.z;
    let z1 = c.z + h.z;

    let faces = [
        ([V3::new(x0, y1, z1), V3::new(x1, y1, z1), V3::new(x1, y1, z0), V3::new(x0, y1, z0)], top_color),
        ([V3::new(x0, y0, z0), V3::new(x1, y0, z0), V3::new(x1, y0, z1), V3::new(x0, y0, z1)], side_color),
        ([V3::new(x0, y0, z1), V3::new(x1, y0, z1), V3::new(x1, y1, z1), V3::new(x0, y1, z1)], side_color),
        ([V3::new(x1, y0, z0), V3::new(x0, y0, z0), V3::new(x0, y1, z0), V3::new(x1, y1, z0)], side_color),
        ([V3::new(x1, y0, z1), V3::new(x1, y0, z0), V3::new(x1, y1, z0), V3::new(x1, y1, z1)], side_color),
        ([V3::new(x0, y0, z0), V3::new(x0, y0, z1), V3::new(x0, y1, z1), V3::new(x0, y1, z0)], side_color),
    ];
    for (pts, col) in faces {
        out.push(Quad3D {
            pts,
            color: col,
            stroke: None,
            specular: spec,
            emissive: 0.0,
            double_sided,
            group,
            sub_order,
            micro_bias: (sub_order as f32) * 0.0008,
            is_key: false,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn add_flat_rect_y(
    out: &mut Vec<Quad3D>,
    cx: f32,
    y: f32,
    cz: f32,
    hx: f32,
    hz: f32,
    color: Color32,
    stroke: Option<Color32>,
    spec: f32,
    emissive: f32,
    group: RenderGroup,
    sub_order: u8,
    micro_bias: f32,
) {
    out.push(Quad3D {
        pts: [
            V3::new(cx - hx, y, cz + hz),
            V3::new(cx + hx, y, cz + hz),
            V3::new(cx + hx, y, cz - hz),
            V3::new(cx - hx, y, cz - hz),
        ],
        color,
        stroke,
        specular: spec,
        emissive,
        double_sided: false,
        group,
        sub_order,
        micro_bias,
        is_key: false,
    });
}

#[allow(clippy::too_many_arguments)]
fn add_flat_rect_x(
    out: &mut Vec<Quad3D>,
    x: f32,
    cy: f32,
    cz: f32,
    hy: f32,
    hz: f32,
    facing_pos_x: bool,
    color: Color32,
    group: RenderGroup,
    sub_order: u8,
    micro_bias: f32,
) {
    let pts = if facing_pos_x {
        [
            V3::new(x, cy - hy, cz + hz),
            V3::new(x, cy - hy, cz - hz),
            V3::new(x, cy + hy, cz - hz),
            V3::new(x, cy + hy, cz + hz),
        ]
    } else {
        [
            V3::new(x, cy - hy, cz - hz),
            V3::new(x, cy - hy, cz + hz),
            V3::new(x, cy + hy, cz + hz),
            V3::new(x, cy + hy, cz - hz),
        ]
    };
    out.push(Quad3D {
        pts,
        color,
        stroke: None,
        specular: 0.2,
        emissive: 0.0,
        double_sided: false,
        group,
        sub_order,
        micro_bias,
        is_key: false,
    });
}

#[allow(clippy::too_many_arguments)]
fn add_quad_xform(
    out: &mut Vec<Quad3D>,
    pts: [V3; 4],
    color: Color32,
    stroke: Option<Color32>,
    spec: f32,
    emissive: f32,
    group: RenderGroup,
    sub_order: u8,
    micro_bias: f32,
    xform: &impl Fn(V3) -> V3,
) {
    out.push(Quad3D {
        pts: [xform(pts[0]), xform(pts[1]), xform(pts[2]), xform(pts[3])],
        color,
        stroke,
        specular: spec,
        emissive,
        double_sided: false,
        group,
        sub_order,
        micro_bias,
        is_key: false,
    });
}

#[allow(clippy::too_many_arguments)]
fn add_windows_logo_3d(
    out: &mut Vec<Quad3D>,
    cx: f32,
    cy: f32,
    z: f32,
    size: f32,
    facing_pos_z: bool,
    colors: [Color32; 4],
    emissive: f32,
    group: RenderGroup,
    sub_order: u8,
    micro_bias: f32,
    xform: &impl Fn(V3) -> V3,
) {
    let gap = size * 0.09;
    let pane = (size - gap) * 0.5;
    let offsets = [
        (-gap * 0.5 - pane, gap * 0.5),
        (gap * 0.5, gap * 0.5),
        (-gap * 0.5 - pane, -gap * 0.5 - pane),
        (gap * 0.5, -gap * 0.5 - pane),
    ];
    for (i, (ox, oy)) in offsets.iter().enumerate() {
        let x0 = cx + ox;
        let x1 = x0 + pane;
        let y0 = cy + oy;
        let y1 = y0 + pane;
        let pts = if facing_pos_z {
            [
                V3::new(x0, y0, z),
                V3::new(x1, y0, z),
                V3::new(x1, y1, z),
                V3::new(x0, y1, z),
            ]
        } else {
            [
                V3::new(x1, y0, z),
                V3::new(x0, y0, z),
                V3::new(x0, y1, z),
                V3::new(x1, y1, z),
            ]
        };
        add_quad_xform(
            out,
            pts,
            colors[i],
            None,
            0.95,
            emissive,
            group,
            sub_order,
            micro_bias,
            xform,
        );
    }
}
