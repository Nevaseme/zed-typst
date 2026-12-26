// SPDX-License-Identifier: GPL-3.0-or-later
//! Page numbers are zero-based here and one-based on the preview socket.
use anyhow::{Context as _, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use resvg::{tiny_skia, usvg};
use std::collections::BTreeMap;

pub const GAP: f32 = 10.;
pub const MAX_PAGES: usize = 100_000;
pub const MAX_CACHE: usize = 36 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageSize {
    pub w: f32,
    pub h: f32,
}
impl Default for PageSize {
    fn default() -> Self {
        Self {
            w: 595.28,
            h: 841.89,
        }
    }
}
#[derive(Debug, Clone, Copy)]
pub struct SlotRect {
    pub index: usize,
    pub top: f32,
    pub height: f32,
}

#[derive(Default)]
pub struct Layout {
    pub total: usize,
    pub sizes: BTreeMap<usize, PageSize>,
    pub width: f32,
    pub height: f32,
    pub zoom: f32,
    pub x: f32,
    pub y: f32,
}

impl Layout {
    pub fn new() -> Self {
        Self {
            zoom: 1.,
            total: 1,
            ..Default::default()
        }
    }
    pub fn width(&self) -> f32 {
        (self.width - 2. * GAP).max(32.) * self.zoom
    }
    pub fn left(&self) -> f32 {
        ((self.width - self.width()) / 2.).max(GAP) - self.x
    }
    fn default_size(&self) -> PageSize {
        self.sizes.get(&0).copied().unwrap_or_default()
    }
    pub fn size(&self, i: usize) -> PageSize {
        self.sizes
            .get(&i)
            .copied()
            .unwrap_or_else(|| self.default_size())
    }
    fn height_for(&self, s: PageSize) -> f32 {
        (self.width() * s.h / s.w).max(1.)
    }
    pub fn top(&self, index: usize) -> f32 {
        let h = self.height_for(self.default_size());
        GAP + (h + GAP) * index as f32
            + self
                .sizes
                .range(..index)
                .map(|(_, s)| self.height_for(*s) - h)
                .sum::<f32>()
    }
    pub fn max_y(&self) -> f32 {
        (self.top(self.total) - self.height).max(0.)
    }
    pub fn clamp(&mut self) {
        self.x = self
            .x
            .clamp(0., (self.width() + 2. * GAP - self.width).max(0.));
        self.y = self.y.clamp(0., self.max_y());
    }
    pub fn visible(&self) -> Vec<SlotRect> {
        let mut pages = Vec::new();
        let mut low = 0;
        let mut high = self.total;
        while low < high {
            let mid = (low + high) / 2;
            if self.top(mid + 1) <= self.y {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        let mut top = self.top(low) - self.y;
        for index in low..self.total {
            if top >= self.height || pages.len() >= 24 {
                break;
            }
            let height = self.height_for(self.size(index));
            if top + height > 0. {
                pages.push(SlotRect { index, top, height });
            }
            top += height + GAP;
        }
        pages
    }
    // Preserve the point under the pointer on zoom, including documents with
    // mixed page sizes. The origin is relative to the preview canvas.
    pub fn resize(&mut self, w: f32, h: f32, zoom: f32, anchor: (f32, f32)) {
        let (ax, ay) = anchor;
        let x = (ax - self.left()) / self.width();
        let row = self
            .visible()
            .into_iter()
            .take_while(|p| p.top <= ay)
            .last();
        let first = self.width <= 0.;
        self.width = w;
        self.height = h;
        self.zoom = zoom.clamp(0.25, 5.);
        if !first {
            self.x = 0.;
            self.x = self.left() + x * self.width() - ax;
            if let Some(p) = row {
                self.y = self.top(p.index)
                    + (ay - p.top) * self.height_for(self.size(p.index)) / p.height
                    - ay;
            }
        }
        self.clamp();
    }
    pub fn jump(&mut self, index: usize, x: f32, y: f32) {
        let s = self.size(index);
        let scale = self.width() / s.w;
        let target = self.top(index) + y * scale;
        if target < self.y + 12. || target > self.y + self.height - 20. {
            self.y = target - self.height * 0.35;
        }
        let pos = self.left() + x * scale;
        if pos < 0. || pos > self.width {
            self.x += pos - self.width * 0.5;
        }
        self.clamp()
    }
    pub fn hit(&self, x: f32, y: f32) -> Option<(usize, f32, f32)> {
        let col = x - self.left();
        if !(0.0..self.width()).contains(&col) {
            return None;
        }
        let p = self
            .visible()
            .into_iter()
            .find(|p| y >= p.top && y < p.top + p.height)?;
        let scale = self.size(p.index).w / self.width();
        Some((p.index, col * scale, (y - p.top) * scale))
    }
}

pub fn parse_jump(data: &[u8]) -> Option<(usize, f32, f32)> {
    let text = std::str::from_utf8(data.strip_prefix(b"jump,")?).ok()?;
    let mut parts = text.split([',', ' ']).filter(|p| !p.is_empty());
    let index = parts.next()?.parse::<usize>().ok()?.checked_sub(1)?;
    let x = parts.next()?.parse::<f32>().ok()?;
    let y = parts.next()?.parse::<f32>().ok()?;
    (index < MAX_PAGES && x.is_finite() && y.is_finite()).then_some((index, x, y))
}

// Keep a parsed page only for ordinary text and line art. Images, effects,
// masks, unusual transforms and unbounded path data use normal full rendering.
pub struct Scene {
    tree: usvg::Tree,
    width: u32,
    height: u32,
}

fn reusable(nodes: &[usvg::Node], budget: &mut usize, depth: usize) -> bool {
    if depth > 32 {
        return false;
    }
    for n in nodes {
        let Some(left) = budget.checked_sub(512) else {
            return false;
        };
        *budget = left;
        match n {
            usvg::Node::Group(g) if !g.should_isolate() => {
                if !reusable(g.children(), budget, depth + 1) {
                    return false;
                }
            }
            usvg::Node::Path(p) => {
                let solid = |paint: &usvg::Paint| matches!(paint, usvg::Paint::Color(_));
                if p.fill().is_some_and(|f| !solid(f.paint()))
                    || p.stroke()
                        .is_some_and(|s| !solid(s.paint()) || s.dasharray().is_some())
                {
                    return false;
                }
                let Some(left) = budget.checked_sub(p.data().points().len().saturating_mul(12))
                else {
                    return false;
                };
                *budget = left;
            }
            _ => return false,
        }
    }
    true
}

// Compare resolved paths, not SVG ids. Identical <use> references can point
// at new glyphs after a font or a definition changes.
fn same(a: &usvg::Node, b: &usvg::Node) -> bool {
    use usvg::Node::*;
    match (a, b) {
        (Group(a), Group(b)) => {
            a.transform() == b.transform()
                && a.children().len() == b.children().len()
                && a.children()
                    .iter()
                    .zip(b.children())
                    .all(|(x, y)| same(x, y))
        }
        (Path(a), Path(b)) => {
            a.is_visible() == b.is_visible()
                && a.paint_order() == b.paint_order()
                && a.rendering_mode() == b.rendering_mode()
                && a.fill().map(|f| (f.paint(), f.opacity(), f.rule()))
                    == b.fill().map(|f| (f.paint(), f.opacity(), f.rule()))
                && a.stroke()
                    .map(|s| (s.paint(), s.opacity(), s.to_tiny_skia()))
                    == b.stroke()
                        .map(|s| (s.paint(), s.opacity(), s.to_tiny_skia()))
                && a.data() == b.data()
        }
        _ => false,
    }
}

// Non-isolated groups draw directly into the page. A conservative band
// includes both old and new ink, stroke extents and an antialiasing margin.
fn rows(node: &usvg::Node, scale: f32, height: usize) -> std::ops::Range<usize> {
    let b = node.abs_stroke_bounding_box();
    let top = ((b.top() * scale).floor() as usize).saturating_sub(3);
    let end = ((b.bottom() * scale).ceil() as usize).saturating_add(3);
    top.min(height)..end.min(height)
}

fn redraw(
    previous: &Scene,
    current: &usvg::Tree,
    scale: f32,
    pixels: &mut tiny_skia::Pixmap,
) -> Option<std::ops::Range<usize>> {
    if previous.width != pixels.width()
        || previous.height != pixels.height()
        || previous.tree.size() != current.size()
    {
        return None;
    }
    let old = previous.tree.root().children();
    let new = current.root().children();
    let h = pixels.height() as usize;
    let prefix = old.iter().zip(new).take_while(|(a, b)| same(a, b)).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| same(a, b))
        .count();
    let mut start = h;
    let mut end = 0;
    for n in old[prefix..old.len() - suffix]
        .iter()
        .chain(&new[prefix..new.len() - suffix])
    {
        let ink = rows(n, scale, h);
        start = start.min(ink.start);
        end = end.max(ink.end);
    }
    if end <= start {
        return Some(0..0);
    }
    if (end - start) * 4 >= h * 3 {
        return None;
    }
    let transform = tiny_skia::Transform::from_scale(scale, scale);
    // Render every overlapping layer in its original order and pixel grid.
    // Only the changed rows will be copied to the frame. render_node offsets
    // by the layer origin, so compensate and check for rounding differences.
    for n in new {
        let ink = rows(n, scale, h);
        if ink.end <= start || ink.start >= end {
            continue;
        }
        let b = n.abs_layer_bounding_box()?;
        let placement = transform.pre_translate(b.x(), b.y());
        if placement.pre_translate(-b.x(), -b.y()) != transform {
            return None;
        }
        resvg::render_node(n, placement, &mut pixels.as_mut())?;
    }
    Some(start..end)
}

pub struct Bitmap {
    pub scene: Option<Box<Scene>>,
    pub reused: bool,
    pub size: PageSize,
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}
pub fn rasterize(encoded: &str, width: u32, previous: Option<(&Scene, &[u8])>) -> Result<Bitmap> {
    ensure!(
        encoded.len() <= 48 * 1024 * 1024,
        "SVG exceeds preview limit"
    );
    let svg = STANDARD.decode(encoded)?;
    // Typst uses 72 points per inch for page coordinates on the socket.
    let mut opt = usvg::Options {
        dpi: 72.,
        ..Default::default()
    };
    // Only embedded image data is allowed. Never resolve a path in a document.
    opt.image_href_resolver.resolve_string = Box::new(|_, _| None);
    let tree = usvg::Tree::from_data(&svg, &opt)?;
    let size = PageSize {
        w: tree.size().width(),
        h: tree.size().height(),
    };
    let ratio = size.h / size.w;
    ensure!(
        (0.01..=100.).contains(&ratio),
        "Unsupported page proportions"
    );
    let w = width.clamp(1, 3072) as f32;
    let w = w
        .min(6144. / ratio)
        .min((5_000_000. / ratio).sqrt())
        .floor()
        .max(1.) as u32;
    let h = (w as f32 * ratio).ceil() as u32;
    let mut pixels = tiny_skia::Pixmap::new(w, h).context("Invalid preview dimensions")?;
    let scale = w as f32 / size.w;
    let can_cache =
        svg.len() <= 512 * 1024 && reusable(tree.root().children(), &mut (2 * 1024 * 1024), 0);
    let mut reused = false;
    let mut changed = 0..pixels.data().len();
    if can_cache
        && let Some((scene, prior)) = previous.filter(|(_, p)| p.len() == pixels.data().len())
    {
        pixels.data_mut().fill(255);
        if let Some(band) = redraw(scene, &tree, scale, &mut pixels) {
            let stride = w as usize * 4;
            changed = band.start * stride..band.end * stride;
            pixels.data_mut()[..changed.start].copy_from_slice(&prior[..changed.start]);
            pixels.data_mut()[changed.end..].copy_from_slice(&prior[changed.end..]);
            reused = true;
        }
    }
    if !reused {
        pixels.data_mut().fill(255);
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixels.as_mut(),
        );
    }
    let mut bgra = pixels.take();
    for rgba in bgra[changed].chunks_exact_mut(4) {
        rgba.swap(0, 2);
    }
    Ok(Bitmap {
        scene: can_cache.then(|| {
            Box::new(Scene {
                tree,
                width: w,
                height: h,
            })
        }),
        reused,
        size,
        width: w,
        height: h,
        bgra,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Layout {
        let mut l = Layout::new();
        l.total = 40;
        l.resize(620., 800., 1., (0., 0.));
        l.sizes.insert(0, PageSize { w: 600., h: 800. });
        l.sizes.insert(3, PageSize { w: 800., h: 400. });
        l
    }

    #[test]
    fn mixed_pages_source_coordinates_are_reversible() {
        let mut l = sample();
        l.jump(11, 42., 350.);
        let y = l.top(11) - l.y + 350.;
        assert_eq!(l.hit(l.left() + 42., y), Some((11, 42., 350.)));
        l.resize(620., 800., 2., (105., y));
        let (page, x, py) = l.hit(105., y).unwrap();
        assert_eq!(page, 11);
        assert!((x - 95.).abs() < 0.05 && (py - 350.).abs() < 0.05);
        l.jump(3, 510., 200.);
        assert!(l.visible().iter().any(|p| p.index == 3));
    }
    #[test]
    fn page_gaps_margins_and_viewport_bounds() {
        let mut l = sample();
        assert!(l.hit(12., 5.).is_none() && l.hit(1., 80.).is_none());
        l.y = 785.;
        assert!(l.hit(32., 29.).is_none());
        assert_eq!(l.hit(32., 45.), Some((1, 22., 10.)));
        l.y = 1e8;
        l.clamp();
        assert_eq!(l.visible().last().unwrap().index, 39);
        l.total = 1;
        l.clamp();
        assert!(l.y <= 20.);
        l.total = 0;
        l.clamp();
        assert!(l.visible().is_empty());
    }
    #[test]
    fn only_finite_one_based_jumps() {
        assert_eq!(parse_jump(b"jump,12 32 57.2"), Some((11, 32., 57.2)));
        for v in [
            "jump,0 13 42",
            "jump,1 nan 42",
            "jump,1 44 inf",
            "new,abc",
            "jump,100001 0 1",
        ] {
            assert!(parse_jump(v.as_bytes()).is_none(), "{v}");
        }
    }
    #[test]
    fn svg_has_expected_pixel_order_and_bounds() {
        let svg = STANDARD.encode(br##"<svg xmlns="http://www.w3.org/2000/svg" width="595pt" height="842pt" viewBox="0 0 595 842"><path fill="#ef2626" d="M0 0 H595 V842 H0 Z"/></svg>"##);
        let b = rasterize(&svg, 600, None).unwrap();
        assert_eq!(&b.bgra[0..4], &[38, 38, 239, 255]);
        assert_eq!(b.size, PageSize { w: 595., h: 842. });
        assert_eq!(b.width, 600);
        assert_eq!(b.height, 850);
        assert_eq!(b.bgra.len(), 600 * 850 * 4);
        assert!(b.bgra.len() < MAX_CACHE);
        assert!(rasterize("invalid!", 400, None).is_err());
        assert!(rasterize(&STANDARD.encode("not SVG"), 400, None).is_err());
    }

    fn svg(body: &str) -> String {
        STANDARD.encode(format!(r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="120pt" height="240pt" viewBox="0 0 120 240">{body}</svg>"#))
    }

    fn compare(before: &str, after: &str, width: u32, expect_reuse: bool) {
        let previous = rasterize(before, width, None).unwrap();
        let prior = previous
            .scene
            .as_deref()
            .map(|s| (s, previous.bgra.as_slice()));
        let full = rasterize(after, width, None).unwrap();
        let result = rasterize(after, width, prior).unwrap();
        assert_eq!(
            result.reused,
            expect_reuse,
            "width={width}, nodes={:?}, old={}, new={}",
            previous
                .scene
                .as_deref()
                .map(|s| s.tree.root().children().len()),
            before.len(),
            after.len()
        );
        assert_eq!(result.bgra.len(), full.bgra.len());
        let different = result.bgra.iter().zip(&full.bgra).position(|(x, y)| x != y);
        assert_eq!(different, None, "first mismatched byte at width {width}");
    }

    #[test]
    fn local_edits_preserve_every_pixel() {
        let page = |x: i32, color: &str, width: i32| {
            svg(&format!(
                r##"
            <rect width="120" height="240" fill="#fffbdc"/>
            <path d="M5 12h49v30H5Z" fill="blue"/>
            <g transform="translate({x} 70.75)"><use xlink:href="#glyph" fill="{color}"/></g>
            <path stroke="#000" stroke-width="{width}" d="M8 80L105 83"/>
            <rect width="120" height="30" y="85" fill="#ee88ee" fill-opacity=".25"/>
            <path d="M2 180h100v28H2Z" fill="#991100"/>
            <defs><symbol id="glyph" overflow="visible"><path d="M2 0L28 25L10 31Z"/></symbol></defs>"##
            ))
        };
        let first = page(15, "red", 2);
        for width in [125, 320, 699] {
            compare(&first, &page(70, "blue", 5), width, true);
            compare(&first, &page(15, "red", 6), width, true);
            compare(&first, &first, width, true);
        }
        let resolved = |d: &str| {
            svg(&format!(
                r##"<use xlink:href="#a" y="25"/><defs><symbol id="a" overflow="visible"><path d="{d}"/></symbol></defs>"##
            ))
        };
        compare(
            &resolved("M5 5h20v12z"),
            &resolved("M5 5h12v10z"),
            384,
            true,
        );
        let empty = svg("");
        let text = svg(r#"<path d="M7 86h75v14H7Z" fill="red"/>"#);
        compare(&text, &empty, 411, true);
        compare(&empty, &text, 411, true);
    }

    #[test]
    fn full_render_for_effects_reflow_and_resizes() {
        let page = svg(r#"<rect width="20" height="20"/>"#);
        let effects = svg(r#"<g opacity="0.4"><rect width="40" height="10"/></g>"#);
        let clipped = svg(
            r##"<use xlink:href="#a"/><defs><symbol id="a"><path d="M1 1h10v15z"/></symbol></defs>"##,
        );
        compare(&page, &clipped, 300, false);
        compare(&page, &effects, 300, false);
        compare(&effects, &page, 300, false);
        compare(
            &page,
            &svg(r#"<rect width="120" height="230" fill="blue"/>"#),
            300,
            false,
        );
        let a = rasterize(&page, 360, None).unwrap();
        let b = rasterize(&page, 420, Some((a.scene.as_deref().unwrap(), &a.bgra))).unwrap();
        assert!(!b.reused);
        assert!(b.bgra == rasterize(&page, 420, None).unwrap().bgra);
    }
}
