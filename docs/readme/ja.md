<div align="center">
  <a href="https://github.com/yuxino/Kiri/blob/9b835607422bc51b7743eb170ecc2e50330d34b0/docs/brand/product-icon.png"><img src="https://cdn.jsdelivr.net/gh/yuxino/Kiri@9b835607422bc51b7743eb170ecc2e50330d34b0/docs/brand/product-icon.png" width="96" alt="Kiri"></a>
  <h1>Kiri</h1>
  <p>スクリーンショットの撮影、文字認識、画面録画をパソコン上で行えます。</p>
  <p><a href="https://kiri.yuxino.cn/ja/">公式サイト</a> · <a href="https://github.com/yuxino/kiri/releases/latest"><strong>最新版をダウンロード</strong></a> · <a href="../usage.ja.md">使い方</a></p>
  <p><a href="../../README.md">English</a> · <a href="zh-CN.md">简体中文</a> · <a href="zh-TW.md">繁體中文</a> · <strong>日本語</strong> · <a href="de.md">Deutsch</a> · <a href="ko.md">한국어</a> · <a href="fr.md">Français</a> · <a href="ru.md">Русский</a> · <a href="ar.md">العربية</a></p>
  <p>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/github/v/release/yuxino/kiri?style=flat&amp;logo=github&amp;logoColor=white" alt="Release"></a>
    <a href="https://github.com/yuxino/kiri/releases"><img src="https://img.shields.io/github/downloads/yuxino/kiri/total?style=flat&amp;labelColor=6d4cb5&amp;color=9f7aea" alt="総ダウンロード数"></a>
    <a href="https://github.com/yuxino/kiri/actions/workflows/build.yml?query=branch%3Amain"><img src="https://img.shields.io/github/actions/workflow/status/yuxino/kiri/build.yml?style=flat&amp;logo=githubactions&amp;logoColor=white&amp;branch=main&amp;event=push&amp;label=CI" alt="CI"></a>
    <a href="../../LICENSE"><img src="https://img.shields.io/github/license/yuxino/kiri?style=flat&amp;logo=opensourceinitiative&amp;logoColor=white" alt="MIT"></a>
  </p>
  <p>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/macOS-14%2B-555?style=flat&amp;logo=apple&amp;logoColor=white" alt="macOS 14+"></a>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/Windows-x64-0078D4?style=flat&amp;logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0id2hpdGUiIGQ9Ik0wIDBoMTF2MTFIMHptMTMgMGgxMXYxMUgxM3pNMCAxM2gxMXYxMUgwem0xMyAwaDExdjExSDEzeiIvPjwvc3ZnPg%3D%3D&amp;logoColor=white" alt="Windows x64"></a>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/Linux-x86__64-FCC624?style=flat&amp;logo=linux&amp;logoColor=white" alt="Linux x86_64"></a>
  </p>
</div>

![Kiri の録画ツールバーと銀髪の少女のイラストに重ねたリアルタイムの注釈](../assets/readme-preview.png)

## 機能

- ウィンドウや範囲を撮影し、文字、矢印、モザイクを追加。画像を最前面に固定して参照できます。保存後も拡大表示して編集できます。
- 上下にスクロールして、重複のない長いスクリーンショットを撮れます（macOS、Windows、Linux X11）。スクロール後に「注釈」で画像を編集し、「保存してコピー」を選びます。
- 内蔵のオフライン OCR で画像の文字を抽出し、テキスト履歴やスクリーンショットの文字検索（任意）、QR コードの読み取りに対応します。
- システム音声やマイクを含む MP4、または音声なしの GIF を録画できます。
- macOS と Windows では録画中にリアルタイムで注釈を付けられます。ひと筆描いてマウスのボタンを離すと、すぐに元のアプリを操作できます。画面上の注釈はワンクリックですべて消せます。
- 一つの動画のクリップを切り取り、並べ替えて新しい MP4 として書き出せます。
- ローカルデータの検索、タグ付け、お気に入り登録、書き出し。誤って削除したデータはゴミ箱から復元できます。
- 設定でキーを押してグローバルショートカットを登録・無効化・初期化できます。Windows では Print Screen（単独または組み合わせ）を直接登録できます。録画の操作キーは録画中のみ有効です（[Wayland はデスクトップ側で設定](../linux.md)）。
- 「設定 → 一般」でログイン時の起動を有効にできます。初期設定はオフで、ログイン時はライブラリを開かずにバックグラウンドで起動します。

現在のソースコードでは、画面表示が19言語に対応しています。設定で変更するまではシステムの言語に従います：English、简体中文、繁體中文、日本語、Deutsch、한국어、Français、Русский、Español、Português (Brasil)、Italiano、ไทย、Tiếng Việt、Bahasa Indonesia、Türkçe、Polski、Nederlands、Українська、العربية。

<p align="center">
  <img src="../assets/scroll-annotate.png" width="760" alt="スクロール撮影中のページと右側のプレビューにある「注釈」ボタン">
</p>

## はじめに

1. macOS では `⇧⌘A`、Windows / Linux X11 では `Shift+Ctrl+A` で撮影画面を開きます。
2. スクリーンショット、録画、OCR を選び、ウィンドウをクリックするか範囲をドラッグします。
3. `Enter` でスクリーンショットをコピーしてライブラリに保存します。保存せずにコピーするには `Shift+Enter`、キャンセルするには `Esc` を押します。

[インストールと使い方](../usage.ja.md) · [動画編集](../video-editing.ja.md) · [Linux](../linux.md) · [問題を報告](https://github.com/yuxino/kiri/issues)

## コントリビューション

PR や AI を活用した貢献を歓迎します。提出する変更を理解し、動作を確認してください。詳しくは[貢献ガイド](../../CONTRIBUTING.md)をご覧ください。

## 謝辞

コードの提供、不具合の報告、試用や共有をしてくださる皆さんに感謝します。

[Linux の初期対応](https://github.com/yuxino/kiri/pull/20)を提供した [@kerwin2046](https://github.com/kerwin2046)、[Windows の文字拡大時の撮影位置](https://github.com/yuxino/kiri/pull/61)を修正した [@LLLin000](https://github.com/LLLin000)、[ロシア語 UI 翻訳](https://github.com/yuxino/kiri/pull/204)を提供した [@AlexZander85](https://github.com/AlexZander85)、そして [Windows の Print Screen ショートカットの問題](https://github.com/yuxino/kiri/issues/209)を報告した [@tiger8888](https://github.com/tiger8888)、そして [管理者ウィンドウのショートカット](https://github.com/yuxino/kiri/issues/255)、[キー入力表示と GIF 画質](https://github.com/yuxino/kiri/issues/256)、[大きい画像のコピー](https://github.com/yuxino/kiri/issues/257) の問題を報告した [@SealinRepo](https://github.com/SealinRepo) に特に感謝します。

フィードバックや共有をしてくださった [V2EX](https://www.v2ex.com/)、[Appinn](https://www.appinn.com/)、[NodeLoc](https://www.nodeloc.com/) の皆さんにも感謝します。

[すべての貢献者](https://github.com/yuxino/kiri/graphs/contributors) · [貢献ガイド](../../CONTRIBUTING.md) · [プライバシー](../privacy/en.md) · [MIT](../../LICENSE) © 2026 yuxino
