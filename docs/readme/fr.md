<div align="center">
  <a href="https://github.com/yuxino/Kiri/blob/9b835607422bc51b7743eb170ecc2e50330d34b0/docs/brand/product-icon.png"><img src="https://cdn.jsdelivr.net/gh/yuxino/Kiri@9b835607422bc51b7743eb170ecc2e50330d34b0/docs/brand/product-icon.png" width="96" alt="Kiri"></a>
  <h1>Kiri</h1>
  <p>Faites des captures d’écran, reconnaissez du texte et enregistrez votre écran en local.</p>
  <p><a href="https://kiri.yuxino.cn/fr/">Site web</a> · <a href="https://github.com/yuxino/kiri/releases/latest"><strong>Télécharger la dernière version</strong></a> · <a href="../usage.fr.md">Guide</a></p>
  <p><a href="../../README.md">English</a> · <a href="zh-CN.md">简体中文</a> · <a href="zh-TW.md">繁體中文</a> · <a href="ja.md">日本語</a> · <a href="de.md">Deutsch</a> · <a href="ko.md">한국어</a> · <strong>Français</strong> · <a href="ru.md">Русский</a> · <a href="ar.md">العربية</a></p>
  <p>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/github/v/release/yuxino/kiri?style=flat&amp;logo=github&amp;logoColor=white" alt="Release"></a>
    <a href="https://github.com/yuxino/kiri/releases"><img src="https://img.shields.io/github/downloads/yuxino/kiri/total?style=flat&amp;labelColor=6d4cb5&amp;color=9f7aea" alt="Téléchargements"></a>
    <a href="https://github.com/yuxino/kiri/actions/workflows/build.yml?query=branch%3Amain"><img src="https://img.shields.io/github/actions/workflow/status/yuxino/kiri/build.yml?style=flat&amp;logo=githubactions&amp;logoColor=white&amp;branch=main&amp;event=push&amp;label=CI" alt="CI"></a>
    <a href="../../LICENSE"><img src="https://img.shields.io/github/license/yuxino/kiri?style=flat&amp;logo=opensourceinitiative&amp;logoColor=white" alt="MIT"></a>
  </p>
  <p>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/macOS-14%2B-555?style=flat&amp;logo=apple&amp;logoColor=white" alt="macOS 14+"></a>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/Windows-x64-0078D4?style=flat&amp;logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0id2hpdGUiIGQ9Ik0wIDBoMTF2MTFIMHptMTMgMGgxMXYxMUgxM3pNMCAxM2gxMXYxMUgwem0xMyAwaDExdjExSDEzeiIvPjwvc3ZnPg%3D%3D&amp;logoColor=white" alt="Windows x64"></a>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/Linux-x86__64-FCC624?style=flat&amp;logo=linux&amp;logoColor=white" alt="Linux x86_64"></a>
  </p>
</div>

![Barre d’enregistrement de Kiri et annotations en direct sur une illustration de jeune fille aux cheveux argentés](../assets/readme-preview.png)

## Fonctions

- Capturez une fenêtre ou une zone, ajoutez du texte, des flèches ou une mosaïque, et épinglez les images comme références flottantes. Zoomez et poursuivez les retouches après l’enregistrement.
- Faites défiler la page dans les deux sens pour créer une longue capture sans doublons (macOS, Windows, Linux X11). Après le défilement, cliquez sur **Annoter** pour modifier l’image, puis sur **Enregistrer et copier**.
- Extrayez le texte avec l’OCR hors ligne intégré, conservez l’historique du texte, recherchez en option du texte dans les nouvelles captures et lisez les codes QR.
- Enregistrez un MP4 avec le son du système et le microphone en option, ou un GIF sans son.
- Sous macOS et Windows, annotez l’écran en direct pendant l’enregistrement. Dessinez un trait, puis relâchez le bouton de la souris pour revenir à votre application. Effacez toutes les annotations en un clic.
- Coupez et réorganisez les clips d’une même vidéo, puis exportez un nouveau MP4.
- Recherchez, étiquetez, ajoutez aux favoris et exportez vos captures locales ; récupérez les suppressions accidentelles dans la corbeille.
- Définissez, désactivez ou rétablissez les raccourcis globaux dans les réglages ; sous Windows, la touche Print Screen (seule ou combinée) peut être enregistrée directement ; les commandes d’enregistrement ne sont actives que pendant celui-ci ([Wayland utilise les réglages du bureau](../linux.md)).
- Activez le lancement à la connexion dans Réglages → Général si nécessaire. Désactivé par défaut, il démarre Kiri en arrière-plan sans ouvrir la bibliothèque.

Dans la version source, l’interface propose 19 langues et suit celle du système tant que vous n’en choisissez pas une dans les réglages : English, 简体中文, 繁體中文, 日本語, Deutsch, 한국어, Français, Русский, Español, Português (Brasil), Italiano, ไทย, Tiếng Việt, Bahasa Indonesia, Türkçe, Polski, Nederlands, Українська, العربية.

<p align="center">
  <img src="../assets/scroll-annotate.png" width="760" alt="Capture par défilement d’une page avec le bouton Annoter dans l’aperçu à droite">
</p>

## Premiers pas

1. Appuyez sur `⇧⌘A` sous macOS ou `Shift+Ctrl+A` sous Windows / Linux X11 pour ouvrir la capture.
2. Choisissez Capture d’écran, Enregistrer ou OCR, puis cliquez sur une fenêtre ou faites glisser une zone.
3. Appuyez sur `Entrée` pour copier la capture et l’enregistrer dans la bibliothèque, sur `Maj+Entrée` pour la copier sans l’enregistrer ou sur `Échap` pour annuler.

[Installation et aide](../usage.fr.md) · [Montage vidéo](../video-editing.fr.md) · [Linux](../linux.md) · [Signaler un problème](https://github.com/yuxino/kiri/issues)

## Contribuer

Les PR et les contributions assistées par IA sont les bienvenues. Veillez à comprendre et à vérifier les modifications que vous proposez ; consultez le [guide de contribution](../../CONTRIBUTING.md).

## Merci

Merci à toutes les personnes qui écrivent du code, signalent des problèmes, essaient Kiri ou le partagent.

Merci en particulier à [@kerwin2046](https://github.com/kerwin2046) pour la [prise en charge initiale de Linux](https://github.com/yuxino/kiri/pull/20), à [@LLLin000](https://github.com/LLLin000) pour la [correction de l’alignement des captures avec la mise à l’échelle du texte Windows](https://github.com/yuxino/kiri/pull/61), à [@AlexZander85](https://github.com/AlexZander85) pour la [traduction russe de l’interface](https://github.com/yuxino/kiri/pull/204), et à [@tiger8888](https://github.com/tiger8888) pour le signalement du [problème de raccourci Print Screen sous Windows](https://github.com/yuxino/kiri/issues/209). Merci également à [@SealinRepo](https://github.com/SealinRepo) pour le signalement des problèmes de [raccourcis globaux dans les fenêtres administrateur](https://github.com/yuxino/kiri/issues/255), d’[affichage des touches et de qualité GIF](https://github.com/yuxino/kiri/issues/256) et de [copie de grandes images](https://github.com/yuxino/kiri/issues/257).

Merci également aux communautés [V2EX](https://www.v2ex.com/), [Appinn](https://www.appinn.com/), [NodeLoc](https://www.nodeloc.com/) pour leurs retours et leurs partages.

[Tous les contributeurs](https://github.com/yuxino/kiri/graphs/contributors) · [Contribuer](../../CONTRIBUTING.md) · [Confidentialité](../privacy/en.md) · [MIT](../../LICENSE) © 2026 yuxino
