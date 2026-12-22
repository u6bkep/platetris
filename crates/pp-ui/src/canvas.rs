// In shape from fabric-cutting (crates/fc-ui/src/pages/cutting/canvas.rs at
// ba38392): the view, zoom about the pointer, pan, the scene as one vector
// asset, and picking by outline. The scene is this tool's own.

//! The bed (`docs/design.md` section 8): drawn to scale, origin at the
//! bottom left as the slicers show it, with each part's shadow in its
//! part's colour.
//!
//! **Drawing.** The scene is one painted vector asset built in the bed's
//! millimetres (y flipped, as vectors run down), whose view box is the
//! part of the bed in view ([`View`]): damascene fits it to the canvas, so
//! zooming and panning only move the view box. Line widths are given in
//! pixels and converted at the view's scale, so outlines stay crisp at any
//! zoom. damascene's strokes have no dashes, so the margin's line is cut
//! into dashes here.
//!
//! **Interaction.** The wheel zooms about the pointer, dragging pans, and
//! the buttons zoom in, out and back to fit (also + − 0). A click picks
//! the topmost shadow under the pointer, tested against its outline.

use std::cell::Cell;

use damascene_core::prelude::*;

use crate::theme;

pub const CANVAS: &str = "bed:canvas";
pub const ZOOM_IN: &str = "bed:zoom-in";
pub const ZOOM_OUT: &str = "bed:zoom-out";
pub const FIT: &str = "bed:fit";

/// A shadow as drawn: a part's outline where a copy of it lies, in the
/// bed's frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    /// Which of the bed's parts, for its colour.
    pub part: usize,
    pub outline: Vec<[f64; 2]>,
}

/// What the canvas shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    /// The bed's least and greatest corners.
    pub bed: ([f64; 2], [f64; 2]),
    /// How far from the bed's edge parts are kept: drawn as a dashed line
    /// inside it, when it is more than nothing.
    pub margin_mm: f64,
    pub shadows: Vec<Drawn>,
}

/// The part of the bed in view: the bed point at the canvas's bottom-left
/// corner, and pixels per millimetre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
}

impl View {
    /// The bed point under the canvas point `(px, py)` (pixels from the
    /// canvas's top-left), for a canvas `h` pixels tall.
    fn to_bed(self, px: f64, py: f64, h: f64) -> [f64; 2] {
        [self.x + px / self.scale, self.y + (h - py) / self.scale]
    }

    /// The same view zoomed by `factor` about the canvas point `(px, py)`.
    fn zoomed(self, factor: f64, px: f64, py: f64, h: f64) -> View {
        let scale = (self.scale * factor).clamp(0.05, 200.0);
        let [bx, by] = self.to_bed(px, py, h);
        View { x: bx - px / scale, y: by - (h - py) / scale, scale }
    }
}

/// The view that shows the whole bed, with a little room about it, in a
/// canvas of `w` × `h` pixels.
fn fit(scene: &Scene, w: f64, h: f64) -> View {
    let (low, high) = scene.bed;
    let (bed_w, bed_h) = ((high[0] - low[0]).max(1.0), (high[1] - low[1]).max(1.0));
    let room = 0.04 * bed_w.max(bed_h);
    let (fw, fh) = (bed_w + 2.0 * room, bed_h + 2.0 * room);
    let scale = (w / fw).min(h / fh);
    View { x: low[0] - room - (w / scale - fw) / 2.0, y: low[1] - room - (h / scale - fh) / 2.0, scale }
}

/// The canvas's own state: the view the user set (none: fit), the shadow
/// picked, a drag under way, and the canvas's size as last laid out.
#[derive(Debug, Default)]
pub struct CanvasState {
    pub view: Option<View>,
    /// Which of the scene's shadows is picked.
    pub selected: Option<usize>,
    drag: Option<Drag>,
    rect: Cell<Option<Rect>>,
    fitted: Cell<Option<View>>,
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    from: (f32, f32),
    view: View,
    moved: bool,
}

impl CanvasState {
    /// Whether the canvas was drawn for another size than the layout gave
    /// it (the window resized, or its first frame), so the frame must be
    /// built again.
    pub fn stale(&self, laid_out: Option<Rect>) -> bool {
        let size = |r: Option<Rect>| r.map(|r| (r.w.round(), r.h.round()));
        laid_out.is_some() && size(laid_out) != size(self.rect.get())
    }

    /// Back to the whole bed, with nothing picked: another bed, or another
    /// layout of this one.
    pub fn reset(&mut self) {
        self.view = None;
        self.selected = None;
        self.drag = None;
    }

    /// The view in force: the user's, or the fit.
    fn current(&self) -> Option<View> {
        self.view.or(self.fitted.get())
    }

    /// Takes an event of the canvas's; returns whether it was one. `hit`
    /// finds the shadow at a bed point.
    pub fn on_event(&mut self, event: &UiEvent, hit: impl Fn([f64; 2]) -> Option<usize>) -> bool {
        let Some(key) = event.route() else {
            return false;
        };
        let rect = self.rect.get();
        let h = rect.map_or(0.0, |r| r.h as f64);
        let middle = rect.map(|r| ((r.w / 2.0) as f64, (r.h / 2.0) as f64)).unwrap_or_default();
        match key {
            ZOOM_IN | ZOOM_OUT if event.is_click_or_activate(key) || event.is_hotkey(key) => {
                if let Some(v) = self.current() {
                    let factor = if key == ZOOM_IN { 1.25 } else { 0.8 };
                    self.view = Some(v.zoomed(factor, middle.0, middle.1, h));
                }
                true
            }
            FIT if event.is_click_or_activate(key) || event.is_hotkey(key) => {
                self.view = None;
                true
            }
            CANVAS => {
                let (Some(r), Some((px, py))) = (rect, event.pointer_pos()) else {
                    return true;
                };
                let local = ((px - r.x) as f64, (py - r.y) as f64);
                match event.kind {
                    UiEventKind::PointerDown => {
                        if let Some(view) = self.current() {
                            self.drag = Some(Drag { from: (px, py), view, moved: false });
                        }
                    }
                    UiEventKind::Drag => {
                        if let Some(d) = self.drag.as_mut() {
                            let (dx, dy) = ((px - d.from.0) as f64, (py - d.from.1) as f64);
                            if dx.abs() + dy.abs() > 3.0 {
                                d.moved = true;
                            }
                            if d.moved {
                                self.view = Some(View { x: d.view.x - dx / d.view.scale, y: d.view.y + dy / d.view.scale, ..d.view });
                            }
                        }
                    }
                    UiEventKind::Click => {
                        let dragged = self.drag.take().is_some_and(|d| d.moved);
                        if !dragged && let Some(v) = self.current() {
                            self.selected = hit(v.to_bed(local.0, local.1, h));
                        }
                    }
                    _ => {}
                }
                true
            }
            _ => false,
        }
    }

    /// Takes a wheel event over the canvas: zoom about the pointer.
    pub fn on_wheel(&mut self, event: &UiEvent) -> bool {
        let (Some(r), Some((px, py)), Some((_, dy))) = (self.rect.get(), event.pointer_pos(), event.wheel_delta) else {
            return false;
        };
        if !r.contains(px, py) {
            return false;
        }
        let Some(v) = self.current() else {
            return false;
        };
        let factor = (-(dy as f64) * 0.0015).exp();
        self.view = Some(v.zoomed(factor, (px - r.x) as f64, (py - r.y) as f64, r.h as f64));
        true
    }
}

/// The canvas's keys: + (or =) and − zoom, 0 fits.
pub fn hotkeys() -> Vec<(KeyChord, String)> {
    let shift = KeyModifiers { shift: true, ..KeyModifiers::default() };
    vec![(KeyChord::vim('='), ZOOM_IN.into()), (KeyChord::vim('+').with_modifiers(shift), ZOOM_IN.into()), (KeyChord::vim('-'), ZOOM_OUT.into()), (KeyChord::vim('0'), FIT.into())]
}

/// The topmost shadow of the scene at a bed point.
pub fn hit(scene: &Scene, p: [f64; 2]) -> Option<usize> {
    scene.shadows.iter().rposition(|shadow| inside(p, &shadow.outline))
}

/// The canvas, with its zoom buttons at its top right.
pub fn canvas(scene: &Scene, state: &CanvasState, cx: &BuildCx) -> El {
    let rect = cx.rect_of_key(CANVAS);
    state.rect.set(rect);
    let drawing = match rect.filter(|r| r.w > 1.0 && r.h > 1.0) {
        Some(r) => {
            let fitted = fit(scene, r.w as f64, r.h as f64);
            state.fitted.set(Some(fitted));
            vector(asset(scene, state.view.unwrap_or(fitted), r, state.selected)).fill_size()
        }
        // Not laid out yet: the host builds again once it is
        // (`CanvasState::stale`).
        None => El::new(Kind::Group).fill_size(),
    };
    let zoom = |key: &str, name: &str, tip: &str| button_with_icon(name, "").key(key).small().tooltip(tip).aria_label(tip);
    let controls = column([zoom(ZOOM_IN, "zoom-in", "Zoom in (+)"), zoom(ZOOM_OUT, "zoom-out", "Zoom out (−)"), zoom(FIT, "maximize", "Fit the bed to the window (0)")])
        .gap(tokens::SPACE_1)
        .padding(tokens::SPACE_2)
        .width(Size::Hug)
        .height(Size::Hug);
    stack([drawing, row([spacer(), controls]).align(Align::Start).fill_width().height(Size::Hug)])
        .key(CANVAS)
        .clip()
        .fill_size()
        .cursor(Cursor::Grab)
        .cursor_pressed(Cursor::Grabbing)
        .aria_label("The bed, drawn to scale")
}

/// The scene as a vector asset whose view box is `view`'s part of the
/// bed, for a canvas of `rect`'s size.
fn asset(scene: &Scene, view: View, rect: Rect, selected: Option<usize>) -> VectorAsset {
    let (vw, vh) = (rect.w as f64 / view.scale, rect.h as f64 / view.scale);
    let px = |p: f64| (p / view.scale) as f32;
    // The bed's frame to the asset's: y runs down there.
    let pt = |p: [f64; 2]| [p[0] as f32, -p[1] as f32];
    let quad = |x0: f64, y0: f64, x1: f64, y1: f64| [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    let (low, high) = scene.bed;
    let mut paths = Vec::new();

    // What is around the bed, then the bed, with a line every 10 mm and a
    // heavier one every 50, as a print bed's sheet is marked.
    paths.push(fill_path(&quad(view.x, view.y, view.x + vw, view.y + vh), tokens::MUTED, 1.0, pt));
    let mut bed = fill_path(&quad(low[0], low[1], high[0], high[1]), theme::BED, 1.0, pt);
    bed.stroke = Some(stroke(theme::BED_LINE, px(1.5)));
    paths.push(bed);
    // Lines closer together than a few pixels would only grey the bed.
    if view.scale * 10.0 >= 6.0 {
        for axis in 0..2 {
            // Inside the edge, which is drawn already.
            let mut at = (low[axis] / 10.0).floor() * 10.0 + 10.0;
            while at < high[axis] {
                let width = if (at / 50.0).round() * 50.0 == at { px(1.0) } else { px(0.5) };
                let (a, b) = if axis == 0 { ([at, low[1]], [at, high[1]]) } else { ([low[0], at], [high[0], at]) };
                paths.push(line(a, b, theme::BED_LINE, width, pt));
                at += 10.0;
            }
        }
    }
    let m = scene.margin_mm;
    if m > 0.0 && high[0] - low[0] > 2.0 * m && high[1] - low[1] > 2.0 * m {
        paths.push(dashed(&quad(low[0] + m, low[1] + m, high[0] - m, high[1] - m), (6.0 / view.scale, 5.0 / view.scale), theme::PART_EDGE, px(1.0), pt));
    }

    for (index, shadow) in scene.shadows.iter().enumerate() {
        let mut part = fill_path(&shadow.outline, theme::part_color(shadow.part), 0.85, pt);
        part.stroke = Some(stroke(theme::PART_EDGE, px(1.25)));
        paths.push(part);
        if selected == Some(index) {
            let mut ring = fill_path(&shadow.outline, tokens::RING, 0.0, pt);
            ring.fill = None;
            ring.stroke = Some(stroke(tokens::RING, px(3.0)));
            paths.push(ring);
        }
    }
    // The origin.
    let r = 4.0 / view.scale;
    paths.push(fill_path(&quad(low[0] - r, low[1] - r, low[0] + r, low[1] + r), tokens::PRIMARY, 1.0, pt));
    VectorAsset::from_paths([view.x as f32, -(view.y + vh) as f32, vw as f32, vh as f32], paths)
}

fn stroke(color: Color, width: f32) -> VectorStroke {
    VectorStroke { color: VectorColor::Solid(color), opacity: 1.0, width, line_cap: VectorLineCap::Butt, line_join: VectorLineJoin::Round, miter_limit: 4.0 }
}

/// A filled outline.
fn fill_path(outline: &[[f64; 2]], color: Color, opacity: f32, pt: impl Fn([f64; 2]) -> [f32; 2]) -> VectorPath {
    let mut segments = Vec::with_capacity(outline.len() + 1);
    if let Some((first, rest)) = outline.split_first() {
        segments.push(VectorSegment::MoveTo(pt(*first)));
        segments.extend(rest.iter().map(|p| VectorSegment::LineTo(pt(*p))));
        segments.push(VectorSegment::Close);
    }
    VectorPath { segments, fill: Some(VectorFill { color: VectorColor::Solid(color), opacity, rule: VectorFillRule::EvenOdd }), stroke: None, clip: None }
}

/// A straight line.
fn line(a: [f64; 2], b: [f64; 2], color: Color, width: f32, pt: impl Fn([f64; 2]) -> [f32; 2]) -> VectorPath {
    VectorPath { segments: vec![VectorSegment::MoveTo(pt(a)), VectorSegment::LineTo(pt(b))], fill: None, stroke: Some(stroke(color, width)), clip: None }
}

/// A closed ring's outline cut into dashes of `(dash, gap)` millimetres.
fn dashed(ring: &[[f64; 2]], (dash, gap): (f64, f64), color: Color, width: f32, pt: impl Fn([f64; 2]) -> [f32; 2]) -> VectorPath {
    let mut segments = Vec::new();
    let mut on = true;
    let mut left = dash;
    for (i, &a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        let mut t = 0.0;
        while t < len {
            let step = left.min(len - t);
            let at = |t: f64| [a[0] + (b[0] - a[0]) * t / len, a[1] + (b[1] - a[1]) * t / len];
            if on {
                segments.push(VectorSegment::MoveTo(pt(at(t))));
                segments.push(VectorSegment::LineTo(pt(at(t + step))));
            }
            t += step;
            left -= step;
            if left <= 1e-9 {
                on = !on;
                left = if on { dash } else { gap };
            }
        }
    }
    VectorPath { segments, fill: None, stroke: Some(stroke(color, width)), clip: None }
}

/// Whether the bed point `p` is inside `outline`.
pub fn inside(p: [f64; 2], outline: &[[f64; 2]]) -> bool {
    let mut odd = false;
    for (i, &a) in outline.iter().enumerate() {
        let b = outline[(i + 1) % outline.len()];
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]) {
            odd = !odd;
        }
    }
    odd
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene() -> Scene {
        let square = |x: f64, y: f64| vec![[x, y], [x + 20.0, y], [x + 20.0, y + 20.0], [x, y + 20.0]];
        Scene { bed: ([0.0, 0.0], [200.0, 100.0]), margin_mm: 2.0, shadows: vec![Drawn { part: 0, outline: square(10.0, 10.0) }, Drawn { part: 1, outline: square(20.0, 20.0) }] }
    }

    #[test]
    fn the_fit_shows_the_whole_bed_in_the_middle() {
        let view = fit(&scene(), 1000.0, 400.0);
        // The bed is twice as wide as deep and the canvas more so: its
        // depth, with room, fills the height.
        assert!((view.scale - 400.0 / 116.0).abs() < 1e-9);
        let (left, right) = (view.to_bed(0.0, 400.0, 400.0), view.to_bed(1000.0, 0.0, 400.0));
        assert!(left[0] < 0.0 && left[1] < 0.0 && right[0] > 200.0 && right[1] > 100.0);
        assert!(((left[0] + right[0]) / 2.0 - 100.0).abs() < 1e-9 && ((left[1] + right[1]) / 2.0 - 50.0).abs() < 1e-9);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let view = fit(&scene(), 800.0, 600.0);
        let before = view.to_bed(300.0, 200.0, 600.0);
        let after = view.zoomed(2.5, 300.0, 200.0, 600.0);
        assert!((after.scale - view.scale * 2.5).abs() < 1e-9);
        let now = after.to_bed(300.0, 200.0, 600.0);
        assert!((now[0] - before[0]).abs() < 1e-9 && (now[1] - before[1]).abs() < 1e-9);
    }

    #[test]
    fn the_topmost_shadow_at_a_point_is_picked() {
        let scene = scene();
        assert_eq!(hit(&scene, [12.0, 12.0]), Some(0));
        // Where the two overlap, the one drawn last.
        assert_eq!(hit(&scene, [25.0, 25.0]), Some(1));
        assert_eq!(hit(&scene, [38.0, 38.0]), Some(1));
        assert_eq!(hit(&scene, [60.0, 60.0]), None);
    }

    #[test]
    fn the_scene_is_drawn_bed_first_and_shadows_over_it() {
        let scene = scene();
        let view = fit(&scene, 800.0, 400.0);
        let drawn = asset(&scene, view, Rect::new(0.0, 0.0, 800.0, 400.0), Some(1));
        // The surround, the bed, its lines, the margin, two shadows, the
        // ring about the one picked, and the origin.
        let lines = 19 + 9;
        assert_eq!(drawn.paths.len(), 2 + lines + 1 + 2 + 1 + 1);
        // Zoomed far out, the lines are left off.
        let far = asset(&scene, View { scale: 0.3, ..view }, Rect::new(0.0, 0.0, 800.0, 400.0), None);
        assert_eq!(far.paths.len(), 2 + 1 + 2 + 1);
    }
}
