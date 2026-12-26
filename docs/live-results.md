# Live preview in Zed on Windows

[日本語](live-results.ja.md) · [Individual measurements](live-results.csv) · [Earlier standalone tests](preview-windows.md)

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

F8 opens native Live. Scroll, zoom, click to return to the source, or use Follow to track the cursor. Turning Follow off still allows unsaved updates and reverse jumps. For selectable text, copying, links or unusual page layouts, use **Tools → Web preview**. **Tools → Native preview** switches back. PDF, Edit PDF and Draft still use WebView2.

Run `node tests/Live.cjs <path-to-tinymist.exe>` with Node 22.4+ to check the preview protocol, unsaved includes and navigation. Run `./tests/Preview.ps1` for page geometry, bitmap, math and PDF source tests.
