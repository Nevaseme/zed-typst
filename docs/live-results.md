# Live preview in Zed on Windows

[日本語](live-results.ja.md) · [Individual measurements](live-results.csv) · [Earlier standalone tests](preview-windows.md)

## Native Live in 2.5.2 (development builds)

WebView2 reached the next frame sooner in all three documents. Native Live used less private memory and CPU time. These Windows tests used the same development build with an optimized Rust renderer, Tinymist 0.15.14 and a 1440 × 960 window. [Raw data](live-strips.csv)

| A4 pages | Renderer | Median / p95 (ms) | Private MiB | GPU MiB | CPU ms/key | After burst (ms) |
|---:|---|---:|---:|---:|---:|---:|
| 1 | Native | 72 / 147 | 213 | 93 | 274 | 306 |
| 1 | WebView2 | 52 / 64 | 362 | 133 | 564 | 208 |
| 12 | Native | 89 / 136 | 235 | 94 | 239 | 279 |
| 12 | WebView2 | 52 / 78 | 655 | 313 | 517 | 160 |
| 40 | Native | 101 / 150 | 262 | 94 | 326 | 281 |
| 40 | WebView2 | 55 / 76 | 1,242 | 848 | 582 | 183 |

Each row covers 13 individual edits on page one, so p95 is the slowest sample. We timed key dispatch to GPUI paint submission or the animation frame after the WebView text changed. Neither measures physical display latency. The last column is the delay from the last of 24 more keystrokes over about one second to the last observed update. We checked the saved text after the burst. We repeated one WebView2 run after a save timeout. CPU is process-tree CPU time per single edit, including background work. Private working set is the median of five post-edit samples. The GPU counter includes shared and dedicated memory and should be read separately.

In a separate 12-page run the old renderer took 98 ms, reusing SVG groups took 88 ms, and also reusing image strips took 89 ms (medians). Private memory was 232, 233 and 234 MiB respectively. The one-millisecond difference is inconclusive. We kept the strips because they reduce the amount of new image data. Starting an export early on another worker did not consistently improve latency.

### What gets reused?

Like [Chromium](https://chromium.googlesource.com/chromium/src/+/main/docs/how_cc_works.md) and [WebRender](https://github.com/mozilla/gecko-dev/blob/master/gfx/wr/webrender/src/picture.rs), this renderer caches parts of the painted output. We split pages along white gaps and give GPUI the same image handles for untouched strips. If text crosses a gap we choose new boundaries. The same Tinymist server still sends a full SVG for each requested visible page. The renderer checks glyph definitions, reparses changed groups and redraws overlapping layers in order. It retains parsed data for at most two visible pages and falls back to general rendering for complex effects or layout changes.

We replayed 48 page states with Japanese, English, emoji, math, emphasis and deletions at widths of 481, 1056 and 1203 px. All 144 reassembled images matched both 2.5.1 and a full redraw byte for byte. At each width, 43 of 47 updates used the small SVG. At 1056 px we alternated the two renderers on each update with release optimization settings. Median image preparation fell from 11.57 to 3.60 ms, but p95 was 22.11 and 22.36 ms. New GPUI image data fell from 6.31 to 1.59 MB at the median. The slowest cases still needed the full page. These byte counts measure image creation. We did not measure GPU bus traffic.

### Why keep the SVG request?

On the 12-page sample, the median binary update was 1.9 kB, compared with 138 kB for a single SVG page before base64 encoding. A page request took about 5.5 ms. We also tried two ways to consume [Tinymist’s vector stream](https://github.com/Myriad-Dreamin/tinymist/blob/v0.15.14/crates/typst-preview/src/actor/render.rs#L135-L161).

- [Reflexo](https://github.com/Myriad-Dreamin/typst.ts/blob/98ea19e0c32277646bf435b246477882ad818c9f/crates/reflexo/src/vector/incr.rs#L7-L40) merged updates in about 0.02 ms. Exporting a self-contained first page took about 1.4 ms including the merge. Our rasterizer then took 13.3 ms to process that SVG, which uses different grouping and rounds page dimensions. The incremental SVG exporter [assumes an existing DOM](https://github.com/Myriad-Dreamin/typst.ts/blob/98ea19e0c32277646bf435b246477882ad818c9f/crates/conversion/vec2svg/src/frontend/incremental.rs#L92-L117). We did not implement a new vector renderer or ship these dependencies.
- [Tinymist’s standalone Vello viewer](https://github.com/Myriad-Dreamin/tinymist/blob/v0.15.14/crates/tinymist-viewer/src/incr.rs#L71-L98) used 411, 497 and 545 MiB, excluding Zed and Tinymist. We could not time GPU presentation on the isolated desktop. These figures do not predict the memory cost of embedding Vello in Zed.

These are separate component measurements. The editor tests above include compilation, scheduling and paint submission.

## Incremental rendering in native Live (development builds)

Full rendering is on the left, incremental rendering on the right. Both development builds used an optimized page renderer. We reversed the order for a second pass and made 17 edits per pass. Memory is the mean of the two post-edit medians. Latency uses all 34 edits per condition. [Raw measurements](live-update.csv).

| A4 pages | Memory (MiB) | Median key to paint (ms) | 95th percentile (ms) |
|---:|---:|---:|---:|
| 1 | 217.8 → 218.1 | 68 → 62.5 | 126 → 98 |
| 12 | 231.7 → 235.6 | 76.5 → 82.5 | 138 → 127 |
| 40 | 263.8 → 264.5 | 104.5 → 97 | 135 → 133 |

For the isolated renderer test, we replayed 15 SVGs exported by Tinymist three times at 1,056 pixels wide. Each run excluded the first three frames and included disposal of the previous image. The four run medians were 30.77, 30.77, 21.39 and 30.11 ms before the change and 12.59, 12.17, 12.41 and 8.20 ms after it. Each renderer used its respective release optimization settings, including the new per-library optimizations for SVG rendering.

At 40 pages the faster build changed between passes. Faster rasterization did not consistently reduce key-to-paint latency. The published builds below were measured separately.

## Published builds before incremental rendering

[WebView2 r51841840810](https://github.com/Nevaseme/zed-typst/releases/tag/v1.33.0-r51841840810) → [GPUI r51928463161](https://github.com/Nevaseme/zed-typst/releases/tag/v1.33.0-r51928463161). Both include Tinymist 0.15.14. Each condition used two fresh starts and 11 edits per start, with the same measurement endpoints described below. Memory is the mean of both post-edit medians. Latency uses all 22 edits. [Raw measurements](live-releases.csv).

| A4 pages | Private working set (MiB) | Key to update, median (ms) | 95th percentile (ms) |
|---:|---:|---:|---:|
| 1 | 374.9 → 213.1 | 33 → 53 | 41 → 77 |
| 12 | 634.2 → 229.5 | 35 → 59.5 | 46 → 88 |
| 40 | 1,213.4 → 256.3 | 44 → 64 | 54 → 82 |

## Original development builds

Each pair compares the previous WebView2 implementation with GPUI. Native Live opened faster and used less memory. Its median response to a single edit was 39–62 ms slower.

| A4 pages | Private working set (MiB) | Saved | F8 to first frame (ms) | Key to update, median (ms) |
|---:|---:|---:|---:|---:|
| 1 | 374.3 → 213.8 | 43% | 797 → 124 | 41 → 83 |
| 12 | 658.0 → 231.5 | 65% | 964 → 197 | 52 → 91 |
| 40 | 1,180.9 → 259.7 | 78% | 2,390 → 233 | 61 → 123 |

## Method

- Windows x64, Core Ultra 7 155H, 150% display scaling, 1440 × 960 test window. Each run started Zed 1.33.0 in a fresh profile with one Tinymist 0.15.14 server. Each page repeated a heading, English and Japanese text, math and a filled rectangle. The cursor started on the first line of page one.
- Both editors were development builds. In the GPUI column the page renderer and its dependencies were optimized with Cargo's release profile. The rest of Zed used the development profile. With all Rust code unoptimized, the medians were 203, 212 and 218 ms respectively. No release binaries were benchmarked in this comparison.
- After the language server started, each run opened Live once with F8. A test driver inserted 11 individual characters, waiting for the update and another 350 ms between edits. The file on disk stayed unchanged. Memory is the median of five samples after editing, summed over the editor and its child processes, including WebView2 when present. This excludes shared and GPU memory and the driver.
- Time starts when the driver posts the key. The WebView2 endpoint is the next animation frame after the expected text appears in the selection layer. The GPUI endpoint is the first paint submission of the changed page. Neither measures scanout. Attaching a local WebView2 observer can add startup overhead. Startup is one sample per condition. These figures do not measure sustained typing, large illustrations or scroll rates.
- Native Live requests the visible SVG pages from the running language server in memory. It rasterizes changed pages and uploads their pixels to GPUI. The older client applies incremental preview updates. Full-page transfer and rasterization can add work on each edit. The earlier single-page prototype omitted the editor and GPU upload.

## Using both views

F8 opens Live with the last selected renderer. The default is Rust and GPUI. Scroll, zoom, click to return to the source, or use Follow to track the cursor. Turning Follow off still allows unsaved updates and reverse jumps. For selectable text, copying, links or unusual page layouts, use **Tools → Web preview**. **Tools → Native preview** switches back. PDF, Edit PDF and Draft still use WebView2.

Run `node tests/Live.cjs <path-to-tinymist.exe>` with Node 22.4+ to check the preview protocol, unsaved includes and navigation. Run `./tests/Preview.ps1` for page geometry, bitmap, math and PDF source tests.
