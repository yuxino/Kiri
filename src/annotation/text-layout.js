export const TEXT_TAB_SIZE = 8;

// Use the paragraph's first letter or direction mark, independent of the UI.
export function paragraphDirection(paragraph) {
  const first = paragraph.match(/[\p{L}\u061c\u200e\u200f]/u)?.[0];
  return first && /[\u0590-\u08ff\u200f\ufb1d-\ufdff\ufe70-\ufefc]/u.test(first) ? "rtl" : "ltr";
}

// Ideographic punctuation and fullwidth forms must break per character.
// Closing marks stay with the preceding glyph; opening marks move with the
// following glyph so a wrapped line does not start or end against kinsoku.
const CJK_CHAR = /[\u3000-\u303f\u3040-\u30ff\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff\uff00-\uffef\uac00-\ud7af]/u;
const CJK_SUPPLEMENT = /[\u{20000}-\u{3ffff}]/u;
const CLOSING_PUNCTUATION = /[\u3001\u3002\u3009\u300b\u300d\u300f\u3011\u3015\u30fb\uff01\uff09\uff0c\uff0e\uff1a\uff1b\uff1f\uff3d\uff5d]/u;
const OPENING_PUNCTUATION = /[\u3008\u300a\u300c\u300e\u3010\u3014\uff08\uff1c\uff3b\uff5b]/u;

function isCjkChar(ch) {
  return CJK_CHAR.test(ch) || CJK_SUPPLEMENT.test(ch);
}

/** Canvas does not apply CSS tab stops; share their positions with the editor. */
export function textLineRuns(text, measureText) {
  const tabWidth = Math.max(1, measureText(" ".repeat(TEXT_TAB_SIZE)));
  const runs = [];
  let x = 0;
  for (const [index, part] of text.split("\t").entries()) {
    if (index) x = (Math.floor(x / tabWidth) + 1) * tabWidth;
    if (part) runs.push({ text: part, x });
    x += measureText(part);
  }
  return { runs, width: x };
}

export function textEditorInsets(uiScale = 1) {
  // Textarea has 8/5px padding and a 1px border on each side.
  return { x: 9 * uiScale, y: 6 * uiScale };
}

export function layoutTextLines(text, maxWidth, measureText) {
  // Spec §5.5: wrap within the rect width. CJK text has no spaces, so
  // break per character for CJK runs while keeping Latin word wrapping.
  // Explicit empty lines are retained so the editor and exported annotation
  // agree on the text frame height.
  const lines = [];
  const measureLine = (value) => textLineRuns(value, measureText).width;
  const availableWidth = Math.max(1, maxWidth);
  const paragraphs = text.split(/\r?\n/);
  paragraphs.forEach((paragraph) => {
    let line = "";
    const flush = () => {
      lines.push(line);
      line = "";
    };
    let index = 0;
    while (index < paragraph.length) {
      const ch = String.fromCodePoint(paragraph.codePointAt(index));
      const step = ch.length;
      // Hang closing punctuation on the current line instead of starting the next one.
      if (CLOSING_PUNCTUATION.test(ch) && line) {
        line += ch;
        index += step;
        continue;
      }
      if (OPENING_PUNCTUATION.test(ch) && line) {
        const nextIndex = index + step;
        const next = nextIndex < paragraph.length
          ? String.fromCodePoint(paragraph.codePointAt(nextIndex))
          : "";
        if (next && measureLine(`${line}${ch}${next}`) > availableWidth) {
          flush();
          continue;
        }
      }
      const isCjk = isCjkChar(ch);
      const candidate = line ? `${line}${ch}` : ch;
      if (isCjk && measureLine(candidate) > availableWidth && line !== "") {
        flush();
        continue;
      }
      if (isCjk) {
        line += ch;
        index += step;
        continue;
      }
      const rest = paragraph.slice(index);
      const wordMatch = rest.match(/^\s*\S+/);
      const word = wordMatch ? wordMatch[0] : ch;
      const candidateWord = line
        ? `${line}${word}`
        : index === 0
          ? word
          : word.trimStart();
      if (measureLine(candidateWord) > availableWidth && line) {
        flush();
        continue;
      }
      if (measureLine(candidateWord) > availableWidth) {
        // A single URL or other unbroken Latin run must still stay inside
        // the annotation frame, matching the textarea's break-word style.
        for (const character of candidateWord) {
          if (line && measureLine(`${line}${character}`) > availableWidth) {
            flush();
          }
          line += character;
        }
      } else {
        line = candidateWord;
      }
      index += word.length;
    }
    flush();
  });
  return lines;
}

export function fitTextEditorFrame(options) {
  const {
    text,
    fontSize,
    x,
    y,
    maxWidth,
    boundsWidth,
    boundsHeight,
    measureText,
    uiScale = 1,
  } = options;
  const safeBoundsWidth = Math.max(1, boundsWidth);
  const safeBoundsHeight = Math.max(1, boundsHeight);
  const widthLimit = Math.max(1, Math.min(maxWidth, safeBoundsWidth));
  const insets = textEditorInsets(uiScale);
  const longestExplicitLine = text
    .split(/\r?\n/)
    .reduce((longest, line) => Math.max(longest, textLineRuns(line, measureText).width), 0);
  const width = Math.min(
    Math.max(Math.min(120 * uiScale, widthLimit), Math.ceil(longestExplicitLine) + 2 * insets.x + 2 * uiScale),
    widthLimit,
  );
  const visualLineCount = layoutTextLines(text, Math.max(1, width - 2 * insets.x), measureText).length;
  const lineHeight = fontSize * 1.25;
  const height = Math.min(
    Math.max(Math.min(34 * uiScale, safeBoundsHeight), Math.ceil(visualLineCount * lineHeight) + 2 * insets.y),
    safeBoundsHeight,
  );
  return {
    x: Math.min(Math.max(0, x), Math.max(0, safeBoundsWidth - width)),
    y: Math.min(Math.max(0, y), Math.max(0, safeBoundsHeight - height)),
    width,
    height,
  };
}
