// SPDX-License-Identifier: GPL-3.0-or-later
use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
use ratex_render::{RenderOptions, render_to_png};
use ratex_types::{color::Color, math_style::MathStyle};

const PX_PER_EM: f32 = 40.0;
const PADDING: f32 = 4.0;
pub(super) const MAX_BYTES: usize = 4096;

pub(super) struct Raster {
    pub png: Vec<u8>,
    pub width_em: f32,
    pub height_em: f32,
    pub pixels: usize,
}

// Input comes from arbitrary Markdown. Only local, self-contained TeX is needed.
pub(super) fn render(
    tex: &str,
    display: bool,
    ink: [f32; 3],
    remaining_pixels: usize,
) -> Option<Raster> {
    if tex.is_empty() || tex.len() > MAX_BYTES || remaining_pixels == 0 {
        return None;
    }
    if tex.split('\\').skip(1).any(|part| {
        matches!(
            part.split(|c: char| !c.is_ascii_alphabetic()).next(),
            Some(
                "includegraphics"
                    | "href"
                    | "url"
                    | "htmlId"
                    | "htmlStyle"
                    | "htmlClass"
                    | "htmlData"
                    | "def"
                    | "gdef"
                    | "edef"
                    | "xdef"
                    | "let"
                    | "newcommand"
                    | "renewcommand"
                    | "providecommand"
            )
        )
    }) {
        return None;
    }
    let nodes = ratex_parser::parse(tex).ok()?;
    let root = layout(
        &nodes,
        &LayoutOptions {
            style: if display {
                MathStyle::Display
            } else {
                MathStyle::Text
            },
            color: Color::new(ink[0], ink[1], ink[2], 1.0),
            ..Default::default()
        },
    );
    validate_layout(&root).ok()?;
    let list = to_display_list(&root);
    let width = (list.width as f32 * PX_PER_EM + 2.0 * PADDING).ceil();
    let height = ((list.height + list.depth) as f32 * PX_PER_EM + 2.0 * PADDING).ceil();
    if list.items.is_empty()
        || !(1.0..=8192.0).contains(&width)
        || !(1.0..=4096.0).contains(&height)
    {
        return None;
    }
    let pixels = width as usize * height as usize;
    if pixels > remaining_pixels.min(1024 * 1024) {
        return None;
    }
    let png = render_to_png(
        &list,
        &RenderOptions {
            font_size: PX_PER_EM,
            padding: PADDING,
            background_color: Color::new(0.0, 0.0, 0.0, 0.0),
            ..Default::default()
        },
    )
    .ok()?;
    Some(Raster {
        png,
        width_em: width / PX_PER_EM,
        height_em: height / PX_PER_EM,
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_math_and_themes() {
        for tex in [
            r"E=mc^2",
            r"\frac{1}{\sqrt{2}}",
            r"\sum_{k=1}^n k",
            r"\int_{-\infty}^{\infty} e^{-x^2}\,dx=\sqrt{\pi}",
            r"\begin{aligned}a&=b+c\\d&=e\end{aligned}",
            r"\begin{pmatrix}1&0\\0&1\end{pmatrix}",
            r"i\hbar\frac{\partial}{\partial t}\psi=\hat{H}\psi",
        ] {
            let dark = render(tex, true, [1.; 3], usize::MAX).unwrap();
            let light = render(tex, true, [0.; 3], usize::MAX).unwrap();
            assert!(dark.png.starts_with(b"\x89PNG"));
            assert_ne!(dark.png, light.png, "{tex}");
            assert!(dark.width_em > 0.0 && dark.height_em > 0.0);
            assert!(render(tex, true, [1.; 3], dark.pixels - 1).is_none());
        }
        let height = |block| {
            render(r"\sum_{i=1}^n i", block, [1.; 3], usize::MAX)
                .unwrap()
                .height_em
        };
        assert!(height(true) > height(false));
    }

    #[test]
    fn incomplete_and_oversized_input_falls_back() {
        for tex in [
            "",
            r"\frac{",
            r"\includegraphics{file}",
            r"\def\a{\a}\a",
            r"\rule{9999em}{9999em}",
            &"a".repeat(MAX_BYTES + 1),
        ] {
            assert!(render(tex, false, [0.; 3], usize::MAX).is_none(), "{tex}");
        }
    }
}
