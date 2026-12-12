//! Estilo e widgets customizados (hover animado, ripple de clique, ícones desenhados).

use crate::claude::{Profile, Session};
use crate::Act;
use eframe::egui::{
    self, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Id, Margin, Pos2, Rect, Response, RichText, Sense, Shape, Stroke,
    StrokeKind, Ui,
};

pub const BG: Color32 = Color32::from_rgb(0x1a, 0x18, 0x14);
pub const SIDEBAR: Color32 = Color32::from_rgb(0x13, 0x11, 0x0e);
pub const CARD: Color32 = Color32::from_rgb(0x24, 0x21, 0x1c);
pub const CARD_HI: Color32 = Color32::from_rgb(0x2d, 0x29, 0x23);
pub const LINE: Color32 = Color32::from_rgb(0x3a, 0x35, 0x2d);
pub const ACCENT: Color32 = Color32::from_rgb(0xd9, 0x77, 0x57);
pub const ACCENT_HI: Color32 = Color32::from_rgb(0xe8, 0x92, 0x74);
pub const DARK: Color32 = Color32::from_rgb(0x1a, 0x18, 0x14);
pub const GREEN: Color32 = Color32::from_rgb(0x6f, 0xbf, 0x73);
pub const AMBER: Color32 = Color32::from_rgb(0xe6, 0xc3, 0x5c);
pub const RED: Color32 = Color32::from_rgb(0xe0, 0x6a, 0x66);
pub const MUTED: Color32 = Color32::from_rgb(0x9a, 0x92, 0x84);
pub const PALETTE: [Color32; 6] = [
    Color32::from_rgb(0xd9, 0x77, 0x57),
    Color32::from_rgb(0x6f, 0xbf, 0x73),
    Color32::from_rgb(0x6a, 0xa9, 0xe8),
    Color32::from_rgb(0xc5, 0x8b, 0xe0),
    Color32::from_rgb(0xe6, 0xc3, 0x5c),
    Color32::from_rgb(0x5c, 0xc7, 0xc0),
];

pub fn setup_style(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = CARD;
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, Color32::from_rgb(0xf0, 0xeb, 0xe2));
    v.extreme_bg_color = Color32::from_rgb(0x14, 0x12, 0x0f);
    v.window_corner_radius = CornerRadius::same(14);
    v.window_stroke = Stroke::new(1.0, LINE);
    v.window_shadow = egui::epaint::Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(140) };
    v.selection.bg_fill = ACCENT.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(8);
    }
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, MUTED);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.interact_size.y = 30.0;
        s.text_styles.insert(egui::TextStyle::Heading, FontId::proportional(24.0));
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.0));
    });
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}

/// Onda que expande a partir do ponto do clique.
fn ripple(ui: &Ui, resp: &Response, rect: Rect, color: Color32) {
    let ctx = ui.ctx();
    let id = Id::new((resp.id, "ripple"));
    let now = ctx.input(|i| i.time);
    if resp.clicked() {
        let p = resp.interact_pointer_pos().unwrap_or(rect.center());
        ctx.data_mut(|d| d.insert_temp(id, (p, now)));
    }
    if let Some((p, t0)) = ctx.data(|d| d.get_temp::<(Pos2, f64)>(id)) {
        let t = ((now - t0) / 0.45) as f32;
        if t < 1.0 {
            let r = rect.size().max_elem() * 1.1 * t;
            ui.painter().with_clip_rect(rect.shrink(1.0)).circle_filled(p, r, color.gamma_multiply(0.35 * (1.0 - t)));
            ctx.request_repaint();
        } else {
            ctx.data_mut(|d| d.remove::<(Pos2, f64)>(id));
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Accent,
    Ghost,
    Danger,
}

pub fn button(ui: &mut Ui, text: &str, kind: Kind, enabled: bool, width: Option<f32>) -> Response {
    let fg = match kind {
        Kind::Accent => DARK,
        Kind::Ghost => Color32::from_rgb(0xf0, 0xeb, 0xe2),
        Kind::Danger => Color32::WHITE,
    };
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(14.0), fg);
    let size = vec2(width.unwrap_or(galley.size().x + 28.0), 32.0);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let hot = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() && enabled, 0.12);
    let down = enabled && resp.is_pointer_button_down_on();
    let r = if down { rect.shrink(1.5) } else { rect };
    let (base, hi) = match kind {
        Kind::Accent => (ACCENT, ACCENT_HI),
        Kind::Ghost => (Color32::TRANSPARENT, CARD_HI),
        Kind::Danger => (Color32::from_rgb(0xb8, 0x4a, 0x46), RED),
    };
    let mut fill = mix(base, hi, hot);
    if !enabled {
        fill = fill.gamma_multiply(0.4);
    }
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(8), fill);
    if kind == Kind::Ghost {
        p.rect_stroke(r, CornerRadius::same(8), Stroke::new(1.0, mix(LINE, MUTED, hot)), StrokeKind::Inside);
    }
    ripple(ui, &resp, rect, if kind == Kind::Ghost { Color32::WHITE } else { fg });
    let col = if enabled { fg } else { fg.gamma_multiply(0.5) };
    ui.painter().galley(r.center() - galley.size() / 2.0, galley, col);
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

#[derive(Clone, Copy)]
pub enum Icon {
    Pencil,
    Trash,
}

pub fn icon_button(ui: &mut Ui, icon: Icon, tip: &str, hot_color: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    let hot = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let down = resp.is_pointer_button_down_on();
    let c = rect.center();
    let scale = if down { 0.88 } else { 1.0 };
    ui.painter().circle_filled(c, 16.0 * scale, hot_color.gamma_multiply(0.16 * hot));
    ripple(ui, &resp, rect, hot_color);
    let col = mix(MUTED, hot_color, hot);
    let s = Stroke::new(1.6, col);
    let p = ui.painter();
    let pt = |x: f32, y: f32| c + vec2(x, y) * scale;
    match icon {
        Icon::Trash => {
            p.line_segment([pt(-6.0, -4.5), pt(6.0, -4.5)], s);
            p.line_segment([pt(-2.5, -4.5), pt(-2.5, -6.5)], s);
            p.line_segment([pt(2.5, -4.5), pt(2.5, -6.5)], s);
            p.line_segment([pt(-2.5, -6.5), pt(2.5, -6.5)], s);
            p.add(Shape::line(vec![pt(-4.5, -2.5), pt(-3.7, 6.5), pt(3.7, 6.5), pt(4.5, -2.5)], s));
            p.line_segment([pt(-1.5, -0.5), pt(-1.5, 4.0)], Stroke::new(1.3, col));
            p.line_segment([pt(1.5, -0.5), pt(1.5, 4.0)], Stroke::new(1.3, col));
        }
        Icon::Pencil => {
            let d = vec2(-1.0, 1.0).normalized();
            let n = vec2(1.0, 1.0).normalized();
            let q = |a: f32, b: f32| c + (d * a + n * b) * scale;
            p.add(Shape::convex_polygon(vec![q(-6.5, -2.0), q(3.0, -2.0), q(3.0, 2.0), q(-6.5, 2.0)], col, Stroke::NONE));
            p.add(Shape::convex_polygon(vec![q(3.5, -2.0), q(3.5, 2.0), q(7.5, 0.0)], col, Stroke::NONE));
            p.line_segment([pt(0.0, 7.5), pt(7.0, 7.5)], Stroke::new(1.4, col));
        }
    }
    resp.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand)
}

pub fn nav_item(ui: &mut Ui, label: &str, count: Option<usize>, selected: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
    let hot = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let sel = ui.ctx().animate_bool_with_time(resp.id.with("sel"), selected, 0.18);
    let p = ui.painter();
    let r = if resp.is_pointer_button_down_on() { rect.shrink2(vec2(2.0, 1.0)) } else { rect };
    p.rect_filled(r, CornerRadius::same(9), mix(Color32::TRANSPARENT, CARD_HI, hot * 0.8));
    p.rect_filled(r, CornerRadius::same(9), ACCENT.gamma_multiply(0.16 * sel));
    let bar = Rect::from_min_size(r.left_center() - vec2(0.0, 9.0 * sel), vec2(3.0, 18.0 * sel));
    p.rect_filled(bar, CornerRadius::same(2), ACCENT);
    ripple(ui, &resp, rect, ACCENT);
    let col = mix(mix(MUTED, Color32::from_rgb(0xf0, 0xeb, 0xe2), hot), ACCENT_HI, sel);
    let p = ui.painter();
    p.text(r.left_center() + vec2(14.0, 0.0), Align2::LEFT_CENTER, label, FontId::proportional(14.5), col);
    if let Some(n) = count {
        p.text(r.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, n.to_string(), FontId::proportional(12.0), MUTED);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(12)
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        });
}

pub fn window<'a>(ctx: &egui::Context, title: &'a str) -> egui::Window<'a> {
    let _ = ctx;
    egui::Window::new(RichText::new(title).strong().size(16.0))
        .collapsible(false)
        .resizable(false)
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
}

fn session_flag(ui: &mut Ui, s: Session) {
    let (t, c) = match s {
        Session::Expired => ("Expirada".to_string(), RED),
        Session::Valid(d) if d <= 3 => (format!("Expira em {d}d"), AMBER),
        Session::Valid(i64::MAX) => ("Sessão ativa".to_string(), GREEN),
        Session::Valid(d) => (format!("Válida · {d}d"), GREEN),
        Session::NoLogin => ("Sem sessão".to_string(), AMBER),
        Session::Unknown => ("Não verificada".to_string(), MUTED),
    };
    ui.label(RichText::new(t).color(c).size(12.5));
}

/// Uma linha da lista. Devolve a ação clicada.
pub fn account_row(ui: &mut Ui, rect: Rect, idx: usize, key: &str, p: &Profile, active: bool, sess: Session, busy: bool) -> Option<Act> {
    let mut act = None;
    let hovered = ui.rect_contains_pointer(rect) && ui.is_enabled();
    let hot = ui.ctx().animate_bool_with_time(Id::new(("row", key)), hovered, 0.15);
    let border = if sess == Session::Expired { mix(LINE, RED, 0.7) } else { mix(LINE, MUTED, hot * 0.6) };
    ui.painter().rect_filled(rect, CornerRadius::same(12), mix(CARD, CARD_HI, hot));
    ui.painter().rect_stroke(rect, CornerRadius::same(12), Stroke::new(1.0, border), StrokeKind::Inside);

    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(14.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let ui = &mut inner;

    // avatar com anel verde quando aberta
    let (ar, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
    let h = p.name.chars().fold(0usize, |a, c| a.wrapping_mul(31).wrapping_add(c as usize));
    ui.painter().circle_filled(ar.center(), 19.0, PALETTE[h % PALETTE.len()]);
    ui.painter().text(ar.center(), Align2::CENTER_CENTER, p.name.chars().next().unwrap_or('?').to_uppercase().to_string(), FontId::proportional(18.0), DARK);
    if active {
        ui.painter().circle_stroke(ar.center(), 22.0, Stroke::new(2.0, GREEN));
        ui.painter().circle_filled(ar.center() + vec2(14.0, 14.0), 5.0, GREEN);
    }
    // Nome e subtítulo centralizados na vertical da linha.
    let tx = ar.right() + 12.0;
    let sub = if !p.email.is_empty() { p.email.clone() } else { p.dir.clone().unwrap_or_else(|| "(pasta padrão do Claude)".into()) };
    let cy = rect.center().y;
    ui.painter().text(Pos2::new(tx, cy - 9.0), Align2::LEFT_CENTER, &p.name, FontId::proportional(15.0), Color32::from_rgb(0xf0, 0xeb, 0xe2));
    ui.painter().text(Pos2::new(tx, cy + 10.0), Align2::LEFT_CENTER, sub, FontId::proportional(12.0), MUTED);

    // Da direita p/ esquerda: Launch (sempre no fim), lápis (colado nele), lixeira, status.
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let label = if active { "Reabrir" } else { "Launch" };
        if button(ui, label, Kind::Accent, !busy, Some(86.0)).clicked() {
            act = Some(Act::Launch(idx));
        }
        if icon_button(ui, Icon::Pencil, "Editar conta", ACCENT_HI).clicked() {
            act = Some(Act::Edit(idx));
        }
        if p.dir.is_some() && icon_button(ui, Icon::Trash, "Remover da lista", RED).clicked() {
            act = Some(Act::Delete(idx));
        }
        ui.add_space(10.0);
        session_flag(ui, sess);
    });
    act
}

/// Controle segmentado: a pílula laranja desliza até a opção escolhida.
pub fn segmented(ui: &mut Ui, sel: &mut usize, labels: &[&str], id: Id) {
    let enabled = ui.is_enabled();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(10), Color32::from_rgb(0x14, 0x12, 0x0f));
    ui.painter().rect_stroke(rect, CornerRadius::same(10), Stroke::new(1.0, LINE), StrokeKind::Inside);
    let n = labels.len();
    let pad = 3.0;
    let sw = (rect.width() - 2.0 * pad) / n as f32;
    let pos = ui.ctx().animate_value_with_time(id.with("pos"), *sel as f32, 0.22);
    let seg = |i: f32| Rect::from_min_size(rect.min + vec2(pad + i * sw, pad), vec2(sw, rect.height() - 2.0 * pad));
    let pill = seg(pos);
    ui.painter().rect_filled(pill, CornerRadius::same(8), if enabled { ACCENT } else { ACCENT.gamma_multiply(0.4) });
    for (i, label) in labels.iter().enumerate() {
        let r = seg(i as f32);
        let resp = ui.interact(r, id.with(i), Sense::click());
        if resp.clicked() {
            *sel = i;
        }
        let near = (1.0 - (pos - i as f32).abs()).clamp(0.0, 1.0);
        let col = mix(Color32::from_rgb(0xb8, 0xb0, 0xa2), DARK, near);
        ui.painter().text(r.center(), Align2::CENTER_CENTER, *label, FontId::proportional(14.0), col);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum StepState {
    Running,
    Done,
    Failed,
}

/// Linha de etapa com spinner / check / x desenhados (sem depender de glifos da fonte).
pub fn step_row(ui: &mut Ui, text: &str, state: StepState) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
        let c = r.center();
        match state {
            StepState::Running => {
                egui::Spinner::new().size(16.0).color(ACCENT).paint_at(ui, Rect::from_center_size(c, vec2(16.0, 16.0)));
                ui.ctx().request_repaint();
            }
            StepState::Done => {
                ui.painter().circle_filled(c, 9.0, GREEN.gamma_multiply(0.2));
                let s = Stroke::new(2.0, GREEN);
                ui.painter().line_segment([c + vec2(-4.0, 0.5), c + vec2(-1.0, 3.5)], s);
                ui.painter().line_segment([c + vec2(-1.0, 3.5), c + vec2(4.5, -3.0)], s);
            }
            StepState::Failed => {
                ui.painter().circle_filled(c, 9.0, RED.gamma_multiply(0.2));
                let s = Stroke::new(2.0, RED);
                ui.painter().line_segment([c + vec2(-3.5, -3.5), c + vec2(3.5, 3.5)], s);
                ui.painter().line_segment([c + vec2(-3.5, 3.5), c + vec2(3.5, -3.5)], s);
            }
        }
        let col = if state == StepState::Running { Color32::from_rgb(0xf0, 0xeb, 0xe2) } else { MUTED };
        ui.label(RichText::new(text).color(col));
    });
}
