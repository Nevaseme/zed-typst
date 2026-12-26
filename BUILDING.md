# Building Zed Typst

English · [日本語](BUILDING.ja.md)

Use Windows x64 with PowerShell 7, Git, Python 3.11 or newer, Rustup, Visual Studio C++ tools with Spectre-mitigated libraries, Windows SDK, .NET Framework 4.8 and the WebView2 Runtime.

## Local build

Place the release's `BUILD.json` in the working directory. Use `builderCommit` for the editor build. Package with the scripts from the release tag. Copy `out/core` between checkouts if needed.

```powershell
$b = Get-Content ./BUILD.json -Raw | ConvertFrom-Json
python tests/test_core.py
./builder/Build-Editor.ps1 -Version $b.version -Commit $b.commit
./builder/Package.ps1 -Tag $b.tag -Builder $b.builderCommit
python builder/core.py check-package
./tests/Tools.ps1
./tests/Install.ps1
```

Distribution files go into `out/release`. Run `./builder/Build-Manager.ps1` to compile separate Setup and Manager executables. The installer tests use dedicated test executables, local release files and disposable folders. Both the test destination for Zed.exe and the backup stay outside the temporary profile to exercise loss and recovery.

## GitHub Actions

[Build editor](.github/workflows/build.yml) compares upstream stable Zed with the latest distribution on pushes to main, on manual dispatch and daily at 01:23, 09:23 and 17:23 UTC. [builder/core.py](builder/core.py) lists the inputs.

- An upstream revision or editor input change triggers compilation. Ordinary builds use sccache when available. Manual `force` bypasses it.
- Changes confined to Manager, TypstTools, preview assets or packaging can reuse the published editor and matching sources.
- Unchanged inputs skip publication. Incompatible changes to the Rust and JavaScript protocol require a new editor and matching assets.

[Publish Windows release](.github/workflows/publish.yml) verifies the hashes from GitHub and `BUILD.json`, tests recovery, installation, updates and rollback, then publishes immutable release assets. Manual packaging accepts the `build_id` of a successful run whose artifacts have not expired. [Measure Rust build cache](.github/workflows/cache-benchmark.yml) compares cold and warm builds and publishes no release.

## Source and licenses

The changes to Zed, Manager and TypstTools use [GPL-3.0-or-later](LICENSE). Each release includes `editor-sources.zip` and `dependency-sources.zip`. See `manager/` and `tools/` at the release tag for the other components.

The binary package includes third-party notices in `licenses/`, including [Zed](https://github.com/zed-industries/zed), [Tinymist](https://github.com/Myriad-Dreamin/tinymist) and the [Typst extension](https://github.com/zed-extensions/typst).
