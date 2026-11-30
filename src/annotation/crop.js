import { parseAnnotationDocument } from "./project.js";
import {watermarkBounds,watermarkIntersectsRect} from "./watermark-geometry.js";

export const MIN_CROP_SOURCE_PIXELS = 8;

export function fullCropRect(document) {
  const parsed = parseAnnotationDocument(document);
  return { x: 0, y: 0, width: parsed.canvas.width, height: parsed.canvas.height };
}

export function cropPixelsFromDocumentRect(document, selection) {
  const parsed = parseAnnotationDocument(document);
  const rect = normalizedRect(selection);
  const scaleX = parsed.sourcePixels.width / parsed.canvas.width;
  const scaleY = parsed.sourcePixels.height / parsed.canvas.height;
  const left = clamp(Math.round(rect.x * scaleX), 0, parsed.sourcePixels.width - 1);
  const top = clamp(Math.round(rect.y * scaleY), 0, parsed.sourcePixels.height - 1);
  const right = clamp(
    Math.round((rect.x + rect.width) * scaleX),
    left + 1,
    parsed.sourcePixels.width,
  );
  const bottom = clamp(
    Math.round((rect.y + rect.height) * scaleY),
    top + 1,
    parsed.sourcePixels.height,
  );
  return { x: left, y: top, width: right - left, height: bottom - top };
}

export function isFullCrop(document, selection) {
  const parsed = parseAnnotationDocument(document);
  const crop = cropPixelsFromDocumentRect(parsed, selection);
  return crop.x === 0 && crop.y === 0 &&
    crop.width === parsed.sourcePixels.width &&
    crop.height === parsed.sourcePixels.height;
}

export function cropAnnotationDocument(document, selection) {
  const parsed = parseAnnotationDocument(document);
  const cropPixels = cropPixelsFromDocumentRect(parsed, selection);
  const scaleX = parsed.sourcePixels.width / parsed.canvas.width;
  const scaleY = parsed.sourcePixels.height / parsed.canvas.height;
  const cropRect = {
    x: cropPixels.x / scaleX,
    y: cropPixels.y / scaleY,
    width: cropPixels.width / scaleX,
    height: cropPixels.height / scaleY,
  };
  const translated = parsed.marks
    .filter((mark) => mark.kind === "watermark" ?
      mark.mode === "tiled" || watermarkIntersectsRect(mark,cropRect) : intersects(markBounds(mark), cropRect))
    .map((mark) => translateMark(mark, -cropRect.x, -cropRect.y));
  return {
    cropPixels,
    document: parseAnnotationDocument({
      schemaVersion: 1,
      canvas: { width: cropRect.width, height: cropRect.height },
      sourcePixels: { width: cropPixels.width, height: cropPixels.height },
      marks: translated,
    }),
  };
}

function markBounds(mark) {
  switch (mark.kind) {
    case "watermark":
      return watermarkBounds(mark);
    case "callout": {
      const badge = {x: mark.center.x - mark.size / 2, y: mark.center.y - mark.size / 2, width: mark.size, height: mark.size};
      if (!mark.text.trim()) return badge;
      const x = Math.min(badge.x, mark.labelRect.x), y = Math.min(badge.y, mark.labelRect.y);
      return {x, y, width: Math.max(badge.x + badge.width, mark.labelRect.x + mark.labelRect.width) - x,
        height: Math.max(badge.y + badge.height, mark.labelRect.y + mark.labelRect.height) - y};
    }
    case "pen":
      return pointsBounds(mark.points, mark.width / 2);
    case "mosaic":
      return pointsBounds(mark.points, mark.shape && mark.shape !== "brush" ? 0 : mark.brushDiameter / 2);
    case "rectangle":
      return paddedRect(mark.rect, mark.width / 2);
    case "line":
      return pointsBounds([mark.start, mark.end], mark.width / 2);
    case "arrow":
      return pointsBounds(
        [mark.start, mark.end],
        Math.max(mark.width * 4, 12) + mark.width / 2,
      );
    case "text":
      if (mark.labelDirection) {
        // Includes the body padding, tail, gap and dot (model.labelGeometry).
        const side = mark.fontSize * 1.34;
        return {x:mark.rect.x-mark.fontSize*.65-(mark.labelDirection==="left"?side:0),
          y:mark.rect.y-mark.fontSize*.4, width:mark.rect.width+mark.fontSize*1.3+side,
          height:mark.rect.height+mark.fontSize*.8};
      }
      return mark.background === "dark"
        ? { x: mark.rect.x - 5, y: mark.rect.y - 3,
            width: mark.rect.width + 10, height: mark.rect.height + 6 }
        : normalizedRect(mark.rect);
  }
}

function translateMark(mark, dx, dy) {
  switch (mark.kind) {
    case "callout":
      return {...mark, center: translatePoint(mark.center, dx, dy),
        labelRect: {...mark.labelRect, x: mark.labelRect.x + dx, y: mark.labelRect.y + dy}};
    case "pen":
    case "mosaic":
      return { ...mark, points: mark.points.map((point) => translatePoint(point, dx, dy)) };
    case "rectangle":
    case "text":
    case "watermark":
      return { ...mark, rect: { ...mark.rect, x: mark.rect.x + dx, y: mark.rect.y + dy } };
    case "line":
    case "arrow":
      return {
        ...mark,
        start: translatePoint(mark.start, dx, dy),
        end: translatePoint(mark.end, dx, dy),
      };
  }
}

function translatePoint(point, dx, dy) {
  return { x: point.x + dx, y: point.y + dy };
}

function pointsBounds(points, padding) {
  let left = Infinity, top = Infinity, right = -Infinity, bottom = -Infinity;
  for (const point of points) {
    left = Math.min(left, point.x);
    top = Math.min(top, point.y);
    right = Math.max(right, point.x);
    bottom = Math.max(bottom, point.y);
  }
  return { x: left - padding, y: top - padding,
    width: right - left + padding * 2, height: bottom - top + padding * 2 };
}

function paddedRect(value, padding) {
  const rect = normalizedRect(value);
  return {
    x: rect.x - padding,
    y: rect.y - padding,
    width: rect.width + padding * 2,
    height: rect.height + padding * 2,
  };
}

function normalizedRect(value) {
  if (!value || ![value.x, value.y, value.width, value.height].every(Number.isFinite)) {
    throw new TypeError("crop selection must be a finite rectangle");
  }
  return {
    x: value.width >= 0 ? value.x : value.x + value.width,
    y: value.height >= 0 ? value.y : value.y + value.height,
    width: Math.abs(value.width),
    height: Math.abs(value.height),
  };
}

function intersects(a, b) {
  return a.x + a.width >= b.x && b.x + b.width >= a.x &&
    a.y + a.height >= b.y && b.y + b.height >= a.y;
}

function clamp(value, minimum, maximum) {
  return Math.min(Math.max(value, minimum), maximum);
}
