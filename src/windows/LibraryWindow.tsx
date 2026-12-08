// LibraryWindow — the main window: asset grid, search, sections, trash,
// notices, and error recovery. Port of LibraryView.swift + AppModel.

import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {getCurrentWebview} from "@tauri-apps/api/webview";
import {ChevronLeft, ChevronRight, ImagePlus, Plus} from "lucide-react";
import { createPortal } from "react-dom";
import {
  api,
  mediaUrl,
  onAssetContentChanged,
  onError,
  onGifConversionState,
  onLibraryChanged,
  onNotice,
  onRecordingSaveJobs,
  type AssetDto,
  type AssetTagEdit,
  type AssetTagAction,
  type AssetAvailability,
  type ErrorDto,
  type GifConversionStateDto,
  type LibraryStatusDto,
  type NoticeDto,
  type RecordingSaveJob,
  type ShortcutStatusDto,
} from "../lib/ipc";
import { t, fmt, plural } from "../i18n";
import { useAppUpdater } from "../settings/useAppUpdater";
import { QrFavorites } from "../qr/QrResults";
import { TextHistory, OcrDialog } from "../ocr/TextHistory";
import brandIcon from "../../src-tauri/icons/128x128.png";
import { EmptyTrashDialog } from "../components/EmptyTrashDialog";
import { KiriIcon, type IconName } from "../components/KiriIcons";
import { kiriResourceUrl } from "../lib/kiri-resource-url.js";
import {
  getAvailableShortcutLabel,
  getLibraryBandRect,
  getLibraryCardInteraction,
  getLibraryCardPrimaryAction,
  getLibraryContentPoint,
  getLibraryMenuPosition,
  getMenuFocusIndex,
} from "./library-card-interaction.js";
import { canCopyCaptureOnKeyDown } from "./viewer-copy-shortcut.js";

import { gifConversionLabel } from "./gif-conversion";
import { LibraryTagDialog } from "./LibraryTagDialog";
import { useLibraryTagDrag } from "./useLibraryTagDrag";

const SettingsView = React.lazy(() =>
  import("../settings/SettingsView").then((module) => ({ default: module.SettingsView })),
);

type Section = "library" | "trash";
type Destination = "captures" | "text" | "qr" | "settings";

type TagDraft = { from: string | null; value: string };
type TagEditState = {
  draft: TagDraft | null;
  busy: boolean;
  error: string | null;
};
const idleTagEdit: TagEditState = { draft: null, busy: false, error: null };

function thumbnailUrl(id: string, revision: number): string {
  return kiriResourceUrl("thumbnail", [id], { v: revision });
}

// Match the persisted tag identity without folding non-ASCII characters.
function libraryTagKey(tag: string): string {
  return tag.trim().replace(/[A-Z]/g, (letter) => letter.toLowerCase());
}

function collectLibraryTags(assets: AssetDto[], currentTag: string | null = null): string[] {
  const tags = new Map<string, string>();
  if (currentTag) tags.set(libraryTagKey(currentTag), currentTag);
  for (const asset of assets) {
    for (const tag of asset.tags) {
      const key = libraryTagKey(tag);
      if (key && !tags.has(key)) tags.set(key, tag.trim());
    }
  }
  return [...tags.values()].sort((a, b) => a.localeCompare(b));
}

/** Groups assets by calendar day, newest group first. */
function groupByDay<T extends { createdAt: number | string }>(assets: T[]): { key: string; label: string; assets: T[] }[] {
  const groups = new Map<string, T[]>();
  const now = new Date();
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const dayMs = 86_400_000;
  for (const asset of assets) {
    const created = new Date(asset.createdAt); // ms epoch
    const start = new Date(
      created.getFullYear(),
      created.getMonth(),
      created.getDate(),
    ).getTime();
    const key = String(start);
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key)!.push(asset);
  }
  const sorted = [...groups.entries()].sort((a, b) => Number(b[0]) - Number(a[0]));
  return sorted.map(([start, items]) => {
    const startMs = Number(start);
    const diffDays = Math.round((startOfToday - startMs) / dayMs);
    let label: string;
    if (diffDays <= 0) label = t("Today");
    else if (diffDays === 1) label = t("Yesterday");
    else label = new Date(startMs).toLocaleDateString(undefined, {
      month: "short",
      day: "numeric",
    });
    return { key: start, label, assets: items };
  });
}

export function LibraryWindow() {
  const updater = useAppUpdater();
  const [ocrAsset, setOcrAsset] = useState<AssetDto | null>(null);
  const [assetSnapshot, setAssetSnapshot] = useState<{
    query: string;
    showingTrash: boolean;
    assets: AssetDto[];
  } | null>(null);
  const [section, setSection] = useState<Section>("library");
  const [destination, setDestination] = useState<Destination>("captures");
  const [textNavigationLocked, setTextNavigationLocked] = useState(false);
  const textNavigationLock = useRef(false);
  const onTextNavigationLockChange = useCallback((locked: boolean) => {
    textNavigationLock.current = locked;
    setTextNavigationLocked(locked);
  }, []);
  const [query, setQuery] = useState("");
  const [loaded, setLoaded] = useState(false);
  const [libraryStatus, setLibraryStatus] = useState<LibraryStatusDto | null>(null);
  const [libraryStatusError, setLibraryStatusError] = useState(false);
  const [libraryRecoveryBusy, setLibraryRecoveryBusy] = useState(false);
  const [pendingRecordingCount, setPendingRecordingCount] = useState(0);
  const [recordingSaveJobs, setRecordingSaveJobs] = useState<RecordingSaveJob[]>([]);
  const recordingSaveJobsSnapshotRef = useRef<RecordingSaveJob[]>([]);
  const [pendingRetryBusy, setPendingRetryBusy] = useState(false);
  const [assetAvailability, setAssetAvailability] = useState<Record<string, AssetAvailability>>({});
  const [thumbnailRevisions, setThumbnailRevisions] = useState<Record<string, number>>({});
  const thumbnailRevisionsRef = useRef<Record<string, number>>({});
  const [notice, setNotice] = useState<NoticeDto | null>(null);
  const [error, setError] = useState<ErrorDto | null>(null);
  const [screenshotAuthorizationBusy, setScreenshotAuthorizationBusy] = useState(false);
  const [menuFor, setMenuFor] = useState<string | null>(null);
  const [menuFocusFirst, setMenuFocusFirst] = useState(false);
  const [gifConversions, setGifConversions] = useState<Record<string, GifConversionStateDto>>({});
  const activeGifConversions = Object.values(gifConversions).filter((job) => job.isConverting);
  const gifConversionIds = new Set(activeGifConversions.map((job) => job.id));
  // Menu anchor in viewport coordinates (mouse position on right-click, or
  // the ⋯ button's corner), so the menu appears where the user looked.
  const [menuPos, setMenuPos] = useState<{ x: number; y: number } | null>(null);
  const [menuStyle, setMenuStyle] = useState<{ left: number; top: number } | null>(null);
  const menuRef = useRef<HTMLDivElement | null>(null);
  const [shortcutStatus, setShortcutStatus] = useState<ShortcutStatusDto | null>(null);
  const [kindFilter, setKindFilter] = useState<"all" | "image" | "video" | "gif">("all");
  const [favoritesOnly, setFavoritesOnly] = useState(false);
  const [tagFilter, setTagFilter] = useState<string | null>(null);
  // A filter or navigation change can temporarily unmount a card during a save.
  const [tagEdits, setTagEdits] = useState<Record<string, TagEditState>>({});
  const pendingTagWrites = useRef(new Set<string>());
  const setTagEdit = useCallback((id: string, state?: TagEditState) => {
    setTagEdits(current => {
      if (state) return { ...current, [id]: state };
      if (!(id in current)) return current;
      const next = { ...current };
      delete next[id];
      return next;
    });
  }, []);
  // Ordinary card clicks open directly; explicit Select or a rubber-band
  // gesture enters the recoverable batch workflow.
  const [selection, setSelection] = useState<Set<string>>(new Set());
  const [selectionMode, setSelectionMode] = useState(false);
  const [batchBusy, setBatchBusy] = useState(false);
  const [batchTagIds, setBatchTagIds] = useState<Set<string> | null>(null);
  const [emptyTrashOpen, setEmptyTrashOpen] = useState(false);
  const batchMutationLock = useRef(false);
  const [exportBusy, setExportBusy] = useState(false);
  const [exportFailures, setExportFailures] = useState<string[]>([]);
  const [exportError, setExportError] = useState(false);
  // Drag-to-select (rubber band): pointer origin + current corner in the
  // scroll container's coordinates; null when not band-selecting.
  const [band, setBand] = useState<{ x0: number; y0: number; x1: number; y1: number } | null>(null);
  const gridScrollRef = useRef<HTMLDivElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const menuTriggerRef = useRef<HTMLButtonElement | null>(null);
  const refreshGenerationRef = useRef(0);
  const queryRef = useRef(query);
  queryRef.current = query;
  // Card id → DOM element, registered while rendering, used for hit tests.
  const cardElsRef = useRef<Map<string, HTMLDivElement>>(new Map());

  // A snapshot belongs to the query and section that requested it. Switching
  // scope must never give old captures the new page's actions; background
  // refreshes within the same scope can keep their last complete snapshot.
  const assetsMatchScope = assetSnapshot?.query === query.trim() &&
    assetSnapshot.showingTrash === (section === "trash");
  const assets = useMemo(() => assetsMatchScope && assetSnapshot
    ? assetSnapshot.assets : [], [assetSnapshot, assetsMatchScope]);

  // View-layer filters shared by Library and Trash, applied on top of the
  // backend text search.
  const filteredAssets = useMemo(() => {
    const filterKey = tagFilter && libraryTagKey(tagFilter);
    return assets.filter((asset) => {
      if (favoritesOnly && !asset.isFavorite) return false;
      if (filterKey && !asset.tags.some((tag) => libraryTagKey(tag) === filterKey)) {
        return false;
      }
      if (kindFilter === "all") return true;
      return asset.kind === kindFilter;
    });
  }, [assets, kindFilter, favoritesOnly, tagFilter]);

  // An unfinished recording has no searchable title, tags, or favorite state.
  // Keep it in the ordinary media view, without making it selectable as an asset.
  const visibleEntries = useMemo(() => {
    const jobs = section === "library" && !query.trim() && !favoritesOnly && !tagFilter
      ? recordingSaveJobs.filter((job) => kindFilter === "all" || kindFilter === job.kind)
      : [];
    return [...jobs, ...filteredAssets].sort((a, b) =>
      new Date(b.createdAt).getTime() - new Date(a.createdAt).getTime());
  }, [section, query, favoritesOnly, tagFilter, recordingSaveJobs, kindFilter, filteredAssets]);

  const visibleAssetIds = useMemo(
    () => new Set(filteredAssets.map((asset) => asset.id)),
    [filteredAssets],
  );

  const clearSelection = () => {
    setSelection(new Set());
    setSelectionMode(false);
  };
  const toggleSelection = (id: string) => {
    if (batchBusy || exportBusy) return;
    setSelection(current => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id); else next.add(id);
      return next;
    });
  };
  const performBatch = async (action: () => Promise<void>, notice: string, failure: string) => {
    if (batchMutationLock.current || exportBusy) return;
    batchMutationLock.current = true;
    setBatchBusy(true);
    try {
      await action();
      clearSelection();
      showLocalNotice(notice);
    } catch {
      setError({ message: failure, recovery: null });
    } finally {
      batchMutationLock.current = false;
      setBatchBusy(false);
    }
  };

  // Only visible assets are actionable. A library refresh can remove a card
  // before React has committed the effect that prunes its stale selection.
  // Deriving this intersection keeps the batch bar from flashing for an
  // asset that was just moved, restored, or permanently deleted.
  const selectionIds = useMemo(
    () => [...selection].filter((id) => visibleAssetIds.has(id)),
    [selection, visibleAssetIds],
  );

  const localNoticeSeq = useRef(0);
  const showLocalNotice = useCallback((title: string, symbol: IconName = "checkmark") => {
    setNotice({ id: `local-${++localNoticeSeq.current}`, title, symbol });
  }, []);

  useEffect(() => {
    if (!notice) return;
    const timeout = setTimeout(() => setNotice(null),
      notice.symbol?.startsWith("exclamationmark") ? 6000 : 3000);
    return () => clearTimeout(timeout);
  }, [notice]);

  // --- Rubber-band (drag) selection -------------------------------------
  const bandStart = useRef<{ x: number; y: number } | null>(null);

  // Absolute children and card offsets both use the scroll container's
  // padding edge as their origin. clientX/Y already include the visible
  // padding, so adding the CSS padding again would shift the band right and
  // make it enlarge the horizontal scroll area.
  const contentPoint = (e: { clientX: number; clientY: number }, container: HTMLDivElement) => {
    const rect = container.getBoundingClientRect();
    return getLibraryContentPoint({
      clientX: e.clientX,
      clientY: e.clientY,
      rectLeft: rect.left,
      rectTop: rect.top,
      clientLeft: container.clientLeft,
      clientTop: container.clientTop,
      scrollLeft: container.scrollLeft,
      scrollTop: container.scrollTop,
    });
  };

  const releaseBandPointer = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
  };

  const bandPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (batchBusy || exportBusy) return;
    // Only start a band from the empty grid area (not on a card/button).
    const target = e.target as HTMLElement | null;
    if (target && target.closest("[data-card],button,input,a,[data-menu]")) return;
    if (e.button !== 0) return;
    const container = gridScrollRef.current;
    if (!container) return;
    const p = contentPoint(e, container);
    bandStart.current = p;
    setBand({ x0: p.x, y0: p.y, x1: p.x, y1: p.y });
    e.currentTarget.setPointerCapture(e.pointerId);
    e.preventDefault();
  };

  const bandPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!bandStart.current || !gridScrollRef.current) return;
    const p = contentPoint(e, gridScrollRef.current);
    setBand((prev) => (prev ? { ...prev, x1: p.x, y1: p.y } : prev));
  };

  const bandPointerUp = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!bandStart.current) return;
    const container = gridScrollRef.current;
    const start = bandStart.current;
    bandStart.current = null;
    if (!container) {
      setBand(null);
      releaseBandPointer(e);
      return;
    }
    const p = contentPoint(e, container);
    const x1 = p.x;
    const y1 = p.y;
    const minX = Math.min(start.x, x1);
    const maxX = Math.max(start.x, x1);
    const minY = Math.min(start.y, y1);
    const maxY = Math.max(start.y, y1);
    // Tiny drags (e.g. an accidental click) don't select anything.
    const dragged = Math.hypot(x1 - start.x, y1 - start.y) >= 5;
    if (dragged) {
      const next = new Set<string>();
      // Card positions in content space (offsetLeft/Top are relative to the
      // container's padding box — same coordinate space as the band).
      cardElsRef.current.forEach((el, id) => {
        const cardLeft = el.offsetLeft;
        const cardTop = el.offsetTop;
        const cardRight = cardLeft + el.offsetWidth;
        const cardBottom = cardTop + el.offsetHeight;
        const intersects =
          cardLeft <= maxX && cardRight >= minX && cardTop <= maxY && cardBottom >= minY;
        if (intersects) next.add(id);
      });
      setSelection((prev) => {
        const merged = new Set(prev);
        next.forEach((id) => merged.add(id));
        return merged;
      });
    }
    setBand(null);
    releaseBandPointer(e);
  };

  const bandPointerCancel = (e: React.PointerEvent<HTMLDivElement>) => {
    bandStart.current = null;
    setBand(null);
    releaseBandPointer(e);
  };

  const bandRect = useMemo(() => {
    if (!band) return null;
    return getLibraryBandRect(band);
  }, [band]);

  const closeMenu = useCallback((restoreFocus = false) => {
    const trigger = menuTriggerRef.current;
    setMenuFor(null);
    setMenuPos(null);
    setMenuStyle(null);
    menuTriggerRef.current = null;
    if (restoreFocus && trigger?.isConnected) {
      requestAnimationFrame(() => trigger.focus());
    }
  }, []);

  // Esc closes the active menu first, otherwise it clears batch selection.
  useEffect(() => {
    if (selection.size === 0 && !selectionMode && menuFor === null) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        if (menuFor !== null) {
          closeMenu(true);
        } else if (!batchMutationLock.current && !exportBusy) {
          clearSelection();
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [closeMenu, menuFor, selection.size, selectionMode, exportBusy]);

  useEffect(() => {
    if (menuFor === null) return;
    const frame = requestAnimationFrame(() => {
      const menu = document.querySelector<HTMLDivElement>(".kiri-card-menu");
      if (menuFocusFirst) {
        menu?.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
      } else {
        menu?.focus();
      }
    });
    return () => cancelAnimationFrame(frame);
  }, [menuFor, menuFocusFirst]);

  // Changing section/query clears the selection so the bar never points at
  // assets that are no longer visible.
  useEffect(() => {
    clearSelection();
    setBatchTagIds(null);
  }, [section, destination, query, kindFilter, favoritesOnly, tagFilter]);

  // Each filter/navigation change starts with the first matching capture.
  // Layout timing prevents painting the new tab at the old scroll offset.
  useLayoutEffect(() => {
    gridScrollRef.current?.scrollTo({ top: 0, left: 0, behavior: "instant" });
  }, [section, destination, query, kindFilter, favoritesOnly, tagFilter]);

  // Library mutations arrive through `onLibraryChanged`. Reconcile the
  // stored selection with the refreshed view so removed cards cannot leave
  // an invisible selection behind.
  useEffect(() => {
    setSelection((current) => {
      const next = new Set([...current].filter((id) => visibleAssetIds.has(id)));
      return next.size === current.size ? current : next;
    });
  }, [visibleAssetIds]);

  useEffect(() => {
    if (destination !== "captures") return;
    api.getShortcutStatus().then(setShortcutStatus).catch(() => {});
  }, [destination]);

  const showingTrash = section === "trash";
  const showingTrashRef = useRef(showingTrash);
  showingTrashRef.current = showingTrash;

  const refreshAssetContent = useCallback((assetId: string) => {
    // Advance synchronously: an old card's IPC reply can arrive after the
    // content event but before React has rendered the new thumbnail revision.
    const revisions = {
      ...thumbnailRevisionsRef.current,
      [assetId]: (thumbnailRevisionsRef.current[assetId] ?? 0) + 1,
    };
    thumbnailRevisionsRef.current = revisions;
    setThumbnailRevisions(revisions);
    setAssetAvailability((current) => ({ ...current, [assetId]: "ready" }));
  }, []);

  const refresh = useCallback(async () => {
    const generation = ++refreshGenerationRef.current;
    const searchQuery = queryRef.current.trim();
    const searchShowingTrash = showingTrashRef.current;
    try {
      const status = await api.getLibraryStatus();
      if (generation !== refreshGenerationRef.current) return;
      setLibraryStatus(status);
      setLibraryStatusError(false);

      if (status.availability !== "ready") {
        setAssetSnapshot(null);
        setPendingRecordingCount(0);
        return;
      }

      const [list, pending] = await Promise.all([
        api.listAssets(searchQuery, searchShowingTrash),
        api.listPendingRecordings().catch(() => []),
      ]);
      if (generation !== refreshGenerationRef.current) return;
      setAssetSnapshot({ query: searchQuery, showingTrash: searchShowingTrash, assets: list });
      // Only an unsearched snapshot proves a tag no longer exists. A search
      // can temporarily hide tagged assets without removing their category.
      if (!searchQuery) {
        setTagFilter((current) => current && !list.some((asset) =>
          asset.tags.some((tag) => libraryTagKey(tag) === libraryTagKey(current))) ? null : current);
      }
      setPendingRecordingCount(pending.length);
      setAssetAvailability({});
      // Commit completion and the refreshed real assets together. A removed
      // job stays visible until this fetch settles instead of leaving a gap.
      setRecordingSaveJobs(recordingSaveJobsSnapshotRef.current);
    } catch {
      if (generation !== refreshGenerationRef.current) return;
      setLibraryStatusError(true);
      setAssetSnapshot(null);
      setPendingRecordingCount(0);
    } finally {
      if (generation === refreshGenerationRef.current) setLoaded(true);
    }
  }, []);

  const confirmFavorites = useCallback((ids: string[], isFavorite: boolean) => {
    const changed = new Set(ids);
    setAssetSnapshot((current) => current && {
      ...current,
      assets: current.assets.map((asset) => changed.has(asset.id) ? { ...asset, isFavorite } : asset),
    });
    // A command can finish before its library event's fetch. Publish the
    // acknowledged value for cards/filters and invalidate all older reads.
    void refresh();
  }, [refresh]);

  const editAssetTag = async (asset: AssetDto, edit: AssetTagEdit, draft: TagDraft | null) => {
    if (batchMutationLock.current || pendingTagWrites.current.has(asset.id)) return;
    pendingTagWrites.current.add(asset.id);
    setTagEdit(asset.id, { draft, busy: true, error: null });
    try {
      const tags = await api.editAssetTag(asset.id, edit);
      setTagEdit(asset.id, edit.kind === "remove" && draft ? { ...idleTagEdit, draft } : undefined);
      setAssetSnapshot(current => current && {
        ...current,
        // Publish the acknowledgement only while the same asset snapshot is
        // current. A newer library read may already include another tag edit.
        assets: current.assets.map(item => item.id === asset.id && item.tags === asset.tags
          ? { ...item, tags }
          : item),
      });
      void refresh();
    } catch (error) {
      const message = error === "This tag already exists." || error === "This tag has changed." ||
        error === "Enter a tag name." ? error : "Couldn't update this item";
      setTagEdit(asset.id, { draft, busy: false, error: message });
      if (error === "This tag has changed.") void refresh();
    } finally {
      pendingTagWrites.current.delete(asset.id);
    }
  };

  const editAssetTags = async (ids: string[], tag: string, action: AssetTagAction) => {
    if (batchMutationLock.current || exportBusy || ids.some(id => pendingTagWrites.current.has(id))) {
      throw new Error("Library action in progress");
    }
    const previousTags = new Map(assets.map(asset => [asset.id, asset.tags]));
    batchMutationLock.current = true;
    setBatchBusy(true);
    try {
      const updates = await api.editAssetTags(ids, tag, action, showingTrash);
      const tagsById = new Map(updates.map(({ id, tags }) => [id, tags]));
      setAssetSnapshot((current) => current && {
        ...current,
        assets: current.assets.map((asset) => {
          const tags = tagsById.get(asset.id);
          return tags && previousTags.get(asset.id) === asset.tags ? { ...asset, tags } : asset;
        }),
      });
    } finally {
      // Invalidate older list replies and reconcile stale tags or assets even
      // when a mutation was rejected.
      void refresh();
      batchMutationLock.current = false;
      setBatchBusy(false);
    }
  };

  useEffect(() => {
    void refresh().catch(() => {});
  }, [query, refresh, showingTrash]);

  useEffect(() => {
    let active = true;
    let eventVersion = 0;
    let dispose: (() => void) | undefined;
    const acceptSnapshot = (next: RecordingSaveJob[], refreshAfterSnapshot = false) => {
      if (!active) return;
      const ids = new Set(next.map((job) => job.id));
      const removed = recordingSaveJobsSnapshotRef.current.some((job) => !ids.has(job.id));
      recordingSaveJobsSnapshotRef.current = next;
      setRecordingSaveJobs((current) => [
        ...next,
        ...current.filter((job) => !ids.has(job.id)),
      ]);
      if (removed || refreshAfterSnapshot) void refresh();
    };
    // Listen first so a long save can finish while this window is opening.
    // The initial reply must never overwrite an event received after its request.
    void onRecordingSaveJobs((next) => {
      eventVersion++;
      acceptSnapshot(next);
    }).then(async (unlisten) => {
      if (!active) { unlisten(); return; }
      dispose = unlisten;
      const version = eventVersion;
      const snapshot = await api.getRecordingSaveJobs();
      // The first asset fetch may have preceded the library subscription.
      // Refresh after this snapshot even if a completed job is already absent.
      if (active && version === eventVersion) acceptSnapshot(snapshot, true);
    }).catch(() => {});
    return () => { active = false; dispose?.(); };
  }, [refresh]);

  useEffect(() => {
    let active = true;
    const updatedIds = new Set<string>();
    let dispose: (() => void) | undefined;
    void onGifConversionState((job) => {
      updatedIds.add(job.id);
      if (active) setGifConversions((current) => ({ ...current, [job.id]: job }));
    }).then(async (unlisten) => {
      if (!active) { unlisten(); return; }
      dispose = unlisten;
      const jobs = await api.getGifConversionStates();
      // A newer event protects only its own job, including terminal states.
      // Other active jobs still need restoring from the opening snapshot.
      if (active) setGifConversions((current) => ({
        ...current, ...Object.fromEntries(jobs.filter((job) => !updatedIds.has(job.id)).map((job) => [job.id, job])),
      }));
    }).catch(() => {});
    return () => { active = false; dispose?.(); };
  }, []);

  useEffect(() => {
    const subscriptions = [
      onLibraryChanged(() => {
        void refresh().catch(() => {});
      }),
      onAssetContentChanged(refreshAssetContent),
      onNotice(setNotice),
      onError((e) => setError(e)),
    ];
    return () => {
      subscriptions.forEach((subscription) => {
        void subscription.then((dispose) => dispose()).catch(() => {});
      });
    };
  }, [refresh, refreshAssetContent]);

  // Select-all applies to the filtered assets only after explicit selection.
  // Editing a search, title or tag retains native text selection.
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const mod = e.metaKey || e.ctrlKey;
      if (destination === "captures" && mod && !e.altKey && !e.shiftKey &&
          e.key.toLowerCase() === "a" && (selectionMode || selection.size > 0) &&
          !e.defaultPrevented && !e.isComposing &&
          !(e.target as HTMLElement | null)?.closest?.("input,textarea,select,[contenteditable]") &&
          !batchBusy && !exportBusy) {
        e.preventDefault();
        setSelection(new Set(visibleAssetIds));
        return;
      }
      if (
        destination === "captures" &&
        mod &&
        !e.altKey &&
        e.key.toLowerCase() === "f"
      ) {
        e.preventDefault();
        searchInputRef.current?.focus();
        searchInputRef.current?.select();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [assets, destination, favoritesOnly, kindFilter, query, tagFilter,
      selectionMode, selection.size, visibleAssetIds, batchBusy, exportBusy]);

  const gridStyle: React.CSSProperties = {
    display: "grid",
    gridTemplateColumns: "repeat(auto-fill, minmax(206px, 1fr))",
    gap: 16,
    alignContent: "start",
  };

  // Filtering is case-insensitive, so present one chip per matching category.
  // Keep the selected chip visible while searching even if no result has it.
  const allTags = useMemo(() => collectLibraryTags(assets, tagFilter), [assets, tagFilter]);

  const hasActiveFilter =
    query.trim().length > 0 || kindFilter !== "all" || favoritesOnly || tagFilter !== null;
  const loadingAssets = !loaded || (libraryStatus?.availability === "ready" &&
    !libraryStatusError && !assetsMatchScope);
  const isEmpty = visibleEntries.length === 0 && loaded && !hasActiveFilter;
  const isFilterEmpty = visibleEntries.length === 0 && loaded && hasActiveFilter;
  const libraryUnavailable =
    loaded && (libraryStatusError || libraryStatus?.availability === "unavailable");
  const libraryMigrating = loaded && libraryStatus?.availability === "migrating";
  const showCaptureSearch = destination === "captures" &&
    !libraryStatusError && libraryStatus?.availability === "ready";

  const copyCapture = async (id: string, file = false) => {
    try {
      await (file ? api.copyAssetFile(id) : api.copyAsset(id));
    } catch {
      setError({ message: "Couldn't copy this capture.", recovery: null });
    }
  };

  const openMenu = (id: string, x: number, y: number, trigger?: HTMLButtonElement, focusFirst = false) => {
    if (menuFor === id && trigger && menuTriggerRef.current === trigger) {
      closeMenu();
      return;
    }
    menuTriggerRef.current = trigger ?? null;
    setMenuFocusFirst(focusFirst);
    setMenuFor(id);
    setMenuPos({ x, y });
    setMenuStyle(null);
  };

  // Capture pointer-down before the grid's pointer handlers can consume it.
  // The current trigger is left to its click handler so a second click toggles.
  useEffect(() => {
    if (menuFor === null) return;
    const close = (e: PointerEvent) => {
      const target = e.target;
      if (target instanceof Element &&
          (target.closest(".kiri-card-menu") || menuTriggerRef.current?.contains(target))) return;
      closeMenu();
    };
    const closeOnBlur = () => closeMenu();
    document.addEventListener("pointerdown", close, true);
    window.addEventListener("blur", closeOnBlur);
    return () => {
      document.removeEventListener("pointerdown", close, true);
      window.removeEventListener("blur", closeOnBlur);
    };
  }, [closeMenu, menuFor]);

  // Measure the rendered menu: available actions and translated labels change
  // its size. A guessed height can put it over the toolbar or offscreen.
  useLayoutEffect(() => {
    const menu = menuRef.current;
    if (menuFor === null || !menuPos || !menu) return;
    const place = () => setMenuStyle(getLibraryMenuPosition({
      ...menuPos,
      width: menu.offsetWidth,
      height: menu.offsetHeight,
      viewportWidth: window.innerWidth,
      viewportHeight: window.innerHeight,
    }));
    place();
    window.addEventListener("resize", place);
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(place);
    observer?.observe(menu);
    return () => {
      window.removeEventListener("resize", place);
      observer?.disconnect();
    };
  }, [menuFor, menuPos]);

  // Run a menu action then close the menu (native menus dismiss on click).
  const run = useCallback(
    (fn: () => void, restoreFocus = true) => () => {
      fn();
      closeMenu(restoreFocus);
    },
    [closeMenu],
  );
  const startGifConversion = useCallback((id: string) => {
    setGifConversions((current) => ({ ...current, [id]: {
      id, isConverting: true, phase: "preparing", progress: null, error: null,
    } }));
    void api.convertToGif(id).catch((error: unknown) => {
      const message = error instanceof Error ? error.message : String(error);
      setGifConversions((current) => ({ ...current, [id]: {
        id, isConverting: false, phase: "failed", progress: null, error: message,
      } }));
    });
  }, []);

  const cancelGifConversion = useCallback((id: string) => {
    void api.cancelGifConversion(id).catch((error: unknown) => {
      setError({ message: error instanceof Error ? error.message : String(error), recovery: null });
    });
  }, []);

  const showConfirmDialog = useCallback((...args: Parameters<typeof api.showConfirmDialog>) => {
    void api.showConfirmDialog(...args).catch(() => {
      setError({ message: "Couldn't complete this action", recovery: null });
    });
  }, []);

  const restoreMissing = useCallback(async (id: string) => {
    setError(null);
    try {
      const restored = await api.restoreMissingAsset(id);
      if (!restored) return;
      refreshAssetContent(id);
      await refresh();
    } catch {
      setError({ message: "Couldn't restore this file", recovery: null });
    }
  }, [refresh, refreshAssetContent]);

  const runLibraryRecovery = useCallback(async (action: () => Promise<unknown>) => {
    if (libraryRecoveryBusy) return;
    setLibraryRecoveryBusy(true);
    setError(null);
    try {
      await action();
    } catch {
      setError({ message: "Couldn't update location", recovery: null });
    } finally {
      await refresh().catch(() => {});
      setLibraryRecoveryBusy(false);
    }
  }, [libraryRecoveryBusy, refresh]);

  const retryPendingRecordings = useCallback(async () => {
    if (pendingRetryBusy) return;
    setPendingRetryBusy(true);
    setError(null);
    try {
      await api.retryPendingRecordings();
    } catch {
      setError({ message: "Could not save the recording.", recovery: null });
    } finally {
      await refresh().catch(() => {});
      setPendingRetryBusy(false);
    }
  }, [pendingRetryBusy, refresh]);

  const itemMenu = useCallback(
    (asset: AssetDto) => (
      <div
        ref={menuRef}
        id={`kiri-card-menu-${asset.id}`}
        className="kiri-card-menu"
        role="menu"
        tabIndex={-1}
        aria-label={t("More Actions")}
        onKeyDown={(event) => {
          if (event.key === "Tab") {
            event.preventDefault();
            closeMenu(true);
            return;
          }
          if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
          const items = [
            ...event.currentTarget.querySelectorAll<HTMLButtonElement>(
              '[role="menuitem"]:not(:disabled)',
            ),
          ];
          if (items.length === 0) return;
          event.preventDefault();
          const current = items.indexOf(document.activeElement as HTMLButtonElement);
          const next = getMenuFocusIndex(
            event.key as "ArrowDown" | "ArrowUp" | "Home" | "End",
            current,
            items.length,
          );
          items[next]?.focus();
        }}
        onClick={(event) => event.stopPropagation()}
        onDoubleClick={(event) => event.stopPropagation()}
        style={{
          position: "fixed",
          ...(menuStyle ?? { left: menuPos?.x ?? 0, top: menuPos?.y ?? 0 }),
          visibility: menuStyle ? "visible" : "hidden",
          background: "color-mix(in srgb, var(--kiri-elevated) 92%, transparent)",
          backdropFilter: "blur(18px)",
          WebkitBackdropFilter: "blur(18px)",
          border: "1px solid var(--kiri-surface-border)",
          borderRadius: 14,
          padding: 6,
          minWidth: 196,
          maxHeight: "calc(100vh - 20px)",
          overflowY: "auto",
          boxShadow: "0 8px 24px rgba(0,0,0,0.14)",
          zIndex: 100,
          display: "flex",
          flexDirection: "column",
          animation: "kiri-menu-in 0.12s ease-out",
        }}
      >
        <MenuRow
          icon="doc.on.doc"
          label={t("Copy")}
          disabled={assetAvailability[asset.id] !== undefined && assetAvailability[asset.id] !== "ready"}
          onClick={run(() => void copyCapture(asset.id))}
        />
        <MenuRow
          icon="doc.on.doc"
          label={t("Copy File")}
          disabled={assetAvailability[asset.id] !== undefined && assetAvailability[asset.id] !== "ready"}
          onClick={run(() => void copyCapture(asset.id, true))}
        />
        {asset.kind === "image" && !showingTrash && <MenuRow icon="qrcode" label={t("Recognize QR Codes")} disabled={assetAvailability[asset.id] !== undefined && assetAvailability[asset.id] !== "ready"} onClick={run(() => void api.openEditor(asset.id, true).catch(() => setError({ message: t("QR recognition failed."), recovery: null })))} />}
        {asset.kind === "image" && (!showingTrash || asset.ocrText != null) && <MenuRow
          icon="text.viewfinder"
          label={t(asset.ocrText != null ? "Read Text" : "Recognize Text Locally")}
          disabled={asset.ocrText == null && assetAvailability[asset.id] !== undefined && assetAvailability[asset.id] !== "ready"}
          onClick={run(() => setOcrAsset(asset))}
        />}
        {asset.kind === "image" && asset.ocrText == null && !showingTrash && <MenuRow
          icon="photo.on.rectangle"
          label={t("Pin Screenshot on Top")}
          disabled={assetAvailability[asset.id] !== undefined && assetAvailability[asset.id] !== "ready"}
          onClick={run(() => void api.pinAsset(asset.id).catch(() => setError({message:t("Could not pin this screenshot."),recovery:null})))}
        />}
        <MenuRow
          icon="character.textbox"
          label={t("Rename")}
          disabled={gifConversionIds.has(asset.id) || (assetAvailability[asset.id] !== undefined && assetAvailability[asset.id] !== "ready")}
          onClick={run(() => {
            window.dispatchEvent(new CustomEvent(`kiri-rename:${asset.id}`));
          }, false)}
        />
        <MenuRow
          icon="tag"
          label={t("Add Tag…")}
          onClick={run(() => {
            window.dispatchEvent(new CustomEvent(`kiri-addtag:${asset.id}`));
          }, false)}
        />
        <MenuRow
          icon={asset.kind === "image" ? "pencil.tip" : "photo.on.rectangle"}
          label={t(asset.kind === "image" && asset.ocrText == null ? "Edit" : "Open")}
          disabled={assetAvailability[asset.id] !== undefined && assetAvailability[asset.id] !== "ready"}
          onClick={run(() =>
            void (asset.kind === "image"
              ? (asset.ocrText != null ? api.openAsset(asset.id) : api.openEditor(asset.id))
              : api.openAsset(asset.id)
            ).catch(() => {}),
          )}
        />
        <MenuRow
          icon="folder"
          label={t("Show in Folder")}
          disabled={assetAvailability[asset.id] === "missing"}
          onClick={run(() => void api.revealAsset(asset.id).catch(() => setError({ message: "Couldn't open folder", recovery: null })))}
        />
        {asset.gifEligible && (
          <MenuRow
            icon="sparkles.rectangle.stack"
            label={gifConversionIds.has(asset.id) ? t("Creating GIF…") : t("Convert to GIF")}
            disabled={
              gifConversionIds.has(asset.id) ||
              (assetAvailability[asset.id] !== undefined && assetAvailability[asset.id] !== "ready")
            }
            onClick={run(() => startGifConversion(asset.id))}
          />
        )}
        {assetAvailability[asset.id] === "missing" && !showingTrash && (
          <>
            <MenuRow
              icon="folder"
              label={t("Restore File…")}
              onClick={run(() => void restoreMissing(asset.id).catch(() => {}))}
            />
            <MenuRow
              icon="trash.fill"
              label={t("Remove Record")}
              destructive
              onClick={run(() =>
                showConfirmDialog(
                  `removeMissing:${asset.id}`,
                  "Remove this record?",
                  "",
                  "Remove Record",
                  undefined,
                  true,
                ),
              )}
            />
          </>
        )}
        <div style={{ height: 1, background: "var(--kiri-surface-border)", margin: "5px 8px", opacity: 0.8 }} />
        {showingTrash ? (
          <MenuRow
            icon="arrow.uturn.backward"
            label={t("Restore")}
            onClick={run(() => void api.restoreAsset(asset.id).catch(() => setError({ message: "Couldn't complete this action", recovery: null })))}
          />
        ) : (
          <MenuRow
            icon="trash.fill"
            label={t("Move to Trash")}
            onClick={run(() => void api.moveToTrash(asset.id).catch(() => setError({ message: "Couldn't complete this action", recovery: null })))}
          />
        )}
        <MenuRow
          icon="trash.fill"
          label={t("Delete Permanently")}
          destructive
          onClick={run(() =>
            showConfirmDialog(
              `delete:${asset.id}`,
              "Delete this capture permanently?",
              "This cannot be undone.",
              "Delete Permanently",
              undefined,
              true,
            ),
          )}
        />
      </div>
    ),
    [
      assetAvailability,
      closeMenu,
      gifConversionIds,
      menuPos,
      menuStyle,
      restoreMissing,
      run,
      showConfirmDialog,
      showingTrash,
      startGifConversion,
    ],
  );

  const [mediaImportBusy,setMediaImportBusy]=useState(false);
  const mediaImporting=useRef(false);
  const [mediaDrop,setMediaDrop]=useState(false);
  const importMedia=useCallback(async(paths?:string[])=>{
    if(mediaImporting.current||textNavigationLock.current||libraryStatus?.availability!=="ready")return;
    mediaImporting.current=true;setMediaImportBusy(true);
    try{
      const result=await api.importMedia(paths);
      if (result.failed) showLocalNotice(fmt("Imported %d files; %d could not be imported.", result.ids.length, result.failed), "exclamationmark.triangle");
      else if (result.ids.length) showLocalNotice(fmt("Imported %d files.", result.ids.length));
      if(result.ids.length&&!textNavigationLock.current){
        queryRef.current="";showingTrashRef.current=false;
        setQuery("");setSection("library");setDestination("captures");
        setKindFilter("all");setFavoritesOnly(false);setTagFilter(null);setSelection(new Set());
        gridScrollRef.current?.scrollTo({top:0});
      }
      await refresh();
    }
    catch{showLocalNotice(t("Could not import these files. Choose supported local images or videos."),"exclamationmark.triangle");}
    finally{mediaImporting.current=false;setMediaImportBusy(false);}
  },[libraryStatus?.availability,refresh,showLocalNotice]);
  const pasteImage=useCallback(async()=>{
    if(mediaImporting.current||textNavigationLock.current||libraryStatus?.availability!=="ready")return;
    mediaImporting.current=true;setMediaImportBusy(true);
    try{
      await api.pasteClipboardImage();
      if(!textNavigationLock.current){
        queryRef.current="";showingTrashRef.current=false;
        setQuery("");setSection("library");setDestination("captures");
        setKindFilter("all");setFavoritesOnly(false);setTagFilter(null);setSelection(new Set());
        gridScrollRef.current?.scrollTo({top:0});
      }
      showLocalNotice(t("Clipboard image added to Library."));
      await refresh();
    }catch{showLocalNotice(t("Could not paste an image from the clipboard."),"exclamationmark.triangle");}
    finally{mediaImporting.current=false;setMediaImportBusy(false);}
  },[libraryStatus?.availability,refresh,showLocalNotice]);
  useEffect(()=>{
    if(destination!=="captures"||showingTrash)return;
    const onKeyDown=(event:KeyboardEvent)=>{
      if(event.key.toLowerCase()!=="v"||!(event.metaKey||event.ctrlKey)||event.altKey||event.shiftKey)return;
      const target=event.target;
      if(target instanceof Element && target.closest("input, textarea, [contenteditable], [role='textbox']"))return;
      event.preventDefault();
      void pasteImage();
    };
    window.addEventListener("keydown",onKeyDown);
    return()=>window.removeEventListener("keydown",onKeyDown);
  },[destination,showingTrash,pasteImage]);
  useEffect(()=>{
    let disposed=false;let stop:(()=>void)|undefined;
    void getCurrentWebview().onDragDropEvent(event=>{
      if(disposed)return;
      const type=event.payload.type;
      setMediaDrop(type==="enter"||type==="over");
      if(type==="drop")void importMedia(event.payload.paths);
    }).then(unlisten=>{if(disposed)unlisten();else stop=unlisten;}).catch(()=>{});
    return()=>{disposed=true;stop?.();};
  },[importMedia]);

  const { targetTag, cancel: cancelTagDrag, rootProps: tagDragProps } = useLibraryTagDrag(
    destination === "captures" && !showingTrash && allTags.length > 0 &&
      !batchBusy && !exportBusy && !batchTagIds && !mediaDrop,
    (id) => {
      if (!visibleAssetIds.has(id)) return [];
      return selection.has(id) ? selectionIds : [id];
    },
    (ids, tag) => {
      if (!ids.every((id) => visibleAssetIds.has(id))) {
        setError({ message: "The selection changed. Select the captures again.", recovery: null });
        return;
      }
      void editAssetTags(ids, tag, "addExisting")
        .then(() => showLocalNotice(t("Saved")))
        .catch((reason) => setError({
          message: reason === "This tag no longer exists." ? reason : "Couldn't complete this action",
          recovery: null,
        }));
    },
  );
  useLayoutEffect(() => {
    cancelTagDrag();
  }, [cancelTagDrag, section, destination, query, kindFilter, favoritesOnly, tagFilter]);

  return (
    <div
      className="library-root kiri-canvas-surface"
      {...tagDragProps}
      onPointerDownCapture={(event) => {
        // Rubber-band selection and some card actions prevent native blur.
        // Finish the focused editor when the pointer moves to another control.
        const focused = document.activeElement as HTMLElement | null;
        const editor = focused?.closest(".kiri-tag-editor");
        if (editor && !editor.contains(event.target as Node)) focused?.blur();
        tagDragProps.onPointerDownCapture(event);
      }}
    >
      {mediaDrop&&<div className="library-media-drop">{t("Drop images or videos to import")}</div>}
      <aside className="library-sidebar">
        <div className="library-sidebar__brand">
          <img src={brandIcon} alt="" />
          <strong>kiri</strong>
        </div>
      <SegmentedPicker
        options={[
          { label: t("Library"), icon: "square.grid.3x3.fill" },
          { label: t("Text History"), icon: "text.viewfinder" },
          { label: t("QR Favorites"), icon: "qrcode" },
          { label: t("Trash"), icon: "trash" },
          { label: t("Settings"), icon: "slider.horizontal.3", notification: updater.hasUpdate ? t("Update available") : undefined },
        ]}
        value={destination === "settings" ? 4 : destination === "qr" ? 2 : destination === "text" ? 1 : section === "library" ? 0 : 3}
        disabled={textNavigationLocked}
        onChange={(index) => {
          if (textNavigationLock.current) return;
          clearSelection();
          setMenuFor(null);
          if (index === 4) {
            setDestination("settings");
            return;
          }
          if (index === 1) { setDestination("text"); return; }
          if (index === 2) { setDestination("qr"); return; }
          setDestination("captures");
          setSection(index === 0 ? "library" : "trash");
          setKindFilter("all");
          setFavoritesOnly(false);
          setTagFilter(null);
        }}
      />
      </aside>
      <div className="library-workspace">
      <header className={`library-control-panel${destination === "settings" ? " library-control-panel--settings" : destination === "text" || destination === "qr" ? " library-control-panel--records" : ""}`}>
        <div className={`library-control-panel__primary${showCaptureSearch ? " library-control-panel__primary--search" : ""}`}>
          <div className="library-control-panel__heading">
            <div className="library-control-panel__titles">
              <h1 id="library-page-title" className="library-control-panel__title">
                {destination === "settings"
                  ? t("Settings")
                  : destination === "qr" ? t("QR Favorites")
                  : destination === "text" ? t("Text History")
                  : showingTrash
                    ? t("Trash")
                    : t("Library")}
              </h1>
              {destination === "captures" && <span className="library-control-panel__subtitle">
                {libraryUnavailable
                    ? t("Unavailable")
                    : libraryMigrating
                      ? t("Moving…")
                      : loadingAssets
                        ? t("Loading Library…")
                        : plural(assets.length, {
                            one: "%d capture",
                            few: "%d captures.few",
                            many: "%d captures",
                            other: "%d captures",
                          })}
              </span>}
            </div>

            {showCaptureSearch && (
              <div className="kiri-library-search">
                <KiriIcon name="magnifyingglass" size={14} />
                <input
                  ref={searchInputRef}
                  type="search"
                  value={query}
                  aria-label={t("Search captures")}
                  placeholder={t("Search captures")}
                  onChange={(event) => setQuery(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === "Escape" && query) {
                      event.stopPropagation();
                      if (event.nativeEvent.isComposing || event.keyCode === 229) return;
                      event.preventDefault();
                      setQuery("");
                    }
                  }}
                />
                {query && (
                  <button
                    type="button"
                    className="kiri-search-clear"
                    aria-label={t("Clear Search")}
                    title={t("Clear Search")}
                    onClick={() => {
                      setQuery("");
                      searchInputRef.current?.focus();
                    }}
                  >
                    <KiriIcon name="xmark" size={10} />
                  </button>
                )}
              </div>
            )}
          </div>

          <div className="library-control-panel__actions">
            {destination === "captures" && libraryStatus?.availability === "ready" && <>
              <button type="button" className="kiri-button kiri-button--secondary"
                aria-pressed={selectionMode || selectionIds.length > 0}
                disabled={batchBusy || exportBusy || (!selectionMode && selectionIds.length === 0 && filteredAssets.length === 0)}
                onClick={() => {
                  closeMenu();
                  if (selectionMode || selectionIds.length > 0) clearSelection();
                  else setSelectionMode(true);
                }}>
                <KiriIcon name="checkmark" size={15} />
                {t(selectionMode || selectionIds.length > 0 ? "Cancel" : "Select captures")}
              </button>
              {(selectionMode || selectionIds.length > 0) && <button type="button"
                className="kiri-button kiri-button--secondary" disabled={batchBusy || exportBusy || filteredAssets.length === 0}
                onClick={() => setSelection(new Set(visibleAssetIds))}>{t("Select All")}</button>}
            </>}
            {destination==="captures"&&!showingTrash&&<button type="button" className="kiri-button kiri-button--secondary" disabled={mediaImportBusy||libraryStatus?.availability!=="ready"} title={t("Import local images or videos")} onClick={()=>void importMedia()}><ImagePlus size={15}/>{t(mediaImportBusy?"Importing…":"Import media")}</button>}
            {destination==="captures"&&!showingTrash&&<button type="button" className="kiri-button kiri-button--secondary" disabled={mediaImportBusy||libraryStatus?.availability!=="ready"} title={t("Paste Image (Cmd/Ctrl+V)")} onClick={()=>void pasteImage()}><KiriIcon name="doc.on.doc" size={15}/>{t("Paste Image")}</button>}
            {destination === "captures" && showingTrash && assets.length > 0 && (
              <button
                type="button"
                className="kiri-button kiri-button--secondary library-empty-trash"
                disabled={batchBusy || exportBusy || libraryStatus?.availability !== "ready"}
                onClick={() => { closeMenu(); setEmptyTrashOpen(true); }}
              >
                <KiriIcon name="trash.fill" size={15} />
                {t("Empty Trash")}
              </button>
            )}

          </div>
        </div>

        {showCaptureSearch && (
          <div className="library-control-panel__filter-rail">
            <FilterBar
              kind={kindFilter}
              favoritesOnly={favoritesOnly}
              tagFilter={tagFilter}
              allTags={allTags}
              onChangeKind={setKindFilter}
              onToggleFavorites={() => setFavoritesOnly((value) => !value)}
              onToggleTag={(tag) => setTagFilter((current) => (current && libraryTagKey(current) === libraryTagKey(tag) ? null : tag))}
              tagDropTarget={targetTag}
            />

          </div>
        )}
      </header>

      {destination === "captures" ? (
        <>
      {libraryUnavailable ? (
        <LibraryUnavailableState
          status={libraryStatus}
          busy={libraryRecoveryBusy}
          onRetry={() => void runLibraryRecovery(api.retryLibrary)}
          onLocate={() => void runLibraryRecovery(api.locateLibrary)}
        />
      ) : libraryMigrating ? (
        <LibraryStatusState title={t("Moving Library…")} />
      ) : (
        <>
      {!showingTrash && pendingRecordingCount > 0 && (
        <div className="library-recovery-banner" role="status">
          <span>
            {fmt(
              pendingRecordingCount === 1
                ? "%d recording is waiting to save"
                : "%d recordings are waiting to save",
              pendingRecordingCount,
            )}
          </span>
          <button
            type="button"
            className="kiri-button kiri-button--secondary"
            disabled={pendingRetryBusy}
            onClick={() => void retryPendingRecordings().catch(() => {})}
          >
            {t("Retry")}
          </button>
        </div>
      )}
      {(exportFailures.length > 0 || exportError) && <div className="library-recovery-banner" role="alert">
        <div>
          <strong>{t("Some selected files could not be exported.")}</strong>
          {exportFailures.length > 0 && <ul>{exportFailures.map((name) => <li key={name}>{name}</li>)}</ul>}
        </div>
        <button type="button" className="kiri-button kiri-button--secondary" onClick={() => { setExportFailures([]); setExportError(false); }}>{t("Close")}</button>
      </div>}
      {/* Grid */}
      {selectionIds.length > 0 && (
        <BatchActionBar
          count={selectionIds.length}
          showingTrash={showingTrash}
          allFavorites={selectionIds.length > 0 && selectionIds.every((id) => assets.find((a) => a.id === id)?.isFavorite)}
          busy={exportBusy || batchBusy}
          onExport={() => {
            if (batchMutationLock.current || exportBusy) return;
            batchMutationLock.current = true;
            setExportBusy(true); setExportFailures([]); setExportError(false);
            void api.exportSelectedAssets(selectionIds).then((result) => {
              if (!result) return;
              if (result.exported > 0) showLocalNotice(t("Exported {n} files").replace("{n}", String(result.exported)));
              setExportFailures(result.failed);
              const failed = new Set(result.failed);
              setSelection(new Set(assets.filter((asset) => failed.has(asset.filename)).map((asset) => asset.id)));
            }).catch(() => setExportError(true)).finally(() => {
              batchMutationLock.current = false;
              setExportBusy(false);
            });
          }}
          onManageTags={() => {
            if (batchMutationLock.current) return;
            closeMenu();
            setBatchTagIds(new Set(selectionIds));
          }}
          onRestore={() => {
            void performBatch(() => api.batchRestore(selectionIds), t("Restored to Library"), "Couldn't complete this action");
          }}
          onDelete={() =>
            showConfirmDialog(
              "batchDelete",
              "Delete these captures permanently?",
              "This cannot be undone.",
              "Delete Permanently (N)",
              selectionIds,
              true,
            )
          }
          onMoveToTrash={() => {
            void performBatch(() => api.batchMoveToTrash(selectionIds), t("Moved to Trash"), "Couldn't move these captures to Trash.");
          }}
          onToggleFavorite={() => {
            const allFav = selectionIds.every((id) => assets.find((a) => a.id === id)?.isFavorite);
            void performBatch(async () => {
              await api.batchSetFavorite(selectionIds, !allFav);
              confirmFavorites(selectionIds, !allFav);
            },
              t(allFav ? "Remove from Favorites" : "Add to Favorites"), "Couldn't complete this action");
          }}
          onClear={clearSelection}
        />
      )}
      {loadingAssets ? (
        <div style={{ flex: 1, display: "flex", alignItems: "center", justifyContent: "center", color: "var(--kiri-secondary-label)" }}>
          {t("Loading Library…")}
        </div>
      ) : isEmpty ? (
        <EmptyState
          isTrashEmpty={isEmpty && showingTrash}
          shortcutStatus={shortcutStatus}
        />
      ) : isFilterEmpty ? (
        <div
          style={{
            flex: 1,
            display: "flex",
            alignItems: "center",
            justifyContent: "center",
            flexDirection: "column",
            gap: 6,
            color: "var(--kiri-secondary-label)",
            fontSize: 12.5,
          }}
        >
          {t("No captures match this filter")}
        </div>
      ) : (
        <div
          ref={gridScrollRef}
          style={{
            flex: 1,
            overflowY: "auto",
            overflowX: "hidden",
            padding: "8px var(--kiri-space-page) 24px",
            position: "relative",
            touchAction: "none",
            cursor: band ? "crosshair" : undefined,
          }}
          onPointerDown={bandPointerDown}
          onPointerMove={bandPointerMove}
          onPointerUp={bandPointerUp}
          onPointerCancel={bandPointerCancel}
          onLostPointerCapture={bandPointerCancel}
        >
          {/* Rubber-band selection rectangle */}
          {bandRect && (
            <div
              style={{
                position: "absolute",
                left: bandRect.x,
                top: bandRect.y,
                width: bandRect.w,
                height: bandRect.h,
                boxSizing: "border-box",
                background: "rgba(0,0,0,0.08)",
                border: "1px solid rgba(0,0,0,0.62)",
                borderRadius: 6,
                pointerEvents: "none",
                zIndex: 5,
              }}
            />
          )}
          {groupByDay(visibleEntries).map((group) => (
            <div key={group.key} style={{ marginBottom: 22 }}>
              <div
                style={{
                  display: "flex",
                  alignItems: "center",
                  gap: 8,
                  marginBottom: 10,
                  paddingTop: 12,
                }}
              >
                <div
                  style={{
                    width: 5,
                    height: 5,
                    borderRadius: "50%",
                    background: "var(--kiri-accent)",
                  }}
                />
                <span
                  style={{
                    fontSize: 14,
                    fontWeight: 650,
                    color: "var(--kiri-label)",
                  }}
                >
                  {group.label}
                </span>
                <span
                  style={{
                    fontSize: 12.5,
                    fontWeight: 600,
                    color: "var(--kiri-secondary-label)",
                    background: "var(--kiri-group-fill)",
                    borderRadius: 8,
                    padding: "1px 7px",
                  }}
                >
                  {group.assets.length}
                </span>
              </div>
              <div style={gridStyle}>
                {group.assets.map((asset) => !("filename" in asset) ? (
                  <RecordingSaveCard key={`saving-${asset.id}`} job={asset} />
                ) : (
                  <AssetCard
                    key={asset.id}
                    asset={asset}
                    availability={assetAvailability[asset.id]}
                    thumbnailRevision={thumbnailRevisions[asset.id] ?? 0}
                    menuOpen={menuFor === asset.id}
                    onMenu={(x, y, trigger, focusFirst) => openMenu(asset.id, x, y, trigger, focusFirst)}
                    menu={menuFor === asset.id ? itemMenu(asset) : null}
                    selected={selection.has(asset.id)}
                    selectionActive={selectionMode || selectionIds.length > 0}
                    selectionBusy={batchBusy || exportBusy}
                    onToggleSelection={() => toggleSelection(asset.id)}
                    registerRef={(el) => {
                      if (el) cardElsRef.current.set(asset.id, el);
                      else cardElsRef.current.delete(asset.id);
                    }}
                    onAvailability={(availability) => {
                      if ((thumbnailRevisionsRef.current[asset.id] ?? 0) !==
                          (thumbnailRevisions[asset.id] ?? 0)) return;
                      setAssetAvailability((current) => ({
                        ...current,
                        [asset.id]: availability,
                      }));
                      if (availability === "libraryUnavailable") {
                        void refresh().catch(() => {});
                      }
                    }}
                    onRestoreMissing={() => restoreMissing(asset.id)}
                    onCopy={() => void copyCapture(asset.id)}
                    onFavoriteChanged={(isFavorite) => confirmFavorites([asset.id], isFavorite)}
                    tagEdit={tagEdits[asset.id] ?? idleTagEdit}
                    onTagEditChange={(state) => setTagEdit(asset.id, state)}
                    onEditTag={(edit, draft) => void editAssetTag(asset, edit, draft)}
                    onActionError={(message) => setError({ message, recovery: null })}
                    onOpen={() =>
                      assetAvailability[asset.id] === undefined ||
                      assetAvailability[asset.id] === "ready"
                        ? void (asset.kind === "image"
                            ? (asset.ocrText != null ? api.openAsset(asset.id) : api.openEditor(asset.id))
                            : api.openAsset(asset.id)
                          ).catch(() => {})
                        : undefined
                    }
                  />
                ))}
              </div>
            </div>
          ))}
        </div>
      )}
        </>
      )}
        </>
      ) : destination === "qr" ? (
        <QrFavorites />
      ) : destination === "text" ? (
        <TextHistory onNavigationLockChange={onTextNavigationLockChange} onNotice={showLocalNotice} />
      ) : (
        <React.Suspense
          fallback={
            <div
              role="status"
              style={{
                flex: 1,
                display: "grid",
                placeItems: "center",
                color: "var(--kiri-secondary-label)",
                fontSize: 12.5,
              }}
            >
              {t("Loading Settings…")}
            </div>
          }
        >
          <SettingsView updater={updater} />
        </React.Suspense>
      )}

      {emptyTrashOpen && <EmptyTrashDialog
        onClose={() => setEmptyTrashOpen(false)}
        onConfirm={async () => {
          await api.emptyTrash();
          clearSelection();
          await refresh();
        }}
      />}
      {batchTagIds && <LibraryTagDialog
        count={batchTagIds.size}
        canEdit={[...batchTagIds].every((id) => visibleAssetIds.has(id) && !tagEdits[id]?.busy)}
        existingTags={allTags}
        removableTags={collectLibraryTags(filteredAssets.filter((asset) => batchTagIds.has(asset.id)))}
        currentTag={tagFilter}
        onEdit={async (tag, action) => {
          await editAssetTags([...batchTagIds], tag, action);
          showLocalNotice(t("Saved"));
        }}
        onClose={() => setBatchTagIds(null)}
      />}
      {ocrAsset && <OcrDialog key={ocrAsset.id} asset={ocrAsset} onClose={() => setOcrAsset(null)} />}

      {/* Local operation feedback floats above content without shifting it. */}
      {(gifConversionIds.size > 0 || notice) && (
        <div
          className="library-toast"
          key={gifConversionIds.size > 0 ? "gif-progress" : notice?.id}
          role={gifConversionIds.size === 0 && notice?.symbol?.startsWith("exclamationmark") ? "alert" : "status"}
          aria-atomic="true"
          style={{ bottom: 24 }}
        >
          {gifConversionIds.size > 0 ? (
            <>
              <span
                aria-hidden="true"
                style={{
                  width: 12,
                  height: 12,
                  borderRadius: "50%",
                  border: "1.5px solid var(--kiri-surface-border)",
                  borderTopColor: "var(--kiri-label)",
                  animation: "kiri-library-spin 0.75s linear infinite",
                }}
              />
              <span>{gifConversionLabel(activeGifConversions[0])}
                {activeGifConversions.length > 1 && ` · ${activeGifConversions.length}`}</span>
              {activeGifConversions.length === 1 && activeGifConversions[0].progress != null && (
                <progress aria-label={t("Creating GIF…")} max={1} value={activeGifConversions[0].progress}
                  style={{ width: 80, height: 4, accentColor: "var(--kiri-label)" }} />
              )}
              <button type="button" className="kiri-button kiri-button--secondary"
                style={{ pointerEvents: "auto", flexShrink: 0 }}
                disabled={activeGifConversions.every((job) => job.phase === "saving" || job.phase === "cancelling")}
                onClick={() => activeGifConversions.filter((job) => job.phase !== "saving" && job.phase !== "cancelling")
                  .forEach((job) => cancelGifConversion(job.id))}>
                {t(activeGifConversions.every((job) => job.phase === "cancelling") ? "Cancelling…" :
                  activeGifConversions.length > 1 ? "Cancel all" : "Cancel")}
              </button>
            </>
          ) : (
            <>
              {notice?.symbol && <KiriIcon name={notice.symbol as never} size={13} />}
              <span>{notice && t(notice.title)}</span>
            </>
          )}
        </div>
      )}

      {Object.values(gifConversions).some((job) => job.error) && (
        <div className="library-gif-errors">
          {Object.values(gifConversions).filter((job) => job.error).map((job) => (
            <div key={job.id} className="library-gif-error" role="alert">
              <strong>{t("Could not create GIF")}</strong>
              <span>{assets.find((asset) => asset.id === job.id)?.title ||
                assets.find((asset) => asset.id === job.id)?.filename}</span>
              <p>{job.error}</p>
              <div>
                <button type="button" className="kiri-button kiri-button--secondary" onClick={() => startGifConversion(job.id)}>{t("Retry")}</button>
                <button type="button" className="kiri-button kiri-button--secondary" onClick={() => setGifConversions((current) => {
                  const next = { ...current }; delete next[job.id]; return next;
                })}>{t("Close")}</button>
              </div>
            </div>
          ))}
        </div>
      )}

      {/* Error banner */}
      {error && (
        <div
          style={{
            position: "absolute",
            left: "50%",
            top: 96,
            transform: "translateX(-50%)",
            background: "var(--kiri-elevated)",
            border: "1px solid var(--kiri-surface-border)",
            borderRadius: 13,
            padding: "10px 16px",
            display: "flex",
            gap: 12,
            alignItems: "center",
            boxShadow: "none",
            maxWidth: "min(560px, calc(100% - 48px))",
            boxSizing: "border-box",
            zIndex: 20,
          }}
        >
          {/* Error message: pure i18n keys translate; dynamically-composed
              errors (key + suffix) fall back to the raw text via t(). */}
          <span
            style={{
              color: "var(--kiri-label)",
              fontSize: 12.5,
              flex: "1 1 auto",
              minWidth: 0,
              lineHeight: 1.35,
            }}
          >
            {t(error.message)}
          </span>
          {error.recovery && (
            <button
              type="button"
              className="kiri-primary-button"
              style={{ minHeight: 30, flexShrink: 0, whiteSpace: "nowrap" }}
              disabled={screenshotAuthorizationBusy}
              onClick={() => {
                if (error.recovery === "authorizeScreenshot") {
                  setScreenshotAuthorizationBusy(true);
                  void api.authorizeScreenshot()
                    .then(() => {
                      setError(null);
                      showLocalNotice("Screenshot access is ready. Try Capture again.");
                    })
                    .catch(() => {})
                    .finally(() => setScreenshotAuthorizationBusy(false));
                  return;
                }
                if (error.recovery === "quitKiri") void api.quitApp().catch(() => {});
                else void api.openSettings(error.recovery!).catch(() => {});
                setError(null);
              }}
            >
              {screenshotAuthorizationBusy ? t("Requesting…") : recoveryLabel(error.recovery)}
            </button>
          )}
          <button
            type="button"
            className="kiri-icon-button kiri-inline-dismiss"
            aria-label={t("Close")}
            title={t("Close")}
            style={{
              flexShrink: 0,
            }}
            onClick={() => setError(null)}
          >
            <KiriIcon name="xmark" size={11} />
          </button>
        </div>
      )}

      </div>
    </div>
  );
}

function LibraryStatusState(props: { title: string; children?: React.ReactNode }) {
  return (
    <div className="library-status-state" role="status">
      <strong>{props.title}</strong>
      {props.children}
    </div>
  );
}

function LibraryUnavailableState(props: {
  status: LibraryStatusDto | null;
  busy: boolean;
  onRetry(): void;
  onLocate(): void;
}) {
  const locationLabel = props.status?.isDefault
    ? t("Default")
    : props.status?.locationLabel;
  return (
    <LibraryStatusState title={t("Library unavailable")}>
      {locationLabel && <span>{locationLabel}</span>}
      <div className="library-status-state__actions">
        <button
          type="button"
          className="kiri-button kiri-button--secondary"
          disabled={props.busy}
          onClick={props.onRetry}
        >
          {t("Retry")}
        </button>
        <button
          type="button"
          className="kiri-button kiri-button--secondary"
          disabled={props.busy}
          onClick={props.onLocate}
        >
          {t("Locate…")}
        </button>
      </div>
    </LibraryStatusState>
  );
}

function recoveryLabel(recovery: string): string {
  switch (recovery) {
    case "openSettings":
      return t("Open Settings");
    case "quitKiri":
      return t("Quit Kiri");
    case "openInputMonitoringSettings":
      return t("Open Input Monitoring Settings");
    case "openMicrophoneSettings":
      return t("Open Microphone Settings");
    case "authorizeScreenshot":
      return t("Request Access");
    default:
      return recovery;
  }
}

function RecordingSaveCard({ job }: { job: RecordingSaveJob }) {
  const duration = job.duration != null && Number.isFinite(job.duration) && job.duration >= 0
    ? `${Math.floor(job.duration / 60)}:${String(Math.floor(job.duration % 60)).padStart(2, "0")}`
    : null;
  return (
    <div className="library-recording-save" data-saving-job={job.id} role="status" aria-busy="true">
      <div className="library-recording-save__preview">
        <KiriIcon name="video.fill" size={26} />
        <div className="library-recording-save__status">
          <span className="library-recording-save__spinner" aria-hidden="true" />
          <span>{t("Saving Recording…")}</span>
        </div>
        <span className="library-recording-save__detail">
          {t(job.kind === "gif" ? "GIF" : "Video")}{duration && ` · ${duration}`}
        </span>
      </div>
      <div className="library-recording-save__footer">
        <span>{new Date(job.createdAt).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })}</span>
        {job.pixelWidth > 0 && job.pixelHeight > 0 && <span>{job.pixelWidth}×{job.pixelHeight}</span>}
      </div>
    </div>
  );
}

function formatFileSize(bytes: number | null): string | null {
  if (bytes == null || !Number.isFinite(bytes) || bytes < 0) return null;
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  if (Math.round(value * 10) / 10 >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  return `${value.toLocaleString(undefined, { maximumFractionDigits: unit === 0 ? 0 : 1 })} ${t(units[unit])}`;
}

function AssetCard(props: {
  asset: AssetDto;
  availability?: AssetAvailability;
  thumbnailRevision: number;
  menuOpen: boolean;
  onMenu(x: number, y: number, trigger?: HTMLButtonElement, focusFirst?: boolean): void;
  menu: React.ReactNode;
  onOpen(): void;
  selected: boolean;
  selectionActive: boolean;
  selectionBusy?: boolean;
  onToggleSelection?(): void;
  registerRef(el: HTMLDivElement | null): void;
  onAvailability(availability: AssetAvailability): void;
  onRestoreMissing(): Promise<void>;
  onCopy(): void;
  onFavoriteChanged(isFavorite: boolean): void;
  tagEdit: TagEditState;
  onTagEditChange(state?: TagEditState): void;
  onEditTag(edit: AssetTagEdit, draft: TagDraft | null): void;
  onActionError(message: string): void;
}) {
  const {
    asset,
    availability,
    thumbnailRevision,
    menuOpen,
    onMenu,
    menu,
    onOpen,
    selected,
    selectionActive,
    selectionBusy = false,
    onToggleSelection,
    registerRef,
    onAvailability,
    onRestoreMissing,
    onCopy,
    onFavoriteChanged,
    tagEdit,
    onTagEditChange,
    onEditTag,
    onActionError,
  } = props;
  const fileSize = formatFileSize(asset.fileSize);
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  const [editingTitle, setEditingTitle] = useState(false);
  const previewRef = useRef<HTMLDivElement>(null);
  const [previewVisible, setPreviewVisible] = useState(false);
  const [previewRetry, setPreviewRetry] = useState(0);
  const [previewFailed, setPreviewFailed] = useState(false);
  const [previewBusy, setPreviewBusy] = useState(false);
  const [restoreBusy, setRestoreBusy] = useState(false);
  const [favoriteBusy, setFavoriteBusy] = useState(false);
  const favoriteMutationLock = useRef(false);
  const previewKey = `${asset.id}:${thumbnailRevision}`;
  const previewKeyRef = useRef<string | null>(previewKey);
  const previewRequestRef = useRef(0);
  previewKeyRef.current = previewKey;

  useEffect(() => {
    previewKeyRef.current = previewKey;
    setPreviewFailed(false);
    setPreviewBusy(false);
    return () => {
      previewKeyRef.current = null;
      previewRequestRef.current += 1;
    };
  }, [previewKey]);

  const checkAvailability = async (mediaFailed = false) => {
    if (previewKeyRef.current !== previewKey) return;
    const request = ++previewRequestRef.current;
    const isCurrent = () => previewKeyRef.current === previewKey &&
      previewRequestRef.current === request;
    if (!mediaFailed) setPreviewBusy(true);
    try {
      const next = (await api.getAssetAvailability(asset.id)).status;
      if (!isCurrent()) return;
      onAvailability(next);
      setPreviewFailed(mediaFailed && next === "ready");
      if (!mediaFailed && next === "ready") {
        setPreviewRetry((revision) => revision + 1);
      }
    } catch {
      if (isCurrent()) setPreviewFailed(true);
    } finally {
      if (isCurrent()) setPreviewBusy(false);
    }
  };

  const retryPreview = () => {
    if (!previewBusy) void checkAvailability();
  };

  const restoreAsset = async () => {
    if (restoreBusy) return;
    setRestoreBusy(true);
    try {
      await onRestoreMissing();
    } finally {
      setRestoreBusy(false);
    }
  };

  // Keep only previews near the viewport mounted. Native lazy-loading delays
  // the first decode, but does not release images after the user scrolls past
  // them; unmounting does, while the fixed-height card preserves layout.
  useEffect(() => {
    const preview = previewRef.current;
    if (!preview || typeof IntersectionObserver === "undefined") {
      setPreviewVisible(true);
      return;
    }
    const observer = new IntersectionObserver(
      ([entry]) => setPreviewVisible(entry.isIntersecting),
      { rootMargin: "400px 0px" },
    );
    observer.observe(preview);
    return () => observer.disconnect();
  }, []);
  const lastOpenAtRef = useRef(0);
  const highlighted = hovered || focused;
  const interaction = getLibraryCardInteraction({
    selectionActive,
    selected,
    menuOpen,
    editingTitle,
    highlighted,
  });
  const primaryAction = asset.ocrText != null
    ? { icon: "eye" as const, title: "View", opensEditor: false }
    : getLibraryCardPrimaryAction(asset.kind);
  const openCard = () => {
    if (!interaction.opensOnClick) return;
    const now = Date.now();
    if (now - lastOpenAtRef.current < 500) return;
    lastOpenAtRef.current = now;
    onOpen();
  };
  const handleClick = (event: React.MouseEvent) => {
    if (event.defaultPrevented ||
        (event.target as HTMLElement | null)?.closest?.("button,input,textarea,select,a,[contenteditable]")) return;
    if (selectionActive) {
      if (!selectionBusy) onToggleSelection?.();
      return;
    }
    openCard();
  };
  const [titleDraft, setTitleDraft] = useState(asset.title ?? "");
  const titleFinished = useRef(false);
  const renameBusy = useRef(false);
  const { draft: tagDraft, busy: tagBusy, error: tagError } = tagEdit;
  const tagInputRef = useRef<HTMLInputElement>(null);
  const focusTagInput = useRef(false);
  const tagComposing = useRef(false);

  const beginTagEdit = useCallback((from: string | null) => {
    if (tagBusy || selectionBusy) return;
    if (tagDraft) {
      tagInputRef.current?.focus();
      return;
    }
    focusTagInput.current = true;
    onTagEditChange({ ...idleTagEdit, draft: { from, value: from ?? "" } });
  }, [onTagEditChange, selectionBusy, tagBusy, tagDraft]);

  useLayoutEffect(() => {
    if (!tagDraft || !focusTagInput.current) return;
    focusTagInput.current = false;
    tagInputRef.current?.focus();
    if (tagDraft.from !== null) tagInputRef.current?.select();
  }, [tagDraft]);

  const commitTagDraft = () => {
    if (!tagDraft || tagBusy || selectionBusy || tagComposing.current) return;
    const draft = { ...tagDraft, value: tagInputRef.current?.value ?? tagDraft.value };
    const name = draft.value.trim();
    if (draft.from === null) {
      if (name) onEditTag({ kind: "add", tag: name }, draft);
      else onTagEditChange();
    } else if (!name) {
      onTagEditChange({ ...idleTagEdit, draft, error: "Enter a tag name." });
    } else if (name === draft.from) {
      onTagEditChange();
    } else {
      onEditTag({ kind: "rename", from: draft.from, to: name }, draft);
    }
  };

  // "Rename" menu item dispatches a custom event to enter edit mode.
  useEffect(() => {
    const handler = () => {
      if (renameBusy.current) return;
      titleFinished.current = false;
      setTitleDraft(asset.title ?? "");
      setEditingTitle(true);
    };
    window.addEventListener(`kiri-rename:${asset.id}`, handler);
    return () => window.removeEventListener(`kiri-rename:${asset.id}`, handler);
  }, [asset.id, asset.title]);

  const finishTitle = () => {
    if (titleFinished.current) return;
    titleFinished.current = true;
    renameBusy.current = true;
    setEditingTitle(false);
    void api.renameAsset(asset.id, titleDraft.trim()).catch((error: unknown) => {
      const expected = ["Use a valid file name.", "A file with that name already exists.",
        "Renamed; the old file could not be removed.", "Renamed; disk synchronization failed.",
        "Wait for GIF conversion to finish before renaming."];
      onActionError(typeof error === "string" && expected.includes(error) ? error : "Couldn't rename this capture.");
    }).finally(() => { renameBusy.current = false; });
  };

  // "Add Tag" menu item opens the inline tag input.
  useEffect(() => {
    const handler = () => beginTagEdit(null);
    window.addEventListener(`kiri-addtag:${asset.id}`, handler);
    return () => window.removeEventListener(`kiri-addtag:${asset.id}`, handler);
  }, [asset.id, beginTagEdit]);
  const previewImageStyle: React.CSSProperties = {
    width: "100%",
    height: "100%",
    objectFit: "contain",
    padding: 8,
    boxSizing: "border-box",
    transform: highlighted ? "scale(1.018)" : "scale(1)",
    transition: "transform 0.22s cubic-bezier(0.2, 0.8, 0.2, 1)",
  };
  const toggleFavorite = async () => {
    if (favoriteMutationLock.current) return;
    favoriteMutationLock.current = true;
    setFavoriteBusy(true);
    try {
      await api.setFavorite(asset.id, !asset.isFavorite);
      onFavoriteChanged(!asset.isFavorite);
    } catch {
      onActionError("Couldn't update this item");
    } finally {
      favoriteMutationLock.current = false;
      setFavoriteBusy(false);
    }
  };

  const contentAvailable = availability === undefined || availability === "ready";
  return (
    <div
      ref={registerRef}
      className="library-asset-card"
      data-card={asset.id}
      role="article"
      tabIndex={0}
      aria-label={asset.title ?? asset.filename}
      onKeyDown={(event) => {
        const target = event.target as HTMLElement;
        if (target.closest("input,textarea,[contenteditable=true]")) return;
        if (canCopyCaptureOnKeyDown(event, {
          canCopy: () => contentAvailable,
          hasTextSelection: () => !!window.getSelection()?.toString(),
        })) {
          event.preventDefault();
          event.stopPropagation();
          if (!event.repeat) onCopy();
        } else if (target === event.currentTarget && (event.key === "Enter" || event.key === " ")) {
          event.preventDefault();
          if (selectionActive) { if (!selectionBusy) onToggleSelection?.(); }
          else if (contentAvailable) openCard();
        }
      }}
      onClick={handleClick}
      onContextMenu={(e) => {
        if ((e.target as HTMLElement).closest(".kiri-tag-editor")) return;
        // Right-click shows the localized action menu at the cursor
        // (same as ⋯), never the webview's system context menu.
        e.preventDefault();
        onMenu(e.clientX, e.clientY, undefined, e.button === 0 && !e.ctrlKey);
      }}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      onFocus={() => setFocused(true)}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setFocused(false);
      }}
      style={{
        position: "relative",
        background: "var(--kiri-card)",
        border: `1px solid ${selected ? "var(--kiri-accent-strong)" : highlighted ? "color-mix(in srgb, var(--kiri-label) 34%, var(--kiri-surface-border))" : "var(--kiri-surface-border)"}`,
        borderRadius: 10,
        padding: 8,
        transform: "none",
        boxShadow: selected ? "0 0 0 2px var(--kiri-accent-alpha-18)" : "none",
        transition: "transform 0.18s ease-out, box-shadow 0.18s ease-out, border-color 0.18s ease-out",
      }}
    >
      {selectionActive && <input type="checkbox" checked={selected} disabled={selectionBusy}
        aria-label={`${t("Select capture")}: ${asset.title ?? asset.filename}`}
        onClick={event => event.stopPropagation()}
        onChange={() => onToggleSelection?.()}
        style={{ position: "absolute", top: 10, right: 10, width: 18, height: 18, zIndex: 3, margin: 0, accentColor: "var(--kiri-accent)" }} />}
      <div
        ref={previewRef}
        style={{
          height: 154,
          borderRadius: 6,
          overflow: "hidden",
          background: "var(--kiri-group-fill)",
          border: "1px solid color-mix(in srgb, var(--kiri-surface-border) 72%, transparent)",
          display: "flex",
          alignItems: "center",
          justifyContent: "center",
        }}
      >
        {previewVisible && previewFailed ? (
          <div className="library-asset-unavailable">
            <span>{t("Preview unavailable")}</span>
            <button
              type="button"
              className="kiri-button kiri-button--secondary"
              disabled={previewBusy}
              onClick={(event) => {
                event.stopPropagation();
                void retryPreview();
              }}
              onDoubleClick={(event) => event.stopPropagation()}
            >
              {t("Retry")}
            </button>
          </div>
        ) : previewVisible && availability === "missing" ? (
          <div className="library-asset-unavailable">
            <span>{t("File missing")}</span>
            <button
              type="button"
              className="kiri-button kiri-button--secondary"
              disabled={restoreBusy}
              onClick={(event) => {
                event.stopPropagation();
                void restoreAsset();
              }}
              onDoubleClick={(event) => event.stopPropagation()}
            >
              {t("Restore File…")}
            </button>
          </div>
        ) : previewVisible && availability && availability !== "ready" ? (
          <div className="library-asset-unavailable">
            <span>
              {t(availability === "libraryUnavailable" ? "Library unavailable" : "Can't read this file")}
            </span>
            {availability !== "libraryUnavailable" && (
              <button
                type="button"
                className="kiri-button kiri-button--secondary"
                disabled={previewBusy}
                onClick={(event) => {
                  event.stopPropagation();
                  void retryPreview();
                }}
                onDoubleClick={(event) => event.stopPropagation()}
              >
                {t("Retry")}
              </button>
            )}
          </div>
        ) : previewVisible && (asset.kind === "image" ? (
          <img
            key={`${asset.id}:${thumbnailRevision}:${previewRetry}`}
            src={thumbnailUrl(asset.id, thumbnailRevision)}
            alt=""
            draggable={false}
            loading="lazy"
            decoding="async"
            onError={() => void checkAvailability(true)}
            // Scaled-to-fit keeps the whole capture visible; the neutral
            // stage and tighter height stop wide captures floating in a void.
            // never cropped.
            style={previewImageStyle}
          />
        ) : asset.kind === "video" ? (
          <div style={{ position: "relative", width: "100%", height: "100%" }}>
            <video
              key={`${asset.id}:${thumbnailRevision}:${previewRetry}`}
              src={mediaUrl(asset.id, true)}
              muted
              playsInline
              preload="metadata"
              onLoadedMetadata={(event) => {
                // Seeking a fraction past zero asks WebView2 to decode the
                // first frame without playing the video or downloading a helper.
                event.currentTarget.currentTime = 0.001;
              }}
              onError={() => void checkAvailability(true)}
              style={previewImageStyle}
            />
            <div style={{ position: "absolute", inset: 0, display: "flex", alignItems: "center", justifyContent: "center" }}>
              <svg width="34" height="34" viewBox="0 0 24 24">
                <circle cx="12" cy="12" r="11" fill="rgba(0,0,0,0.45)" />
                <path d="M10 8.5v7l6-3.5z" fill="#fff" />
              </svg>
            </div>
          </div>
        ) : (
          <div style={{ position: "relative", width: "100%", height: "100%" }}>
            <img
              key={`${asset.id}:${thumbnailRevision}:${previewRetry}`}
              src={thumbnailUrl(asset.id, thumbnailRevision)}
              alt=""
              draggable={false}
              loading="lazy"
              decoding="async"
              onError={() => void checkAvailability(true)}
              style={previewImageStyle}
            />
            <div style={{ position: "absolute", left: 8, bottom: 8, background: "rgba(0,0,0,0.6)", color: "#fff", borderRadius: 6, padding: "2px 6px", fontSize: 13, fontWeight: 600 }}>
              GIF
            </div>
          </div>
        ))}
      </div>
      <div style={{ display: "grid", gridTemplateColumns: "minmax(0, 1fr) auto", alignItems: "center", columnGap: 7, rowGap: 2, marginTop: 8, padding: "0 1px 1px", position: "relative" }}>
        {editingTitle ? (
          <input
            className="kiri-inline-rename-input"
            autoFocus
            value={titleDraft}
            onChange={(e) => setTitleDraft(e.target.value)}
            placeholder={t("Name")}
            onBlur={finishTitle}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing || e.keyCode === 229) return;
              if (e.key === "Enter") {
                e.preventDefault();
                finishTitle();
              } else if (e.key === "Escape") {
                titleFinished.current = true;
                setTitleDraft(asset.title ?? "");
                setEditingTitle(false);
              }
              e.stopPropagation();
            }}
            style={{
              flex: 1,
              minWidth: 0,
              height: 28,
              fontSize: 14,
              fontWeight: 600,
              color: "var(--kiri-label)",
              border: "1px solid var(--kiri-accent)",
              borderRadius: 9,
              background: "var(--kiri-group-fill)",
              padding: "0 10px",
              boxShadow: "0 0 0 3px var(--kiri-accent-alpha-18)",
              caretColor: "var(--kiri-accent)",
            }}
          />
        ) : (
          <div
            title={asset.title ?? asset.filename}
            onClick={(e) => {
              // Keep title gestures separate from opening the asset because
              // double-click edits the title inline.
              e.stopPropagation();
            }}
            onDoubleClick={(e) => {
              e.stopPropagation();
              if (renameBusy.current || !contentAvailable) return;
              titleFinished.current = false;
              setTitleDraft(asset.title ?? "");
              setEditingTitle(true);
            }}
            style={{
              flex: 1,
              minWidth: 0,
              display: "flex",
              flexDirection: "column",
              gap: 2,
              overflow: "hidden",
              cursor: "text",
            }}
          >
            <span
              style={{
                fontSize: 14,
                fontWeight: 700,
                color: asset.title ? "var(--kiri-label)" : "var(--kiri-secondary-label)",
                overflow: "hidden",
                textOverflow: "ellipsis",
                whiteSpace: "nowrap",
              }}
            >
              {asset.title ??
                new Date(asset.createdAt).toLocaleTimeString(undefined, {
                  hour: "2-digit",
                  minute: "2-digit",
                })}
            </span>
          </div>
        )}
        <div
          className="kiri-card-actions"
          data-visible={interaction.showsActions || undefined}
        >
          <button
            type="button"
            className="kiri-icon-button"
            title={t(primaryAction.title)}
            aria-label={t(primaryAction.title)}
            disabled={!contentAvailable}
            onMouseDown={(e) => e.preventDefault()}
            onClick={(e) => {
              e.stopPropagation();
              if (contentAvailable) {
                void (primaryAction.opensEditor
                  ? (asset.ocrText != null ? api.openAsset(asset.id) : api.openEditor(asset.id))
                  : api.openAsset(asset.id)
                ).catch(() => {});
              }
            }}
            onDoubleClick={(e) => {
              e.stopPropagation();
              if (contentAvailable) {
                void (primaryAction.opensEditor
                  ? (asset.ocrText != null ? api.openAsset(asset.id) : api.openEditor(asset.id))
                  : api.openAsset(asset.id)
                ).catch(() => {});
              }
            }}
            style={{
              width: 26,
              height: 26,
              borderRadius: 8,
              fontSize: 13,
              cursor: contentAvailable ? "pointer" : "default",
            }}
          >
            <KiriIcon name={primaryAction.icon} size={14} />
          </button>
          <button
            type="button"
            className="kiri-icon-button"
            title={t("Copy")}
            aria-label={t("Copy")}
            disabled={!contentAvailable}
            onMouseDown={(e) => e.preventDefault()}
            onClick={(e) => {
              e.stopPropagation();
              if (contentAvailable) onCopy();
            }}
            onDoubleClick={(e) => {
              // A rapid double-click on Copy must copy, not open the asset.
              e.stopPropagation();
              if (contentAvailable) onCopy();
            }}
            style={{
              width: 26,
              height: 26,
              borderRadius: 8,
              fontSize: 13,
              cursor: contentAvailable ? "pointer" : "default",
            }}
          >
            <KiriIcon name="doc.on.doc" size={14} />
          </button>
          <button
            type="button"
            className="kiri-icon-button kiri-card-favorite"
            title={asset.isFavorite ? t("Remove Favorite") : t("Favorite")}
            aria-label={asset.isFavorite ? t("Remove Favorite") : t("Favorite")}
            aria-pressed={asset.isFavorite}
            data-favorite={asset.isFavorite || undefined}
            disabled={favoriteBusy}
            aria-busy={favoriteBusy || undefined}
            onMouseDown={(e) => e.preventDefault()}
            onClick={(e) => {
              e.stopPropagation();
              void toggleFavorite();
            }}
            onDoubleClick={(e) => {
              // Click already handled the action; a double-click must not
              // submit a third mutation or open the asset.
              e.stopPropagation();
            }}
            style={{
              width: 26,
              height: 26,
              borderRadius: 8,
              fontSize: 13,
              cursor: "pointer",
            }}
          >
            <KiriIcon name={asset.isFavorite ? "star.fill" : "star"} size={15} />
          </button>
          <button
            type="button"
            className="kiri-icon-button"
            title={t("More Actions")}
            aria-label={t("More Actions")}
            aria-haspopup="menu"
            aria-expanded={menuOpen}
            aria-controls={`kiri-card-menu-${asset.id}`}
            onMouseDown={(e) => e.preventDefault()}
            onClick={(e) => {
              e.stopPropagation();
              const rect = e.currentTarget.getBoundingClientRect();
              // Anchor the menu below the ⋯ button; edge-flip handled in
              // menuStyle (left-aligned so a near-right flip stays sane).
              onMenu(rect.left, rect.bottom + 4, e.currentTarget, e.detail === 0);
            }}
            onDoubleClick={(e) => {
              e.stopPropagation();
            }}
            style={{
              width: 26,
              height: 26,
              borderRadius: 8,
              fontSize: 13,
              cursor: "pointer",
            }}
          >
            <KiriIcon name="ellipsis.circle" size={14} />
          </button>
        </div>
        <span
          title={`${asset.pixelWidth} × ${asset.pixelHeight} · ${t(asset.kind === "image" ? "Image" : asset.kind === "video" ? "Video" : "GIF")}${fileSize ? ` · ${t("File Size")}: ${fileSize}` : ""}`}
          style={{
            gridColumn: "1 / -1",
            overflow: "hidden",
            textOverflow: "ellipsis",
            fontSize: 13,
            fontWeight: 500,
            color: "var(--kiri-disabled-label)",
            letterSpacing: "0.01em",
            whiteSpace: "nowrap",
          }}
        >
          {asset.pixelWidth}×{asset.pixelHeight}{fileSize && ` · ${fileSize}`}
        </span>
        {menuOpen &&
          createPortal(
            // Keep viewport-anchored menus above neighboring cards and the
            // scroll container.
            menu,
            document.body,
          )}
      </div>
      <div className="kiri-card-tags">
        {asset.tags.map((tag) => (
          <span key={tag} className="kiri-card-tag">
            <button
              type="button"
              className="kiri-tag-rename-button"
              aria-label={`${t("Rename tag")}: ${tag}`}
              title={`${t("Rename tag")}: ${tag}`}
              disabled={tagBusy || selectionBusy}
              onClick={() => beginTagEdit(tag)}
            >
              <span>{tag}</span>
              <KiriIcon name="pencil.tip" size={11} />
            </button>
            <button
              type="button"
              className="kiri-tag-remove-button"
              aria-label={`${t("Remove tag")}: ${tag}`}
              title={t("Remove tag")}
              disabled={tagBusy || selectionBusy}
              onClick={(event) => {
                event.stopPropagation();
                onEditTag({ kind: "remove", tag }, tagDraft);
              }}
            >
              <KiriIcon name="xmark" size={10} />
            </button>
          </span>
        ))}
        {!tagDraft && (
          <button type="button" className="library-card-tags__add" disabled={tagBusy || selectionBusy}
            aria-label={t("Add tag…")} title={t("Add tag…")}
            onClick={(event) => { event.stopPropagation(); beginTagEdit(null); }}>
            <Plus size={13} aria-hidden="true" />
            {asset.tags.length === 0 && t("Add tag…")}
          </button>
        )}
        {tagDraft && (
          <div
            className="kiri-tag-editor"
            onClick={(event) => event.stopPropagation()}
            onBlur={(event) => {
              if (event.currentTarget.contains(event.relatedTarget)) return;
              // On a composition blur, keep the draft for explicit
              // confirmation instead of persisting a provisional candidate.
              if (!tagError && !tagComposing.current) commitTagDraft();
            }}
            onKeyDown={(event) => {
              event.stopPropagation();
              if (tagComposing.current || event.nativeEvent.isComposing || event.keyCode === 229) return;
              if (event.key === "Escape" && !tagBusy) {
                event.preventDefault();
                onTagEditChange();
              } else if (event.key === "Enter" && event.target === tagInputRef.current) {
                event.preventDefault();
                if (!event.repeat) commitTagDraft();
              }
            }}
          >
            <input
              ref={tagInputRef}
              className="kiri-tag-editor__input"
              value={tagDraft.value}
              readOnly={tagBusy || selectionBusy}
              aria-busy={tagBusy || undefined}
              aria-invalid={!!tagError || undefined}
              aria-describedby={tagError ? `kiri-tag-error-${asset.id}` : undefined}
              aria-label={t(tagDraft.from === null ? "Add tag…" : "Rename tag")}
              placeholder={t(tagDraft.from === null ? "Add tag…" : "Rename tag")}
              onFocus={() => { tagComposing.current = false; }}
              onChange={(event) => onTagEditChange({
                ...idleTagEdit,
                draft: { ...tagDraft, value: event.target.value },
              })}
              onCompositionStart={() => { tagComposing.current = true; }}
              onCompositionEnd={() => { tagComposing.current = false; }}
            />
            <button
              type="button"
              className="kiri-tag-editor__action"
              aria-label={t("Save")}
              title={t("Save")}
              disabled={tagBusy || selectionBusy}
              onMouseDown={(event) => event.preventDefault()}
              onClick={commitTagDraft}
            >
              <KiriIcon name="checkmark" size={14} />
            </button>
            <button
              type="button"
              className="kiri-tag-editor__action"
              aria-label={t("Cancel")}
              title={t("Cancel")}
              disabled={tagBusy || selectionBusy}
              onMouseDown={(event) => event.preventDefault()}
              onClick={() => onTagEditChange()}
            >
              <KiriIcon name="xmark" size={14} />
            </button>
          </div>
        )}
        {tagError && (
          <span id={`kiri-tag-error-${asset.id}`} className="kiri-tag-error" role="alert">
            {t(tagError)}
          </span>
        )}
      </div>
    </div>
  );
}

function MenuRow(props: {
  label: string;
  icon?: IconName;
  onClick(): void;
  destructive?: boolean;
  disabled?: boolean;
}) {
  return (
    <button
      type="button"
      className="kiri-menu-row"
      data-destructive={props.destructive || undefined}
      role="menuitem"
      onClick={(event) => {
        // Portaled menu events still follow the React component tree. Stop at
        // the row before its action closes/unmounts the menu; otherwise the
        // click reaches AssetCard and enters batch selection 220ms later.
        event.stopPropagation();
        props.onClick();
      }}
      onDoubleClick={(event) => event.stopPropagation()}
      disabled={props.disabled}
    >
      {props.icon && (
        <span
          style={{
            width: 15,
            display: "flex",
            justifyContent: "center",
            color: props.destructive ? "var(--kiri-coral)" : "var(--kiri-accent)",
            opacity: props.disabled ? 0.45 : 0.9,
            flexShrink: 0,
          }}
        >
          <KiriIcon name={props.icon} size={14} />
        </span>
      )}
      {props.label}
    </button>
  );
}

function FilterBar(props: {
  kind: "all" | "image" | "video" | "gif";
  favoritesOnly: boolean;
  tagFilter: string | null;
  allTags: string[];
  tagDropTarget: string | null;
  onChangeKind(kind: "all" | "image" | "video" | "gif"): void;
  onToggleFavorites(): void;
  onToggleTag(tag: string): void;
}) {
  const {
    kind,
    favoritesOnly,
    tagFilter,
    allTags,
    tagDropTarget,
    onChangeKind,
    onToggleFavorites,
    onToggleTag,
  } = props;
  const kinds: { value: "all" | "image" | "video" | "gif"; label: string; icon: IconName }[] = [
    { value: "all", label: t("All"), icon: "square.grid.3x3.fill" },
    { value: "image", label: t("Images"), icon: "photo.on.rectangle" },
    { value: "video", label: t("Videos"), icon: "play.rectangle" },
    { value: "gif", label: t("GIFs"), icon: "sparkles.rectangle.stack" },
  ];
  return (
    <div className="library-filter-bar">
      <div className="library-kind-picker">
        {kinds.map((entry) => (
          <button
            type="button"
            key={entry.value}
            className="library-kind-picker__button"
            data-active={kind === entry.value || undefined}
            aria-pressed={kind === entry.value}
            onClick={() => onChangeKind(entry.value)}
            title={entry.label}
          >
            <KiriIcon name={entry.icon} size={12} />
            <span>{entry.label}</span>
          </button>
        ))}
      </div>
      <button
        type="button"
        className="library-favorite-filter"
        data-active={favoritesOnly || undefined}
        aria-pressed={favoritesOnly}
        onClick={onToggleFavorites}
        title={t("Favorites")}
      >
        <KiriIcon name={favoritesOnly ? "star.fill" : "star"} size={12} />
        <span>{t("Favorites")}</span>
      </button>
      {allTags.length > 0 && (
        <TagFilterRail tags={allTags} activeTag={tagFilter} dropTarget={tagDropTarget} onToggleTag={onToggleTag} />
      )}
    </div>
  );
}

function TagFilterRail(props: {
  tags: string[];
  activeTag: string | null;
  dropTarget: string | null;
  onToggleTag(tag: string): void;
}) {
  const { tags, activeTag, dropTarget, onToggleTag } = props;
  const scrollRef = useRef<HTMLDivElement>(null);
  const [edges, setEdges] = useState({ left: false, right: false });
  const measure = useCallback(() => {
    const scroller = scrollRef.current;
    if (!scroller) return;
    const left = scroller.scrollLeft > 1;
    const right = scroller.scrollWidth - scroller.clientWidth - scroller.scrollLeft > 1;
    setEdges(current => current.left === left && current.right === right ? current : { left, right });
  }, []);
  useLayoutEffect(() => {
    const scroller = scrollRef.current;
    if (!scroller) return;
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(scroller);
    return () => observer.disconnect();
  }, [measure, tags, activeTag]);

  const overflows = edges.left || edges.right;
  const scrollTags = (direction: -1 | 1) => {
    const scroller = scrollRef.current;
    if (scroller) scroller.scrollBy({ left: direction * (scroller.clientWidth - 16) });
  };

  return (
    <div className="library-tag-filter" role="group" aria-label={t("Filter by tag")}>
      {overflows && (
        <button
          type="button"
          className="library-tag-filter__scroll-button"
          aria-label={t("Scroll tags left")}
          title={t("Scroll tags left")}
          aria-disabled={!edges.left}
          onClick={() => edges.left && scrollTags(-1)}
        >
          <ChevronLeft size={15} aria-hidden="true" />
        </button>
      )}
      <div ref={scrollRef} className="library-tag-filter__scroll" onScroll={measure}>
        {tags.map((tag) => {
          const active = activeTag !== null && libraryTagKey(activeTag) === libraryTagKey(tag);
          return (
            <button
              type="button"
              key={tag}
              className="library-tag-filter__chip"
              data-active={active || undefined}
              data-library-tag={tag}
              data-drop-active={dropTarget === tag || undefined}
              aria-pressed={active}
              onClick={() => onToggleTag(tag)}
              title={tag}
            >
              <KiriIcon name="tag" size={10} />
              <span>{tag}</span>
            </button>
          );
        })}
      </div>
      {overflows && (
        <button
          type="button"
          className="library-tag-filter__scroll-button"
          aria-label={t("Scroll tags right")}
          title={t("Scroll tags right")}
          aria-disabled={!edges.right}
          onClick={() => edges.right && scrollTags(1)}
        >
          <ChevronRight size={15} aria-hidden="true" />
        </button>
      )}
    </div>
  );
}
/** Contextual selection toolbar; it stays above the scrollable grid. */
function BatchActionBar(props: {
  count: number;
  showingTrash: boolean;
  allFavorites: boolean;
  busy: boolean;
  onExport(): void;
  onManageTags(): void;
  onRestore(): void;
  onDelete(): void;
  onMoveToTrash(): void;
  onToggleFavorite(): void;
  onClear(): void;
}) {
  const { count, showingTrash, allFavorites, busy, onExport, onManageTags, onRestore, onDelete, onMoveToTrash, onToggleFavorite, onClear } = props;
  const countLabel = t("Selected {n}").replace("{n}", String(count));
  return (
    <div className="library-batch-bar" role="toolbar" aria-label={countLabel}>
      <span
        style={{
          fontSize: 13,
          fontWeight: 700,
          color: "var(--kiri-label)",
          padding: "0 10px",
          whiteSpace: "nowrap",
        }}
      >
        {countLabel}
      </span>
      <div style={{ width: 1, height: 22, background: "var(--kiri-surface-border)" }} />
      {showingTrash ? (
        <BatchBarButton icon="arrow.uturn.backward" label={t("Restore (N)").replace("{n}", String(count))} disabled={busy} onClick={onRestore} />
      ) : (
        <>
          <BatchBarButton icon="folder" label={t("Export Selected")} onClick={onExport} disabled={busy} />
          <BatchBarButton icon="tag" label={t("Manage Tags")} onClick={onManageTags} disabled={busy} />
          <BatchBarButton icon="trash" label={t("Move to Trash ({n})").replace("{n}", String(count))} disabled={busy} onClick={onMoveToTrash} />
          <BatchBarButton
            icon={allFavorites ? "star.fill" : "star"}
            label={allFavorites ? t("Remove from Favorites") : t("Add to Favorites")}
            accent
            disabled={busy}
            onClick={onToggleFavorite}
          />
        </>
      )}
      <div style={{ width: 1, height: 22, background: "var(--kiri-surface-border)" }} />
      <BatchBarButton icon="trash.fill" label={t("Delete Permanently (N)").replace("{n}", String(count))} disabled={busy} destructive onClick={onDelete} />
      <BatchBarButton icon="xmark" label={t("Cancel")} disabled={busy} onClick={onClear} />
    </div>
  );
}

function BatchBarButton(props: {
  icon: IconName;
  label: string;
  onClick(): void;
  destructive?: boolean;
  accent?: boolean;
  disabled?: boolean;
}) {
  const { icon, label, onClick, destructive, accent, disabled } = props;
  return (
    <button
      type="button"
      className="kiri-batch-button"
      data-variant={destructive ? "destructive" : accent ? "accent" : undefined}
      disabled={disabled}
      onClick={onClick}
    >
      <KiriIcon name={icon} size={13} />
      {label}
    </button>
  );
}


function SegmentedPicker(props: {
  options: { label: string; icon: IconName; notification?: string }[];
  value: number;
  disabled?: boolean;
  onChange(index: number): void;
}) {
  const buttons = props.options.map((option, index) => (
        <button
          type="button"
          key={option.icon}
          className="library-section-picker__button"
          aria-label={option.notification ? `${option.label} · ${option.notification}` : undefined}
          title={option.notification}
          data-active={props.value === index || undefined}
          aria-pressed={props.value === index}
          aria-current={props.value === index ? "page" : undefined}
          disabled={props.disabled && props.value !== index}
          onClick={() => props.onChange(index)}
        >
          <KiriIcon name={option.icon} size={16} />
          <span className="library-section-picker__copy">
            <span>{option.label}</span>
            {option.notification && <span className="library-update-label" aria-hidden="true">{t("New update")}</span>}
          </span>
        </button>
  ));
  return <nav className="library-section-picker" aria-label="Kiri">
    {buttons.slice(0, -1)}
    <div className="library-section-picker__footer">{buttons[buttons.length - 1]}</div>
  </nav>;
}

function EmptyState(props: {
  isTrashEmpty: boolean;
  shortcutStatus: ShortcutStatusDto | null;
}) {
  const { isTrashEmpty, shortcutStatus } = props;
  const title = isTrashEmpty
    ? t("Trash is empty")
    : t("Ready for your first capture");
  const message = isTrashEmpty
    ? t("Captures you delete stay recoverable here.")
    : null;
  const guidance = !isTrashEmpty
    ? t("Choose Screenshot or Record, then select the region you need.")
    : null;
  const shortcutLabel = getAvailableShortcutLabel(shortcutStatus);
  const hint = !isTrashEmpty && shortcutLabel
    ? fmt("or press  %@", shortcutLabel)
    : null;
  return (
    <div
      style={{
        flex: 1,
        display: "flex",
        flexDirection: "column",
        alignItems: "center",
        justifyContent: "center",
        gap: 8,
        padding: 40,
        textAlign: "center",
      }}
    >
      <div
        style={{
          width: 64,
          height: 64,
          borderRadius: 20,
          overflow: "hidden",
          // Spec (KiriBrandMark): the chibi artwork fills the container.
        }}
      >
        <img
          src={brandIcon}
          alt=""
          style={{ width: "100%", height: "100%", objectFit: "cover", display: "block" }}
        />
      </div>
      <div style={{ fontSize: 15, fontWeight: 600 }}>{title}</div>
      {message && (
        <div style={{ fontSize: 12.5, color: "var(--kiri-secondary-label)", maxWidth: 320 }}>
          {message}
        </div>
      )}
      {guidance && (
        <div style={{ fontSize: 12.5, color: "var(--kiri-secondary-label)", maxWidth: 320 }}>
          {guidance}
        </div>
      )}
      {hint && (
        <div
          style={{
            fontSize: 12.5,
            color: "var(--kiri-accent)",
            fontWeight: 600,
            marginTop: 2,
          }}
        >
          {hint}
        </div>
      )}
    </div>
  );
}
