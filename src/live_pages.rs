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

pub struct Bitmap {
    pub size: PageSize,
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}
pub fn rasterize(encoded: &str, width: u32) -> Result<Bitmap> {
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
    pixels.fill(tiny_skia::Color::WHITE);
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
        let b = rasterize(&svg, 600).unwrap();
        assert_eq!(&b.bgra[0..4], &[38, 38, 239, 255]);
        assert_eq!(b.size, PageSize { w: 595., h: 842. });
        assert_eq!(b.width, 600);
        assert_eq!(b.height, 850);
        assert_eq!(b.bgra.len(), 600 * 850 * 4);
        assert!(b.bgra.len() < MAX_CACHE);
        assert!(rasterize("invalid!", 400).is_err());
        assert!(rasterize(&STANDARD.encode("not SVG"), 400).is_err());
    }
}
