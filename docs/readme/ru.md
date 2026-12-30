<div align="center">
  <a href="https://github.com/yuxino/Kiri/blob/9b835607422bc51b7743eb170ecc2e50330d34b0/docs/brand/product-icon.png"><img src="https://cdn.jsdelivr.net/gh/yuxino/Kiri@9b835607422bc51b7743eb170ecc2e50330d34b0/docs/brand/product-icon.png" width="96" alt="Kiri"></a>
  <h1>Kiri</h1>
  <p>Делайте снимки экрана, распознавайте текст и записывайте видео с экрана на своём компьютере.</p>
  <p><a href="https://kiri.yuxino.cn/ru/">Сайт</a> · <a href="https://github.com/yuxino/kiri/releases/latest"><strong>Скачать последнюю версию</strong></a> · <a href="../usage.ru.md">Руководство</a></p>
  <p><a href="../../README.md">English</a> · <a href="zh-CN.md">简体中文</a> · <a href="zh-TW.md">繁體中文</a> · <a href="ja.md">日本語</a> · <a href="de.md">Deutsch</a> · <a href="ko.md">한국어</a> · <a href="fr.md">Français</a> · <strong>Русский</strong> · <a href="ar.md">العربية</a></p>
  <p>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/github/v/release/yuxino/kiri?style=flat&amp;logo=github&amp;logoColor=white" alt="Release"></a>
    <a href="https://github.com/yuxino/kiri/releases"><img src="https://img.shields.io/github/downloads/yuxino/kiri/total?style=flat&amp;labelColor=6d4cb5&amp;color=9f7aea" alt="Загрузки"></a>
    <a href="https://github.com/yuxino/kiri/actions/workflows/build.yml?query=branch%3Amain"><img src="https://img.shields.io/github/actions/workflow/status/yuxino/kiri/build.yml?style=flat&amp;logo=githubactions&amp;logoColor=white&amp;branch=main&amp;event=push&amp;label=CI" alt="CI"></a>
    <a href="../../LICENSE"><img src="https://img.shields.io/github/license/yuxino/kiri?style=flat&amp;logo=opensourceinitiative&amp;logoColor=white" alt="MIT"></a>
  </p>
  <p>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/macOS-14%2B-555?style=flat&amp;logo=apple&amp;logoColor=white" alt="macOS 14+"></a>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/Windows-x64-0078D4?style=flat&amp;logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0id2hpdGUiIGQ9Ik0wIDBoMTF2MTFIMHptMTMgMGgxMXYxMUgxM3pNMCAxM2gxMXYxMUgwem0xMyAwaDExdjExSDEzeiIvPjwvc3ZnPg%3D%3D&amp;logoColor=white" alt="Windows x64"></a>
    <a href="https://github.com/yuxino/kiri/releases/latest"><img src="https://img.shields.io/badge/Linux-x86__64-FCC624?style=flat&amp;logo=linux&amp;logoColor=white" alt="Linux x86_64"></a>
  </p>
</div>

![Панель записи Kiri и пометки, сделанные во время записи на иллюстрации с сереброволосой девушкой](../assets/readme-preview.png)

## Возможности

- Захватывайте окно или область, добавляйте текст, стрелки или мозаику и закрепляйте снимки как плавающие образцы. После сохранения можно увеличить и продолжить редактирование.
- Прокручивайте страницу вверх или вниз, чтобы получить длинный снимок без повторов (macOS, Windows, Linux X11). Закончив прокрутку, выберите «Разметка», отредактируйте снимок и нажмите «Сохранить и скопировать».
- Извлекайте текст встроенным офлайн-OCR, сохраняйте историю текста, при желании ищите текст на новых снимках и распознавайте QR-коды.
- Записывайте MP4 с системным звуком и микрофоном или сохраняйте GIF без звука.
- В macOS и Windows делайте пометки прямо во время записи экрана. Нарисуйте один штрих и отпустите кнопку мыши, чтобы сразу вернуться к работе в приложении. Все пометки с экрана можно убрать одним щелчком.
- Обрезайте и меняйте порядок клипов одного видео, затем экспортируйте новый MP4.
- Ищите, помечайте, добавляйте в избранное и экспортируйте локальные снимки; корзина хранит случайные удаления.
- Задавайте, отключайте и восстанавливайте глобальные сочетания клавиш в настройках; в Windows клавишу Print Screen (отдельно или в сочетании) можно назначить напрямую; элементы управления записью активны только во время записи ([Wayland использует настройки рабочего стола](../linux.md)).
- Включайте запуск при входе в «Настройки → Общие» при необходимости. По умолчанию выключено и запускает Kiri в фоне, не открывая библиотеку.

В текущей версии исходного кода интерфейс поддерживает 19 языков. По умолчанию используется язык системы, пока вы не выберете другой в настройках: English, 简体中文, 繁體中文, 日本語, Deutsch, 한국어, Français, Русский, Español, Português (Brasil), Italiano, ไทย, Tiếng Việt, Bahasa Indonesia, Türkçe, Polski, Nederlands, Українська, العربية.

<p align="center">
  <img src="../assets/scroll-annotate.png" width="760" alt="Страница во время захвата с прокруткой и кнопка «Разметка» в панели предпросмотра справа">
</p>

## Начало работы

1. Нажмите `⇧⌘A` в macOS или `Shift+Ctrl+A` в Windows / Linux X11, чтобы открыть захват.
2. Выберите «Снимок», «Запись» или «OCR», затем нажмите на окно или выделите область.
3. Нажмите `Enter`, чтобы скопировать снимок и сохранить его в библиотеке, или `Shift+Enter`, чтобы только скопировать. Для отмены нажмите `Esc`.

[Установка и справка](../usage.ru.md) · [Редактирование видео](../video-editing.ru.md) · [Linux](../linux.md) · [Сообщить о проблеме](https://github.com/yuxino/kiri/issues)

## Участие в разработке

PR и изменения, подготовленные с помощью ИИ, приветствуются. Перед отправкой убедитесь, что вы понимаете изменения и проверили их; подробнее в [руководстве для участников](../../CONTRIBUTING.md).

## Благодарности

Спасибо всем, кто пишет код, сообщает о проблемах, пробует Kiri или делится им.

Особая благодарность [@kerwin2046](https://github.com/kerwin2046) за [начальную поддержку Linux](https://github.com/yuxino/kiri/pull/20), [@LLLin000](https://github.com/LLLin000) за [исправление выравнивания захвата при масштабировании текста в Windows](https://github.com/yuxino/kiri/pull/61), [@AlexZander85](https://github.com/AlexZander85) за [перевод интерфейса на русский язык](https://github.com/yuxino/kiri/pull/204) и [@tiger8888](https://github.com/tiger8888) за сообщение о [проблеме с сочетанием Print Screen в Windows](https://github.com/yuxino/kiri/issues/209). Отдельная благодарность [@SealinRepo](https://github.com/SealinRepo) за сообщения о [глобальных сочетаниях в окнах администратора](https://github.com/yuxino/kiri/issues/255), [отображении клавиш и качестве GIF](https://github.com/yuxino/kiri/issues/256) и [копировании больших изображений](https://github.com/yuxino/kiri/issues/257).

Спасибо также сообществам [V2EX](https://www.v2ex.com/), [Appinn](https://www.appinn.com/), [NodeLoc](https://www.nodeloc.com/) за отзывы и публикации.

[Все участники](https://github.com/yuxino/kiri/graphs/contributors) · [Участие в разработке](../../CONTRIBUTING.md) · [Конфиденциальность](../privacy/en.md) · [MIT](../../LICENSE) © 2026 yuxino
