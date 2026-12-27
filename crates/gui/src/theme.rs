//! Apple HIG theme sobre o app existente: fundo agrupado, caixas sem borda,
//! botões preenchidos/cinza, toggles de sistema e ícones vetoriais próprios.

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
            // Apple HIG dark: grouped background, secondary grouped, systemBlue/Green/Red
            Self {
                dark: true,
                bg_canvas: surf(0, 0, 0, 235),
                bg_sidebar: surf(28, 28, 30, 235),
                bg_toolbar: surf(28, 28, 30, 235),
                bg_card: surf(28, 28, 30, 255),
                bg_card_hover: surf(44, 44, 46, 255),
                bg_elevated: surf(44, 44, 46, 255),
                panel_divider: Color32::from_rgb(56, 56, 58),
                border: Color32::from_rgba_unmultiplied(84, 84, 88, 160),
                text_primary: Color32::WHITE,
                text_secondary: Color32::from_rgba_unmultiplied(235, 235, 245, 153),
                text_muted: Color32::from_rgba_unmultiplied(235, 235, 245, 102),
                accent: Color32::from_rgb(10, 132, 255),
                accent_text: Color32::WHITE,
                accent_soft: Color32::from_rgba_unmultiplied(10, 132, 255, 38),
                cyan: Color32::from_rgb(10, 132, 255),
                cyan_soft: Color32::from_rgba_unmultiplied(10, 132, 255, 38),
                purple: Color32::from_rgba_unmultiplied(235, 235, 245, 153),
                purple_soft: Color32::from_rgba_unmultiplied(120, 120, 128, 44),
                green: Color32::from_rgb(48, 209, 88),
                green_soft: Color32::from_rgba_unmultiplied(48, 209, 88, 38),
                amber: Color32::from_rgb(255, 159, 10),
                amber_soft: Color32::from_rgba_unmultiplied(255, 159, 10, 38),
                red: Color32::from_rgb(255, 69, 58),
                red_soft: Color32::from_rgba_unmultiplied(255, 69, 58, 38),
            }
        } else {
            // Apple HIG light: systemGroupedBackground #F2F2F7, secondary white
            Self {
                dark: false,
                bg_canvas: surf(242, 242, 247, 245),
                bg_sidebar: surf(242, 242, 247, 245),
                bg_toolbar: surf(242, 242, 247, 245),
                bg_card: surf(255, 255, 255, 255),
                bg_card_hover: surf(242, 242, 247, 255),
                bg_elevated: Color32::from_rgba_unmultiplied(120, 120, 128, 31),
                panel_divider: Color32::from_rgb(209, 209, 214),
                border: Color32::from_rgba_unmultiplied(60, 60, 67, 74),
                text_primary: Color32::BLACK,
                text_secondary: Color32::from_rgba_unmultiplied(60, 60, 67, 153),
                text_muted: Color32::from_rgba_unmultiplied(60, 60, 67, 102),
                accent: Color32::from_rgb(0, 122, 255),
                accent_text: Color32::WHITE,
                accent_soft: Color32::from_rgba_unmultiplied(0, 122, 255, 26),
                cyan: Color32::from_rgb(0, 122, 255),
                cyan_soft: Color32::from_rgba_unmultiplied(0, 122, 255, 26),
                purple: Color32::from_rgba_unmultiplied(60, 60, 67, 153),
                purple_soft: Color32::from_rgba_unmultiplied(120, 120, 128, 31),
                green: Color32::from_rgb(52, 199, 89),
                green_soft: Color32::from_rgba_unmultiplied(52, 199, 89, 31),
                amber: Color32::from_rgb(255, 149, 0),
                amber_soft: Color32::from_rgba_unmultiplied(255, 149, 0, 31),
                red: Color32::from_rgb(255, 59, 48),
                red_soft: Color32::from_rgba_unmultiplied(255, 59, 48, 26),
            }
        }
    }
}

/// Fonte do sistema (0 bytes no binário) e espaçamento Apple HIG.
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
    visuals.widgets.noninteractive.bg_stroke = Stroke::NONE;
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(10);

    visuals.widgets.inactive.bg_fill = p.bg_elevated;
    visuals.widgets.inactive.weak_bg_fill = p.bg_elevated;
    visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = p.bg_card_hover;
    visuals.widgets.hovered.weak_bg_fill = p.bg_card_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::NONE;
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = p.accent_soft;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.animation_time = 0.45; // animacao lenta e suave (menus, botoes, toggles), sem pulso
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(12.0, 5.0);
    style.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(13.0));
    style.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(13.0));
    style.text_styles.insert(egui::TextStyle::Heading, egui::FontId::proportional(17.0));
    style.text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(11.0));
    style.spacing.window_margin = Margin::same(12);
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

/// Ícones vetoriais monocromáticos estilo SF Symbols.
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
    ui.add_space(16.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(title)
                .size(11.0)
                .strong()
                .color(p.text_muted),
        );
    });
    ui.add_space(4.0);
}

/// Linha de navegação Apple HIG: forma preenchida discreta + squircle colorido.
pub fn nav_sidebar_row(
    ui: &mut Ui,
    icon: IconKind,
    label: &str,
    selected: bool,
    badge: Option<(&str, Color32)>,
    p: &Palette,
) -> Response {
    let desired = Vec2::new(ui.available_width(), 32.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());

    // Fundo anima devagar entre repouso/hover/selecionado (sem salto seco).
    let sel_t = ui.ctx().animate_bool_responsive(resp.id.with("sel"), selected);
    let hov_t = ui.ctx().animate_bool_responsive(resp.id.with("hov"), resp.hovered() && !selected);
    let hover_fill = if p.dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 10)
    } else {
        Color32::from_rgba_unmultiplied(15, 23, 42, 10)
    };
    let fill = lerp_color(lerp_color(Color32::TRANSPARENT, hover_fill, hov_t), p.accent_soft, sel_t);

    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);

    // Apple HIG sidebar: selected row is a quiet filled shape, no side bar.

    // Ícone em squircle colorido (estilo Ajustes Apple): cor = identidade da seção.
    let well_col = match icon {
        IconKind::Home => p.accent,
        IconKind::Game => Color32::from_rgb(175, 82, 222),
        IconKind::God => p.amber,
        IconKind::Shield => p.green,
        IconKind::Power => p.red,
        IconKind::Windows => p.accent,
        IconKind::Tools => Color32::from_rgb(142, 142, 147),
        _ => p.accent,
    };
    let well = Rect::from_center_size(Pos2::new(rect.left() + 17.0, rect.center().y), Vec2::splat(22.0));
    ui.painter().rect_filled(well, CornerRadius::same(6), well_col);
    let icon_rect = Rect::from_center_size(well.center(), Vec2::splat(13.5));
    draw_icon(ui.painter(), icon_rect, icon, Color32::WHITE);

    let text_col = if selected { p.text_primary } else { p.text_secondary };
    ui.painter().text(
        Pos2::new(rect.left() + 38.0, rect.center().y),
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

/// Widget rápido Apple HIG (clipped safely so text NEVER overflows!).
pub fn control_center_tile(
    ui: &mut Ui,
    icon: IconKind,
    title: &str,
    subtitle: &str,
    active: bool,
    accent: Color32,
    p: &Palette,
) -> Response {
    let desired = Vec2::new(ui.available_width(), 56.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());

    let act_t = ui.ctx().animate_bool_responsive(resp.id.with("act"), active);
    let hov_t = ui.ctx().animate_bool_responsive(resp.id.with("hov"), resp.hovered() && !active);
    let active_bg = lerp_color(p.bg_card, accent, if p.dark { 0.14 } else { 0.08 });
    let bg = lerp_color(lerp_color(p.bg_card, p.bg_card_hover, hov_t), active_bg, act_t);

    // Pressionado escurece na hora (feedback tátil Apple), sem borda.
    let bg = if resp.is_pointer_button_down_on() { lerp_color(bg, p.text_primary, 0.08) } else { bg };
    ui.painter().rect_filled(rect, CornerRadius::same(10), bg);

    // Clipped painter guarantees zero overflow at any window width or DPI
    let clip = ui.painter().with_clip_rect(rect.shrink2(Vec2::new(8.0, 2.0)));

    let well_center = Pos2::new(rect.left() + 24.0, rect.center().y);
    let well_bg = if active {
        accent
    } else {
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), if p.dark { 26 } else { 20 })
    };
    clip.circle_filled(well_center, 14.0, well_bg);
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

    let tx = rect.left() + 46.0;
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



    resp
}

/// Toggle de sistema Apple (44x26, verde) com ID estável.
pub fn mac_toggle_id(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    on: &mut bool,
    p: &Palette,
    enabled: bool,
) -> Response {
    ui.push_id(id, |ui| {
        let desired = Vec2::new(44.0, 26.0);
        let (rect, mut resp) = ui.allocate_exact_size(desired, Sense::click());
        if enabled && resp.clicked() {
            *on = !*on;
            resp.mark_changed();
        }
        if ui.is_rect_visible(rect) {
            let how_on = ui.ctx().animate_bool_responsive(resp.id, *on);
            let radius = rect.height() * 0.5;
            let off_bg = if p.dark {
                Color32::from_rgba_unmultiplied(120, 120, 128, 90)
            } else {
                Color32::from_rgba_unmultiplied(120, 120, 128, 82)
            };
            let on_bg = if enabled { p.green } else { p.text_muted };
            let bg = lerp_color(off_bg, on_bg, how_on);

            ui.painter()
                .rect_filled(rect, CornerRadius::same(radius as u8), bg);

            let pad = 3.0;
            let knob_r = radius - pad;
            let cx = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
            let center = Pos2::new(cx, rect.center().y);
            let knob_col = Color32::WHITE;
            ui.painter().circle_filled(center + Vec2::new(0.0, 1.0), knob_r, Color32::from_rgba_unmultiplied(0, 0, 0, 36));
            ui.painter().circle_filled(center, knob_r, knob_col);
        }
        resp
    })
    .inner
}

/// Toggle de sistema Apple.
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

/// Caixa agrupada Apple HIG: sem borda, raio 10, padding 16x12.
pub fn glass_card<R>(ui: &mut Ui, p: &Palette, add_contents: impl FnOnce(&mut Ui) -> R) -> R {
    let target_w = (ui.available_width() - 32.0).max(160.0);
    let resp = egui::Frame::new()
        .fill(p.bg_card)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_min_width(target_w);
            add_contents(ui)
        });
    resp.inner
}

/// Corta explicacao longa: fica a primeira frase, no maximo ~90 caracteres.
pub fn short_subtitle(s: &str) -> String {
    let first = s.split(". ").next().unwrap_or(s).trim().trim_end_matches('.');
    if first.chars().count() <= 90 { return first.to_string(); }
    let cut: String = first.chars().take(87).collect();
    format!("{}…", cut.trim_end())
}

/// Linha de ajuste Apple HIG com ID estável so dynamic banners/search NEVER shift toggle state!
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
        let left_w = (total_w - 56.0).max(120.0);

        ui.horizontal(|ui| {
            let left_resp = ui.allocate_ui_with_layout(
                Vec2::new(left_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_max_width(left_w);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(title).size(13.0).color(p.text_primary));
                        if let Some((bt, fg, bg)) = badge {
                            pill_badge(ui, bt, fg, bg);
                        }
                    });
                    // Sem texto desnecessario: subtitulo = 1 frase curta, resto fora.
                    let short = short_subtitle(subtitle);
                    if !short.is_empty() {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(short)
                                    .size(11.0)
                                    .color(p.text_secondary),
                            )
                            .wrap(),
                        );
                    }
                },
            );
            // Linha inteira clicável (Apple HIG): clicar no texto alterna igual ao toggle
            if enabled {
                let row_rect = left_resp.response.rect;
                if ui.interact(row_rect, ui.id().with("row_click"), Sense::click()).clicked() {
                    *value = !*value;
                    changed = true;
                }
            }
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

/// Linha de ajuste Apple HIG com coluna de texto limitada (keyed by `title`).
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
    _border: Color32,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let target_w = (ui.available_width() - 24.0).max(160.0);
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 8))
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
        .inner_margin(Margin::symmetric(7, 1))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(11.0).color(fg));
        });
}

/// Botao com hover/press animados devagar (fundo desliza, nao salta).
fn animated_button(ui: &mut Ui, label: &str, fg: Color32, fill: Color32, strong: bool, p: &Palette) -> Response {
    let id = ui.id().with(("anim_btn", label));
    let hovered = ui.ctx().read_response(id).map(|r| r.hovered()).unwrap_or(false);
    let hov_t = ui.ctx().animate_bool_responsive(id.with("hov"), hovered);
    let bg = lerp_color(fill, p.text_primary, hov_t * 0.10);
    let text = egui::RichText::new(label).size(13.0).color(fg);
    let text = if strong { text.strong() } else { text };
    ui.add(egui::Button::new(text).min_size(Vec2::new(0.0, 28.0)).fill(bg)
        .stroke(Stroke::NONE).corner_radius(CornerRadius::same(8)))
}

/// Botão primário preenchido Apple HIG.
pub fn primary_button(ui: &mut Ui, label: &str, p: &Palette) -> Response {
    animated_button(ui, label, p.accent_text, p.accent, true, p)
}

/// Botão secundário cinza Apple HIG.
pub fn secondary_button(ui: &mut Ui, label: &str, p: &Palette) -> Response {
    animated_button(ui, label, p.accent, p.bg_elevated, false, p)
}

/// Subtle danger/restore outline button.
pub fn danger_button(ui: &mut Ui, label: &str, p: &Palette) -> Response {
    animated_button(ui, label, p.red, p.red_soft, false, p)
}

/// Subtle hairline divider inside cards.
pub fn hairline(ui: &mut Ui, p: &Palette) {
    ui.add_space(8.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().line_segment(
        [Pos2::new(rect.left(), rect.center().y), Pos2::new(rect.right(), rect.center().y)],
        Stroke::new(1.0_f32, p.border),
    );
    ui.add_space(8.0);
}

/// Lua crescente vetorial via exact circle-circle intersection:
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
