<div align="center">
  <a href="https://github.com/yuxino/Kiri/blob/9b835607422bc51b7743eb170ecc2e50330d34b0/docs/brand/product-icon.png"><img src="https://cdn.jsdelivr.net/gh/yuxino/Kiri@9b835607422bc51b7743eb170ecc2e50330d34b0/docs/brand/product-icon.png" width="96" alt="Kiri"></a>
  <h1>Kiri</h1>
  <p>截圖、文字辨識與螢幕錄影，素材儲存在本機。</p>
  <p><a href="https://kiri.yuxino.cn/zh-tw/">官網</a> · <a href="https://github.com/yuxino/kiri/releases/latest"><strong>下載最新版本</strong></a> · <a href="../usage.zh-TW.md">使用指南</a></p>
  <p><a href="../../README.md">English</a> · <a href="zh-CN.md">简体中文</a> · <strong>繁體中文</strong> · <a href="ja.md">日本語</a> · <a href="de.md">Deutsch</a> · <a href="ko.md">한국어</a> · <a href="fr.md">Français</a> · <a href="ru.md">Русский</a> · <a href="ar.md">العربية</a></p>
  <p>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/github/v/release/yuxino/kiri?style=flat&amp;logo=github&amp;logoColor=white" alt="Release"></a>
    <a href="https://github.com/yuxino/kiri/releases"><img src="https://img.shields.io/github/downloads/yuxino/kiri/total?style=flat&amp;labelColor=6d4cb5&amp;color=9f7aea" alt="總下載量"></a>
    <a href="https://github.com/yuxino/kiri/actions/workflows/build.yml?query=branch%3Amain"><img src="https://img.shields.io/github/actions/workflow/status/yuxino/kiri/build.yml?style=flat&amp;logo=githubactions&amp;logoColor=white&amp;branch=main&amp;event=push&amp;label=CI" alt="CI"></a>
    <a href="../../LICENSE"><img src="https://img.shields.io/github/license/yuxino/kiri?style=flat&amp;logo=opensourceinitiative&amp;logoColor=white" alt="MIT"></a>
  </p>
  <p>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/macOS-14%2B-555?style=flat&amp;logo=apple&amp;logoColor=white" alt="macOS 14+"></a>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/Windows-x64-0078D4?style=flat&amp;logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0id2hpdGUiIGQ9Ik0wIDBoMTF2MTFIMHptMTMgMGgxMXYxMUgxM3pNMCAxM2gxMXYxMUgwem0xMyAwaDExdjExSDEzeiIvPjwvc3ZnPg%3D%3D&amp;logoColor=white" alt="Windows x64"></a>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/Linux-x86__64-FCC624?style=flat&amp;logo=linux&amp;logoColor=white" alt="Linux x86_64"></a>
  </p>
</div>

![Kiri 錄影工具列與銀髮少女插畫上的即時標註](../assets/readme-preview.png)

## 功能

- 擷取視窗或區域，加入文字、箭頭與馬賽克，也能將截圖置頂作為參考。儲存後可放大檢視並繼續編輯。
- 上下捲動拼成長截圖，捲回已擷取的區域也不會重複拼接（macOS、Windows、Linux X11）。捲動後按「標註」編輯長圖，再按「儲存並複製」。
- 使用內建離線 OCR 擷取圖片中的文字，支援文字歷史、可選截圖文字搜尋與辨識 QR Code。
- 錄製 MP4，可選系統音訊與麥克風；也能儲存為無聲 GIF。
- 在 macOS 和 Windows 上，可邊錄影邊標註。畫完一筆，放開滑鼠即可繼續操作原本的應用程式，也能一鍵清除所有標註。
- 裁切、重新排列同一部影片的片段，再匯出新的 MP4。
- 搜尋、加標籤、加入收藏與匯出本機素材，誤刪可從垃圾桶還原。
- 在設定中直接錄入、停用或還原全域快捷鍵，Windows 上 Print Screen（單獨或組合）可直接錄入；錄影控制按鍵僅在錄影時生效（[Wayland 由桌面管理](../linux.md)）。
- 可在「設定 → 一般」手動開啟登入時啟動，預設關閉；登入後在背景執行，不開啟素材庫。

目前原始碼中的介面支援 19 種語言，預設跟隨系統，也可在設定中切換：English、简体中文、繁體中文、日本語、Deutsch、한국어、Français、Русский、Español、Português (Brasil)、Italiano、ไทย、Tiếng Việt、Bahasa Indonesia、Türkçe、Polski、Nederlands、Українська、العربية。

<p align="center">
  <img src="../assets/scroll-annotate.png" width="760" alt="捲動截圖中的頁面與右側預覽列裡的「標註」按鈕">
</p>

## 開始使用

1. 按 `⇧⌘A`（macOS）或 `Shift+Ctrl+A`（Windows / Linux X11）開啟擷取面板。
2. 選擇截圖、錄影或 OCR，點選視窗或拖曳選取區域。
3. 按 `Enter` 複製截圖並存入素材庫。若只想貼到對話中，按 `Shift+Enter` 即可複製而不儲存。按 `Esc` 取消。

[安裝與使用說明](../usage.zh-TW.md) · [影片剪輯](../video-editing.zh-TW.md) · [Linux](../linux.md) · [回報問題](https://github.com/yuxino/kiri/issues)

## 參與貢獻

歡迎提交 PR，也歡迎使用 AI 輔助貢獻。請理解並驗證提交的改動，詳見[貢獻指南](../../CONTRIBUTING.md)。

## 感謝

感謝每一位寫程式、回報問題、試用與分享的朋友。

特別感謝 [@kerwin2046](https://github.com/kerwin2046) 提供 [Linux 初始支援](https://github.com/yuxino/kiri/pull/20)、[@LLLin000](https://github.com/LLLin000) 修復 [Windows 文字縮放下的截圖對齊](https://github.com/yuxino/kiri/pull/61)，[@AlexZander85](https://github.com/AlexZander85) 提供 [俄語介面翻譯](https://github.com/yuxino/kiri/pull/204)，以及 [@tiger8888](https://github.com/tiger8888) 回報 [Windows Print Screen 快捷鍵問題](https://github.com/yuxino/kiri/issues/209)；還有 [@SealinRepo](https://github.com/SealinRepo) 回報 [管理員視窗下的全域快捷鍵](https://github.com/yuxino/kiri/issues/255)、[按鍵顯示與 GIF 畫質](https://github.com/yuxino/kiri/issues/256) 和 [大尺寸圖片複製](https://github.com/yuxino/kiri/issues/257) 問題。

也感謝 [V2EX](https://www.v2ex.com/)、[Appinn](https://www.appinn.com/)、[NodeLoc](https://www.nodeloc.com/) 社群朋友的回饋與分享。

[所有貢獻者](https://github.com/yuxino/kiri/graphs/contributors) · [貢獻指南](../../CONTRIBUTING.md) · [隱私政策](../privacy/en.md) · [MIT](../../LICENSE) © 2026 yuxino
