# ビルド

Windows x64、PowerShell 7、Git、Python 3.11 以降、Rustup、Visual Studio の C++ ツール、Windows SDK、.NET Framework 4.8、WebView2 Runtime を使用します。C++ の Spectre 対策ライブラリも必要です。

## ローカルでの確認

リリースの `BUILD.json` を作業ディレクトリに置きます。エディタには `builderCommit` の版、Manager とパッケージにはリリースタグの版のスクリプトを使います。

```powershell
$b = Get-Content ./BUILD.json -Raw | ConvertFrom-Json
./builder/Build-Editor.ps1 -Version $b.version -Commit $b.commit
./builder/Package.ps1 -Tag $b.tag -Builder $b.builderCommit
./tests/Tools.ps1
./tests/Install.ps1
```

エディタの成果物は `out/core`、配布ファイルは `out/release` に出力します。別のチェックアウトでパッケージ化する場合は `out/core` をコピーします。Manager 単体は `./builder/Build-Manager.ps1` でビルドできます。

## GitHub Actions

[Build editor](.github/workflows/build.yml) は毎日 01:23、09:23、17:23 UTC に Zed 安定版を確認します。新版を検出した場合と手動実行時に Windows でビルドします。

[Publish Windows release](.github/workflows/publish.yml) はビルド成功後に Manager と本体を梱包し、導入・更新・切り戻しをテストします。GitHub のファイルハッシュを照合後に公開します。Manager のみの変更では、保存期間内の成功したビルドの実行 ID を `build_id` に指定して再梱包できます。

互換性の問題でビルドやテストが失敗した場合は、前のリリースを維持します。配布先のリポジトリ ID は固定です。公開には GitHub の immutable releases を有効にします。

## ソースとライセンス

- エディタの変更、Manager、TypstTools は [GPL-3.0-or-later](LICENSE) です。TypstTools のソースは各タグの `tools/` にあります。
- 各リリースの `editor-sources.zip` に変更後のエディタ、`dependency-sources.zip` に依存ソースを収録しています。Manager のソースは各タグの `manager/` にあります。
- [Zed](https://github.com/zed-industries/zed)、[Tinymist](https://github.com/Myriad-Dreamin/tinymist)、[Typst 拡張](https://github.com/weethet/typst.zed) などのライセンスは配布パッケージの `licenses/` を参照してください。
