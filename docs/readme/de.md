<div align="center">
  <a href="https://github.com/yuxino/Kiri/blob/9b835607422bc51b7743eb170ecc2e50330d34b0/docs/brand/product-icon.png"><img src="https://cdn.jsdelivr.net/gh/yuxino/Kiri@9b835607422bc51b7743eb170ecc2e50330d34b0/docs/brand/product-icon.png" width="96" alt="Kiri"></a>
  <h1>Kiri</h1>
  <p>Erstellen Sie Screenshots, erkennen Sie Text und zeichnen Sie Ihren Bildschirm lokal auf.</p>
  <p><a href="https://kiri.yuxino.cn/de/">Website</a> · <a href="https://github.com/yuxino/kiri/releases/latest"><strong>Aktuelle Version herunterladen</strong></a> · <a href="../usage.de.md">Anleitung</a></p>
  <p><a href="../../README.md">English</a> · <a href="zh-CN.md">简体中文</a> · <a href="zh-TW.md">繁體中文</a> · <a href="ja.md">日本語</a> · <strong>Deutsch</strong> · <a href="ko.md">한국어</a> · <a href="fr.md">Français</a> · <a href="ru.md">Русский</a> · <a href="ar.md">العربية</a></p>
  <p>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/github/v/release/yuxino/kiri?style=flat&amp;logo=github&amp;logoColor=white" alt="Release"></a>
    <a href="https://github.com/yuxino/kiri/releases"><img src="https://img.shields.io/github/downloads/yuxino/kiri/total?style=flat&amp;labelColor=6d4cb5&amp;color=9f7aea" alt="Downloads gesamt"></a>
    <a href="https://github.com/yuxino/kiri/actions/workflows/build.yml?query=branch%3Amain"><img src="https://img.shields.io/github/actions/workflow/status/yuxino/kiri/build.yml?style=flat&amp;logo=githubactions&amp;logoColor=white&amp;branch=main&amp;event=push&amp;label=CI" alt="CI"></a>
    <a href="../../LICENSE"><img src="https://img.shields.io/github/license/yuxino/kiri?style=flat&amp;logo=opensourceinitiative&amp;logoColor=white" alt="MIT"></a>
  </p>
  <p>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/macOS-14%2B-555?style=flat&amp;logo=apple&amp;logoColor=white" alt="macOS 14+"></a>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/Windows-x64-0078D4?style=flat&amp;logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0id2hpdGUiIGQ9Ik0wIDBoMTF2MTFIMHptMTMgMGgxMXYxMUgxM3pNMCAxM2gxMXYxMUgwem0xMyAwaDExdjExSDEzeiIvPjwvc3ZnPg%3D%3D&amp;logoColor=white" alt="Windows x64"></a>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/Linux-x86__64-FCC624?style=flat&amp;logo=linux&amp;logoColor=white" alt="Linux x86_64"></a>
  </p>
</div>

![Kiris Aufnahmeleiste und Live-Markierungen auf einer Illustration eines Mädchens mit silbernem Haar](../assets/readme-preview.png)

## Funktionen

- Fenster oder Bereiche aufnehmen, Text, Pfeile und Mosaik hinzufügen und Screenshots als schwebende Referenzen anheften. Nach dem Speichern vergrößern und weiterbearbeiten.
- Nach oben oder unten scrollen und einen langen Screenshot ohne doppelte Inhalte erstellen (macOS, Windows, Linux X11). Nach dem Scrollen mit **Markieren** das Bild bearbeiten und dann **Speichern und kopieren** wählen.
- Text mit integriertem Offline-OCR aus Bildern kopieren, den Textverlauf nutzen, optional Text in neuen Screenshots suchen und QR-Codes lesen.
- MP4 mit optionalem Systemton und Mikrofon aufnehmen oder als GIF ohne Ton speichern.
- Unter macOS und Windows während der Aufnahme live zeichnen. Nach einem Strich die Maustaste loslassen und direkt in der App weiterarbeiten. Alle Markierungen lassen sich mit einem Klick entfernen.
- Clips eines Videos kürzen und umordnen, dann eine neue MP4-Datei exportieren.
- Lokale Aufnahmen suchen, mit Tags versehen, favorisieren und exportieren; versehentlich Gelöschtes aus dem Papierkorb wiederherstellen.
- Globale Tastenkürzel direkt in den Einstellungen festlegen, deaktivieren oder zurücksetzen; unter Windows lässt sich Print Screen (allein oder mit Zusatztasten) direkt erfassen; Aufnahmesteuerungen gelten nur während einer Aufnahme ([Wayland nutzt Desktop-Einstellungen](../linux.md)).
- Unter Einstellungen → Allgemein lässt sich der Start bei der Anmeldung aktivieren. Er ist standardmäßig aus und startet Kiri im Hintergrund, ohne die Bibliothek zu öffnen.

Die Oberfläche im aktuellen Quellstand unterstützt 19 Sprachen und folgt der Systemsprache, bis Sie in den Einstellungen eine andere wählen: English, 简体中文, 繁體中文, 日本語, Deutsch, 한국어, Français, Русский, Español, Português (Brasil), Italiano, ไทย, Tiếng Việt, Bahasa Indonesia, Türkçe, Polski, Nederlands, Українська, العربية.

<p align="center">
  <img src="../assets/scroll-annotate.png" width="760" alt="Seite während der Scrollaufnahme mit der Schaltfläche „Markieren“ in der Vorschau rechts">
</p>

## Erste Schritte

1. Drücken Sie `⇧⌘A` auf macOS oder `Shift+Ctrl+A` auf Windows / Linux X11, um die Aufnahme zu öffnen.
2. Wählen Sie Screenshot, Aufnahme oder OCR, dann ein Fenster oder einen aufgezogenen Bereich.
3. Mit `Enter` wird der Screenshot kopiert und in der Bibliothek gespeichert. `Umschalt+Enter` kopiert ihn ohne Speichern. `Esc` bricht die Aufnahme ab.

[Installation und Hilfe](../usage.de.md) · [Videobearbeitung](../video-editing.de.md) · [Linux](../linux.md) · [Fehler melden](https://github.com/yuxino/kiri/issues)

## Mitwirken

PRs und KI-unterstützte Beiträge sind willkommen. Bitte verstehe und überprüfe deine Änderungen vor dem Einreichen; siehe den [Leitfaden für Beiträge](../../CONTRIBUTING.md).

## Danke

Vielen Dank an alle, die Code schreiben, Probleme melden, Kiri ausprobieren oder teilen.

Besonderer Dank gilt [@kerwin2046](https://github.com/kerwin2046) für die [erste Linux-Unterstützung](https://github.com/yuxino/kiri/pull/20), [@LLLin000](https://github.com/LLLin000) für die [Korrektur der Screenshot-Ausrichtung bei Windows-Textskalierung](https://github.com/yuxino/kiri/pull/61), [@AlexZander85](https://github.com/AlexZander85) für die [russische Übersetzung der Oberfläche](https://github.com/yuxino/kiri/pull/204) und [@tiger8888](https://github.com/tiger8888) für die Meldung des [Problems mit der PrintScreen-Taste unter Windows](https://github.com/yuxino/kiri/issues/209). Wir danken außerdem [@SealinRepo](https://github.com/SealinRepo) für die Meldung der [Probleme mit globalen Tastenkürzeln in Administratorfenstern](https://github.com/yuxino/kiri/issues/255), der [Tastenanzeige und GIF-Qualität](https://github.com/yuxino/kiri/issues/256) und des [Kopierens großer Bilder](https://github.com/yuxino/kiri/issues/257).

Danke auch an die Communitys von [V2EX](https://www.v2ex.com/), [Appinn](https://www.appinn.com/), [NodeLoc](https://www.nodeloc.com/) für Rückmeldungen und Weiterempfehlungen.

[Alle Mitwirkenden](https://github.com/yuxino/kiri/graphs/contributors) · [Mitwirken](../../CONTRIBUTING.md) · [Datenschutz](../privacy/en.md) · [MIT](../../LICENSE) © 2026 yuxino
