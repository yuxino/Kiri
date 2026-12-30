<div align="center">
  <a href="https://github.com/yuxino/Kiri/blob/9b835607422bc51b7743eb170ecc2e50330d34b0/docs/brand/product-icon.png"><img src="https://cdn.jsdelivr.net/gh/yuxino/Kiri@9b835607422bc51b7743eb170ecc2e50330d34b0/docs/brand/product-icon.png" width="96" alt="Kiri"></a>
  <h1>Kiri</h1>
  <p>Take screenshots, recognize text and record your screen locally.</p>
  <p><a href="https://kiri.yuxino.cn">Website</a> · <a href="https://github.com/yuxino/kiri/releases/latest"><strong>Download the latest release</strong></a> · <a href="docs/usage.md">User guide</a></p>
  <p><strong>English</strong> · <a href="docs/readme/zh-CN.md">简体中文</a> · <a href="docs/readme/zh-TW.md">繁體中文</a> · <a href="docs/readme/ja.md">日本語</a> · <a href="docs/readme/de.md">Deutsch</a> · <a href="docs/readme/ko.md">한국어</a> · <a href="docs/readme/fr.md">Français</a> · <a href="docs/readme/ru.md">Русский</a> · <a href="docs/readme/ar.md">العربية</a></p>
  <p>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/github/v/release/yuxino/kiri?style=flat&amp;logo=github&amp;logoColor=white" alt="Release"></a>
    <a href="https://github.com/yuxino/kiri/releases"><img src="https://img.shields.io/github/downloads/yuxino/kiri/total?style=flat&amp;labelColor=6d4cb5&amp;color=9f7aea" alt="Downloads"></a>
    <a href="https://github.com/yuxino/kiri/actions/workflows/build.yml?query=branch%3Amain"><img src="https://img.shields.io/github/actions/workflow/status/yuxino/kiri/build.yml?style=flat&amp;logo=githubactions&amp;logoColor=white&amp;branch=main&amp;event=push&amp;label=CI" alt="CI"></a>
    <a href="LICENSE"><img src="https://img.shields.io/github/license/yuxino/kiri?style=flat&amp;logo=opensourceinitiative&amp;logoColor=white" alt="MIT"></a>
  </p>
  <p>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/macOS-14%2B-555?style=flat&amp;logo=apple&amp;logoColor=white" alt="macOS 14+"></a>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/Windows-x64-0078D4?style=flat&amp;logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0id2hpdGUiIGQ9Ik0wIDBoMTF2MTFIMHptMTMgMGgxMXYxMUgxM3pNMCAxM2gxMXYxMUgwem0xMyAwaDExdjExSDEzeiIvPjwvc3ZnPg%3D%3D&amp;logoColor=white" alt="Windows x64"></a>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/Linux-x86__64-FCC624?style=flat&amp;logo=linux&amp;logoColor=white" alt="Linux x86_64"></a>
  </p>
</div>

![Kiri’s recording toolbar and live annotations over an illustration of a silver-haired girl](docs/assets/readme-preview.png)

<a name="功能"></a>

## Features

- Capture a window or region, add text, arrows or mosaic, and pin screenshots as floating references. Zoom and continue editing after saving.
- Scroll up or down to capture a long screenshot without duplicating content (macOS, Windows, Linux X11). When you finish scrolling, choose **Annotate** to edit the image, then **Save and Copy**.
- Extract text with built-in offline OCR, keep Text History, optionally search text in new screenshots, and read QR codes.
- Record MP4 with optional system audio and microphone, or save a silent GIF.
- Annotate live while recording on macOS and Windows. Draw a single stroke and release the mouse to keep using your app. Clear all marks in one click.
- Trim and reorder clips from one video, then export a new MP4.
- Search, tag, favorite and export local captures, with Trash for accidental deletions.
- Set, disable or restore global shortcuts directly in Settings; on Windows, Print Screen (alone or with modifiers) can be recorded directly; recording controls are active only while recording ([Wayland uses desktop settings](docs/linux.md)).
- Enable Start at login in Settings → General when needed. It is off by default and starts Kiri in the background without opening the library.

In the current source, the interface supports 19 languages, following your system until you choose one in Settings: English, 简体中文, 繁體中文, 日本語, Deutsch, 한국어, Français, Русский, Español, Português (Brasil), Italiano, ไทย, Tiếng Việt, Bahasa Indonesia, Türkçe, Polski, Nederlands, Українська, العربية.

<p align="center">
  <img src="docs/assets/scroll-annotate.png" width="760" alt="A page in scrolling capture mode with the Annotate button in the preview on the right">
</p>

<a name="开始使用"></a>

## Get started

1. Press `⇧⌘A` on macOS or `Shift+Ctrl+A` on Windows / Linux X11 to open capture.
2. Choose Screenshot, Record, or OCR, then select a window or drag a region.
3. Press `Enter` to copy the screenshot and save it to your library. For a quick paste, use `Shift+Enter` to copy without saving. Press `Esc` to cancel.

[Setup and help](docs/usage.md) · [Video editing](docs/video-editing.md) · [Linux](docs/linux.md) · [Report an issue](https://github.com/yuxino/kiri/issues)

<a name="参与贡献"></a>

## Contributing

PRs and AI-assisted contributions are welcome. Please understand and verify the changes you submit; see the [contributing guide](CONTRIBUTING.md).

<a name="感谢"></a>

## Thanks

Thank you to everyone who writes code, reports issues, tries Kiri, or shares it.

Special thanks to [@kerwin2046](https://github.com/kerwin2046) for [initial Linux support](https://github.com/yuxino/kiri/pull/20), [@LLLin000](https://github.com/LLLin000) for [Windows text-scaling capture alignment](https://github.com/yuxino/kiri/pull/61), [@AlexZander85](https://github.com/AlexZander85) for [Russian UI translation](https://github.com/yuxino/kiri/pull/204), and [@tiger8888](https://github.com/tiger8888) for reporting the [Windows Print Screen shortcut issue](https://github.com/yuxino/kiri/issues/209), and [@SealinRepo](https://github.com/SealinRepo) for reporting the [administrator-window shortcut](https://github.com/yuxino/kiri/issues/255), [keystroke display and GIF quality](https://github.com/yuxino/kiri/issues/256) and [large-image copy](https://github.com/yuxino/kiri/issues/257) issues.

Thanks also to the [V2EX](https://www.v2ex.com/), [Appinn](https://www.appinn.com/), [NodeLoc](https://www.nodeloc.com/) communities for their feedback and sharing.

[All contributors](https://github.com/yuxino/kiri/graphs/contributors) · [Contributing](CONTRIBUTING.md) · [Privacy](docs/privacy/en.md) · [MIT](LICENSE) © 2026 yuxino
