# Windows Typst preview measurements

[日本語の詳細](preview-windows.ja.md) · [Individual measurements](preview-windows.csv)

The next experiment should render visible Live pages in GPUI using the existing Tinymist server. Keep the current renderer available until navigation, selection, accessibility and visual fidelity pass the same tests. This release keeps the existing preview.

## Results

| A4 pages | WebView2 | Tinymist GPU viewer | Single-page Rust prototype | WebView2 median / p95 | Rust median / p95 |
|---:|---:|---:|---:|---:|---:|
| 1 | 149.0 MiB | 410.6 MiB | 16.3 MiB | 77.7 / 118.9 ms | 49.3 / 66.7 ms |
| 12 | 348.6 MiB | 499.0 MiB | 16.6 MiB | 82.2 / 100.4 ms | 51.4 / 70.8 ms |
| 40 | 945.1 MiB | 553.2 MiB | 16.7 MiB | 95.1 / 137.4 ms | 52.6 / 65.0 ms |

Memory covers each display process tree's private working set after editing. Zed, Tinymist, the Node driver, shared pages and dedicated GPU memory are excluded. The [official viewer](https://github.com/Myriad-Dreamin/tinymist/releases/tag/v0.15.14) ran in a separate window. It connected to the preview socket, but its GPU output could not be captured on the isolated desktop, so no latency is reported for it. Its memory sample followed 15 edits. The independent WebView2 run with 15 edits and no per-edit capture measured 151.5, 364.9 and 942.5 MiB.

Tests used a Core Ultra 7 155H on Windows x64 and Tinymist 0.15.14. Each synthetic page used 32 pt margins, 11 pt text, a Japanese heading, Japanese and English prose, an exponential expression and six lines with integrals. The driver verified page counts with Tinymist. Each edit switched a rectangle on the first page between red and blue using an unsaved LSP change. The driver waited 255 ms after each successful capture, with 21 changes per document. The nearest-rank percentiles include the screen probe, which averaged 16–19 ms.

The 920×920 WebView2 host used a fresh profile with the bundled Tinymist client and partial rendering. The Rust prototype kept the preview connection open, requested the first page from the same LSP, decoded SVG in memory and rasterized it with [resvg](https://github.com/linebender/resvg) 0.49.0. A Windows Forms test host displayed the 920×1,302 BGRA buffer via GDI. It omitted scrolling, text selection, links, PDF editing and GPUI texture uploads. The measured 37–45% median improvement applies to this workload only. Cold viewer startup after LSP preparation took 923–1,538 ms and 148–162 ms respectively, with one sample per condition.

## Implementation constraints

- [Tinymist exportSvg](https://github.com/Myriad-Dreamin/tinymist/blob/v0.15.14/crates/tinymist/src/cmd/export.rs#L269-L325) accepted an absolute source path, `{"pages":["1"]}` and `{"write":false}` and returned Base64 data for unsaved content without writing an SVG. Median single-page retrieval took 4.3, 5.6 and 8.1 ms. Disk export took 33.6, 34.4 and 29.5 ms. A separate Japanese text edit produced median preview deltas of 1,164, 1,428 and 2,100 bytes. The SVG response was about 248 KB encoded. Reuse the [incremental protocol](https://github.com/Myriad-Dreamin/tinymist/blob/v0.15.14/crates/tinymist-viewer/src/main.rs#L1207-L1246) if repeated full-page transfers become expensive.
- In a 40-page document, `tinymist.scrollPreview` returned a jump to page 12 for source line 205. A nearby `src-point` on Japanese text returned [window/showDocument](https://github.com/Myriad-Dreamin/tinymist/blob/v0.15.14/crates/tinymist/src/tool/preview.rs#L480-L490) at line 205, column 2, with focus requested. The GPUI integration must map scaled clicks and preserve focus, multi-file navigation and independent Follow behavior. The fork described in [Zed discussion #51633](https://github.com/zed-industries/zed/discussions/51633) did not demonstrate this full workflow.
- Keep a bounded cache, discard stale results and release [GPUI images](https://github.com/zed-industries/gpui/blob/72729192efec27c9f1072f5fba3c272dc38ee2fa/crates/gpui/src/window.rs#L1240-L1340). Rendering a 1,200 px page took 13.3 ms median and 18.5 ms p95 in 31 warm iterations. A 2,400 px page took 25.9 and 30.9 ms and used four times the pixel memory. In a separate short-document test, the development editor used 332 MiB including 165 MiB for WebView2. A budget of four 1,200 px buffers (31 MiB) and 16–48 MiB for other preview data gives a **conditional target of 214–246 MiB** for the whole editor. This budget still needs validation with full functionality and realistic figures.
- Preserve PDF search, Draft, text selection, Japanese IME, equation editing, ambiguous-match rejection and undo. Replacing [the PDF editing UI](../preview/pdf_edit.js) is separate work. Low RAM and Markdown math already use different rendering paths. Before switching defaults, compare release builds under continuous typing, document reflow, dense figures, high DPI, repeated dock and window transitions, and LSP restarts.
