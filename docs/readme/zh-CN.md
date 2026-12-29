<div align="center">
  <a href="https://github.com/yuxino/Kiri/blob/9b835607422bc51b7743eb170ecc2e50330d34b0/docs/brand/product-icon.png"><img src="https://cdn.jsdelivr.net/gh/yuxino/Kiri@9b835607422bc51b7743eb170ecc2e50330d34b0/docs/brand/product-icon.png" width="96" alt="Kiri"></a>
  <h1>Kiri</h1>
  <p>截图、文字识别和录屏，素材保存在本机。</p>
  <p><a href="https://kiri.yuxino.cn/zh/">官网</a> · <a href="https://github.com/yuxino/kiri/releases/latest"><strong>下载最新版本</strong></a> · <a href="../usage.zh-CN.md">使用指南</a></p>
  <p><a href="../../README.md">English</a> · <strong>简体中文</strong> · <a href="zh-TW.md">繁體中文</a> · <a href="ja.md">日本語</a> · <a href="de.md">Deutsch</a> · <a href="ko.md">한국어</a> · <a href="fr.md">Français</a> · <a href="ru.md">Русский</a> · <a href="ar.md">العربية</a></p>
  <p>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/github/v/release/yuxino/kiri?style=flat&amp;logo=github&amp;logoColor=white" alt="Release"></a>
    <a href="https://github.com/yuxino/kiri/releases"><img src="https://img.shields.io/github/downloads/yuxino/kiri/total?style=flat&amp;labelColor=6d4cb5&amp;color=9f7aea" alt="总下载量"></a>
    <a href="https://github.com/yuxino/kiri/actions/workflows/build.yml?query=branch%3Amain"><img src="https://img.shields.io/github/actions/workflow/status/yuxino/kiri/build.yml?style=flat&amp;logo=githubactions&amp;logoColor=white&amp;branch=main&amp;event=push&amp;label=CI" alt="CI"></a>
    <a href="../../LICENSE"><img src="https://img.shields.io/github/license/yuxino/kiri?style=flat&amp;logo=opensourceinitiative&amp;logoColor=white" alt="MIT"></a>
  </p>
  <p>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/macOS-14%2B-555?style=flat&amp;logo=apple&amp;logoColor=white" alt="macOS 14+"></a>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/Windows-x64-0078D4?style=flat&amp;logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0id2hpdGUiIGQ9Ik0wIDBoMTF2MTFIMHptMTMgMGgxMXYxMUgxM3pNMCAxM2gxMXYxMUgwem0xMyAwaDExdjExSDEzeiIvPjwvc3ZnPg%3D%3D&amp;logoColor=white" alt="Windows x64"></a>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/Linux-x86__64-FCC624?style=flat&amp;logo=linux&amp;logoColor=white" alt="Linux x86_64"></a>
  </p>
</div>

![Kiri 录屏工具栏和银发少女插画上的实时标注](../assets/readme-preview.png)

## 功能

- 截取窗口或区域，添加文字、箭头和马赛克，也能把截图置顶作参考。保存后可放大查看并继续编辑。
- 上下滚动拼成长截图，滚回已截区域不会重复拼接（macOS、Windows、Linux X11）。滚动后点「标注」编辑长图，再点「保存并复制」。
- 用内置离线 OCR 提取图片里的文字，支持文字历史、可选截图文字搜索和二维码识别。
- 录制 MP4，可选系统声音和麦克风；也可保存为无声 GIF。
- 在 macOS 和 Windows 上，可边录屏边标注。画完一笔，松手即可继续操作原应用，也能一键清空所有标注。
- 裁切、重排同一视频的片段，导出新的 MP4。
- 搜索、打标签、收藏和导出本地素材，误删可从回收站恢复。
- 在设置中直接录入、停用或恢复全局快捷键，Windows 上 Print Screen（单独或组合）可直接录入；录屏控制按键仅在录制时生效（[Wayland 由桌面管理](../linux.md)）。
- 可在「设置 → 通用」手动开启登录时启动，默认关闭；登录后在后台运行，不弹出素材库。

当前源码中的界面支持 19 种语言，默认跟随系统，也可在设置中切换：English、简体中文、繁體中文、日本語、Deutsch、한국어、Français、Русский、Español、Português (Brasil)、Italiano、ไทย、Tiếng Việt、Bahasa Indonesia、Türkçe、Polski、Nederlands、Українська、العربية。

<p align="center">
  <img src="../assets/scroll-annotate.png" width="760" alt="滚动截图中的页面和右侧预览栏里的「标注」按钮">
</p>

## 开始使用

1. 按 `⇧⌘A`（macOS）或 `Shift+Ctrl+A`（Windows / Linux X11）打开捕获面板。
2. 选择截图、录屏或 OCR，点击窗口或拖出一个区域。
3. 按 `Enter` 复制截图并存入素材库。只想粘贴到聊天里时，按 `Shift+Enter` 复制这张图，不保存。按 `Esc` 取消。

[使用与常见问题](../usage.zh-CN.md) · [视频剪辑](../video-editing.zh-CN.md) · [Linux](../linux.md) · [反馈问题](https://github.com/yuxino/kiri/issues)

## 参与贡献

欢迎提交 PR，也欢迎使用 AI 辅助贡献。请理解并验证提交的改动，详见[贡献指南](../../CONTRIBUTING.md)。

## 感谢

感谢每一位写代码、提问题、试用和分享的朋友 (๑•̀ㅂ•́)و✧

特别感谢 [@kerwin2046](https://github.com/kerwin2046) 提供 [Linux 初始支持](https://github.com/yuxino/kiri/pull/20)，[@LLLin000](https://github.com/LLLin000) 修复 [Windows 文字缩放下的截图对齐](https://github.com/yuxino/kiri/pull/61)，[@AlexZander85](https://github.com/AlexZander85) 提供 [俄语界面支持](https://github.com/yuxino/kiri/pull/204)，以及 [@tiger8888](https://github.com/tiger8888) 反馈 [Windows Print Screen 快捷键问题](https://github.com/yuxino/kiri/issues/209)；还有 [@SealinRepo](https://github.com/SealinRepo) 反馈 [管理员窗口下的全局快捷键](https://github.com/yuxino/kiri/issues/255)、[按键显示与 GIF 画质](https://github.com/yuxino/kiri/issues/256) 和 [大尺寸图片复制](https://github.com/yuxino/kiri/issues/257) 问题。

也感谢 [V2EX](https://www.v2ex.com/)、[Appinn](https://www.appinn.com/)、[NodeLoc](https://www.nodeloc.com/) 社区朋友的反馈与分享。

[所有贡献者](https://github.com/yuxino/kiri/graphs/contributors) · [贡献指南](../../CONTRIBUTING.md) · [隐私说明](../privacy/zh-CN.md) · [MIT](../../LICENSE) © 2026 yuxino
