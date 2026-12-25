# Zed Typst

[Zed-Typst-Manager.exe をダウンロード](https://github.com/Nevaseme/zed-typst/releases/latest/download/Zed-Typst-Manager.exe) ・ Windows x64 ・ コード署名なし

1. `Zed-Typst-Manager.exe` を開いて「インストール」を押します（約 144 MB）。
2. デスクトップの **Zed Typst** をダブルクリックし、Typst（`.typ`）または Markdown（`.md`、`.markdown` など）を開きます。信頼できる原稿に限り「Trust and Continue」を選んでください。
3. 原稿で **F8** または **Ctrl+K → V** を押すと、右側にプレビューが開きます。複数ファイルの Typst 原稿では親ファイルから開いてください。

## Markdown

Zed 標準のプレビューが入力中に更新されます。プレビューの本文をクリックすると、原稿の対応箇所にカーソルが移ります。独自にキー設定を変更している場合はそのまま維持されます。`.md` のプレビューは **Ctrl+K → V** でも開けます。

## Typst

**Window** で別ウィンドウに移し、**Dock** または別ウィンドウの閉じるボタンでタブに戻せます。

| 表示 | 更新 | 操作 |
| --- | --- | --- |
| Live | 入力中 | 文字をクリックして原稿に移動。Follow をオフにするとカーソルの追従だけが止まります。 |
| PDF | 保存時 | PDF 内をクリックして Ctrl+F、または虫眼鏡で検索します。 |
| Draft | 保存時 | 画像や CeTZ・Fletcher の図を枠で代用します。改ページや寸法は PDF で確認してください。 |
| Low RAM | 保存時 | 1 ページずつ表示します。‹ と › で移動します。Tinymist の補完と診断は Live に戻すと再開します。 |

PDF・Draft・Low RAM は保存済みのファイルを使います。動的にパスを組み立てる原稿などでは、Draft で図を省略できない場合があります。外部で更新したデータが反映されない場合は **Refresh** で再生成してください。

### 表・画像・見出し

- **Table** で CSV・TSV を開くか、Excel から Ctrl+V で貼り付けます。表を編集して「原稿に挿入」を押します。
- **Image** で幅と形式を選び、変換前後の容量を確認します。「別名で保存して挿入」でプロジェクト内に PNG・JPEG のコピーを作成します。
- **Outline** で保存済みの見出しを検索し、Enter で移動します。ファイル名を直接指定した `#include` の章も対象です。

編集中の位置が変わった場合、表や画像の挿入コードはクリップボードに入ります。

## 起動と更新

- **Zed Typst** はエディタを直接開きます。デスクトップとスタートメニューから起動できます。
- **Zed Typst Manager** は管理画面を開きます。スタートメニューか、ダウンロードした `Zed-Typst-Manager.exe` から起動できます。
- インストール後は、ダウンロードフォルダーの `Zed-Typst-Manager.exe` を削除できます。
- デスクトップのアイコンを削除した場合は、Manager の「その他」→「エディタのショートカットを作成」で戻せます。
- タイトルバーの **Manager** は管理アプリのバージョンです。**Zed 本体** はエディタのベースに使った Zed のバージョンです。
- Manager またはショートカットからの起動時に、前回の確認から6時間以上経っていれば更新を確認します。更新は次の起動から有効です。
- 「その他」→「前の版に戻す」で自動更新も一時停止します。公式 Zed がインストール済みなら「その他」から切り替えられます。

## 削除

保存済み原稿のプレビューは `%LOCALAPPDATA%\ZedTypst\pdf-cache` に残ります。別のプレビューを生成するときに古いものから整理します。エディタを終了してこのフォルダーを削除すると、キャッシュをすべて消せます。

Zed Typst と Manager を終了し、必要な原稿や設定を退避してから `%LOCALAPPDATA%\ZedTypst` と、デスクトップおよびスタートメニューのショートカットを削除します。このフォルダーにはサンプル原稿と専用の設定が含まれます。

[リリース](https://github.com/Nevaseme/zed-typst/releases) ・ [ビルドとライセンス](BUILDING.md) ・ [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)

Zed Industries とは独立したプロジェクトです。
