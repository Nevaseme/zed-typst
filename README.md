# Zed Typst

English · [日本語](README.ja.md)

[Download Zed-Typst-Setup.exe](https://github.com/Nevaseme/zed-typst/releases/latest/download/Zed-Typst-Setup.exe) · Windows x64 · Unsigned

1. Open Setup. Keep the default folder or choose **Browse…** and select an empty folder on a local drive. To use your existing shortcut, close Zed and select [Install in existing Zed](#using-your-existing-zed-installation). Click **Install**.
2. Open **Zed Typst** from the desktop, or **Zed** if you chose the existing installation. Open a Typst or Markdown file. Choose **Trust and Continue** only for projects you trust.
3. Press **F8** or **Ctrl+K → V** to preview the document on the right. For a multi-file Typst project, start from the main file.

## Typst

**Window** opens the preview in its own window. **Dock** or closing that window returns it to a tab. **Tools** shows additional commands.

| Mode | Updates | How to use it |
| --- | --- | --- |
| Live | As you type | Click text to jump to the source. Turn off **Follow** to stop tracking cursor movements. |
| PDF | On save | Click inside the PDF and press Ctrl+F to search. |
| Edit PDF | On save | Click text or drag across a phrase to correct the source. |
| Draft | On save | Uses placeholders for images and supported CeTZ and Fletcher figures. Check pagination in PDF mode. |
| Low RAM | On save | Displays one page at a time. Use ‹ and › to turn pages. Return to Live to resume Tinymist completions and diagnostics. |

Live uses Rust and GPUI by default. Choose **Tools → Web preview** for text selection, copying and links. Choose **Tools → Native preview** to switch back. Zed remembers your choice across restarts. PDF, Edit PDF and Draft still use WebView2.

You can also change **Native Live preview** under **Ctrl+, → General → Zed Typst** or in Manager under **More → Preview features**. Uncheck it for WebView2. Return to the editor to apply the change. The same settings let you hide Edit PDF, Draft and Low RAM. An active Low RAM session keeps its exit control.

With Follow on, a Live preview hidden behind another tab in the same pane pauses after two minutes. It resumes when you return. This does not pause detached windows or PDF editing. Use **Tools → Refresh** to rebuild previews after external data changes.

### Correcting text and equations

1. Save the source and open **Edit PDF**. Click the text or select a phrase on one line. Check the highlighted source and the file and line number.
2. Edit the text and click **原稿に反映して保存** to save the corresponding `.typ` and regenerate the PDF. To undo, press **Ctrl+Z** in the source and save. **Save PDF** exports a PDF.
3. For a numbered equation such as `#eq(1, $ a_1 arrow.r b $)` with a right-hand number, click a character in the formula. Edit the Typst expression inside the dollar signs. Leave out both dollar signs.

This works with the main source and supported literal includes. External PDFs are unsupported. If text is ambiguous, include more surrounding words or select a shorter span without generated labels. Edit other equations, duplicate equation numbers, generated content, images and code in the source.

### Tables, images and headings

- **Table** imports CSV, TSV and pasted spreadsheet cells. Edit the table and choose **原稿に挿入** to insert it.
- **Image** creates a PNG or JPEG copy in the project. Choose a width and format, then **別名で保存して挿入**.
- **Outline** searches saved headings, including chapters referenced by literal includes. Press Enter to jump.

If the insertion point changes, the table or image markup goes to the clipboard.

## Markdown

The preview follows unsaved changes. Click the preview to jump back. Write inline math as `$E=mc^2$`, use a fenced `math` block or put display math between double dollar signs.

```md
$$
\int_0^1 x^2\,dx = \frac{1}{3}
$$
```

RaTeX renders the math. Some KaTeX commands differ. Incomplete or oversized expressions and formulas beyond the rendering limit appear as source. Use `\$` for a literal dollar sign.

## Manager and updates

Setup installs the editor, Manager and Tinymist in the chosen folder. The default is `%LOCALAPPDATA%\ZedTypst`. Settings, samples and caches stay in the user profile. Running Setup again keeps the original location. From 2.5, the current and previous editors share one `Zed-Typst-Manager.exe` in this folder. The first launch of the new Manager removes verified older copies. If an old process is still using a file, cleanup retries after exit or on the next launch.

**Zed Typst** opens the editor. **Zed Typst Manager** opens settings and updates. Delete the downloaded Setup after installation if you like. Keep Manager installed for updates and recovery. The standalone Manager release asset is for older updaters. Open Manager from Start. **More → Create desktop shortcut** adds an editor shortcut. English is the default. Use **日本語** before installation or **More → 日本語** afterwards to change language.

The title bar shows the Manager version. **Zed** indicates the upstream editor version, followed by the release number. When enabled, automatic updates check at launch and roughly every six hours while Manager or the managed editor is running. Checks within six hours of the last one are skipped. The Manager window can stay closed during editing. Closing both apps stops checks. Reopen the editor to use an update. Compatible releases can reuse verified local files and download only the changes.

- **More → Choose version** lists verified stable releases from GitHub. **Previous version** switches between the two local versions. Selecting an older editor retains the newer Manager. Both commands pause automatic updates. Tick the box again to resume.
- For a separate installation, **Switch to official Zed** redirects the managed shortcut to the installed official Zed and pauses updates. **Switch to Zed Typst** reverses this. Open windows, documents and settings are preserved.

### Using your existing Zed installation

Manager supports `%LOCALAPPDATA%\Programs\Zed\Zed.exe`. If Manager is already installed, close Zed and choose **More → Install in existing Zed**.

After confirmation, Manager checks the publisher, backs up the signed executable to `%LOCALAPPDATA%\ZedTypstRecovery\Zed.original.exe` and puts unsigned Zed Typst in its place. Your original shortcut opens Zed Typst. Settings and extensions use a separate profile.

Close Zed and use **More → Restore official Zed** before reinstalling or independently updating official Zed, deleting Manager or choosing a release older than Manager 2.3.0 (2.4.0 for a custom program folder). Manager refuses to overwrite unexpected changes to the executable or backup. Older releases can run as separate installations.

## Recovering a deleted Manager

Starting with 2.4, installing in existing Zed keeps the original executable and a restore record in `%LOCALAPPDATA%\ZedTypstRecovery`. Keep this folder until you restore official Zed.

Close Zed and run the latest Setup. If only Manager is missing, **Reinstall** downloads the matching Manager from GitHub and verifies it. To return to the original editor, use **Open Manager → More → Restore official Zed**. If Manager is missing, Setup also offers **Restore official Zed** directly, even offline. Recovery requires the intact backup and a recognized Zed executable. Reinstalling does not recover deleted settings or documents.

## Removal

**Restore official Zed first if you used the existing installation.**

Close the editor and Manager. Save any documents or settings you need, then remove the dedicated program folder, `%LOCALAPPDATA%\ZedTypst` and the Zed Typst shortcuts. The latter folder includes the sample document, settings and the saved-preview cache in `pdf-cache`. To clear the cache alone, close the editor and delete only that subfolder.

[Releases](https://github.com/Nevaseme/zed-typst/releases) · [Build and licenses](BUILDING.md) · [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)

This project is independent of Zed Industries.
