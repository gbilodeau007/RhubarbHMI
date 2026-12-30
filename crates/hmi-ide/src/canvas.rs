//! The screen editor: drop, select, move and size objects.

use crate::draw::{self, View};
use crate::toolbox::{self, Dragged};
use egui::epaint::StrokeKind;
use egui::{Color32, CursorIcon, Key, Modifiers, PointerButton, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2, pos2, vec2};
use hmi_core::{Kind, Object, Project, Screen, free_name};

const ACCENT: Color32 = Color32::from_rgb(0x0b, 0x7f, 0xab);
const HANDLE: f32 = 8.0;
const MIN_SIZE: f64 = 4.0;

pub struct Canvas {
    /// Window points per panel pixel; `None` fits the panel in the window.
    pub zoom: Option<f32>,
    pan: Vec2,
    pub snap: bool,
    pub grid: f64,
    drag: Option<Drag>,
    /// The zoom drawn last.
    pub shown_zoom: f32,
    /// The view drawn last.
    view: View,
}

enum Drag {
    /// The objects' positions when it began; the first is the one that was grabbed.
    Move { from: (f64, f64), objects: Vec<(String, f64, f64)> },
    Size { from: (f64, f64), handle: (i8, i8), name: String, start: [f64; 4] },
    /// Selects what is in a rectangle.
    Band { from: Pos2, before: Vec<String> },
    Pan,
}

impl Default for Canvas {
    fn default() -> Self {
        let view = View { origin: Pos2::ZERO, zoom: 1.0 };
        Canvas { zoom: None, pan: Vec2::ZERO, snap: true, grid: 10.0, drag: None, shown_zoom: 1.0, view }
    }
}

/// A clipboard text is only taken if it begins with this.
const CLIP: &str = "RhubarbHMI objects\n";

impl Canvas {
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Where a panel position is in the window.
    pub fn window_pos(&self, x: f64, y: f64) -> Pos2 {
        self.view.pos(x, y)
    }

    fn snapped(&self, x: f64, free: bool) -> f64 {
        if self.snap && !free && self.grid > 0.0 { (x / self.grid).round() * self.grid } else { x.round() }
    }

    pub fn show(&mut self, ui: &mut Ui, project: &mut Project, screen: usize, selection: &mut Vec<String>) -> Response {
        let area = ui.available_rect_before_wrap();
        let r = ui.allocate_rect(area, Sense::click_and_drag());
        // Not 0, which a file can have
        let size = vec2(project.panel.width.max(1) as f32, project.panel.height.max(1) as f32);
        self.navigate(ui, &r, area, size);
        let fit = ((area.width() - 32.0) / size.x).min((area.height() - 32.0) / size.y).max(0.05);
        let zoom = self.zoom.unwrap_or(fit);
        if self.zoom.is_none() {
            self.pan = Vec2::ZERO;
        }
        let view = View { origin: area.center() + self.pan - size * zoom / 2.0, zoom };
        (self.view, self.shown_zoom) = (view, zoom);

        self.drop(ui, &r, project, screen, selection);
        self.pointer(ui, &r, &mut project.screens[screen], selection);
        self.paint(ui, area, project, screen, selection);
        r
    }

    fn navigate(&mut self, ui: &Ui, r: &Response, area: Rect, size: Vec2) {
        if !r.hovered() {
            return;
        }
        let (scroll, zoom, at) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta(), i.pointer.hover_pos()));
        if zoom != 1.0
            && let Some(at) = at
        {
            let old = self.shown_zoom;
            let new = (old * zoom).clamp(0.1, 8.0);
            // The point under the mouse stays there.
            let origin = area.center() + self.pan - size * old / 2.0;
            let origin = at - (at - origin) * (new / old);
            self.pan = origin + size * new / 2.0 - area.center();
            self.zoom = Some(new);
        } else if self.zoom.is_some() {
            self.pan += scroll;
        }
    }

    fn drop(&mut self, ui: &Ui, r: &Response, project: &mut Project, screen: usize, selection: &mut Vec<String>) {
        let at = ui.input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos()));
        let Some(d) = r.dnd_release_payload::<Dragged>() else { return };
        let Some(at) = at else { return };
        self.add(project, screen, selection, (*d).clone(), Some(at));
    }

    /// Puts something from the toolbox on the screen: around a window position, or in
    /// the middle.
    pub fn add(&mut self, project: &mut Project, screen: usize, selection: &mut Vec<String>, d: Dragged, at: Option<Pos2>) {
        let d = match d {
            Dragged::Tag(name) => {
                let target = at.and_then(|p| hit(&project.screens[screen], &self.view, p));
                let ty = project.tag_type(&name);
                let used = target.is_some_and(|i| match &mut project.screens[screen].objects[i].kind {
                    // One more curve
                    Kind::Trend(t) => {
                        if !t.pens.iter().any(|p| p.tag == name) {
                            t.add_pen(name.clone());
                        }
                        true
                    }
                    k => k.tag_mut().map(|t| t.clone_from(&name)).is_some(),
                });
                if used {
                    *selection = target.map(|i| project.screens[screen].objects[i].name.clone()).into_iter().collect();
                    return;
                }
                let Ok(ty) = ty else { return };
                toolbox::for_tag(&name, ty)
            }
            d => d,
        };
        let Dragged::New { kind, width, height } = d else { return };
        let (x, y) = match at {
            Some(p) => self.view.panel(p),
            None => (project.panel.width as f64 / 2.0, project.panel.height as f64 / 2.0),
        };
        let s = &mut project.screens[screen];
        let base = match kind.tag() {
            Some(t) if !t.is_empty() => t.clone(),
            _ => format!("{}_1", kind.label()),
        };
        let name = free_name(&base, |n| s.object(n).is_some());
        let (x, y) = (self.snapped(x - width / 2.0, false), self.snapped(y - height / 2.0, false));
        s.objects.push(Object { name: name.clone(), x, y, width, height, animations: Default::default(), kind });
        *selection = vec![name];
    }

    fn pointer(&mut self, ui: &Ui, r: &Response, s: &mut Screen, selection: &mut Vec<String>) {
        let v = self.view;
        let (modifiers, at) = ui.input(|i| (i.modifiers, i.pointer.interact_pos()));
        let many = modifiers.shift || modifiers.command;
        if r.is_pointer_button_down_on() || r.clicked() || r.secondary_clicked() {
            r.request_focus();
        }
        if let Some(at) = at {
            let handle = one(s, selection).and_then(|o| handles(o, &v).into_iter().find(|(_, p)| p.distance(at) <= HANDLE));
            if r.hovered() && self.drag.is_none() {
                if let Some((h, _)) = handle {
                    ui.set_cursor_icon(cursor(h));
                } else if hit(s, &v, at).is_some() {
                    ui.set_cursor_icon(CursorIcon::Move);
                }
            }
            // On the way down, not at egui's drag start, which is a few points later.
            let pressed = ui.input(|i| i.pointer.primary_pressed());
            if pressed && r.is_pointer_button_down_on() {
                let from = v.panel(at);
                self.drag = if let (Some((handle, _)), Some(o)) = (handle, one(s, selection)) {
                    Some(Drag::Size { from, handle, name: o.name.clone(), start: [o.x, o.y, o.width, o.height] })
                } else if let Some(i) = hit(s, &v, at) {
                    let name = s.objects[i].name.clone();
                    match (many, selection.iter().position(|n| *n == name)) {
                        (true, Some(k)) => drop(selection.remove(k)),
                        (true, None) => selection.push(name.clone()),
                        (false, None) => *selection = vec![name.clone()],
                        (false, Some(_)) => {}
                    }
                    let mut objects: Vec<_> =
                        s.objects.iter().filter(|o| selection.contains(&o.name)).map(|o| (o.name.clone(), o.x, o.y)).collect();
                    objects.sort_by_key(|(n, ..)| *n != name);
                    (!many).then_some(Drag::Move { from, objects })
                } else {
                    if !many {
                        selection.clear();
                    }
                    Some(Drag::Band { from: at, before: selection.clone() })
                };
            }
            if r.drag_started_by(PointerButton::Middle) {
                self.drag = Some(Drag::Pan);
            }
            if r.secondary_clicked() {
                match hit(s, &v, at).map(|i| s.objects[i].name.clone()) {
                    Some(n) if !selection.contains(&n) => *selection = vec![n],
                    Some(_) => {}
                    None => selection.clear(),
                }
            }
            self.drag_to(ui, at, s, selection, modifiers.alt);
        }
        // A click on one of several selected objects selects just that one.
        if r.clicked()
            && !many
            && selection.len() > 1
            && let Some(i) = at.and_then(|at| hit(s, &v, at))
        {
            *selection = vec![s.objects[i].name.clone()];
        }
        if !ui.input(|i| i.pointer.any_down()) {
            self.drag = None;
        }
    }

    fn drag_to(&mut self, ui: &Ui, at: Pos2, s: &mut Screen, selection: &mut Vec<String>, free: bool) {
        let v = self.view;
        let (x, y) = v.panel(at);
        // Beyond a slight tremble of the hand
        let far = |from: (f64, f64)| (x - from.0).hypot(y - from.1) * v.zoom as f64 > 3.0;
        match &self.drag {
            Some(Drag::Move { from, objects }) if far(*from) || ui.input(|i| i.pointer.is_decidedly_dragging()) => {
                let Some((_, x0, y0)) = objects.first() else { return };
                let (dx, dy) = (self.snapped(x0 + x - from.0, free) - x0, self.snapped(y0 + y - from.1, free) - y0);
                for (n, ox, oy) in objects {
                    if let Some(o) = s.objects.iter_mut().find(|o| o.name == *n) {
                        (o.x, o.y) = (ox + dx, oy + dy);
                    }
                }
            }
            Some(Drag::Size { from, handle, name, start: [x0, y0, w0, h0] }) if far(*from) => {
                let Some(o) = s.objects.iter_mut().find(|o| o.name == *name) else { return };
                let least = if matches!(o.kind, Kind::Line(_)) { f64::NEG_INFINITY } else { MIN_SIZE };
                (o.x, o.width) = sized(handle.0, *x0, *w0, x - from.0, least, |x| self.snapped(x, free));
                (o.y, o.height) = sized(handle.1, *y0, *h0, y - from.1, least, |y| self.snapped(y, free));
            }
            Some(Drag::Band { from, before }) => {
                let band = Rect::from_two_pos(*from, at);
                *selection = before.clone();
                for o in s.objects.iter().filter(|o| band.contains_rect(v.rect(o))) {
                    if !selection.contains(&o.name) {
                        selection.push(o.name.clone());
                    }
                }
            }
            Some(Drag::Pan) => {
                self.zoom = Some(self.shown_zoom);
                self.pan += ui.input(|i| i.pointer.delta());
            }
            _ => {}
        }
    }

    fn paint(&self, ui: &Ui, area: Rect, project: &Project, screen: usize, selection: &[String]) {
        let v = self.view;
        let s = &project.screens[screen];
        let p = ui.painter_at(area);
        p.rect_filled(area, 0.0, ui.visuals().extreme_bg_color);
        let size = vec2(project.panel.width as f32, project.panel.height as f32) * v.zoom;
        let panel = Rect::from_min_size(v.origin, size);
        p.rect_filled(panel, 0.0, draw::color(&s.background));
        if self.snap && self.grid > 0.0 {
            // Every second, fourth... point when they would be too dense
            let mut step = self.grid;
            while step as f32 * v.zoom < 12.0 {
                step *= 2.0;
            }
            let count = |size: u32| (size as f64 / step).ceil() as usize;
            for i in 1..count(project.panel.width) {
                for j in 1..count(project.panel.height) {
                    let at = v.pos(i as f64 * step, j as f64 * step).floor();
                    if area.contains(at) {
                        p.rect_filled(Rect::from_min_size(at, Vec2::splat(1.0)), 0.0, Color32::from_black_alpha(70));
                    }
                }
            }
        }
        for o in &s.objects {
            draw::object(&p, &v, project, o);
        }
        // What lies outside the panel is not shown there.
        let shade = Color32::from_black_alpha(90);
        for r in [
            Rect::from_min_max(area.min, pos2(area.right(), panel.top())),
            Rect::from_min_max(pos2(area.left(), panel.bottom()), area.max),
            Rect::from_min_max(pos2(area.left(), panel.top()), panel.left_bottom()),
            Rect::from_min_max(panel.right_top(), pos2(area.right(), panel.bottom())),
        ] {
            if r.is_positive() {
                p.rect_filled(r, 0.0, shade);
            }
        }
        p.rect_stroke(panel, 0.0, Stroke::new(1.0, Color32::GRAY), StrokeKind::Outside);
        for o in s.objects.iter().filter(|o| selection.contains(&o.name)) {
            p.rect_stroke(v.rect(o), 0.0, Stroke::new(1.5, ACCENT), StrokeKind::Outside);
        }
        if let Some(o) = one(s, selection) {
            for (_, at) in handles(o, &v) {
                p.rect(Rect::from_center_size(at, Vec2::splat(HANDLE)), 1.0, Color32::WHITE, Stroke::new(1.5, ACCENT), StrokeKind::Middle);
            }
        }
        if let (Some(Drag::Band { from, .. }), Some(at)) = (&self.drag, ui.input(|i| i.pointer.interact_pos())) {
            p.rect(Rect::from_two_pos(*from, at), 0.0, ACCENT.gamma_multiply(0.15), Stroke::new(1.0, ACCENT), StrokeKind::Middle);
        }
        // The outline of what is dragged in
        if let (Some(d), Some(at)) = (egui::DragAndDrop::payload::<Dragged>(ui.ctx()), ui.input(|i| i.pointer.hover_pos()))
            && area.contains(at)
        {
            let size = match &*d {
                Dragged::New { width, height, .. } => vec2(*width as f32, height.max(2.0) as f32),
                Dragged::Tag(_) => vec2(60.0, 50.0),
            };
            p.rect_stroke(Rect::from_center_size(at, size * v.zoom), 0.0, Stroke::new(2.0, ACCENT), StrokeKind::Middle);
        }
    }

    /// Moves with the arrow keys, when the screen has the keyboard.
    pub fn arrows(&self, ui: &Ui, s: &mut Screen, selection: &[String]) {
        let step = if self.snap { self.grid.max(1.0) } else { 1.0 };
        for (key, dx, dy) in
            [(Key::ArrowLeft, -1.0, 0.0), (Key::ArrowRight, 1.0, 0.0), (Key::ArrowUp, 0.0, -1.0), (Key::ArrowDown, 0.0, 1.0)]
        {
            for (modifiers, step) in [(Modifiers::SHIFT, 1.0), (Modifiers::NONE, step)] {
                if ui.input_mut(|i| i.consume_key(modifiers, key)) {
                    for o in s.objects.iter_mut().filter(|o| selection.contains(&o.name)) {
                        o.x += dx * step;
                        o.y += dy * step;
                    }
                }
            }
        }
    }
}

/// The new start and length along one axis.
fn sized(handle: i8, start: f64, len: f64, by: f64, least: f64, snap: impl Fn(f64) -> f64) -> (f64, f64) {
    match handle {
        1 => (start, (snap(start + len + by) - start).max(least)),
        -1 => {
            let s = snap(start + by).min(start + len - least);
            (s, start + len - s)
        }
        _ => (start, len),
    }
}

fn one<'a>(s: &'a Screen, selection: &[String]) -> Option<&'a Object> {
    match selection {
        [n] => s.object(n),
        _ => None,
    }
}

/// The topmost object at a window position.
fn hit(s: &Screen, v: &View, at: Pos2) -> Option<usize> {
    s.objects.iter().rposition(|o| match &o.kind {
        Kind::Line(l) => {
            let (a, b) = (v.pos(o.x, o.y), v.pos(o.x + o.width, o.y + o.height));
            let len = (b - a).length_sq();
            let t = if len > 0.0 { ((at - a).dot(b - a) / len).clamp(0.0, 1.0) } else { 0.0 };
            (a + (b - a) * t).distance(at) <= (l.thickness as f32 * v.zoom / 2.0).max(5.0)
        }
        _ => v.rect(o).contains(at),
    })
}

/// The points to size an object by, with the sides each moves.
fn handles(o: &Object, v: &View) -> Vec<((i8, i8), Pos2)> {
    if matches!(o.kind, Kind::Line(_)) {
        return vec![((-1, -1), v.pos(o.x, o.y)), ((1, 1), v.pos(o.x + o.width, o.y + o.height))];
    }
    let r = v.rect(o);
    let at = |h: i8, a: f32, b: f32| [a, (a + b) / 2.0, b][(h + 1) as usize];
    [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)]
        .into_iter()
        .map(|(h, k)| ((h, k), pos2(at(h, r.left(), r.right()), at(k, r.top(), r.bottom()))))
        .collect()
}

fn cursor(h: (i8, i8)) -> CursorIcon {
    match h {
        (0, _) => CursorIcon::ResizeVertical,
        (_, 0) => CursorIcon::ResizeHorizontal,
        (a, b) if a == b => CursorIcon::ResizeNwSe,
        _ => CursorIcon::ResizeNeSw,
    }
}

// ---- Commands on the selected objects -------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrange {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
    SameWidth,
    SameHeight,
    SpreadAcross,
    SpreadDown,
}

/// Aligns to the first object selected; spreads between the outer two.
pub fn arrange(s: &mut Screen, selection: &[String], how: Arrange) {
    let Some(first) = selection.first().and_then(|n| s.object(n)).cloned() else { return };
    let mut objects: Vec<&mut Object> = s.objects.iter_mut().filter(|o| selection.contains(&o.name)).collect();
    if matches!(how, Arrange::SpreadAcross | Arrange::SpreadDown) {
        let across = how == Arrange::SpreadAcross;
        let center = |o: &Object| if across { o.x + o.width / 2.0 } else { o.y + o.height / 2.0 };
        objects.sort_by(|a, b| center(a).total_cmp(&center(b)));
        let n = objects.len();
        if n < 3 {
            return;
        }
        let (a, b) = (center(objects[0]), center(objects[n - 1]));
        for (i, o) in objects.into_iter().enumerate().skip(1).take(n - 2) {
            let by = (a + (b - a) * i as f64 / (n - 1) as f64 - center(o)).round();
            if across { o.x += by } else { o.y += by }
        }
        return;
    }
    for o in objects {
        match how {
            Arrange::Left => o.x = first.x,
            Arrange::Center => o.x = (first.x + (first.width - o.width) / 2.0).round(),
            Arrange::Right => o.x = first.x + first.width - o.width,
            Arrange::Top => o.y = first.y,
            Arrange::Middle => o.y = (first.y + (first.height - o.height) / 2.0).round(),
            Arrange::Bottom => o.y = first.y + first.height - o.height,
            Arrange::SameWidth => o.width = first.width,
            Arrange::SameHeight => o.height = first.height,
            Arrange::SpreadAcross | Arrange::SpreadDown => {}
        }
    }
}

pub fn restack(s: &mut Screen, selection: &[String], front: bool) {
    let (sel, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut s.objects).into_iter().partition(|o| selection.contains(&o.name));
    s.objects = if front { rest.into_iter().chain(sel).collect() } else { sel.into_iter().chain(rest).collect() };
}

pub fn delete(s: &mut Screen, selection: &mut Vec<String>) {
    s.objects.retain(|o| !selection.contains(&o.name));
    selection.clear();
}

pub fn copy(s: &Screen, selection: &[String]) -> Option<String> {
    let objects: Vec<&Object> = s.objects.iter().filter(|o| selection.contains(&o.name)).collect();
    (!objects.is_empty()).then(|| format!("{CLIP}{}", serde_json::to_string(&objects).unwrap_or_default()))
}

/// Adds copied objects under free names. A copy that would lie on its original moves aside.
pub fn paste(s: &mut Screen, selection: &mut Vec<String>, text: &str) -> bool {
    let objects = text.strip_prefix(CLIP).and_then(|t| serde_json::from_str::<Vec<Object>>(t).ok());
    let Some(mut objects) = objects else { return false };
    let covers = |s: &Screen, o: &Object, by: f64| s.objects.iter().any(|b| (b.x, b.y, b.width, b.height) == (o.x + by, o.y + by, o.width, o.height));
    let by = (0..100).map(|i| i as f64 * 20.0).find(|by| !objects.iter().any(|o| covers(s, o, *by))).unwrap_or(0.0);
    selection.clear();
    for o in &mut objects {
        o.x += by;
        o.y += by;
        o.name = free_name(&o.name, |n| s.object(n).is_some());
        selection.push(o.name.clone());
        s.objects.push(o.clone());
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(boxes: &[(f64, f64, f64, f64)]) -> (Screen, Vec<String>) {
        let mut p = Project::new("x");
        let s = &mut p.screens[0];
        for (i, (x, y, width, height)) in boxes.iter().copied().enumerate() {
            s.objects.push(Object { name: format!("R_{i}"), x, y, width, height, animations: Default::default(), kind: Kind::Rectangle(Default::default()) });
        }
        let names = s.objects.iter().map(|o| o.name.clone()).collect();
        (p.screens.remove(0), names)
    }

    #[test]
    fn arranging() {
        let (mut s, sel) = screen(&[(0.0, 0.0, 10.0, 10.0), (90.0, 5.0, 20.0, 10.0), (30.0, 50.0, 10.0, 30.0)]);
        arrange(&mut s, &sel, Arrange::SpreadAcross);
        assert_eq!(s.objects[2].x, 48.0);
        arrange(&mut s, &sel, Arrange::Bottom);
        assert_eq!(s.objects.iter().map(|o| o.y).collect::<Vec<_>>(), [0.0, 0.0, -20.0]);
        restack(&mut s, &sel[..1], true);
        assert_eq!(s.objects[2].name, "R_0");
    }

    #[test]
    fn copies_get_their_own_place_and_name() {
        let (mut s, sel) = screen(&[(0.0, 0.0, 10.0, 10.0)]);
        let clip = copy(&s, &sel).unwrap();
        let mut sel = sel;
        assert!(paste(&mut s, &mut sel, &clip) && paste(&mut s, &mut sel, &clip));
        assert_eq!(s.objects.iter().map(|o| (o.name.as_str(), o.x)).collect::<Vec<_>>(), [("R_0", 0.0), ("R_1", 20.0), ("R_2", 40.0)]);
        assert!(!paste(&mut s, &mut sel, "hello"));
    }

    #[test]
    fn sizing_keeps_the_other_side() {
        let snap = |x: f64| x.round();
        assert_eq!(sized(1, 10.0, 50.0, 7.0, MIN_SIZE, snap), (10.0, 57.0));
        assert_eq!(sized(-1, 10.0, 50.0, 7.0, MIN_SIZE, snap), (17.0, 43.0));
        assert_eq!(sized(-1, 10.0, 50.0, 99.0, MIN_SIZE, snap), (56.0, 4.0));
        assert_eq!(sized(1, 10.0, 50.0, -99.0, MIN_SIZE, snap), (10.0, 4.0));
        assert_eq!(sized(1, 10.0, 50.0, -99.0, f64::NEG_INFINITY, snap), (10.0, -49.0));
    }
}
