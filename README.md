# Zed Typst

English · [日本語](README.ja.md)

[Download Zed-Typst-Setup.exe](https://github.com/Nevaseme/zed-typst/releases/latest/download/Zed-Typst-Setup.exe) · Windows x64 · Unsigned

Zed Typst adds a live Typst preview and Markdown math to the [Zed editor](https://github.com/zed-industries/zed). It ships as a Windows application with Tinymist. The preview tab and its controls are built into the editor.

## Install

Open **Zed-Typst-Setup.exe** and choose how to start the editor.

| Installation | What changes | How to return to Zed |
| --- | --- | --- |
| Separate (default) | Adds a **Zed Typst** shortcut. Your existing Zed stays in place. | Open your original **Zed** shortcut. |
| **Install in existing Zed** | Replaces the signed Zed executable after making a backup. Your **Zed** shortcut opens Zed Typst. | Close Zed, then choose **More → Restore official Zed** in Manager. |

The second option requires Zed at `%LOCALAPPDATA%\Programs\Zed\Zed.exe`. Close Zed before selecting it. Both options use separate settings and extensions for Zed Typst.

Use the default folder (`%LOCALAPPDATA%\ZedTypst`) or choose **Browse…** and select an empty folder on a local drive. Click **Install**. Start the editor from its shortcut. You can delete the downloaded Setup. Keep **Zed Typst Manager** for updates and recovery.

## Preview a document

1. Open a `.typ` or Markdown file. Choose **Trust and Continue** only for projects you trust. For a multi-file Typst document, open the main file first.
2. Press **F8** or **Ctrl+K → V** to open a preview on the right.
3. Edit without saving. Click the preview to jump back to the source.

### Typst

| Mode | Updates | Use |
| --- | --- | --- |
| Live | As you type | **Follow** tracks the source cursor. Turn it off to keep your reading position. Edits and click-to-source still work. |
| PDF | On save | Click inside the PDF and press **Ctrl+F** to search. |
| Edit PDF | On save | Correct source text or supported numbered equations from the preview. |
| Draft | On save | Use placeholders for images and supported CeTZ and Fletcher figures. Check pagination in PDF. |
| Low RAM | On save | Turn pages with ‹ and ›. Return to Live to resume Tinymist completions and diagnostics. |

**Window** moves the preview into a separate window. **Dock** or closing that window returns it to a tab. **Tools → Refresh** reloads external data.

Live uses Rust and GPUI by default. Choose **Tools → Web preview** for text selection, copying and links. **Tools → Native preview** switches back. Zed remembers the choice. PDF, Edit PDF and Draft use WebView2.

<details>
<summary>Correct text or a numbered equation in Edit PDF</summary>

1. Save the source and open **Edit PDF**. Click text or drag across a phrase on one line. Check the highlighted source, file and line number.
2. Edit the text and click **原稿に反映して保存** to save the corresponding `.typ` and regenerate the PDF. To undo, press **Ctrl+Z** in the source and save. **Save PDF** exports the PDF.
3. For a formula such as `#eq(1, $ a_1 arrow.r b $)` with a right-hand number, click a character in the formula. Edit the expression inside the dollar signs. Leave out both dollar signs.

This works with the main source and supported literal includes. External PDFs are unsupported. For ambiguous text, include more surrounding words or select a shorter span without generated labels. Edit other equations, duplicate equation numbers, generated content, images and code in the source.

</details>

<details>
<summary>Insert a table or image, or jump to a heading</summary>

- **Table** imports CSV, TSV and pasted spreadsheet cells. Edit the table and choose **原稿に挿入** to insert it.
- **Image** creates a PNG or JPEG copy in the project. Choose a width and format, then **別名で保存して挿入**.
- **Outline** searches saved headings, including chapters referenced by literal includes. Press Enter to jump.

If the insertion point changes, the table or image markup goes to the clipboard.

</details>

### Markdown

Use `$E=mc^2$` for inline math. For display math, use a fenced `math` block or double dollar signs.

```md
$$
\int_0^1 x^2\,dx = \frac{1}{3}
$$
```

RaTeX renders the math. Some KaTeX commands differ. Incomplete or oversized expressions and formulas beyond the rendering limit appear as source. Use `\$` for a literal dollar sign.

## Settings and updates

- **Ctrl+, → General → Zed Typst** in the editor or **More → Preview features** in Manager controls the Live renderer and the visibility of Edit PDF, Draft and Low RAM. Return to the editor to apply changes. You can always exit Low RAM.
- With Follow on, a Live tab hidden behind another tab pauses after two minutes and resumes when you return. Detached windows and PDF editing stay active.
- Open **Zed Typst Manager** from Start. **More → 日本語** changes the language. **More → Create desktop shortcut** restores a deleted editor shortcut.
- Automatic updates check at launch and roughly every six hours while the editor or Manager is running. Checks within six hours of the last one are skipped. Restart the editor to use the update. Compatible releases download only the changes.

<details>
<summary>Version selection and switching editors</summary>

The Manager title shows its own version. **Zed** indicates the upstream editor version, followed by the release number. **More → Choose version** lists verified stable releases. **Previous version** switches between the two local versions. Both pause automatic updates. Tick the box again to resume. The current Manager stays installed.

With a separate installation, **Switch to official Zed** redirects the managed shortcut to your installed Zed and pauses updates. **Switch to Zed Typst** reverses this. Open windows, documents and settings are preserved.

To use the existing Zed installation later, close Zed and choose **More → Install in existing Zed**. Restore official Zed before selecting a release older than Manager 2.3.0 (2.4.0 for a custom program folder).

</details>

## Recovery and removal

**If you installed in existing Zed, restore official Zed before updating it independently, reinstalling it or deleting Manager.** Keep `%LOCALAPPDATA%\ZedTypstRecovery` intact. It contains the signed backup `Zed.original.exe` and the recovery record. Manager refuses to overwrite unexpected changes.

- **Missing Manager** — Close Zed and run the latest Setup. **Reinstall** downloads and verifies the matching Manager. If Manager is missing after installing in existing Zed, Setup also offers **Restore official Zed** offline with an intact backup and recognized executable.
- **Remove Zed Typst** — After restoring Zed if necessary, close both apps and back up your files. Remove the dedicated program folder, `%LOCALAPPDATA%\ZedTypst` and Zed Typst shortcuts. The default folder also contains settings, samples and the saved-preview cache. To clear just the cache, remove only its `pdf-cache` subfolder.

## Development and licensing

[Build and test on Windows](BUILDING.md) · [Releases and source archives](https://github.com/Nevaseme/zed-typst/releases) · [GPL-3.0-or-later](LICENSE) · [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)

This project is independent of Zed Industries.
