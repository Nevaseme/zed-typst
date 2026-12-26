// SPDX-License-Identifier: GPL-3.0-or-later
//! Page numbers are zero-based here and one-based on the preview socket.
use anyhow::{Context as _, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use resvg::{tiny_skia, usvg};
use std::collections::BTreeMap;
use std::sync::Arc;

pub const GAP: f32 = 10.;
pub const MAX_PAGES: usize = 100_000;
pub const MAX_CACHE: usize = 36 * 1024 * 1024;

/// Tinymist 0.15 sends a render delta even for cursor-only source lookups.
/// Recognize only the single-layout, paged tsvr v0 format. Treat the page
/// fingerprints and sizes as opaque bytes. Never dereference archive offsets.
#[derive(Default)]
pub struct FrameHistory {
    pages: Vec<u8>,
    preferred: Option<usize>,
}

impl FrameHistory {
    pub fn preferred(&self) -> Option<usize> {
        self.preferred
    }

    pub fn repeated(&mut self, frame: &[u8]) -> bool {
        self.preferred = None;
        let Some((pages, empty)) = Self::layout(frame) else {
            self.pages.clear();
            return false;
        };
        if empty && self.pages == pages {
            return true;
        }
        // Use a matching page table only as a scheduling hint. A hint never
        // exempts any visible page from validation after a document change.
        if self.pages.len() == pages.len() {
            self.preferred = self
                .pages
                .chunks_exact(24)
                .zip(pages.chunks_exact(24))
                .position(|(before, after)| before != after);
        }
        self.pages.clear();
        self.pages.extend_from_slice(pages);
        false
    }

    fn layout(frame: &[u8]) -> Option<(&[u8], bool)> {
        // Fixed trailer for one layout with five module metadata entries.
        // Each page contains a 16-byte fingerprint and two 32-bit dimensions.
        const TRAILER: usize = 132;
        let body = frame.strip_prefix(b"diff-v1,")?;
        let split = body.len().checked_sub(TRAILER)?;
        let (head, tail) = body.split_at(split);
        let words: [i32; TRAILER / 4] = std::array::from_fn(|i| {
            let start = i * 4;
            i32::from_le_bytes([
                tail[start],
                tail[start + 1],
                tail[start + 2],
                tail[start + 3],
            ])
        });
        const TSVR: i32 = i32::from_le_bytes(*b"tsvr");
        #[rustfmt::skip]
        let [
            0, 0, page_offset, count @ 1..=4096, 0, 1, -24, 0, region_offset, 1, -24, 1, -20, 1,
            3, gc_offset, gc @ 0..=65536, 5, _, fonts, 6, _, glyphs, 4, _, vectors, 7, -60, 0,
            TSVR, 0, -68, 5,
        ] = words else { return None };
        if page_offset != -(count * 24 + 8) || region_offset != page_offset - 32 {
            return None;
        }
        let (items, pages) = head.split_at(head.len().checked_sub(count as usize * 24)?);
        // After an edit the next cursor lookup may only retire old vector
        // IDs. No live page changed if the entire page table still matches.
        let retired = gc as usize * 16;
        let empty = items.len() == retired + 32
            && gc_offset == page_offset - 84 - retired as i32
            && items[retired..retired + 24] == [0; 24]
            && [fonts, glyphs, vectors] == [0; 3];
        Some((pages, empty))
    }
}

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
    sizes: BTreeMap<usize, PageSize>,
    // Cumulative height deltas only for pages with a non-default size.
    // A uniform document needs no per-page index, even while scrolling.
    offsets: Vec<(usize, f64)>,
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
    fn reindex(&mut self, from: usize) {
        let first = from.max(1);
        self.offsets
            .truncate(self.offsets.partition_point(|(n, _)| *n < first));
        let mut delta = self.offsets.last().map_or(0., |v| v.1);
        let normal = self.height_for(self.default_size()) as f64;
        for (&i, &size) in self.sizes.range(first..) {
            delta += self.height_for(size) as f64 - normal;
            self.offsets.push((i, delta));
        }
    }
    pub fn set_count(&mut self, n: usize) {
        if n < self.total {
            self.sizes.split_off(&n);
            self.offsets
                .truncate(self.offsets.partition_point(|(i, _)| *i < n));
        }
        self.total = n;
    }
    pub fn set_size(&mut self, index: usize, size: PageSize) {
        let old = self.sizes.get(&index).copied();
        if old == Some(size) {
            return;
        }
        if index != 0 && size == self.default_size() {
            if old.is_none() {
                return;
            }
            self.sizes.remove(&index);
        } else {
            self.sizes.insert(index, size);
        }
        self.reindex(index);
    }
    pub fn top(&self, index: usize) -> f32 {
        let h = self.height_for(self.default_size());
        let k = self.offsets.partition_point(|(i, _)| *i < index);
        let delta = if k == 0 { 0. } else { self.offsets[k - 1].1 };
        (GAP as f64 + (h + GAP) as f64 * index as f64 + delta) as f32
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
    pub fn neighbor(&self, forward: bool, width: u32, retained: usize) -> Option<usize> {
        let slots = self.visible();
        let index = if forward {
            slots.last()?.index + 1
        } else {
            slots.first()?.index.checked_sub(1)?
        };
        if index >= self.total {
            return None;
        }
        let s = self.size(index);
        let height = (width as f32 * s.h / s.w).ceil() as usize;
        let cost = height.checked_mul(width as usize * 4)?;
        (cost <= 8 * 1024 * 1024 && retained.saturating_add(cost) <= MAX_CACHE).then_some(index)
    }
    pub fn visible(&self) -> Vec<SlotRect> {
        let mut pages = Vec::new();
        let mut low = 0;
        let mut high = self.total;
        if self.offsets.is_empty() {
            low = (((self.y - GAP) / (self.height_for(self.default_size()) + GAP)).floor()
                as usize)
                .min(high);
            high = low;
        }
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
        if !self.offsets.is_empty() {
            self.reindex(1);
        }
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
    pub fn cursor_on(
        &self,
        page: usize,
        position: Option<(usize, f32, f32)>,
    ) -> Option<(f32, f32)> {
        let (index, x, y) = position?;
        let size = self.size(page);
        if page != index
            || page >= self.total
            || !(0.0..=size.w).contains(&x)
            || !(0.0..=size.h).contains(&y)
        {
            return None;
        }
        let scale = self.width() / size.w;
        Some((x * scale, y * scale))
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

// panelScrollTo uses Typst's line_column_to_byte, unlike UTF-16 LSP ranges.
pub fn preview_column<'a>(chunks: impl Iterator<Item = &'a str>) -> u32 {
    chunks.map(|s| s.chars().count() as u32).sum()
}

pub fn parse_jump(data: &[u8]) -> Option<(usize, f32, f32)> {
    let text = std::str::from_utf8(data.strip_prefix(b"jump,")?).ok()?;
    let mut parts = text.split([',', ' ']).filter(|p| !p.is_empty());
    let index = parts.next()?.parse::<usize>().ok()?.checked_sub(1)?;
    let x = parts.next()?.parse::<f32>().ok()?;
    let y = parts.next()?.parse::<f32>().ok()?;
    (index < MAX_PAGES && x.is_finite() && y.is_finite()).then_some((index, x, y))
}

const MAX_SVG: usize = 512 * 1024;
const SCENE_BUDGET: usize = 2 * 1024 * 1024;
const XLINK: &str = "http://www.w3.org/1999/xlink";

// Typst exports self-contained groups followed by a dictionary of glyph paths.
// Only index this subset. CSS, nested viewports, ids outside the dictionary or
// references between groups would invalidate the independence of the pieces.
struct PageSource {
    header: String,
    parts: Vec<String>,
    glyphs: BTreeMap<String, String>,
}

impl PageSource {
    fn read(doc: &usvg::roxmltree::Document<'_>) -> Option<Self> {
        let root = doc.root_element();
        let text = doc.input_text();
        if !root.has_tag_name("svg")
            || root
                .attributes()
                .any(|a| !matches!(a.name(), "viewBox" | "width" | "height"))
            || !root.attribute("width")?.ends_with("pt")
            || !root.attribute("height")?.ends_with("pt")
            || text.contains("<!")
        {
            return None;
        }
        let defs = root.last_element_child()?;
        if !defs.has_tag_name("defs") || defs.attributes().len() != 0 {
            return None;
        }
        let mut glyphs = BTreeMap::new();
        for glyph in defs.children().filter(|n| n.is_element()) {
            let id = glyph.attribute("id")?;
            let path = glyph.first_element_child()?;
            if !glyph.has_tag_name("symbol")
                || glyph.attribute("overflow") != Some("visible")
                || glyph.attributes().len() != 2
                || !id.starts_with('g')
                || id.len() > 65
                || !id.bytes().all(|b| b.is_ascii_alphanumeric())
                || !path.has_tag_name("path")
                || path.attribute("d").is_none()
                || path.attributes().len() != 1
                || path.has_children()
                || path.next_sibling().is_some()
                || glyphs
                    .insert(id.to_owned(), text.get(glyph.range())?.to_owned())
                    .is_some()
            {
                return None;
            }
        }
        let mut parts = Vec::new();
        for group in root
            .children()
            .filter(|n| n.is_element())
            .take_while(|n| *n != defs)
        {
            // usvg emits at most one root node for each path or group.
            if !matches!(group.tag_name().name(), "path" | "g") {
                return None;
            }
            for n in group.descendants().filter(|n| n.is_element()) {
                match n.tag_name().name() {
                    "g" | "path" => {}
                    "use" => {
                        if !glyphs.contains_key(n.attribute((XLINK, "href"))?.strip_prefix('#')?) {
                            return None;
                        }
                    }
                    _ => return None,
                }
                for a in n.attributes() {
                    match a.name() {
                        "href" if n.has_tag_name("use") && a.namespace() == Some(XLINK) => {}
                        "fill" | "stroke" if a.value().starts_with('#') || a.value() == "none" => {}
                        "d" | "x" | "y" | "transform" | "fill-rule" | "fill-opacity"
                        | "stroke-width" | "stroke-linecap" | "stroke-linejoin"
                        | "stroke-miterlimit" | "stroke-opacity" => {}
                        _ => return None,
                    }
                }
            }
            parts.push(text.get(group.range())?.to_owned());
        }
        let header = text
            .get(root.range().start..root.first_element_child()?.range().start)?
            .to_owned();
        Some(Self {
            header,
            parts,
            glyphs,
        })
    }

    fn update(
        &self,
        doc: &usvg::roxmltree::Document<'_>,
        previous: &Scene,
        opt: &usvg::Options<'_>,
    ) -> Option<Vec<Arc<usvg::Node>>> {
        let old = previous.source.as_ref()?;
        if self.header != old.header
            || self
                .glyphs
                .iter()
                .any(|(id, value)| old.glyphs.get(id).is_some_and(|v| v != value))
        {
            return None;
        }
        let prefix = self
            .parts
            .iter()
            .zip(&old.parts)
            .take_while(|(a, b)| a == b)
            .count();
        let suffix = self.parts[prefix..]
            .iter()
            .rev()
            .zip(old.parts[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let changed = &self.parts[prefix..self.parts.len() - suffix];
        if changed.len() > 32 {
            return None;
        }
        let mut layers = Vec::with_capacity(self.parts.len());
        layers.extend_from_slice(&previous.layers[..prefix]);
        if !changed.is_empty() {
            let mut subset = self.header.clone();
            for part in changed {
                subset.push_str(part);
            }
            subset.push_str("<defs>");
            let mut used = std::collections::BTreeSet::new();
            for part in doc
                .root_element()
                .children()
                .filter(|n| n.is_element())
                .skip(prefix)
                .take(changed.len())
            {
                for n in part.descendants().filter(|n| n.has_tag_name("use")) {
                    let id = n.attribute((XLINK, "href"))?.strip_prefix('#')?;
                    if used.insert(id) {
                        subset.push_str(self.glyphs.get(id)?);
                    }
                }
            }
            subset.push_str("</defs></svg>");
            let tree = usvg::Tree::from_str(&subset, opt).ok()?;
            let nodes = tree.root().children();
            if nodes.len() != changed.len()
                || tree.size().width() != previous.size.w
                || tree.size().height() != previous.size.h
            {
                return None;
            }
            layers.extend(nodes.iter().cloned().map(Arc::new));
        }
        layers.extend_from_slice(&previous.layers[old.parts.len() - suffix..]);
        let mut budget = SCENE_BUDGET;
        if !layers
            .iter()
            .all(|n| reusable(std::slice::from_ref(n.as_ref()), &mut budget, 0))
        {
            return None;
        }
        Some(layers)
    }
}

pub struct Scene {
    layers: Vec<Arc<usvg::Node>>,
    source: Option<PageSource>,
    size: PageSize,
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

// The scan converter tests control points against the canvas when choosing
// its clipping algorithm. Its output can change even if the visible ink fits.
// Keep the full canvas for strokes, rotation, skew and unusual transforms.
fn canvas_rows(node: &usvg::Node, scale: f32, height: usize) -> usize {
    match node {
        usvg::Node::Group(group) => group
            .children()
            .iter()
            .map(|child| canvas_rows(child, scale, height))
            .max()
            .unwrap_or(0),
        usvg::Node::Path(path) if path.stroke().is_none() => {
            let t = path.abs_transform();
            if t.kx != 0. || t.ky != 0. {
                return height;
            }
            let bounds = path.data().bounds();
            let y = if t.sy < 0. {
                bounds.top()
            } else {
                bounds.bottom()
            };
            let scaled = y * t.sy * scale;
            let offset = t.ty * scale;
            if !(scaled.abs() < 1e6 && offset.abs() < 1e6) {
                return height;
            }
            ((scaled + offset).ceil() as usize)
                .saturating_add(4)
                .min(height)
        }
        _ => height,
    }
}

fn redraw(previous: &Scene, current: &Scene) -> Option<(Vec<u8>, std::ops::Range<usize>)> {
    if previous.width != current.width
        || previous.height != current.height
        || previous.size != current.size
    {
        return None;
    }
    let scale = current.width as f32 / current.size.w;
    let old = &previous.layers;
    let new = &current.layers;
    let h = current.height as usize;
    let prefix = old
        .iter()
        .zip(new)
        .take_while(|(a, b)| Arc::ptr_eq(a, b) || same(a, b))
        .count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| Arc::ptr_eq(a, b) || same(a, b))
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
        return Some((Vec::new(), 0..0));
    }
    if (end - start) * 4 >= h * 3 {
        return None;
    }
    // Preserve the original coordinate origin and all overlapping ink. Rows
    // below these layers cannot contribute to this update.
    let mut canvas_end = end;
    let mut layers = Vec::new();
    let transform = tiny_skia::Transform::from_scale(scale, scale);
    // Render every overlapping layer in its original order and pixel grid.
    // Only the changed rows will be copied to the frame. render_node offsets
    // by the layer origin, so compensate and check for rounding differences.
    for (i, n) in new.iter().enumerate() {
        // Typst starts a page with a white rectangle. White over our opaque
        // white background is a no-op even along antialiased edges.
        if i == 0
            && let usvg::Node::Path(p) = n.as_ref()
            && p.stroke().is_none()
            && matches!(p.fill().map(|f|f.paint()), Some(usvg::Paint::Color(c)) if *c==usvg::Color::white())
        {
            continue;
        }
        let ink = rows(n, scale, h);
        if ink.end <= start || ink.start >= end {
            continue;
        }
        let b = n.abs_layer_bounding_box()?;
        let placement = transform.pre_translate(b.x(), b.y());
        if placement.pre_translate(-b.x(), -b.y()) != transform {
            return None;
        }
        if canvas_end < h {
            canvas_end = canvas_end.max(ink.end).max(canvas_rows(n, scale, h));
        }
        layers.push((n, placement));
    }
    let mut pixels = tiny_skia::Pixmap::new(current.width, canvas_end as u32)?;
    let stride = current.width as usize * 4;
    let changed = start * stride..end * stride;
    pixels.data_mut()[changed.clone()].fill(255);
    for (node, placement) in layers {
        resvg::render_node(node, placement, &mut pixels.as_mut())?;
    }
    let mut bgra = pixels.take();
    for rgba in bgra[changed].chunks_exact_mut(4) {
        rgba.swap(0, 2);
    }
    Some((bgra, start..end))
}

pub struct Bitmap {
    pub scene: Option<Box<Scene>>,
    pub reused: bool,
    pub patched: bool,
    pub size: PageSize,
    pub width: u32,
    pub height: u32,
    bgra: Vec<u8>,
    changed: std::ops::Range<usize>,
}
// GPUI uploads a RenderImage the first time it is painted. Keep the same
// image for every unchanged strip. Cut only across white gutters so that
// device-pixel rounding cannot cut through a line of type or an illustration.
#[derive(Clone)]
pub struct Strip<T> {
    pub rows: std::ops::Range<usize>,
    pub image: T,
}

impl Bitmap {
    pub fn strips<T: Clone>(
        &mut self,
        old: &[Strip<T>],
        bytes: impl Fn(&T) -> Option<&[u8]>,
        mut make: impl FnMut(u32, u32, Vec<u8>) -> Result<T>,
    ) -> Result<Vec<Strip<T>>> {
        let stride = self.width as usize * 4;
        let h = self.height as usize;
        let changed = self.changed.clone();
        if self.reused && changed.is_empty() && !old.is_empty() {
            return Ok(old.to_vec());
        }
        let mut cuts = Vec::new();
        if self.reused {
            let mut next = 0;
            let mut redivide = false;
            for strip in old {
                let r = &strip.rows;
                ensure!(
                    r.start == next && r.start < r.end && r.end <= h,
                    "Stale preview strips"
                );
                if r.end < h {
                    let gutter =
                        r.end.saturating_sub(2).max(changed.start)..(r.end + 2).min(changed.end);
                    if !gutter.is_empty()
                        && !white(&self.bgra[gutter.start * stride..gutter.end * stride])
                    {
                        redivide = true;
                    }
                }
                next = r.end;
            }
            ensure!(next == h, "Missing preview strip");
            if !redivide {
                // Copy unchanged rows directly into their final strip. Leave the
                // short render buffer alone, even for a one-strip page.
                let mut result = old.to_vec();
                for strip in &mut result {
                    let r = &strip.rows;
                    let start = r.start.max(changed.start);
                    let end = r.end.min(changed.end);
                    if start >= end {
                        continue;
                    }
                    let prior = bytes(&strip.image).context("Missing page pixels")?;
                    ensure!(prior.len() == r.len() * stride, "Wrong preview resolution");
                    let patch = &self.bgra[start * stride..end * stride];
                    let offset = (start - r.start) * stride;
                    let tail = offset + patch.len();
                    if &prior[offset..tail] == patch {
                        continue;
                    }
                    let mut data = Vec::with_capacity(prior.len());
                    data.extend_from_slice(&prior[..offset]);
                    data.extend_from_slice(patch);
                    data.extend_from_slice(&prior[tail..]);
                    strip.image = make(self.width, r.len() as u32, data)?;
                }
                return Ok(result);
            }

            // Ink now crosses a cut. Recover the rest of the page before
            // finding new safe gutters.
            self.bgra.resize(h * stride, 0);
            for strip in old {
                let r = &strip.rows;
                let prior = bytes(&strip.image).context("Missing page pixels")?;
                ensure!(prior.len() == r.len() * stride, "Wrong preview resolution");
                let dest = &mut self.bgra[r.start * stride..r.end * stride];
                let start = changed.start.clamp(r.start, r.end) - r.start;
                let end = changed.end.clamp(r.start, r.end) - r.start;
                dest[..start * stride].copy_from_slice(&prior[..start * stride]);
                dest[end * stride..].copy_from_slice(&prior[end * stride..]);
            }
        }

        if self.scene.is_some() {
            // Keep the normal strip height when the next gap is close. For
            // tall figures, look above the figure before scanning past it.
            let gutter = |y: usize| white(&self.bgra[(y - 2) * stride..(y + 2) * stride]);
            let mut top = 0;
            while top + 192 + 96 < h {
                let target = top + 192;
                let nearby = (target + 36).min(h - 96);
                let Some(end) = (target..nearby)
                    .step_by(4)
                    .chain((top + 96..=target - 4).rev().step_by(4))
                    .chain((nearby..h - 96).step_by(4))
                    .find(|&y| gutter(y))
                else {
                    break;
                };
                cuts.push(end);
                top = end;
            }
        }
        cuts.push(h);
        let mut top = 0;
        let mut result = Vec::with_capacity(cuts.len());
        for end in cuts {
            let rows = top..end;
            let buf = if top == 0 && end == h {
                std::mem::take(&mut self.bgra)
            } else {
                self.bgra[top * stride..end * stride].to_vec()
            };
            let image = make(self.width, rows.len() as u32, buf)?;
            result.push(Strip { rows, image });
            top = end;
        }
        Ok(result)
    }
}

fn white(bytes: &[u8]) -> bool {
    bytes.chunks_exact(16).all(|block| block == [255; 16])
        && bytes.chunks_exact(16).remainder().iter().all(|b| *b == 255)
}

pub fn rasterize(encoded: &str, width: u32, previous: Option<&Scene>) -> Result<Bitmap> {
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
    // A normal edit needs only a structural XML pass and a small SVG made
    // from the changed groups. Keep the full renderer as the reference for
    // anything we cannot prove independent, including missing glyphs.
    let xml = if svg.len() <= MAX_SVG {
        std::str::from_utf8(&svg).ok().and_then(|s| {
            usvg::roxmltree::Document::parse_with_options(
                s,
                usvg::roxmltree::ParsingOptions {
                    nodes_limit: 8192,
                    ..Default::default()
                },
            )
            .ok()
        })
    } else {
        None
    };
    let mut source = xml.as_ref().and_then(PageSource::read);
    if let (Some(doc), Some(index), Some(prev)) = (&xml, &source, previous)
        && width == prev.width
        && let Some(layers) = index.update(doc, prev, &opt)
    {
        let mut current = Box::new(Scene {
            layers,
            source: None,
            size: prev.size,
            width,
            height: prev.height,
        });
        if let Some((bgra, changed)) = redraw(prev, &current) {
            current.source = source.take();
            return Ok(Bitmap {
                size: current.size,
                width,
                height: current.height,
                scene: Some(current),
                reused: true,
                changed,
                patched: true,
                bgra,
            });
        }
    }
    let tree = if let Some(doc) = xml.as_ref() {
        usvg::Tree::from_xmltree(doc, &opt)?
    } else {
        usvg::Tree::from_data(&svg, &opt)?
    };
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
    let nodes = tree.root().children();
    let mut budget = SCENE_BUDGET;
    let scene = if svg.len() <= MAX_SVG && reusable(nodes, &mut budget, 0) {
        Some(Box::new(Scene {
            source: source.filter(|x| x.parts.len() == nodes.len()),
            layers: nodes.iter().cloned().map(Arc::new).collect(),
            size,
            width: w,
            height: h,
        }))
    } else {
        None
    };
    if let (Some(current), Some(prev)) = (&scene, previous)
        && let Some((bgra, changed)) = redraw(prev, current)
    {
        return Ok(Bitmap {
            scene,
            reused: true,
            changed,
            patched: false,
            size,
            width: w,
            height: h,
            bgra,
        });
    }
    let mut pixels = tiny_skia::Pixmap::new(w, h).context("Invalid preview dimensions")?;
    pixels.data_mut().fill(255);
    let scale = w as f32 / size.w;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixels.as_mut(),
    );
    let mut bgra = pixels.take();
    for rgba in bgra.chunks_exact_mut(4) {
        rgba.swap(0, 2);
    }
    Ok(Bitmap {
        scene,
        reused: false,
        changed: 0..h as usize,
        patched: false,
        size,
        width: w,
        height: h,
        bgra,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cursor_frame(fingerprint: u8) -> Vec<u8> {
        // One page, no module changes. The last 8 bytes before the page table
        // describe the glyph cache and can vary independently of the page.
        let mut frame = b"diff-v1,".to_vec();
        frame.extend([0u8; 32]);
        frame.extend([fingerprint; 16]);
        frame.extend(595f32.to_le_bytes());
        frame.extend(842f32.to_le_bytes());
        let trailer: [i32; 33] = [
            0,
            0,
            -32,
            1,
            0,
            1,
            -24,
            0,
            -64,
            1,
            -24,
            1,
            -20,
            1,
            3,
            -116,
            0,
            5,
            -128,
            0,
            6,
            -128,
            0,
            4,
            -128,
            0,
            7,
            -60,
            0,
            i32::from_le_bytes(*b"tsvr"),
            0,
            -68,
            5,
        ];
        frame.extend(trailer.into_iter().flat_map(i32::to_le_bytes));
        frame
    }

    #[test]
    fn page_hint_follows_the_edited_page_and_resets_on_unknown_data() {
        let mut h = FrameHistory::default();
        let mut frame = cursor_frame(7);
        let first = frame[40..64].to_vec();
        frame.splice(64..64, first);
        let n = frame.len();
        for (word, value) in [
            (2, -56i32),
            (3, 2),
            (8, -88),
            (15, -140),
            (18, -152),
            (21, -152),
            (24, -152),
        ] {
            let offset = n - 132 + word * 4;
            frame[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        assert!(!h.repeated(&frame));
        assert_eq!(h.preferred(), None);
        frame[64] ^= 1;
        assert!(!h.repeated(&frame));
        assert_eq!(h.preferred(), Some(1));
        frame[40] ^= 1;
        assert!(!h.repeated(&frame));
        assert_eq!(h.preferred(), Some(0));
        assert!(!h.repeated(b"new,"));
        assert_eq!(h.preferred(), None);
    }

    #[test]
    fn garbage_collection_alone_does_not_export_pages() {
        let mut history = FrameHistory::default();
        let mut frame = cursor_frame(42);
        assert!(!history.repeated(&frame));
        // Tinymist retires one 16-byte vector after an edit. The page
        // table and the three other module lists are unchanged.
        frame.splice(8..8, [57; 16]);
        let n = frame.len();
        frame[n - 72..n - 68].copy_from_slice(&(-132i32).to_le_bytes());
        frame[n - 68..n - 64].copy_from_slice(&1i32.to_le_bytes());
        assert!(history.repeated(&frame));
        frame[56] ^= 1;
        assert!(!history.repeated(&frame));
        frame[n - 68..n - 64].copy_from_slice(&2i32.to_le_bytes());
        assert!(!history.repeated(&frame));
    }

    #[test]
    fn preview_coordinates_count_non_bmp_characters_once() {
        assert_eq!(preview_column(["A😀", "触媒𝑥"].into_iter()), 5);
        assert_eq!(preview_column([""].into_iter()), 0);
    }

    #[test]
    fn cursor_is_visible_without_scrolling_and_tracks_zoom() {
        let mut l = sample();
        let position = parse_jump(b"jump,1 90 120").unwrap();
        l.jump(position.0, position.1, position.2);
        assert_eq!(l.y, 0.);
        assert_eq!(l.cursor_on(0, Some(position)), Some((90., 120.)));
        assert_eq!(l.cursor_on(1, Some(position)), None);
        assert_eq!(l.cursor_on(0, None), None);
        assert_eq!(l.cursor_on(0, Some((0, 900., 10.))), None);
        l.resize(620., 800., 2., (0., 0.));
        assert_eq!(l.cursor_on(0, Some(position)), Some((180., 240.)));
        assert_eq!(l.cursor_on(3, Some((3, 50., 60.))), Some((75., 90.)));
    }

    #[test]
    fn only_unchanged_cursor_frames_can_skip_export() {
        let mut history = FrameHistory::default();
        let mut frame = cursor_frame(1);
        assert!(!history.repeated(&frame));
        assert!(history.repeated(&frame));
        frame[32] = 17;
        assert!(history.repeated(&frame));
        frame[56..60].copy_from_slice(&420f32.to_le_bytes());
        assert!(!history.repeated(&frame));
        assert!(!history.repeated(&cursor_frame(2)));
        for end in [68, 56, 44, 32] {
            let mut changed = cursor_frame(2);
            let pos = changed.len() - end;
            changed[pos] = 1;
            assert!(!history.repeated(&changed));
        }
    }

    #[test]
    fn reconnect_or_unknown_format_forces_a_new_export() {
        let mut history = FrameHistory::default();
        let frame = cursor_frame(3);
        assert!(!history.repeated(&frame));
        for n in 0..frame.len() {
            assert!(!history.repeated(&frame[..n]));
            assert!(!history.repeated(&frame));
        }
        for offset in [120, 116, 16, 12, 4] {
            let mut invalid = frame.clone();
            invalid[frame.len() - offset] = 0xff;
            assert!(!history.repeated(&invalid));
            assert!(!history.repeated(&frame));
        }
        assert!(!history.repeated(b"new,"));
        assert!(!history.repeated(&frame));
    }

    // Reassemble the same strips as GPUI for pixel-level assertions.
    fn rasterize(encoded: &str, width: u32, previous: Option<(&Scene, &[u8])>) -> Result<Bitmap> {
        let mut b = super::rasterize(encoded, width, previous.map(|p| p.0))?;
        let old: Vec<_> = previous
            .into_iter()
            .map(|(s, buf)| Strip {
                rows: 0..s.height as usize,
                image: buf.to_vec(),
            })
            .collect();
        let strips = b.strips(&old, |v| Some(v.as_slice()), |_, _, data| Ok(data))?;
        b.bgra = strips.into_iter().flat_map(|s| s.image).collect();
        Ok(b)
    }

    fn sample() -> Layout {
        let mut l = Layout::new();
        l.total = 40;
        l.resize(620., 800., 1., (0., 0.));
        l.set_size(0, PageSize { w: 600., h: 800. });
        l.set_size(3, PageSize { w: 800., h: 400. });
        l
    }

    #[test]
    fn only_one_neighbor_in_scroll_direction_within_budget() {
        let mut l = sample();
        assert_eq!(l.neighbor(true, 600, 0), Some(1));
        assert_eq!(l.neighbor(false, 600, 0), None);
        assert_eq!(l.neighbor(true, 600, MAX_CACHE - 128), None);
        l.y = l.top(12) + 380.;
        assert_eq!(l.neighbor(true, 600, 0), Some(14));
        assert_eq!(l.neighbor(false, 600, 0), Some(11));
        l.y = l.max_y();
        assert_eq!(l.neighbor(true, 600, 0), None);
    }
    #[test]
    fn long_mixed_document_reindexes_only_on_page_size_changes() {
        let mut l = Layout::new();
        l.resize(620., 800., 1., (0., 0.));
        l.set_count(1200);
        for i in 0..l.total {
            l.set_size(
                i,
                PageSize {
                    w: 600.,
                    h: if i % 2 == 0 { 800. } else { 400. },
                },
            );
        }
        assert_eq!(l.top(1000), GAP + 610000.);
        l.set_size(1, PageSize { w: 600., h: 800. });
        assert_eq!(l.top(1000), GAP + 610400.);
        l.jump(1198, 240., 100.);
        assert_eq!(l.visible()[0].index, 1197);
        l.set_count(100);
        l.clamp();
        assert_eq!(l.visible().last().unwrap().index, 99);
        assert!(l.size(101) == l.size(0));
        l.resize(620., 800., 2., (0., 0.));
        assert_eq!(l.top(100), GAP + 121800.);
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
            previous.scene.as_deref().map(|s| s.layers.len()),
            before.len(),
            after.len()
        );
        assert_eq!(result.bgra.len(), full.bgra.len());
        let different = result.bgra.iter().zip(&full.bgra).position(|(x, y)| x != y);
        assert_eq!(different, None, "first mismatched byte at width {width}");
    }

    #[test]
    fn strips_survive_edits_and_move_out_of_the_way_of_new_ink() {
        let mut old: Vec<Strip<Arc<Vec<u8>>>> = Vec::new();
        let mut prior = None;
        for (i, y) in [25, 22, 61, 61, 28].into_iter().enumerate() {
            let page = svg(&format!(
                r##"<path fill="#ffffff" d="M0 0h120v240H0Z"/>
                <path fill="blue" d="M9 198h50v15H9Z"/>
                <path fill="red" d="M9 {y}h50v10H9Z"/><defs/>"##
            ));
            let mut b = super::rasterize(&page, 360, prior.as_deref()).unwrap();
            let pieces = b
                .strips(
                    &old,
                    |v| Some(v.as_slice()),
                    |_, _, data| Ok(Arc::new(data)),
                )
                .unwrap();
            let full = super::rasterize(&page, 360, None).unwrap();
            assert!(
                pieces
                    .iter()
                    .flat_map(|p| p.image.iter())
                    .eq(full.bgra.iter())
            );
            match i {
                0 => assert_eq!(pieces[0].rows.end, 192),
                1 => {
                    assert!(!Arc::ptr_eq(&pieces[0].image, &old[0].image));
                    assert!(Arc::ptr_eq(&pieces[1].image, &old[1].image));
                }
                2 => assert_eq!(pieces[0].rows.end, 216),
                3 => assert!(
                    pieces
                        .iter()
                        .zip(&old)
                        .all(|(a, b)| Arc::ptr_eq(&a.image, &b.image))
                ),
                _ => {}
            }
            prior = b.scene;
            old = pieces;
        }
    }

    #[test]
    fn strip_above_a_figure_does_not_copy_the_figure() {
        let page = |x: usize| {
            svg(&format!(
                r##"
            <path d="M{x} 36h18v7H{x}Z" fill="#005ca2"/>
            <path d="M4 54h110v88H4Z" fill="#881144"/>
            <defs/>"##
            ))
        };
        let mut old = super::rasterize(&page(1), 360, None).unwrap();
        let strips = old
            .strips(
                &[],
                |v: &Arc<Vec<u8>>| Some(v.as_slice()),
                |_, _, pixels| Ok(Arc::new(pixels)),
            )
            .unwrap();
        assert!(strips[0].rows.end <= 162);
        let mut new = super::rasterize(&page(12), 360, old.scene.as_deref()).unwrap();
        assert!(new.patched);
        assert!(new.bgra.len() < 360 * 4 * 162);
        let mut bytes = 0;
        let output = new
            .strips(
                &strips,
                |v| Some(v.as_slice()),
                |_, _, pixels| {
                    bytes += pixels.len();
                    Ok(Arc::new(pixels))
                },
            )
            .unwrap();
        assert!(bytes > 0 && bytes <= 360 * 4 * 162);
        assert!(Arc::ptr_eq(&output[1].image, &strips[1].image));
        let full = super::rasterize(&page(12), 360, None).unwrap();
        assert!(
            output
                .iter()
                .flat_map(|s| s.image.iter())
                .eq(full.bgra.iter())
        );
    }

    #[test]
    fn invisible_edits_keep_the_image() {
        let page = |x| {
            svg(&format!(
                r##"
            <path d="M{x} 10h10v10H{x}Z" fill="#123456"/>
            <path d="M0 0h60v80H0Z" fill="#778899"/>
            <defs/>"##
            ))
        };
        let mut a = super::rasterize(&page(5), 320, None).unwrap();
        let strips = a
            .strips(&[], |v: &Vec<u8>| Some(v.as_slice()), |_, _, data| Ok(data))
            .unwrap();
        let mut b = super::rasterize(&page(7), 320, a.scene.as_deref()).unwrap();
        assert!(b.reused && !b.changed.is_empty());
        let output = b
            .strips(
                &strips,
                |v| Some(v.as_slice()),
                |_, _, _| panic!("unexpected upload"),
            )
            .unwrap();
        let full = super::rasterize(&page(7), 320, None).unwrap();
        assert!(
            output
                .iter()
                .flat_map(|s| s.image.iter())
                .eq(full.bgra.iter())
        );
    }

    #[test]
    fn control_points_beyond_the_ink_do_not_change_curve_clipping() {
        let shape = |x, y, angle| {
            STANDARD.encode(format!(
                r##"
            <svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"
                 width="120pt" height="180pt" viewBox="0 0 120 180">
            <g transform="translate({x}.237 {y}.7) rotate({angle})">
              <use xlink:href="#a" fill="#84005e"/>
            </g>
            <defs><symbol id="a" overflow="visible">
              <path d="M-4 -2c6 41 17 29 30 0L11 13Z"/>
            </symbol></defs></svg>"##
            ))
        };
        for w in [81, 233, 490] {
            compare(&shape(16, 134, 283), &shape(33, 157, 300), w, true);
        }
        let curve = |x| {
            svg(&format!(
                r##"
            <path d="M{x} 10c6 100 17 29 30 0L11 13Z" fill="#221100"/>
            <defs/>"##
            ))
        };
        compare(&curve(11), &curve(24), 360, true);
        let a = super::rasterize(&curve(11), 360, None).unwrap();
        let b = super::rasterize(&curve(24), 360, a.scene.as_deref()).unwrap();
        assert!(b.bgra.len() >= 360 * 4 * 330);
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

    fn check_patch(before: &str, after: &str, should_patch: bool) {
        let old = rasterize(before, 357, None).unwrap();
        let prior = old.scene.as_deref().map(|s| (s, old.bgra.as_slice()));
        let b = rasterize(after, 357, prior).unwrap();
        let reference = rasterize(after, 357, None).unwrap();
        assert_eq!(b.patched, should_patch);
        assert!(b.bgra == reference.bgra);
    }

    #[test]
    fn changes_in_glyph_definitions_and_overlapping_ink() {
        let glyph = |id: &str, d: &str| {
            format!(r#"<symbol id="{id}" overflow="visible"><path d="{d}"/></symbol>"#)
        };
        let a = glyph("g123", "M0 0h6v9H0Z");
        let b = glyph("g456", "M0 0L10 0L4 9Z");
        let line = |id: &str, x: usize| {
            format!(
                r##"<g transform="translate({x} 77.113)"><g transform="scale(1 -1)"><use xlink:href="#{id}" x="1" y="0" fill="#ce064a" fill-rule="nonzero"/></g></g>"##
            )
        };
        let page = |line: &str, defs: &str| {
            svg(&format!(
                r##"<path fill="#ffffff" d="M0 0h120v240H0Z"/><g transform="translate(4 17)"><use xlink:href="#g123" fill="#00f"/></g>{line}<path stroke="#022" stroke-width="2" d="M7 75L110 73"/><path fill="#cfa" d="M5 191h90v13H5Z"/><defs>{defs}</defs>"##
            ))
        };
        let one = page(&line("g123", 12), &a);
        let two = page(&line("g456", 23), &format!("{b}{a}"));
        let none = page("", &a);
        check_patch(&one, &two, true);
        check_patch(&two, &one, true);
        check_patch(&one, &none, true);
        check_patch(&none, &two, true);
        check_patch(
            &one,
            &page(&line("g123", 12), &glyph("g123", "M1 1h3v4H1Z")),
            false,
        );
        check_patch(&one, &page(&line("g456", 13), &a), false);
        check_patch(&one, &page(&line("g123", 17), &format!("{a}{a}")), false);
    }

    #[test]
    fn unsafe_to_splice_or_out_of_budget_uses_normal_rendering() {
        let page = |body: &str| {
            svg(&format!(
                r##"<path fill="#ffffff" d="M0 0h120v240H0Z"/>{body}<defs/>"##
            ))
        };
        let first = page(r#"<path fill="blue" d="M1 31h8v9H1Z"/>"#);
        for body in [
            r#"<style>path{fill:red}</style><path d="M1 31h8v9H1Z"/>"#,
            r#"<g opacity=".2"><path fill="red" d="M1 31h8v9H1Z"/></g>"#,
            r#"<path fill="red" id="outside" d="M1 31h8v9H1Z"/>"#,
            r#"<path fill="red" d="M1 1h118v238H1Z"/>"#,
        ] {
            check_patch(&first, &page(body), false);
        }
        let wide = page(&r#"<path fill="red" d="M1 31h8v9H1Z"/>"#.repeat(33));
        check_patch(&first, &wide, false);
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
