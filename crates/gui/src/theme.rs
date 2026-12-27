//! Minimalist Windows 11 Fluent / Wintoys-inspired theme with Apple-level breathing room,
//! clean Mica-like surfaces, crisp DPI-independent vector icons, and zero visual clutter.

use eframe::egui::{
    self, Color32, CornerRadius, Margin, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
};

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg_canvas: Color32,
    pub bg_sidebar: Color32,
    pub bg_toolbar: Color32,
    pub bg_card: Color32,
    pub bg_card_hover: Color32,
    pub bg_elevated: Color32,
    /// Opaque hairline divider color (prevents OpenGL backbuffer bleed on panel frames!)
    pub panel_divider: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub highlight_top: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_text: Color32,
    pub accent_soft: Color32,
    pub cyan: Color32,
    pub cyan_soft: Color32,
    pub purple: Color32,
    pub purple_soft: Color32,
    pub green: Color32,
    pub green_soft: Color32,
    pub amber: Color32,
    pub amber_soft: Color32,
    pub red: Color32,
    pub red_soft: Color32,
}

impl Palette {
    pub fn from_dark(dark: bool) -> Self {
        let translucent = crate::windows_transparency_enabled();
        let surf = |r: u8, g: u8, b: u8, a: u8| -> Color32 {
            if translucent {
                Color32::from_rgba_unmultiplied(r, g, b, a)
            } else {
                Color32::from_rgb(r, g, b)
            }
        };
        if dark {
            // Unified Windows 11 Fluent 2 Dark aesthetic (#1C1C1C / #202020 / #272727 / #2D2D2D / #383838)
            Self {
                dark: true,
                bg_canvas: surf(28, 28, 28, 186),
                bg_sidebar: surf(24, 24, 24, 192),
                bg_toolbar: surf(32, 32, 32, 196),
                bg_card: surf(39, 39, 39, 208),
                bg_card_hover: surf(45, 45, 45, 222),
                bg_elevated: surf(56, 56, 56, 228),
                panel_divider: Color32::from_rgb(56, 56, 56),
                border: Color32::from_rgba_unmultiplied(255, 255, 255, 24),
                border_strong: Color32::from_rgba_unmultiplied(255, 255, 255, 44),
                highlight_top: Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                text_primary: Color32::from_rgb(245, 247, 252),
                text_secondary: Color32::from_rgb(178, 184, 196),
                text_muted: Color32::from_rgb(132, 138, 150),
                accent: Color32::from_rgb(76, 194, 255), // Authentic Win11 Fluent Sky Blue
                accent_text: Color32::from_rgb(14, 24, 36),
                accent_soft: Color32::from_rgba_unmultiplied(76, 194, 255, 34),
                cyan: Color32::from_rgb(45, 212, 191), // Distinct Fluent Teal (#2DD4BF)
                cyan_soft: Color32::from_rgba_unmultiplied(45, 212, 191, 30),
                purple: Color32::from_rgb(184, 134, 255),
                purple_soft: Color32::from_rgba_unmultiplied(184, 134, 255, 30),
                green: Color32::from_rgb(84, 214, 128),
                green_soft: Color32::from_rgba_unmultiplied(84, 214, 128, 28),
                amber: Color32::from_rgb(248, 184, 64),
                amber_soft: Color32::from_rgba_unmultiplied(248, 184, 64, 30),
                red: Color32::from_rgb(255, 102, 96),
                red_soft: Color32::from_rgba_unmultiplied(255, 102, 96, 30),
            }
        } else {
            // Airy Windows 11 Mica/Wintoys Translucent Light aesthetic
            Self {
                dark: false,
                bg_canvas: surf(240, 243, 248, 188),
                bg_sidebar: surf(233, 237, 244, 196),
                bg_toolbar: surf(240, 243, 248, 202),
                bg_card: surf(255, 255, 255, 212),
                bg_card_hover: surf(246, 248, 252, 226),
                bg_elevated: surf(236, 240, 247, 224),
                panel_divider: Color32::from_rgb(214, 220, 230),
                border: Color32::from_rgba_unmultiplied(15, 23, 42, 22),
                border_strong: Color32::from_rgba_unmultiplied(15, 23, 42, 42),
                highlight_top: Color32::from_rgba_unmultiplied(255, 255, 255, 200),
                text_primary: Color32::from_rgb(22, 26, 36),
                text_secondary: Color32::from_rgb(84, 94, 112),
                text_muted: Color32::from_rgb(132, 142, 160),
                accent: Color32::from_rgb(0, 103, 192), // Authentic Win11 Light Fluent Blue
                accent_text: Color32::WHITE,
                accent_soft: Color32::from_rgba_unmultiplied(0, 103, 192, 24),
                cyan: Color32::from_rgb(13, 148, 136), // Distinct Fluent Teal (#0D9488)
                cyan_soft: Color32::from_rgba_unmultiplied(13, 148, 136, 24),
                purple: Color32::from_rgb(124, 77, 214),
                purple_soft: Color32::from_rgba_unmultiplied(124, 77, 214, 24),
                green: Color32::from_rgb(22, 146, 68),
                green_soft: Color32::from_rgba_unmultiplied(22, 146, 68, 24),
                amber: Color32::from_rgb(186, 112, 0),
                amber_soft: Color32::from_rgba_unmultiplied(212, 132, 0, 24),
                red: Color32::from_rgb(198, 42, 42),
                red_soft: Color32::from_rgba_unmultiplied(198, 42, 42, 22),
            }
        }
    }
}

/// Load Windows' native Segoe UI Variable font (0 bytes added to binary!) and configure calm Fluent spacing.
pub fn configure_fonts_and_style(ctx: &egui::Context, dark: bool) {
    let mut fonts = egui::FontDefinitions::default();
    let primary_candidates = [
        ("segoe", r"C:\Windows\Fonts\SegUIVar.ttf"),
        ("segoe_std", r"C:\Windows\Fonts\segoeui.ttf"),
        ("arial", r"C:\Windows\Fonts\arial.ttf"),
    ];
    for (name, path) in primary_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert(name.to_owned(), egui::FontData::from_owned(bytes).into());
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, name.to_owned());
            break;
        }
    }
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\seguisym.ttf") {
        fonts
            .font_data
            .insert("segoe_sym".to_owned(), egui::FontData::from_owned(bytes).into());
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .push("segoe_sym".to_owned());
    }
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\consola.ttf") {
        fonts
            .font_data
            .insert("consolas".to_owned(), egui::FontData::from_owned(bytes).into());
        fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .insert(0, "consolas".to_owned());
    }
    if let Some(prop_first) = fonts
        .families
        .get(&egui::FontFamily::Proportional)
        .and_then(|v| v.first().cloned())
    {
        let mono = fonts.families.entry(egui::FontFamily::Monospace).or_default();
        if !mono.contains(&prop_first) {
            mono.push(prop_first);
        }
    }
    if fonts.font_data.contains_key("segoe_sym") {
        let mono = fonts.families.entry(egui::FontFamily::Monospace).or_default();
        if !mono.iter().any(|s| s == "segoe_sym") {
            mono.push("segoe_sym".to_owned());
        }
    }
    ctx.set_fonts(fonts);
    apply_theme(ctx, dark);
}

pub fn apply_theme(ctx: &egui::Context, dark: bool) {
    let p = Palette::from_dark(dark);
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };

    visuals.panel_fill = p.bg_canvas;
    visuals.window_fill = p.bg_card;
    visuals.extreme_bg_color = p.bg_sidebar;
    visuals.faint_bg_color = p.bg_elevated;
    visuals.selection.bg_fill = p.accent;
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent_text);
    visuals.override_text_color = Some(p.text_primary);

    visuals.widgets.noninteractive.bg_fill = p.bg_card;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = p.bg_elevated;
    visuals.widgets.inactive.weak_bg_fill = p.bg_elevated;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(7);

    visuals.widgets.hovered.bg_fill = p.bg_card_hover;
    visuals.widgets.hovered.weak_bg_fill = p.bg_card_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.border_strong);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(7);

    visuals.widgets.active.bg_fill = p.accent_soft;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.active.corner_radius = CornerRadius::same(7);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 7.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.window_margin = Margin::same(14);
    ctx.set_style(style);
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum IconKind {
    Home,
    Game,
    God,
    Shield,
    Power,
    Windows,
    Tools,
    Snowflake,
    MoonPixels,
    Rocket,
    Search,
    Sun,
    Moon,
    Refresh,
    Display,
    Cpu,
    Battery,
    Memory,
}

/// Crisp DPI-independent Fluent / SF-inspired monochrome vector icons.
pub fn draw_icon(painter: &egui::Painter, rect: Rect, kind: IconKind, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.5;
    let st = Stroke::new((s * 0.20).clamp(1.25, 1.85), color);

    match kind {
        IconKind::Windows => {
            draw_windows_logo_tinted(painter, rect.shrink(s * 0.14), color);
        }
        IconKind::Home => {
            let roof_top = Pos2::new(c.x, c.y - s * 0.78);
            let roof_l = Pos2::new(c.x - s * 0.80, c.y - s * 0.06);
            let roof_r = Pos2::new(c.x + s * 0.80, c.y - s * 0.06);
            painter.line_segment([roof_l, roof_top], st);
            painter.line_segment([roof_top, roof_r], st);
            let body = Rect::from_min_max(
                Pos2::new(c.x - s * 0.54, c.y - s * 0.08),
                Pos2::new(c.x + s * 0.54, c.y + s * 0.76),
            );
            painter.rect_stroke(body, CornerRadius::same(2), st, StrokeKind::Middle);
            let door = Rect::from_min_max(
                Pos2::new(c.x - s * 0.15, c.y + s * 0.30),
                Pos2::new(c.x + s * 0.15, c.y + s * 0.76),
            );
            painter.rect_filled(door, CornerRadius::same(1), color);
        }
        IconKind::Game => {
            let body = Rect::from_center_size(c, Vec2::new(s * 1.68, s * 1.10));
            painter.rect_stroke(body, CornerRadius::same((s * 0.50) as u8), st, StrokeKind::Middle);
            let dl = Pos2::new(c.x - s * 0.40, c.y);
            painter.line_segment([Pos2::new(dl.x - s * 0.18, dl.y), Pos2::new(dl.x + s * 0.18, dl.y)], st);
            painter.line_segment([Pos2::new(dl.x, dl.y - s * 0.18), Pos2::new(dl.x, dl.y + s * 0.18)], st);
            painter.circle_filled(Pos2::new(c.x + s * 0.44, c.y - s * 0.14), s * 0.11, color);
            painter.circle_filled(Pos2::new(c.x + s * 0.26, c.y + s * 0.15), s * 0.11, color);
        }
        IconKind::God => {
            let pts = [
                Pos2::new(c.x, c.y - s * 0.84),
                Pos2::new(c.x + s * 0.24, c.y - s * 0.24),
                Pos2::new(c.x + s * 0.84, c.y),
                Pos2::new(c.x + s * 0.24, c.y + s * 0.24),
                Pos2::new(c.x, c.y + s * 0.84),
                Pos2::new(c.x - s * 0.24, c.y + s * 0.24),
                Pos2::new(c.x - s * 0.84, c.y),
                Pos2::new(c.x - s * 0.24, c.y - s * 0.24),
            ];
            for i in 0..pts.len() {
                painter.line_segment([pts[i], pts[(i + 1) % pts.len()]], st);
            }
            painter.circle_filled(c, s * 0.15, color);
        }
        IconKind::Shield => {
            let pts = [
                Pos2::new(c.x, c.y - s * 0.84),
                Pos2::new(c.x + s * 0.70, c.y - s * 0.54),
                Pos2::new(c.x + s * 0.60, c.y + s * 0.24),
                Pos2::new(c.x, c.y + s * 0.84),
                Pos2::new(c.x - s * 0.60, c.y + s * 0.24),
                Pos2::new(c.x - s * 0.70, c.y - s * 0.54),
            ];
            for i in 0..pts.len() {
                painter.line_segment([pts[i], pts[(i + 1) % pts.len()]], st);
            }
            painter.line_segment(
                [Pos2::new(c.x - s * 0.24, c.y + s * 0.02), Pos2::new(c.x - s * 0.04, c.y + s * 0.22)],
                st,
            );
            painter.line_segment(
                [Pos2::new(c.x - s * 0.04, c.y + s * 0.22), Pos2::new(c.x + s * 0.30, c.y - s * 0.18)],
                st,
            );
        }
        IconKind::Power => {
            let pts = [
                Pos2::new(c.x + s * 0.14, c.y - s * 0.84),
                Pos2::new(c.x - s * 0.50, c.y + s * 0.08),
                Pos2::new(c.x + s * 0.04, c.y + s * 0.08),
                Pos2::new(c.x - s * 0.14, c.y + s * 0.84),
                Pos2::new(c.x + s * 0.50, c.y - s * 0.08),
                Pos2::new(c.x - s * 0.04, c.y - s * 0.08),
            ];
            for i in 0..pts.len() {
                painter.line_segment([pts[i], pts[(i + 1) % pts.len()]], st);
            }
        }
        IconKind::Tools => {
            for (dy, knob_x) in [(-0.44, -0.22), (0.0, 0.28), (0.44, -0.10)] {
                let y = c.y + s * dy;
                painter.line_segment([Pos2::new(c.x - s * 0.72, y), Pos2::new(c.x + s * 0.72, y)], st);
                painter.circle_filled(Pos2::new(c.x + s * knob_x, y), s * 0.18, color);
            }
        }
        IconKind::Snowflake => {
            for k in 0..3 {
                let ang = (k as f32) * std::f32::consts::FRAC_PI_3;
                let dx = ang.cos() * s * 0.80;
                let dy = ang.sin() * s * 0.80;
                painter.line_segment([Pos2::new(c.x - dx, c.y - dy), Pos2::new(c.x + dx, c.y + dy)], st);
                for sign in [-1.0_f32, 1.0] {
                    let tx = c.x + dx * 0.62 * sign;
                    let ty = c.y + dy * 0.62 * sign;
                    for side in [-0.55_f32, 0.55] {
                        let a2 = ang + side;
                        let bx = tx + a2.cos() * s * 0.26 * sign;
                        let by = ty + a2.sin() * s * 0.26 * sign;
                        painter.line_segment([Pos2::new(tx, ty), Pos2::new(bx, by)], st);
                    }
                }
            }
            painter.circle_filled(c, s * 0.13, color);
        }
        IconKind::MoonPixels => {
            let disp = Rect::from_center_size(Pos2::new(c.x, c.y - s * 0.12), Vec2::new(s * 1.48, s * 1.02));
            painter.rect_stroke(disp, CornerRadius::same(3), st, StrokeKind::Middle);
            painter.line_segment(
                [Pos2::new(c.x - s * 0.34, c.y + s * 0.68), Pos2::new(c.x + s * 0.34, c.y + s * 0.68)],
                st,
            );
            painter.line_segment(
                [Pos2::new(c.x, c.y + s * 0.40), Pos2::new(c.x, c.y + s * 0.68)],
                st,
            );
            painter.line_segment(
                [Pos2::new(c.x - s * 0.64, c.y - s * 0.60), Pos2::new(c.x + s * 0.64, c.y + s * 0.36)],
                st,
            );
        }
        IconKind::Rocket => {
            for off in [-0.20_f32, 0.26] {
                let cy = c.y + s * off;
                painter.line_segment([Pos2::new(c.x - s * 0.56, cy + s * 0.24), Pos2::new(c.x, cy - s * 0.32)], st);
                painter.line_segment([Pos2::new(c.x, cy - s * 0.32), Pos2::new(c.x + s * 0.56, cy + s * 0.24)], st);
            }
        }
        IconKind::Search => {
            let lens = Pos2::new(c.x - s * 0.16, c.y - s * 0.16);
            painter.circle_stroke(lens, s * 0.50, st);
            painter.line_segment(
                [Pos2::new(lens.x + s * 0.36, lens.y + s * 0.36), Pos2::new(c.x + s * 0.72, c.y + s * 0.72)],
                st,
            );
        }
        IconKind::Sun => {
            painter.circle_stroke(c, s * 0.35, st);
            for k in 0..8 {
                let a = (k as f32) * std::f32::consts::FRAC_PI_4;
                painter.line_segment(
                    [
                        Pos2::new(c.x + a.cos() * s * 0.56, c.y + a.sin() * s * 0.56),
                        Pos2::new(c.x + a.cos() * s * 0.82, c.y + a.sin() * s * 0.82),
                    ],
                    st,
                );
            }
        }
        IconKind::Moon => {
            let pts = moon_crescent_points(c, s);
            painter.add(egui::Shape::closed_line(pts, st));
        }
        IconKind::Refresh => {
            // Crisp open circular arrow arc
            let r = s * 0.56;
            let mut prev: Option<Pos2> = None;
            for i in 0..=14 {
                let a = (-25.0_f32 + (i as f32 / 14.0) * 305.0).to_radians();
                let pt = Pos2::new(c.x + a.cos() * r, c.y + a.sin() * r);
                if let Some(p0) = prev {
                    painter.line_segment([p0, pt], st);
                }
                prev = Some(pt);
            }
            let tip = Pos2::new(c.x + (-25.0_f32).to_radians().cos() * r, c.y + (-25.0_f32).to_radians().sin() * r);
            painter.line_segment([tip, Pos2::new(tip.x - s * 0.34, tip.y - s * 0.08)], st);
            painter.line_segment([tip, Pos2::new(tip.x + s * 0.02, tip.y - s * 0.34)], st);
        }
        IconKind::Display => {
            let scr = Rect::from_center_size(Pos2::new(c.x, c.y - s * 0.12), Vec2::new(s * 1.48, s * 1.0));
            painter.rect_stroke(scr, CornerRadius::same(2), st, StrokeKind::Middle);
            painter.line_segment([Pos2::new(c.x - s * 0.34, c.y + s * 0.66), Pos2::new(c.x + s * 0.34, c.y + s * 0.66)], st);
            painter.line_segment([Pos2::new(c.x, c.y + s * 0.38), Pos2::new(c.x, c.y + s * 0.66)], st);
        }
        IconKind::Cpu => {
            let core = Rect::from_center_size(c, Vec2::splat(s * 1.04));
            painter.rect_stroke(core, CornerRadius::same(2), st, StrokeKind::Middle);
            painter.rect_filled(Rect::from_center_size(c, Vec2::splat(s * 0.44)), CornerRadius::same(1), color);
            for off in [-0.28_f32, 0.28] {
                painter.line_segment([Pos2::new(c.x + s * off, c.y - s * 0.54), Pos2::new(c.x + s * off, c.y - s * 0.78)], st);
                painter.line_segment([Pos2::new(c.x + s * off, c.y + s * 0.54), Pos2::new(c.x + s * off, c.y + s * 0.78)], st);
                painter.line_segment([Pos2::new(c.x - s * 0.54, c.y + s * off), Pos2::new(c.x - s * 0.78, c.y + s * off)], st);
                painter.line_segment([Pos2::new(c.x + s * 0.54, c.y + s * off), Pos2::new(c.x + s * 0.78, c.y + s * off)], st);
            }
        }
        IconKind::Battery => {
            let body = Rect::from_center_size(Pos2::new(c.x - s * 0.06, c.y), Vec2::new(s * 1.36, s * 0.84));
            painter.rect_stroke(body, CornerRadius::same(2), st, StrokeKind::Middle);
            let tip = Rect::from_center_size(Pos2::new(body.right() + s * 0.14, c.y), Vec2::new(s * 0.16, s * 0.36));
            painter.rect_filled(tip, CornerRadius::same(1), color);
            let fill = Rect::from_min_max(
                Pos2::new(body.left() + s * 0.16, body.top() + s * 0.18),
                Pos2::new(body.right() - s * 0.26, body.bottom() - s * 0.18),
            );
            painter.rect_filled(fill, CornerRadius::same(1), color);
        }
        IconKind::Memory => {
            let stick = Rect::from_center_size(c, Vec2::new(s * 1.48, s * 0.76));
            painter.rect_stroke(stick, CornerRadius::same(2), st, StrokeKind::Middle);
            for dx in [-0.42_f32, 0.0, 0.42] {
                let chip = Rect::from_center_size(Pos2::new(c.x + s * dx, c.y), Vec2::new(s * 0.24, s * 0.36));
                painter.rect_filled(chip, CornerRadius::same(1), color);
            }
        }
    }
}

/// Crisp vector Windows 11 4-pane logo.
pub fn draw_windows_logo(painter: &egui::Painter, rect: Rect, bright: bool) {
    let gap = (rect.width() * 0.09).max(1.4);
    let half_w = (rect.width() - gap) * 0.5;
    let half_h = (rect.height() - gap) * 0.5;
    let r = CornerRadius::same((rect.width() * 0.09).clamp(1.0, 3.0) as u8);

    let colors = if bright {
        [
            Color32::from_rgb(88, 200, 255),
            Color32::from_rgb(56, 174, 255),
            Color32::from_rgb(36, 148, 245),
            Color32::from_rgb(16, 120, 224),
        ]
    } else {
        [
            Color32::from_rgb(0, 146, 238),
            Color32::from_rgb(0, 128, 220),
            Color32::from_rgb(0, 112, 202),
            Color32::from_rgb(0, 96, 180),
        ]
    };

    let tl = Rect::from_min_size(rect.min, Vec2::new(half_w, half_h));
    let tr = Rect::from_min_size(Pos2::new(rect.min.x + half_w + gap, rect.min.y), Vec2::new(half_w, half_h));
    let bl = Rect::from_min_size(Pos2::new(rect.min.x, rect.min.y + half_h + gap), Vec2::new(half_w, half_h));
    let br = Rect::from_min_size(
        Pos2::new(rect.min.x + half_w + gap, rect.min.y + half_h + gap),
        Vec2::new(half_w, half_h),
    );

    painter.rect_filled(tl, r, colors[0]);
    painter.rect_filled(tr, r, colors[1]);
    painter.rect_filled(bl, r, colors[2]);
    painter.rect_filled(br, r, colors[3]);
}

fn draw_windows_logo_tinted(painter: &egui::Painter, rect: Rect, color: Color32) {
    let gap = (rect.width() * 0.11).max(1.2);
    let half_w = (rect.width() - gap) * 0.5;
    let half_h = (rect.height() - gap) * 0.5;
    let r = CornerRadius::same(1);
    let panes = [
        Rect::from_min_size(rect.min, Vec2::new(half_w, half_h)),
        Rect::from_min_size(Pos2::new(rect.min.x + half_w + gap, rect.min.y), Vec2::new(half_w, half_h)),
        Rect::from_min_size(Pos2::new(rect.min.x, rect.min.y + half_h + gap), Vec2::new(half_w, half_h)),
        Rect::from_min_size(
            Pos2::new(rect.min.x + half_w + gap, rect.min.y + half_h + gap),
            Vec2::new(half_w, half_h),
        ),
    ];
    for pane in panes {
        painter.rect_filled(pane, r, color);
    }
}

/// Quiet minimalist sidebar section divider / label.
pub fn nav_section_label(ui: &mut Ui, title: &str, p: &Palette) {
    ui.add_space(11.0);
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new(title)
                .size(10.2)
                .strong()
                .color(p.text_muted),
        );
    });
    ui.add_space(3.0);
}

/// Authentic Wintoys / Windows 11 Fluent NavigationView row:
/// subtle translucent pill background + crisp 3px vertical Fluent accent indicator bar on the left!
pub fn nav_sidebar_row(
    ui: &mut Ui,
    icon: IconKind,
    label: &str,
    selected: bool,
    badge: Option<(&str, Color32)>,
    p: &Palette,
) -> Response {
    let desired = Vec2::new(ui.available_width(), 34.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());

    let fill = if selected {
        if crate::windows_transparency_enabled() {
            if p.dark {
                Color32::from_rgba_unmultiplied(46, 52, 66, 212)
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, 226)
            }
        } else if p.dark {
            Color32::from_rgb(46, 52, 66)
        } else {
            Color32::WHITE
        }
    } else if resp.hovered() {
        if p.dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 10)
        } else {
            Color32::from_rgba_unmultiplied(15, 23, 42, 10)
        }
    } else {
        Color32::TRANSPARENT
    };

    ui.painter().rect_filled(rect, CornerRadius::same(7), fill);

    if selected {
        if !p.dark {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(7),
                Stroke::new(1.0_f32, p.border),
                StrokeKind::Inside,
            );
        }
        // Signature Windows 11 / Wintoys 3px vertical accent indicator pill on left edge
        let pill = Rect::from_min_max(
            Pos2::new(rect.left() + 2.0, rect.top() + 8.0),
            Pos2::new(rect.left() + 5.0, rect.bottom() - 8.0),
        );
        ui.painter().rect_filled(pill, CornerRadius::same(2), p.accent);
    }

    let icon_col = if selected { p.accent } else { p.text_secondary };
    let icon_rect = Rect::from_center_size(Pos2::new(rect.left() + 21.0, rect.center().y), Vec2::splat(14.5));
    draw_icon(ui.painter(), icon_rect, icon, icon_col);

    let text_col = if selected { p.text_primary } else { p.text_secondary };
    ui.painter().text(
        Pos2::new(rect.left() + 37.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.0),
        text_col,
    );

    if let Some((btxt, bcol)) = badge {
        let pill_col = Color32::from_rgba_unmultiplied(bcol.r(), bcol.g(), bcol.b(), if p.dark { 30 } else { 22 });
        let bw = (btxt.chars().count() as f32 * 5.8 + 12.0).clamp(28.0, 62.0);
        let brect = Rect::from_center_size(
            Pos2::new(rect.right() - bw * 0.5 - 8.0, rect.center().y),
            Vec2::new(bw, 17.0),
        );
        ui.painter().rect_filled(brect, CornerRadius::same(9), pill_col);
        ui.painter().text(
            brect.center(),
            egui::Align2::CENTER_CENTER,
            btxt,
            egui::FontId::proportional(10.0),
            bcol,
        );
    }

    resp
}

/// Calm, tactile Wintoys / Apple quick-action card (clipped safely so text NEVER overflows!).
pub fn control_center_tile(
    ui: &mut Ui,
    icon: IconKind,
    title: &str,
    subtitle: &str,
    active: bool,
    accent: Color32,
    p: &Palette,
) -> Response {
    let desired = Vec2::new(ui.available_width(), 68.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());

    let bg = if active {
        if p.dark {
            lerp_color(p.bg_card, accent, 0.14)
        } else {
            lerp_color(p.bg_card, accent, 0.08)
        }
    } else if resp.hovered() {
        p.bg_card_hover
    } else {
        p.bg_card
    };

    let border = if active {
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 140)
    } else if resp.hovered() {
        p.border_strong
    } else {
        p.border
    };

    ui.painter().rect_filled(rect, CornerRadius::same(11), bg);
    ui.painter()
        .rect_stroke(rect, CornerRadius::same(11), Stroke::new(1.0_f32, border), StrokeKind::Inside);

    // Clipped painter guarantees zero overflow at any window width or DPI
    let clip = ui.painter().with_clip_rect(rect.shrink2(Vec2::new(8.0, 2.0)));

    let well_center = Pos2::new(rect.left() + 26.0, rect.center().y);
    let well_bg = if active {
        accent
    } else {
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), if p.dark { 26 } else { 20 })
    };
    clip.circle_filled(well_center, 15.0, well_bg);
    let icon_fg = if active {
        if p.dark { Color32::from_rgb(18, 22, 30) } else { Color32::WHITE }
    } else {
        accent
    };
    draw_icon(
        &clip,
        Rect::from_center_size(well_center, Vec2::splat(14.5)),
        icon,
        icon_fg,
    );

    let tx = rect.left() + 50.0;
    clip.text(
        Pos2::new(tx, rect.center().y - 8.5),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(13.0),
        p.text_primary,
    );
    clip.text(
        Pos2::new(tx, rect.center().y + 9.5),
        egui::Align2::LEFT_CENTER,
        subtitle,
        egui::FontId::proportional(11.0),
        if active { accent } else { p.text_secondary },
    );

    if active {
        clip.circle_filled(
            Pos2::new(rect.right() - 12.0, rect.top() + 12.0),
            3.2,
            accent,
        );
    }

    resp
}

/// Clean Windows 11 Fluent / Apple-smooth spring toggle switch with explicit stable ID.
pub fn mac_toggle_id(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    on: &mut bool,
    p: &Palette,
    enabled: bool,
) -> Response {
    ui.push_id(id, |ui| {
        let desired = Vec2::new(40.0, 20.0);
        let (rect, mut resp) = ui.allocate_exact_size(desired, Sense::click());
        if enabled && resp.clicked() {
            *on = !*on;
            resp.mark_changed();
        }
        if ui.is_rect_visible(rect) {
            let how_on = ui.ctx().animate_bool_responsive(resp.id, *on);
            let radius = rect.height() * 0.5;
            let off_bg = if p.dark {
                Color32::from_rgb(56, 62, 76)
            } else {
                Color32::from_rgb(208, 214, 226)
            };
            let on_bg = if enabled { p.accent } else { p.text_muted };
            let bg = lerp_color(off_bg, on_bg, how_on);

            ui.painter()
                .rect_filled(rect, CornerRadius::same(radius as u8), bg);
            if !enabled {
                ui.painter().rect_stroke(
                    rect,
                    CornerRadius::same(radius as u8),
                    Stroke::new(1.0_f32, p.border_strong),
                    StrokeKind::Inside,
                );
            }

            let pad = 3.0;
            let knob_r = radius - pad;
            let cx = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
            let center = Pos2::new(cx, rect.center().y);
            let knob_col = if !enabled {
                Color32::from_rgb(185, 190, 200)
            } else if *on && p.dark {
                Color32::from_rgb(16, 22, 30)
            } else {
                Color32::WHITE
            };
            ui.painter().circle_filled(center, knob_r, knob_col);
        }
        resp
    })
    .inner
}

/// Clean Windows 11 Fluent / Apple-smooth spring toggle switch.
#[allow(dead_code)]
pub fn mac_toggle(ui: &mut Ui, on: &mut bool, p: &Palette, enabled: bool) -> Response {
    mac_toggle_id(ui, "mac_toggle_anon", on, p, enabled)
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(
        (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t) as u8,
        (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t) as u8,
        (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t) as u8,
        (a.a() as f32 + (b.a() as f32 - a.a() as f32) * t) as u8,
    )
}

/// Full-width Wintoys / Fluent calm card container (always aligns cleanly to the grid!).
pub fn glass_card<R>(ui: &mut Ui, p: &Palette, add_contents: impl FnOnce(&mut Ui) -> R) -> R {
    let target_w = (ui.available_width() - 30.0).max(160.0);
    let resp = egui::Frame::new()
        .fill(p.bg_card)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::same(15))
        .show(ui, |ui| {
            ui.set_min_width(target_w);
            add_contents(ui)
        });
    let r = resp.response.rect;
    ui.painter().line_segment(
        [Pos2::new(r.left() + 12.0, r.top() + 1.0), Pos2::new(r.right() - 12.0, r.top() + 1.0)],
        Stroke::new(1.0_f32, p.highlight_top),
    );
    resp.inner
}

/// Clean Wintoys setting row with explicit stable ID so dynamic banners/search NEVER shift toggle state!
pub fn mac_setting_row_id(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    title: &str,
    subtitle: &str,
    badge: Option<(&str, Color32, Color32)>,
    value: &mut bool,
    enabled: bool,
    p: &Palette,
) -> bool {
    ui.push_id(id, |ui| {
        let mut changed = false;
        let total_w = ui.available_width();
        let left_w = (total_w - 60.0).max(120.0);

        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_max_width(left_w);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(title).size(13.2).strong().color(p.text_primary));
                        if let Some((bt, fg, bg)) = badge {
                            pill_badge(ui, bt, fg, bg);
                        }
                    });
                    if !subtitle.is_empty() {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(subtitle)
                                    .size(11.6)
                                    .color(p.text_secondary),
                            )
                            .wrap(),
                        );
                    }
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if mac_toggle_id(ui, "toggle", value, p, enabled).changed() {
                    changed = true;
                }
            });
        });
        changed
    })
    .inner
}

/// Clean Wintoys setting row with strictly bounded left text column (keyed by `title`).
#[allow(dead_code)]
pub fn mac_setting_row(
    ui: &mut Ui,
    title: &str,
    subtitle: &str,
    badge: Option<(&str, Color32, Color32)>,
    value: &mut bool,
    enabled: bool,
    p: &Palette,
) -> bool {
    mac_setting_row_id(ui, title, title, subtitle, badge, value, enabled, p)
}

/// Tinted calm notice / alert banner card (full width).
pub fn banner_card<R>(
    ui: &mut Ui,
    fill: Color32,
    border: Color32,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let target_w = (ui.available_width() - 26.0).max(160.0);
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(13, 9))
        .show(ui, |ui| {
            ui.set_min_width(target_w);
            add_contents(ui)
        })
        .inner
}

/// Quiet rounded status pill badge.
pub fn pill_badge(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(20))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(10.8).strong().color(fg));
        });
}

/// Primary Fluent accent button.
pub fn primary_button(ui: &mut Ui, label: &str, p: &Palette) -> Response {
    let btn = egui::Button::new(egui::RichText::new(label).size(12.4).strong().color(p.accent_text))
        .fill(p.accent)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(7));
    ui.add(btn)
}

/// Subtle secondary Fluent button.
pub fn secondary_button(ui: &mut Ui, label: &str, p: &Palette) -> Response {
    let btn = egui::Button::new(egui::RichText::new(label).size(12.4).color(p.text_primary))
        .fill(p.bg_elevated)
        .stroke(Stroke::new(1.0_f32, p.border_strong))
        .corner_radius(CornerRadius::same(7));
    ui.add(btn)
}

/// Subtle danger/restore outline button.
pub fn danger_button(ui: &mut Ui, label: &str, p: &Palette) -> Response {
    let btn = egui::Button::new(egui::RichText::new(label).size(12.4).strong().color(p.red))
        .fill(p.red_soft)
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(p.red.r(), p.red.g(), p.red.b(), 110),
        ))
        .corner_radius(CornerRadius::same(7));
    ui.add(btn)
}

/// Subtle hairline divider inside cards.
pub fn hairline(ui: &mut Ui, p: &Palette) {
    ui.add_space(4.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().line_segment(
        [Pos2::new(rect.left(), rect.center().y), Pos2::new(rect.right(), rect.center().y)],
        Stroke::new(1.0_f32, p.border),
    );
    ui.add_space(4.0);
}

/// Crisp Fluent-style crescent moon polygon via exact circle-circle intersection:
/// outer circle centered at `c` (r_out = s * 0.68), inner cutout circle offset
/// toward upper-right (-42 deg) so the crescent forms a classic C-curve silhouette.
fn moon_crescent_points(c: Pos2, s: f32) -> Vec<Pos2> {
    let r_out = s * 0.68;
    let r_in = s * 0.56;
    let d = s * 0.44;
    let phi = (-42.0_f32).to_radians();
    let c_in = Pos2::new(c.x + phi.cos() * d, c.y + phi.sin() * d);

    let a = (r_out * r_out - r_in * r_in + d * d) / (2.0 * d);
    let alpha_out = (a / r_out).clamp(-1.0, 1.0).acos();
    let alpha_in = ((d - a) / r_in).clamp(-1.0, 1.0).acos();

    let mut pts: Vec<Pos2> = Vec::with_capacity(32);
    // Outer circular arc: right tip -> bottom -> left -> top tip
    let o0 = phi + alpha_out;
    let o1 = phi - alpha_out + std::f32::consts::TAU;
    let outer_steps = 18;
    for i in 0..=outer_steps {
        let ang = o0 + (o1 - o0) * (i as f32 / outer_steps as f32);
        pts.push(Pos2::new(c.x + ang.cos() * r_out, c.y + ang.sin() * r_out));
    }
    // Inner concave circular arc: top tip -> lower-left curve -> right tip
    let i0 = phi + std::f32::consts::PI + alpha_in;
    let i1 = phi + std::f32::consts::PI - alpha_in;
    let inner_steps = 12;
    for i in 1..inner_steps {
        let ang = i0 + (i1 - i0) * (i as f32 / inner_steps as f32);
        pts.push(Pos2::new(c_in.x + ang.cos() * r_in, c_in.y + ang.sin() * r_in));
    }
    pts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moon_crescent_geometry_is_well_proportioned_and_closed() {
        let c = Pos2::new(10.0, 10.0);
        let s = 7.0; // 14px toolbar icon
        let pts = moon_crescent_points(c, s);
        assert_eq!(pts.len(), 30);

        let r_out = s * 0.68;
        for pt in &pts {
            assert!(pt.x.is_finite() && pt.y.is_finite());
            let dist = (*pt - c).length();
            assert!(dist <= r_out + 1e-3, "point outside outer circle: {dist}");
        }

        // Adjacent segments (including wrap-around) must be short & continuous (no jumps)
        for i in 0..pts.len() {
            let step = (pts[(i + 1) % pts.len()] - pts[i]).length();
            assert!(step > 0.2 && step < 1.6, "unexpected step length {step} at index {i}");
        }

        // Belly thickness at outer midpoint (idx 9) vs inner midpoint (idx 24) ~41% of diameter
        let outer_belly = pts[9];
        let inner_belly = pts[24];
        let belly_thickness = (outer_belly - inner_belly).length();
        let ratio = belly_thickness / (2.0 * r_out);
        assert!(
            (0.38..=0.45).contains(&ratio),
            "crescent belly ratio out of balanced range: {ratio}"
        );
    }
}
