# ビルド

[English](BUILDING.md) · 日本語

Windows x64、PowerShell 7、Git、Python 3.11 以降、Rustup、Visual Studio の C++ ツール、Windows SDK、.NET Framework 4.8、WebView2 Runtime を使用します。C++ の Spectre 対策ライブラリも必要です。

## ローカルでの確認

リリースの `BUILD.json` を作業ディレクトリに置きます。エディタには `builderCommit` の版、Manager とパッケージにはリリースタグの版のスクリプトを使います。

```powershell
$b = Get-Content ./BUILD.json -Raw | ConvertFrom-Json
python tests/test_core.py
./builder/Build-Editor.ps1 -Version $b.version -Commit $b.commit
./builder/Package.ps1 -Tag $b.tag -Builder $b.builderCommit
python builder/core.py check-package
./tests/Tools.ps1
./tests/Install.ps1
```

エディタの成果物は `out/core`、配布ファイルは `out/release` に出力します。別のチェックアウトでパッケージ化する場合は `out/core` をコピーします。Setup と Manager は `./builder/Build-Manager.ps1` でビルドできます。

## GitHub Actions

[Build editor](.github/workflows/build.yml) は main への push、毎日 01:23、09:23、17:23 UTC、手動実行時に Zed 安定版と最新の配布版を比較します。

| 変更内容 | 処理 |
| --- | --- |
| Zed の版・コミット、Rust コード、パッチ、本体のビルド手順 | 本体をビルド |
| Setup、Manager、TypstTools、`preview/` の HTML・JavaScript、パッケージ作成手順 | 公開済みの本体と対応ソースを再利用して再梱包 |
| ビルド入力に変更なし | 公開せず終了 |

判定対象は [builder/core.py](builder/core.py) の `EDITOR_INPUTS` と `PACKAGE_INPUTS` です。初回や互換性を確認できない場合は本体をビルドします。手動実行の `force` で再ビルドを指定できます。

[Publish Windows release](.github/workflows/publish.yml) は再利用時に変更不可のリリースタグを指定し、GitHub のハッシュと `BUILD.json` の各ファイルのハッシュを照合します。公開前に新しい ZIP からの本体の復元、導入・更新・切り戻しをテストします。手動で再梱包する場合は保存期間内の成功したビルドの実行 ID を `build_id` に指定できます。

PDF 編集画面とズーム処理は `app/preview-v2/` から読み込みます。Rust と JavaScript 間の通信に互換性のない変更を加える場合は本体側も更新し、両方を同時に配布してください。

通常のビルドは sccache を使います。キャッシュの起動に失敗した場合は通常の Cargo ビルドに戻ります。手動の `force` ではキャッシュを使用しません。

[Measure Rust build cache](.github/workflows/cache-benchmark.yml) は手動計測専用です。同じソースを別々の Windows ランナーでビルドし、sccache の初回と再利用時を計測します。同じコミットの Build editor の Cargo 所要時間がキャッシュなしの比較対象です。計測で作った本体は公開しません。

互換性の問題でビルドやテストが失敗した場合は、前のリリースを維持します。配布先のリポジトリ ID は固定です。公開には GitHub の immutable releases を有効にします。

## ソースとライセンス

- エディタの変更、Manager、TypstTools は [GPL-3.0-or-later](LICENSE) です。TypstTools のソースは各タグの `tools/` にあります。
- 各リリースの `editor-sources.zip` に変更後のエディタ、`dependency-sources.zip` に依存ソースを収録しています。Manager のソースは各タグの `manager/` にあります。
- [Zed](https://github.com/zed-industries/zed)、[Tinymist](https://github.com/Myriad-Dreamin/tinymist)、[Typst 拡張](https://github.com/weethet/typst.zed) などのライセンスは配布パッケージの `licenses/` を参照してください。
