// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-preview math. Only the current document's equations survive a reparse.
#[path = "math_raster.rs"]
mod raster;

use collections::HashMap;
use gpui::{App, Image, ImageFormat, RenderImage, Rgba, StyledImage, SvgRenderer, Window, img};
use std::{ops::Range, sync::Arc};
use ui::prelude::*;

use super::MarkdownElementBuilder;

// BGRA decoded bytes, excluding the GPU's own textures. Never build an
// unbounded cache of the intermediate formulas typed by the user.
const MAX_PIXELS: usize = 4 * 1024 * 1024;
const MAX_UNIQUE: usize = 256;

#[derive(Debug)]
pub(super) struct Equation {
    image: Arc<RenderImage>,
    width_em: f32,
    height_em: f32,
    pixels: usize,
    display: bool,
}

impl Equation {
    pub(super) fn push(
        &self,
        builder: &mut MarkdownElementBuilder,
        range: Range<usize>,
        fenced: bool,
        window: &Window,
    ) {
        builder.flush_text();
        let em = builder.text_style().font_size.to_pixels(window.rem_size());
        let anchor = builder.render_source_anchor(range.clone());
        let formula = div()
            .relative()
            .min_w_0()
            .max_w_full()
            .when(self.display, |d| d.w_full().flex().justify_center().py_1())
            .child(anchor)
            .child(
                img(self.image.clone())
                    .id(("markdown-math", range.start))
                    .min_w_0()
                    .max_w_full()
                    .w(em * self.width_em)
                    .h(em * self.height_em)
                    .object_fit(gpui::ObjectFit::Contain),
            );
        if fenced {
            builder.append_child(formula.into_any_element());
        } else {
            builder.push_image_child(formula);
            builder.modify_current_div(|el| el.items_center());
        }
        builder.current_source_index = range.end;
    }
}

#[derive(Debug, Default)]
pub(super) struct Sheet {
    by_offset: HashMap<usize, Arc<Equation>>,
    cache: HashMap<(bool, String), Option<Arc<Equation>>>,
    ink: [f32; 3],
}

impl Sheet {
    pub(super) fn get(&self, offset: usize) -> Option<&Equation> {
        self.by_offset.get(&offset).map(AsRef::as_ref)
    }

    pub(super) fn release_except(&self, next: Option<&Self>, cx: &mut App) {
        for (key, equation) in &self.cache {
            if let Some(old) = equation
                && !next
                    .and_then(|sheet| sheet.cache.get(key))
                    .and_then(Option::as_ref)
                    .is_some_and(|new| Arc::ptr_eq(new, old))
            {
                cx.drop_image(old.image.clone(), None);
            }
        }
    }
}

pub(super) struct Batch {
    next: Sheet,
    previous: Option<Arc<Sheet>>,
    renderer: SvgRenderer,
    remaining: usize,
    rendered: usize,
}

impl Batch {
    pub(super) fn new(previous: Option<Arc<Sheet>>, cx: &App) -> Self {
        let Rgba { r, g, b, .. } = cx.theme().colors().text.into();
        let ink = [r, g, b];
        Self {
            next: Sheet {
                ink,
                ..Default::default()
            },
            previous: previous.filter(|sheet| sheet.ink == ink),
            renderer: cx.svg_renderer(),
            remaining: MAX_PIXELS,
            rendered: 0,
        }
    }

    pub(super) fn record(&mut self, offset: usize, tex: &str, display: bool) {
        let tex = tex.trim();
        if tex.is_empty() || tex.len() > raster::MAX_BYTES {
            return;
        }
        let key = (display, tex.to_owned());
        let equation = if let Some(cached) = self.next.cache.get(&key) {
            cached.clone()
        } else {
            if self.next.cache.len() >= MAX_UNIQUE || self.remaining == 0 {
                return;
            }
            let equation = match self.previous.as_ref().and_then(|s| s.cache.get(&key)) {
                Some(cached) => cached.clone(),
                None => {
                    self.rendered += 1;
                    self.render(tex, display)
                }
            };
            if let Some(eq) = &equation {
                if eq.pixels > self.remaining {
                    return;
                }
                self.remaining -= eq.pixels;
            }
            self.next.cache.insert(key, equation.clone());
            equation
        };
        if let Some(eq) = equation {
            self.next.by_offset.insert(offset, eq);
        }
    }

    fn render(&self, tex: &str, display: bool) -> Option<Arc<Equation>> {
        let raster = raster::render(tex, display, self.next.ink, MAX_PIXELS)?;
        let image = Image::from_bytes(ImageFormat::Png, raster.png)
            .to_image_data(self.renderer.clone())
            .ok()?;
        Some(Arc::new(Equation {
            image,
            width_em: raster.width_em,
            height_em: raster.height_em,
            pixels: raster.pixels,
            display,
        }))
    }

    pub(super) fn finish(self) -> Option<Arc<Sheet>> {
        if self.next.cache.is_empty() {
            return None;
        }
        log::debug!(
            "Markdown math: {} shown, {} unique, {} computed, {} pixels",
            self.next.by_offset.len(),
            self.next.cache.len(),
            self.rendered,
            MAX_PIXELS - self.remaining
        );
        Some(Arc::new(self.next))
    }
}
