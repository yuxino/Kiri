<div align="center">
  <a href="https://github.com/yuxino/Kiri/blob/9b835607422bc51b7743eb170ecc2e50330d34b0/docs/brand/product-icon.png"><img src="https://cdn.jsdelivr.net/gh/yuxino/Kiri@9b835607422bc51b7743eb170ecc2e50330d34b0/docs/brand/product-icon.png" width="96" alt="Kiri"></a>
  <h1>Kiri</h1>
  <p>컴퓨터에서 스크린샷을 찍고 문자를 인식하고 화면을 녹화할 수 있습니다.</p>
  <p><a href="https://kiri.yuxino.cn/ko/">공식 웹사이트</a> · <a href="https://github.com/yuxino/kiri/releases/latest"><strong>최신 버전 다운로드</strong></a> · <a href="../usage.ko.md">사용 안내</a></p>
  <p><a href="../../README.md">English</a> · <a href="zh-CN.md">简体中文</a> · <a href="zh-TW.md">繁體中文</a> · <a href="ja.md">日本語</a> · <a href="de.md">Deutsch</a> · <strong>한국어</strong> · <a href="fr.md">Français</a> · <a href="ru.md">Русский</a> · <a href="ar.md">العربية</a></p>
  <p>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/github/v/release/yuxino/kiri?style=flat&amp;logo=github&amp;logoColor=white" alt="Release"></a>
    <a href="https://github.com/yuxino/kiri/releases"><img src="https://img.shields.io/github/downloads/yuxino/kiri/total?style=flat&amp;labelColor=6d4cb5&amp;color=9f7aea" alt="총 다운로드"></a>
    <a href="https://github.com/yuxino/kiri/actions/workflows/build.yml?query=branch%3Amain"><img src="https://img.shields.io/github/actions/workflow/status/yuxino/kiri/build.yml?style=flat&amp;logo=githubactions&amp;logoColor=white&amp;branch=main&amp;event=push&amp;label=CI" alt="CI"></a>
    <a href="../../LICENSE"><img src="https://img.shields.io/github/license/yuxino/kiri?style=flat&amp;logo=opensourceinitiative&amp;logoColor=white" alt="MIT"></a>
  </p>
  <p>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/macOS-14%2B-555?style=flat&amp;logo=apple&amp;logoColor=white" alt="macOS 14+"></a>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/Windows-x64-0078D4?style=flat&amp;logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0id2hpdGUiIGQ9Ik0wIDBoMTF2MTFIMHptMTMgMGgxMXYxMUgxM3pNMCAxM2gxMXYxMUgwem0xMyAwaDExdjExSDEzeiIvPjwvc3ZnPg%3D%3D&amp;logoColor=white" alt="Windows x64"></a>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/Linux-x86__64-FCC624?style=flat&amp;logo=linux&amp;logoColor=white" alt="Linux x86_64"></a>
  </p>
</div>

![Kiri 녹화 도구 모음과 은발 소녀 일러스트 위에 실시간으로 그린 주석](../assets/readme-preview.png)

## 기능

- 창이나 영역을 캡처하고 텍스트, 화살표, 모자이크를 추가합니다. 스크린샷을 떠 있는 참고 이미지로 고정할 수 있습니다. 저장 후에도 확대하여 확인하고 계속 편집할 수 있습니다.
- 위아래로 스크롤해 중복 없이 긴 스크린샷을 만듭니다(macOS, Windows, Linux X11). 스크롤을 마치면 ‘주석’을 눌러 이미지를 편집한 뒤 ‘저장 및 복사’를 누릅니다.
- 내장 오프라인 OCR로 이미지 속 문자를 추출하고, 글자 기록과 선택적 새 스크린샷 문자 검색, QR 코드 인식을 지원합니다.
- 시스템 소리와 마이크를 선택하여 MP4로 녹화하거나 소리 없는 GIF로 저장합니다.
- macOS와 Windows에서는 녹화 중에 실시간으로 주석을 달 수 있습니다. 한 획을 그리고 마우스 버튼을 놓으면 바로 원래 앱을 조작할 수 있습니다. 화면의 주석은 클릭 한 번으로 모두 지울 수 있습니다.
- 한 동영상의 클립을 자르고 순서를 바꾼 뒤 새 MP4로 내보냅니다.
- 로컬 자료를 검색하고 태그와 즐겨찾기를 지정하거나 내보냅니다. 잘못 삭제한 자료는 휴지통에서 복원할 수 있습니다.
- 설정에서 키를 눌러 전역 단축키를 지정하거나 해제하고 기본값으로 복원합니다. Windows에서는 Print Screen(단독 또는 조합)을 바로 등록할 수 있습니다. 녹화 제어 키는 녹화 중에만 작동합니다([Wayland는 데스크톱에서 설정](../linux.md)).
- 설정 → 일반에서 로그인 시 시작을 직접 켤 수 있습니다. 기본값은 꺼짐이며, 로그인할 때 라이브러리를 열지 않고 백그라운드에서 시작합니다.

현재 소스 버전의 인터페이스는 19개 언어를 지원하며, 설정에서 직접 선택하기 전까지 시스템 언어를 따릅니다: English, 简体中文, 繁體中文, 日本語, Deutsch, 한국어, Français, Русский, Español, Português (Brasil), Italiano, ไทย, Tiếng Việt, Bahasa Indonesia, Türkçe, Polski, Nederlands, Українська, العربية.

<p align="center">
  <img src="../assets/scroll-annotate.png" width="760" alt="스크롤 캡처 중인 페이지와 오른쪽 미리보기의 ‘주석’ 버튼">
</p>

## 시작하기

1. macOS에서 `⇧⌘A`, Windows / Linux X11에서 `Shift+Ctrl+A`를 눌러 캡처 화면을 엽니다.
2. 스크린샷, 녹화 또는 OCR을 선택한 뒤 창을 클릭하거나 영역을 드래그합니다.
3. `Enter`를 누르면 스크린샷이 복사되고 라이브러리에 저장됩니다. 저장하지 않고 복사만 하려면 `Shift+Enter`를, 취소하려면 `Esc`를 누르세요.

[설치 및 사용 안내](../usage.ko.md) · [동영상 편집](../video-editing.ko.md) · [Linux](../linux.md) · [문제 신고](https://github.com/yuxino/kiri/issues)

## 기여하기

PR과 AI 도구를 활용한 기여를 환영합니다. 제출하는 변경 사항을 이해하고 검증해 주세요. 자세한 내용은 [기여 안내](../../CONTRIBUTING.md)를 참고하세요.

## 감사합니다

코드를 작성하고, 문제를 신고하고, Kiri를 사용하거나 공유해 주신 모든 분께 감사합니다.

[초기 Linux 지원](https://github.com/yuxino/kiri/pull/20)을 제공한 [@kerwin2046](https://github.com/kerwin2046), [Windows 텍스트 배율에 따른 캡처 정렬](https://github.com/yuxino/kiri/pull/61)을 수정한 [@LLLin000](https://github.com/LLLin000), [러시아어 UI 번역](https://github.com/yuxino/kiri/pull/204)을 제공한 [@AlexZander85](https://github.com/AlexZander85), 그리고 [Windows Print Screen 단축키 문제](https://github.com/yuxino/kiri/issues/209)를 신고한 [@tiger8888](https://github.com/tiger8888)께  그리고 [관리자 창의 전역 단축키](https://github.com/yuxino/kiri/issues/255), [키 입력 표시와 GIF 품질](https://github.com/yuxino/kiri/issues/256), [큰 이미지 복사](https://github.com/yuxino/kiri/issues/257) 문제를 신고한 [@SealinRepo](https://github.com/SealinRepo)께도 특별히 감사드립니다.

의견을 주고 공유해 주신 [V2EX](https://www.v2ex.com/) · [Appinn](https://www.appinn.com/) · [NodeLoc](https://www.nodeloc.com/) 커뮤니티 여러분께도 감사합니다.

[모든 기여자](https://github.com/yuxino/kiri/graphs/contributors) · [기여 안내](../../CONTRIBUTING.md) · [개인정보 처리방침](../privacy/en.md) · [MIT](../../LICENSE) © 2026 yuxino
