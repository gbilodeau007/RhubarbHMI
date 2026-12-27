//! Draws objects as the page does (`hmi.js`), with sample values.

use egui::epaint::{EllipseShape, StrokeKind};
use egui::{Align2, Color32, FontFamily, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};
use hmi_core::{Align, Direction, Kind, Object, PlcType, Project};

const REGULAR: &str = "hmi";
const BOLD: &str = "hmi-bold";

/// The page's font (Liberation Sans, as wide as Arial), so texts are as long as there.
pub fn add_fonts(ctx: &egui::Context) {
    use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
    let fonts: [(&str, &'static [u8]); 2] = [
        (REGULAR, include_bytes!("../fonts/LiberationSans-Regular.ttf")),
        (BOLD, include_bytes!("../fonts/LiberationSans-Bold.ttf")),
    ];
    for (name, bytes) in fonts {
        let family = InsertFontFamily { family: FontFamily::Name(name.into()), priority: FontPriority::Highest };
        ctx.add_font(FontInsert::new(name, egui::FontData::from_static(bytes), vec![family]));
    }
}

/// Where the panel is in the window.
#[derive(Debug, Clone, Copy)]
pub struct View {
    pub origin: Pos2,
    pub zoom: f32,
}

impl View {
    pub fn pos(&self, x: f64, y: f64) -> Pos2 {
        self.origin + vec2(x as f32, y as f32) * self.zoom
    }

    /// A window position in panel pixels.
    pub fn panel(&self, p: Pos2) -> (f64, f64) {
        let v = (p - self.origin) / self.zoom;
        (v.x as f64, v.y as f64)
    }

    pub fn rect(&self, o: &Object) -> Rect {
        Rect::from_two_pos(self.pos(o.x, o.y), self.pos(o.x + o.width, o.y + o.height))
    }
}

pub fn color(c: &str) -> Color32 {
    let [r, g, b, a] = hmi_core::parse_color(c).unwrap_or([128, 128, 128, 255]);
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

struct Style<'a> {
    size: f64,
    color: Color32,
    bold: bool,
    align: Align,
    pad: f32,
    text: &'a str,
}

fn label(p: &Painter, v: &View, r: Rect, s: Style<'_>) {
    let font = FontId::new(s.size as f32 * v.zoom, FontFamily::Name(if s.bold { BOLD } else { REGULAR }.into()));
    let pad = s.pad * v.zoom;
    let (x, anchor) = match s.align {
        Align::Left => (r.left() + pad, Align2::LEFT_CENTER),
        Align::Center => (r.center().x, Align2::CENTER_CENTER),
        Align::Right => (r.right() - pad, Align2::RIGHT_CENTER),
    };
    let lines: Vec<&str> = s.text.split('\n').collect();
    let step = s.size as f32 * 1.2 * v.zoom;
    let y = r.center().y - (lines.len() - 1) as f32 * step / 2.0;
    for (i, line) in lines.iter().enumerate() {
        p.text(pos2(x, y + i as f32 * step), anchor, line, font.clone(), s.color);
    }
}

pub fn object(p: &Painter, v: &View, project: &Project, o: &Object) {
    let r = v.rect(o);
    let z = v.zoom;
    let white = Color32::WHITE;
    match &o.kind {
        Kind::Line(l) => {
            let (a, b) = (v.pos(o.x, o.y), v.pos(o.x + o.width, o.y + o.height));
            let (w, c) = (l.thickness as f32 * z, color(&l.color));
            p.line_segment([a, b], Stroke::new(w, c));
            // Round ends
            p.circle_filled(a, w / 2.0, c);
            p.circle_filled(b, w / 2.0, c);
        }
        Kind::Rectangle(k) => {
            let border = Stroke::new(k.border_width as f32 * z, color(&k.border_color));
            p.rect(r, k.corner_radius as f32 * z, color(&k.fill), border, StrokeKind::Middle);
        }
        Kind::Circle(k) => {
            let mut e = EllipseShape::filled(r.center(), r.size() / 2.0, color(&k.fill));
            e.stroke = Stroke::new(k.border_width as f32 * z, color(&k.border_color));
            p.add(Shape::Ellipse(e));
        }
        Kind::Text(t) => {
            let s = Style { size: t.font_size, color: color(&t.color), bold: t.bold, align: t.align, pad: 0.0, text: &t.text };
            label(p, v, r, s);
        }
        Kind::Button(b) => {
            p.rect_filled(r, 8.0 * z, color(&b.fill));
            let s = Style { size: b.font_size, color: color(&b.color), bold: true, align: Align::Center, pad: 0.0, text: &b.text };
            label(p, v, r, s);
        }
        Kind::IoField(f) => {
            let (w, c) = match f.mode {
                hmi_core::IoMode::InputOutput => (2.0, "#0b7fab"),
                hmi_core::IoMode::Output => (1.0, "#9aa5b1"),
            };
            p.rect(r, 3.0 * z, color(&f.fill), Stroke::new(w * z, color(c)), StrokeKind::Middle);
            let mut text = match project.tag_type(&f.tag) {
                Ok(PlcType::Bool) => "FALSE".to_string(),
                Ok(PlcType::String) => "Text".into(),
                Ok(PlcType::Real | PlcType::LReal) => format!("{:.*}", f.decimals.min(20) as usize, 0.0),
                Ok(_) => "0".into(),
                Err(_) => "#####".into(),
            };
            if !f.unit.is_empty() {
                text = format!("{text} {}", f.unit);
            }
            let s = Style { size: f.font_size, color: color(&f.color), bold: false, align: f.align, pad: 10.0, text: &text };
            label(&p.with_clip_rect(r), v, r, s);
        }
        Kind::Lamp(l) => {
            let radius = r.width().min(r.height()) / 2.0 - 2.0 * z;
            p.circle(r.center(), radius.max(0.0), color(&l.off_color), Stroke::new(3.0 * z, color("#3e4c59")));
        }
        Kind::Bar(b) => {
            let up = b.direction == Direction::Up;
            let (w, h) = (o.width as f32, o.height as f32);
            let room = match (b.scale, up) {
                (false, _) => 0.0,
                (true, true) => (w / 2.0).min(60.0),
                (true, false) => (h / 2.0).min(28.0),
            };
            let end = if !b.scale { 0.0 } else if up { 8.0 } else { 20.0 };
            let (at, size) = if up { (vec2(0.0, end), vec2(w - room, h - 2.0 * end)) } else { (vec2(end, 0.0), vec2(w - 2.0 * end, h - room)) };
            let bar = Rect::from_min_size(r.min + at * z, size.max(Vec2::ZERO) * z);
            p.rect_filled(bar, 0.0, color(&b.background));
            // Half full, as a sample
            let part = if up { Rect::from_min_max(bar.left_center(), bar.max) } else { Rect::from_min_max(bar.min, bar.center_bottom()) };
            p.rect_filled(part, 0.0, color(&b.color));
            p.rect_stroke(bar, 0.0, Stroke::new(z, color("#7b8794")), StrokeKind::Middle);
            if b.scale && b.max > b.min {
                scale(p, z, bar, up, b.min, b.max);
            }
        }
        Kind::Gauge(g) => gauge(p, v, r, g),
        Kind::Slider(s) => {
            let up = s.direction == Direction::Up;
            let (w, h) = (o.width as f32, o.height as f32);
            let room = match (s.scale, up) {
                (false, _) => 0.0,
                (true, true) => (w / 2.0).min(60.0),
                (true, false) => (h / 2.0).min(28.0),
            };
            let radius = (((if up { w } else { h }) - room) / 2.0 - 1.0).clamp(0.0, 28.0);
            let end = (radius + 1.0).max(if !s.scale { 0.0 } else if up { 8.0 } else { 20.0 });
            let (at, size) = if up { (vec2(0.0, end), vec2(w - room, h - 2.0 * end)) } else { (vec2(end, 0.0), vec2(w - 2.0 * end, h - room)) };
            let b = Rect::from_min_size(r.min + at * z, size.max(Vec2::splat(1.0)) * z);
            let thick = radius.min(12.0) * z;
            let track = Rect::from_center_size(b.center(), if up { vec2(thick, b.height()) } else { vec2(b.width(), thick) });
            p.rect_filled(track, thick / 2.0, color(&s.background));
            // In the middle, as a sample
            let part = if up { Rect::from_min_max(track.left_center(), track.max) } else { Rect::from_min_max(track.min, track.center_bottom()) };
            p.rect_filled(part, thick / 2.0, color(&s.color));
            if s.scale && s.max > s.min {
                scale(p, z, b, up, s.min, s.max);
            }
            p.circle(b.center(), radius * z, white, Stroke::new(3.0 * z, color(&s.color)));
        }
        Kind::Switch(s) => {
            let h = r.height().min(r.width() / 1.8);
            let track = Rect::from_min_size(pos2(r.left(), r.center().y - h / 2.0), vec2(h * 1.8, h)).shrink(z);
            p.rect_filled(track, h / 2.0, color(&s.off_color));
            p.circle_filled(pos2(r.left() + h / 2.0, r.center().y), (h / 2.0 - 5.0 * z).max(0.0), white);
            let rest = Rect::from_min_max(pos2(r.left() + h * 1.8 + 10.0 * z, r.top()), r.max);
            let style = Style { size: s.font_size, color: color(&s.color), bold: false, align: Align::Left, pad: 0.0, text: &s.off_text };
            label(p, v, rest, style);
        }
        Kind::Trend(t) => trend(p, v, r, t),
        Kind::AlarmList(a) => alarm_list(p, v, r, a),
        Kind::AlarmIndicator(a) => {
            p.rect_filled(r, 8.0 * z, color("#6b7785"));
            let s = Style { size: a.font_size, color: white, bold: true, align: Align::Center, pad: 0.0, text: "No alarms" };
            label(p, v, r, s);
        }
    }
    if r.width() < 1.0 && r.height() < 1.0 {
        p.circle_filled(r.center(), 2.0, white);
    }
}

/// A plain text in the page's ink.
fn words(p: &Painter, v: &View, r: Rect, size: f64, align: Align, bold: bool, text: &str) {
    label(p, v, r, Style { size, color: color("#1f2933"), bold, align, pad: 0.0, text });
}

fn gauge(p: &Painter, v: &View, r: Rect, g: &hmi_core::Gauge) {
    let ink = color("#3e4c59");
    let c = r.center();
    let radius = r.width().min(r.height()) / 2.0 - 2.0 * v.zoom;
    // From lower left over the top to lower right
    let at = |part: f32, k: f32| c + Vec2::angled((135.0 + 270.0 * part).to_radians()) * radius * k;
    let arc = |from: f32, to: f32, color: Color32| {
        let n = ((to - from) * 60.0).ceil().max(1.0) as usize;
        let line = (0..=n).map(|i| at(from + (to - from) * i as f32 / n as f32, 0.88)).collect();
        p.add(Shape::line(line, Stroke::new(radius * 0.1, color)));
    };
    p.circle(c, radius, color(&g.background), Stroke::new(v.zoom, color("#7b8794")));
    arc(0.0, 1.0, color("#cbd2d9"));
    if g.max > g.min {
        let part = |x: f64| ((x - g.min) / (g.max - g.min)).clamp(0.0, 1.0) as f32;
        for z in g.zones.iter().filter(|z| part(z.to) > part(z.from)) {
            arc(part(z.from), part(z.to), color(&z.color));
        }
        let font = FontId::new(radius * 0.14, FontFamily::Name(REGULAR.into()));
        let step = (g.max - g.min) / 4.0;
        for i in 0..=4 {
            let k = i as f32 / 4.0;
            p.line_segment([at(k, 0.82), at(k, 0.74)], Stroke::new(2.0 * v.zoom, ink));
            p.text(at(k, 0.58), Align2::CENTER_CENTER, short(g.min + i as f64 * step, step), font.clone(), ink);
        }
    }
    let needle = color(&g.color);
    let side = vec2(radius * 0.04, radius * 0.1);
    p.add(Shape::convex_polygon(vec![c - vec2(0.0, radius * 0.78), c + side, c + vec2(-side.x, side.y)], needle, Stroke::NONE));
    p.circle_filled(c, radius * 0.08, needle);
    let middle = (g.min + g.max) / 2.0;
    let text = format!("{middle:.*} {}", g.decimals.min(20) as usize, g.unit);
    let font = FontId::new(radius * 0.2, FontFamily::Name(BOLD.into()));
    p.text(c + vec2(0.0, radius * 0.74), Align2::CENTER_CENTER, text.trim_end(), font, color("#1f2933"));
}

fn trend(p: &Painter, v: &View, r: Rect, t: &hmi_core::Trend) {
    let z = v.zoom;
    p.rect(r, 0.0, color(&t.background), Stroke::new(z, color("#7b8794")), StrokeKind::Middle);
    let rows = if t.pens.len() > 4 { 2 } else { 1 };
    let across = t.pens.len().div_ceil(rows).max(1);
    let head = rows as f32 * 24.0;
    let plot = Rect::from_min_max(r.min + vec2(58.0, 14.0 + head) * z, r.max - vec2(16.0, 28.0) * z);
    if plot.width() < 1.0 || plot.height() < 1.0 {
        return;
    }
    let grid = Stroke::new(z, color("#d5dae0"));
    let step = (t.max - t.min) / 4.0;
    for i in 0..=4 {
        let k = i as f32 / 4.0;
        let (x, y) = (plot.left() + plot.width() * k, plot.bottom() - plot.height() * k);
        p.hline(plot.x_range(), y, grid);
        p.vline(x, plot.y_range(), grid);
        if step > 0.0 {
            let font = FontId::new(15.0 * z, FontFamily::Name(REGULAR.into()));
            p.text(pos2(plot.left() - 8.0 * z, y), Align2::RIGHT_CENTER, short(t.min + i as f64 * step, step), font, color("#3e4c59"));
        }
    }
    let ago = |s: u32| match s {
        s if s % 3600 == 0 => format!("−{} h", s / 3600),
        s if s % 60 == 0 => format!("−{} min", s / 60),
        s => format!("−{s} s"),
    };
    let below = Rect::from_min_max(pos2(plot.left(), plot.bottom()), pos2(plot.right(), r.bottom()));
    words(p, v, below, 14.0, Align::Left, false, &ago(t.seconds));
    words(p, v, below, 14.0, Align::Right, false, "now");
    let w = (r.width() - 16.0 * z) / across as f32;
    for (i, pen) in t.pens.iter().enumerate() {
        let ink = color(&pen.color);
        // Made-up curves, each a bit different
        let line = (0..=60).map(|k| {
            let k = k as f32 / 60.0;
            let y = 0.5 + 0.3 * (k * 7.0 + i as f32 * 0.9).sin();
            pos2(plot.left() + plot.width() * k, plot.bottom() - plot.height() * y)
        });
        p.add(Shape::line(line.collect(), Stroke::new(2.0 * z, ink)));
        let at = r.min + vec2(8.0 * z + (i % across) as f32 * w, 4.0 * z + (i / across) as f32 * 24.0 * z);
        let cell = Rect::from_min_size(at, vec2(w - 6.0 * z, 24.0 * z));
        p.line_segment([cell.left_center(), cell.left_center() + vec2(16.0 * z, 0.0)], Stroke::new(4.0 * z, ink));
        let name = Rect::from_min_max(cell.min + vec2(22.0 * z, 0.0), cell.max);
        words(&p.with_clip_rect(cell.intersect(p.clip_rect())), v, name, 16.0, Align::Left, false, &pen.tag);
    }
}

fn alarm_list(p: &Painter, v: &View, r: Rect, a: &hmi_core::AlarmList) {
    let z = v.zoom;
    p.rect(r, 0.0, color(&a.background), Stroke::new(z, color("#7b8794")), StrokeKind::Middle);
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    let f = a.font_size as f32 * z;
    let row = f * 2.2;
    for (x, w, name, fill) in [(4.0 * z, f * 6.5, "Now (2)", "#3e4c59"), (8.0 * z + f * 6.5, f * 3.5, "Log", "#7b8794")] {
        let b = Rect::from_min_size(r.min + vec2(x, 5.0 * z), vec2(w, row - 6.0 * z));
        p.rect_filled(b, 6.0 * z, color(fill));
        label(&p, v, b, Style { size: a.font_size * 0.9, color: Color32::WHITE, bold: true, align: Align::Center, pad: 0.0, text: name });
    }
    let narrow = r.width() < f * 34.0;
    let (date, sample) = if narrow { (f * 4.8, "12:00:00") } else { (f * 8.0, "01-31 12:00:00") };
    for (i, (kind, mark)) in [("Error", "#dc3c3d"), ("Warning", "#fbb315")].into_iter().enumerate() {
        let y = r.top() + row + 4.0 * z + i as f32 * row;
        p.rect_filled(Rect::from_min_size(pos2(r.left() + 4.0 * z, y + 2.0 * z), vec2(8.0 * z, row - 6.0 * z)), 0.0, color(mark));
        let mut x = r.left() + 20.0 * z;
        for (w, text) in [(date, sample), (f * 4.5, kind), (0.0, "Alarm text")] {
            let cell = Rect::from_min_max(pos2(x, y), pos2(r.right(), y + row));
            words(&p, v, cell, a.font_size, Align::Left, false, text);
            x += w;
        }
    }
}

/// A number for a scale with these steps, without needless zeros.
fn short(x: f64, step: f64) -> String {
    let digits = (1.0 - step.log10().floor()).clamp(0.0, 6.0) as usize;
    let text = format!("{x:.digits$}");
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').into() } else { text }
}

fn scale(p: &Painter, z: f32, bar: Rect, up: bool, min: f64, max: f64) {
    let ink = color("#3e4c59");
    let line = Stroke::new(z, ink);
    let font = FontId::new(15.0 * z, FontFamily::Name(REGULAR.into()));
    let step = (max - min) / 4.0;
    for i in 0..=4 {
        let part = i as f32 / 4.0;
        let text = short(min + i as f64 * step, step);
        if up {
            let at = pos2(bar.right(), bar.bottom() - bar.height() * part);
            p.line_segment([at, at + vec2(6.0 * z, 0.0)], line);
            p.text(at + vec2(10.0 * z, 0.0), Align2::LEFT_CENTER, text, font.clone(), ink);
        } else {
            let at = pos2(bar.left() + bar.width() * part, bar.bottom());
            p.line_segment([at, at + vec2(0.0, 6.0 * z)], line);
            p.text(at + vec2(0.0, 18.0 * z), Align2::CENTER_CENTER, text, font.clone(), ink);
        }
    }
}
