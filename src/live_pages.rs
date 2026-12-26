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
    let mut pixels = tiny_skia::Pixmap::new(current.width, current.height)?;
    let stride = current.width as usize * 4;
    let changed = start * stride..end * stride;
    pixels.data_mut()[changed.clone()].fill(255);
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
        resvg::render_node(n, placement, &mut pixels.as_mut())?;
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
                cuts.extend(old.iter().map(|strip| strip.rows.end));
            }
            for strip in old {
                let r = &strip.rows;
                if !redivide && (r.end <= changed.start || r.start >= changed.end) {
                    continue;
                }
                let prior = bytes(&strip.image).context("Missing page pixels")?;
                ensure!(prior.len() == r.len() * stride, "Wrong preview resolution");
                let dest = &mut self.bgra[r.start * stride..r.end * stride];
                let start = changed.start.clamp(r.start, r.end) - r.start;
                let end = changed.end.clamp(r.start, r.end) - r.start;
                dest[..start * stride].copy_from_slice(&prior[..start * stride]);
                dest[end * stride..].copy_from_slice(&prior[end * stride..]);
            }
        }

        let reuse = self.reused && !cuts.is_empty();
        if !reuse {
            // A full-page image or colored background may have no safe cuts.
            // Use a single image in that case, and for non-cacheable pages.
            if self.scene.is_some() {
                let mut y = 192;
                while y + 96 < h {
                    if white(&self.bgra[(y - 2) * stride..(y + 2) * stride]) {
                        cuts.push(y);
                        y += 192;
                    } else {
                        y += 4;
                    }
                }
            }
            cuts.push(h);
        }
        let mut top = 0;
        let mut result = Vec::with_capacity(cuts.len());
        for (i, end) in cuts.into_iter().enumerate() {
            let rows = top..end;
            let image = if reuse && (end <= changed.start || top >= changed.end) {
                old[i].image.clone()
            } else {
                let buf = if top == 0 && end == h {
                    std::mem::take(&mut self.bgra)
                } else {
                    self.bgra[top * stride..end * stride].to_vec()
                };
                make(self.width, rows.len() as u32, buf)?
            };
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
                2 => assert!(pieces[0].rows.end > 213),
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
