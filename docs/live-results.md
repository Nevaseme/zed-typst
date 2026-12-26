# Live preview in Zed on Windows

[日本語](live-results.ja.md) · [Individual measurements](live-results.csv) · [Earlier standalone tests](preview-windows.md)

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
