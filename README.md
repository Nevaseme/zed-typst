# Zed Typst

[Zed-Typst-Manager.exe をダウンロード](https://github.com/Nevaseme/zed-typst/releases/latest/download/Zed-Typst-Manager.exe) ・ Windows x64 ・ コード署名なし

1. `Zed-Typst-Manager.exe` を開いて「インストール」を押します（約 144 MB）。
2. デスクトップの **Zed Typst** をダブルクリックし、`.typ` ファイルを開きます。信頼できる原稿に限り「Trust and Continue」を選んでください。
3. 原稿で **F8** または **Ctrl+K → V** を押すと、右側にプレビューが開きます。複数ファイルの原稿では親ファイルから開いてください。

プレビューの文字をクリックすると原稿に戻れます。**Follow** をオフにすると、原稿のカーソル移動でプレビューがスクロールしなくなります。未保存の編集は引き続き反映されます。

## 起動と更新

- **Zed Typst** はエディタを直接開きます。デスクトップとスタートメニューから起動できます。
- **Zed Typst Manager** は管理画面を開きます。スタートメニューか、ダウンロードした `Zed-Typst-Manager.exe` から起動できます。
- デスクトップのアイコンを削除した場合は、Manager の「その他」→「エディタのショートカットを作成」で戻せます。
- タイトルバーの **Manager** は管理アプリのバージョンです。**Zed 本体** はエディタのベースに使った Zed のバージョンです。
- Manager またはショートカットからの起動時に、前回の確認から6時間以上経っていれば更新を確認します。更新は次の起動から有効です。
- 「その他」→「前の版に戻す」で自動更新も一時停止します。公式 Zed がインストール済みなら「その他」から切り替えられます。

## 削除

Zed Typst と Manager を終了し、必要な原稿や設定を退避してから `%LOCALAPPDATA%\ZedTypst` と、デスクトップおよびスタートメニューのショートカットを削除します。このフォルダーにはサンプル原稿と専用の設定が含まれます。

[リリース](https://github.com/Nevaseme/zed-typst/releases) ・ [ビルドとライセンス](BUILDING.md) ・ [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)

Zed Industries とは独立したプロジェクトです。
