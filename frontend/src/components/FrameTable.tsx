import { Component, createSignal, onMount, onCleanup, Show, For, createEffect, on } from 'solid-js';
import { createStore } from 'solid-js/store';
import { Portal } from 'solid-js/web';
import type { FrameInfo, DecodedSignalInfo, FrameTableFilter, PlaylistFileInfo } from '../types';
import { formatHex, formatDataHex, formatSignal } from '../types';
import ContextMenu, { type ContextMenuItem } from './ContextMenu';
import { SlidersHorizontal, Search, Eraser, Pause, Play, ListClock, Activity, ChevronRight, ChevronDown, ChevronUp, Check, X, Copy, Hash, FileCode, Binary, LineChart, Filter, Info, Settings, ArrowBigDownDash, Star } from 'lucide-solid';
import type { FrameTableSettings } from './FrameTableSettings';
import { loadSettings, saveSettings } from './FrameTableSettings';
import FrameTableSettingsDialog from './FrameTableSettingsDialog';

interface FrameTableProps {
  frames: FrameInfo[];
  frameOffset: number;
  onRequestPage: (offset: number, limit: number, filter?: FrameTableFilter) => Promise<void>;
  totalFrameCount: number;
  traceMode: boolean;
  hiddenTraceFrames: number;
  estimatedCacheBytes: number;
  estimatedChartCacheBytes: number;
  receivedFrameCount: number;
  transmittedFrameCount: number;
  errorFrameCount: number;
  cacheFullPolicy: 'evict-oldest' | 'clear-all' | 'stop-measurement';
  cacheLimitReached: boolean;
  onMonitorRefreshRateChange: (rate: number) => void;
  hasDbc?: boolean;
  onClear?: () => void;
  onSelectMessage?: (canId: number) => void;
  onFilterByCanId?: (canId: number) => void;
  projectName: string;
  busType?: string;
  startTime?: string | null;
  playbackFiles?: PlaylistFileInfo[];
  timeOrigin?: number;
}

const ROW_HEIGHT = 28;
const OVERSCAN = 20;
const PAGE_SIZE = 512;

interface ColumnDef {
  key: string;
  label: string;
  defaultWidth: number;
  minWidth: number;
}

const COLUMNS: ColumnDef[] = [
  { key: 'time',      label: '时间', defaultWidth: 120, minWidth: 60 },
  { key: 'channel',   label: '通道', defaultWidth: 55,  minWidth: 40 },
  { key: 'canid',     label: 'ID',   defaultWidth: 50,  minWidth: 50 },
  { key: 'name',      label: '名称', defaultWidth: 120, minWidth: 60 },
  { key: 'type',      label: '类型', defaultWidth: 60,  minWidth: 40 },
  { key: 'direction', label: '方向', defaultWidth: 44,  minWidth: 36 },
  { key: 'dlc',       label: '长度', defaultWidth: 40,  minWidth: 36 },
  { key: 'data',      label: '数据', defaultWidth: 0,   minWidth: 80 },
];

const FrameTable: Component<FrameTableProps> = (props) => {
  let containerRef!: HTMLDivElement;
  let resizeObserver: ResizeObserver | undefined;
  let timeMenuRef!: HTMLDivElement;
  let timeBtnRef!: HTMLButtonElement;
  let pauseBtnRef!: HTMLButtonElement;
  const [scrollTop, setScrollTop] = createSignal(0);
  const [viewHeight, setViewHeight] = createSignal(0);
  const [selectedRow, setSelectedRow] = createSignal<number | null>(null);
  const [selectedRows, setSelectedRows] = createSignal<Set<number>>(new Set<number>());
  const [selectionAnchor, setSelectionAnchor] = createSignal<number | null>(null);
  const [isPaused, setIsPaused] = createSignal(false);
  const [pausedSnapshot, setPausedSnapshot] = createSignal<{
    frames: FrameInfo[];
    frameOffset: number;
    totalFrameCount: number;
  } | null>(null);
  const [clearConfirm, setClearConfirm] = createSignal(false);
  let clearConfirmTimer: ReturnType<typeof setTimeout> | undefined;
  const displayFrames = () => pausedSnapshot()?.frames ?? props.frames;
  const displayFrameOffset = () => pausedSnapshot()?.frameOffset ?? props.frameOffset;
  const displayTotalFrameCount = () => pausedSnapshot()?.totalFrameCount ?? props.totalFrameCount;

  createEffect(on(
    () => props.totalFrameCount,
    (totalFrameCount) => {
      if (totalFrameCount === 0 && props.frames.length === 0) {
        setPausedSnapshot(null);
        setIsPaused(false);
        setSelectedRow(null);
        setSelectedRows(new Set<number>());
        setSelectionAnchor(null);
      }
    },
  ));

  type FlatRow =
    | { kind: 'frame'; displayIdx: number; frame: FrameInfo }
    | { kind: 'signal'; parentDisplayIdx: number; signal: DecodedSignalInfo };

  const channelLabel = (busId: number): string => {
    const bt = (props.busType ?? 'Can').toLowerCase();
    const n = busId + 1;
    switch (bt) {
      case 'can':     return `CAN ${n}`;
      case 'lin':     return `LIN ${n}`;
      case 'flexray': return `FR ${n}`;
      case 'most':    return `MOST ${n}`;
      case 'ethernet': return `ETH ${n}`;
      default:        return `CH${n}`;
    }
  };

  const [expandedFrames, setExpandedFrames] = createSignal<Set<number>>(new Set<number>());
  const [markedFrames, setMarkedFrames] = createSignal<Set<number>>(new Set<number>());

  const toggleFrameExpand = (displayIdx: number) => {
    const next = new Set(expandedFrames());
    if (next.has(displayIdx)) {
      next.delete(displayIdx);
    } else {
      next.add(displayIdx);
    }
    setExpandedFrames(next);
  };

  const toggleMarkFrame = (displayIdx: number) => {
    const next = new Set(markedFrames());
    if (next.has(displayIdx)) {
      next.delete(displayIdx);
    } else {
      next.add(displayIdx);
    }
    setMarkedFrames(next);
  };

  // ---- 设置 ----
  const [settings, setSettings] = createSignal<FrameTableSettings>(loadSettings(props.projectName));
  const formatCanId = (canId: number, isExtended: boolean) => {
    const formatted = formatHex(canId, isExtended ? 8 : 3);
    return settings().canIdFormat === '0x-prefix' ? `0x${formatted}` : formatted;
  };
  const [isSettingsOpen, setIsSettingsOpen] = createSignal(false);
  const [timeFormat, setTimeFormat] = createSignal<'absolute' | 'relative-to-start' | 'relative-to-prev'>(
    settings().timeFormat,
  );
  const [isTimeMenuOpen, setIsTimeMenuOpen] = createSignal(false);
  const [menuPos, setMenuPos] = createSignal({ left: 0, top: 0 });

  const handleApplySettings = (s: FrameTableSettings) => {
    if (s.autoScroll && !settings().autoScroll) {
      setIsFollowingPlayback(true);
      resumeTraceFollow();
    }
    setSettings(s);
    saveSettings(props.projectName, s);
    setTimeFormat(s.timeFormat);
    props.onMonitorRefreshRateChange(s.monitorRefreshRate);
  };

  const handleAutoScrollToggle = () => {
    const s = settings();
    const updated = { ...s, autoScroll: !s.autoScroll };
    if (updated.autoScroll) {
      setIsFollowingPlayback(true);
      setSettings(updated);
      saveSettings(props.projectName, updated);
      resumeTraceFollow();
    } else {
      setSettings(updated);
      saveSettings(props.projectName, updated);
    }
  };

  const resumeTraceFollow = () => {
    requestAnimationFrame(() => {
      if (containerRef) {
        containerRef.scrollTop = containerRef.scrollHeight;
        setScrollTop(containerRef.scrollTop);
        setIsFollowingPlayback(true);
      }
    });
  };

  // ---- 变化字节高亮 ----
  const [flashingBytes, setFlashingBytes] = createSignal<Record<string, boolean>>({});
  const canIdPrevData = new Map<number, number[]>();
  let processedCount = 0;
  let processedOffset = -1;

  createEffect(on(
    () => ({ len: props.frames.length, offset: props.frameOffset, enabled: settings().highlightChanges, paused: isPaused() }),
    ({ len, offset, enabled, paused }) => {
      if (
        processedOffset < 0 ||
        (!props.traceMode && offset !== processedOffset) ||
        offset < processedOffset ||
        len < processedCount
      ) {
        processedCount = 0;
        canIdPrevData.clear();
        setFlashingBytes({});
      } else if (props.traceMode && offset > processedOffset) {
        processedCount = Math.max(0, processedCount - (offset - processedOffset));
      }
      processedOffset = offset;
      if (!enabled || paused) {
        processedCount = len;
        return;
      }
      for (let i = processedCount; i < len; i++) {
        const frame = props.frames[i];
        const absoluteIndex = offset + i;
        const prev = canIdPrevData.get(frame.can_id);
        const dlc = frame.dlc;
        if (prev) {
          const changed: Record<string, boolean> = {};
          const minLen = Math.min(prev.length, dlc);
          for (let b = 0; b < minLen; b++) {
            if (prev[b] !== frame.data[b]) {
              changed[`${absoluteIndex}-${b}`] = true;
            }
          }
          for (let b = minLen; b < dlc; b++) {
            changed[`${absoluteIndex}-${b}`] = true;
          }
          const keys = Object.keys(changed);
          if (keys.length > 0) {
            setFlashingBytes((prev) => ({ ...prev, ...changed }));
            setTimeout(() => {
              setFlashingBytes((prev) => {
                const next = { ...prev };
                for (const k of keys) delete next[k];
                return next;
              });
            }, 450);
          }
        }
        canIdPrevData.set(frame.can_id, frame.data.slice(0, dlc));
      }
      processedCount = len;
    },
  ));

  // ---- 列宽状态 ----
  const initWidths: Record<string, number> = {};
  for (const col of COLUMNS) initWidths[col.key] = col.defaultWidth;
  const [columnWidths, setColumnWidths] = createStore<Record<string, number>>(initWidths);
  const [activeResizer, setActiveResizer] = createSignal<string | null>(null);

  const getColConfig = (key: string) => COLUMNS.find((c) => c.key === key)!;

  const handleResizeStart = (colKey: string, e: MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    const startX = e.clientX;
    const startWidth = columnWidths[colKey] || getColConfig(colKey).minWidth;
    setActiveResizer(colKey);

    const handleMouseMove = (e: MouseEvent) => {
      const minW = getColConfig(colKey).minWidth;
      const newWidth = Math.max(minW, startWidth + (e.clientX - startX));
      setColumnWidths(colKey, newWidth);
    };

    const handleMouseUp = () => {
      document.removeEventListener('mousemove', handleMouseMove);
      document.removeEventListener('mouseup', handleMouseUp);
      document.body.style.cursor = '';
      document.body.style.userSelect = '';
      setActiveResizer(null);
    };

    document.addEventListener('mousemove', handleMouseMove);
    document.addEventListener('mouseup', handleMouseUp);
    document.body.style.cursor = 'col-resize';
    document.body.style.userSelect = 'none';
  };

  const visibleColumns = () => {
    const cols = settings().visibleColumns;
    const hasDbc = props.hasDbc;
    return COLUMNS.filter((c) => {
      if (!cols.includes(c.key)) return false;
      if (c.key === 'name' && !hasDbc) return false;
      return true;
    });
  };

  // ---- 属性面板 ----
  interface TreeNode {
    id: string;
    label: string;
    value?: string;
    badgeClass?: string;
    children?: TreeNode[];
  }

  const [isPropertiesOpen, setIsPropertiesOpen] = createSignal(false);
  const [propertiesWidth, setPropertiesWidth] = createSignal(280);
  const [propertiesSplitPct, setPropertiesSplitPct] = createSignal(50);
  const [selectedByteIndex, setSelectedByteIndex] = createSignal<number | null>(null);
  const [expandedNodes, setExpandedNodes] = createSignal(new Set<string>(['basic', 'dbc', 'signals']));
  createEffect(on(
    () => {
      const index = selectedRow();
      return index === null ? null : frameAt(index);
    },
    () => setSelectedByteIndex(null),
  ));

  const toggleNode = (nodeId: string) => {
    const next = new Set(expandedNodes());
    if (next.has(nodeId)) {
      next.delete(nodeId);
    } else {
      next.add(nodeId);
    }
    setExpandedNodes(next);
  };

  const toggleProperties = () => setIsPropertiesOpen(!isPropertiesOpen());

  const propertyTree = (): TreeNode[] => {
    const idx = selectedRow();
    if (idx === null) return [];
    const frame = frameAt(idx);
    if (!frame) return [];

    const isBrs = frame.is_brs;
    const typeLabel = frame.is_error
      ? 'ErrorFrame'
      : frame.is_fd
        ? (isBrs ? 'CAN FD BRS' : 'CAN FD')
        : 'CAN';
    const typeBadge = frame.is_error
      ? 'error'
      : frame.is_fd
        ? (isBrs ? 'canfd-brs' : 'canfd')
        : 'can';

    const nodes: TreeNode[] = [];

    const basicNode: TreeNode = {
      id: 'basic',
      label: '基本信息',
      children: [
        { id: 'ts',    label: '时间戳', value: formatTimestamp(frame, idx) },
        { id: 'bus',   label: '通道',   value: channelLabel(frame.bus_id) },
        { id: 'canid', label: 'CAN ID', value: formatHex(frame.can_id, frame.is_extended ? 8 : 3) },
        { id: 'fmt',   label: '帧格式', value: frame.is_extended ? '扩展帧' : '标准帧' },
        { id: 'type',  label: '帧类型', value: typeLabel, badgeClass: `frame-table__type-badge--${typeBadge}` },
        { id: 'dir',   label: '方向',   value: getDirection(frame) },
        { id: 'dlc',   label: 'DLC',    value: String(frame.dlc) },
        { id: 'len',   label: '数据长度', value: `${frame.data.length} bytes` },
      ],
    };
    nodes.push(basicNode);

    const msgName = frame.message_name;
    if (msgName) {
      const dbcNode: TreeNode = {
        id: 'dbc',
        label: 'DBC 信息',
        children: [
          { id: 'msg', label: '报文名称', value: msgName },
        ],
      };
      nodes.push(dbcNode);
    }

    if (frame.signals && frame.signals.length > 0) {
      const sigNode: TreeNode = {
        id: 'signals',
        label: '信号值',
        children: frame.signals.map((s) => ({
          id: `sig-${s.name}`,
          label: s.name,
          value: s.unit ? `${s.physical_value} ${s.unit}` : `${s.physical_value}`,
        })),
      };
      nodes.push(sigNode);
    }

    return nodes;
  };

  const renderTree = (nodes: TreeNode[], depth: number = 0): any => {
    const expanded = expandedNodes();
    return nodes.map((node) => {
      const hasChildren = node.children && node.children.length > 0;
      return (
        <>
          <div
            class="property-tree__node"
            classList={{ 'property-tree__node--parent': hasChildren }}
            style={{ 'padding-left': `${12 + depth * 14}px` }}
            onClick={() => hasChildren && toggleNode(node.id)}
          >
            {hasChildren && (
              <span
                class="property-tree__toggle"
                classList={{ 'property-tree__toggle--open': expanded.has(node.id) }}
              >
                <ChevronRight size={11} />
              </span>
            )}
            <span class="property-tree__label">{node.label}</span>
            {node.value && (
              <span
                class="property-tree__value"
                classList={{
                  'property-tree__value--badge': !!node.badgeClass,
                  ...(node.badgeClass ? { [node.badgeClass]: true } : {}),
                }}
              >
                {node.value}
              </span>
            )}
          </div>
          {hasChildren && expanded.has(node.id) && renderTree(node.children!, depth + 1)}
        </>
      );
    });
  };

  // 属性面板水平拖拽
  const handlePropertiesResizeStart = (e: MouseEvent) => {
    e.preventDefault();
    const startX = e.clientX;
    const startWidth = propertiesWidth();
    const onMove = (e: MouseEvent) => {
      const w = Math.max(200, Math.min(500, startWidth + (e.clientX - startX)));
      setPropertiesWidth(w);
    };
    const onUp = () => {
      document.removeEventListener('mousemove', onMove);
      document.removeEventListener('mouseup', onUp);
      document.body.style.cursor = '';
      document.body.style.userSelect = '';
    };
    document.addEventListener('mousemove', onMove);
    document.addEventListener('mouseup', onUp);
    document.body.style.cursor = 'col-resize';
    document.body.style.userSelect = 'none';
  };

  // 属性面板内上下分割拖拽
  const handleVerticalResizeStart = (e: MouseEvent) => {
    e.preventDefault();
    const startY = e.clientY;
    const panelEl = (e.currentTarget as HTMLElement).parentElement;
    const totalHeight = panelEl?.clientHeight ?? 400;
    const startPct = propertiesSplitPct();
    const onMove = (e: MouseEvent) => {
      const delta = e.clientY - startY;
      const newPct = Math.max(30, Math.min(80, startPct + (delta / totalHeight) * 100));
      setPropertiesSplitPct(newPct);
    };
    const onUp = () => {
      document.removeEventListener('mousemove', onMove);
      document.removeEventListener('mouseup', onUp);
      document.body.style.cursor = '';
      document.body.style.userSelect = '';
    };
    document.addEventListener('mousemove', onMove);
    document.addEventListener('mouseup', onUp);
    document.body.style.cursor = 'row-resize';
    document.body.style.userSelect = 'none';
  };

  const [displayedFrames, setDisplayedFrames] = createSignal<FrameInfo[]>([]);
  const [flattenedRows, setFlattenedRows] = createSignal<FlatRow[]>([]);
  const [isFollowingPlayback, setIsFollowingPlayback] = createSignal(true);

  let _flatIdxArray: number[] = [];
  const frameRowCache = new Map<number, { frame: FrameInfo; row: FlatRow }>();
  let requestedOffset: number | null = null;
  const sourceFrameAt = (displayIdx: number) => displayFrames()[displayIdx - displayFrameOffset()];
  const frameAt = (displayIdx: number) => displayedFrames()[displayIdx - displayFrameOffset()];

  const tableFilter = (): FrameTableFilter => {
    const startTime = props.startTime ? new Date(props.startTime) : null;
    const startTimeOfDayMs = startTime && !Number.isNaN(startTime.getTime())
      ? ((startTime.getHours() * 60 + startTime.getMinutes()) * 60 + startTime.getSeconds()) * 1000
        + startTime.getMilliseconds()
      : null;
    return {
      time: filterTime(),
      channel: filterChannel(),
      canId: filterId(),
      frameType: filterType(),
      direction: filterDirection(),
      dlc: filterDlc(),
      data: filterData(),
      name: filterName(),
      timeFormat: timeFormat(),
      startTimeOfDayMs,
    };
  };

  createEffect(() => {
    if (props.traceMode || isPaused()) return;
    const targetIndex = Math.max(0, Math.floor(scrollTop() / ROW_HEIGHT) - OVERSCAN);
    const targetOffset = Math.floor(targetIndex / PAGE_SIZE) * PAGE_SIZE;
    if (targetOffset === displayFrameOffset()) {
      requestedOffset = null;
    } else if (targetOffset !== requestedOffset && targetOffset < displayTotalFrameCount()) {
      requestedOffset = targetOffset;
      void props.onRequestPage(targetOffset, PAGE_SIZE, tableFilter()).catch((error) => {
        requestedOffset = null;
        console.error('Failed to load frame page:', error);
      });
    }
  });

  let filterRequestTimer: ReturnType<typeof setTimeout> | undefined;
  createEffect(on(
    () => [
      filterTime(),
      filterChannel(),
      filterId(),
      filterType(),
      filterDirection(),
      filterDlc(),
      filterData(),
      filterName(),
      timeFormat(),
      isPaused(),
    ],
    () => {
      if (filterRequestTimer) clearTimeout(filterRequestTimer);
      requestedOffset = 0;
      setSelectedRow(null);
      setSelectedRows(new Set<number>());
      setSelectionAnchor(null);
      setScrollTop(0);
      if (containerRef) containerRef.scrollTop = 0;
      if (props.traceMode || isPaused()) return;
      const activeFilter = tableFilter();
      filterRequestTimer = setTimeout(() => {
        void props.onRequestPage(0, PAGE_SIZE, activeFilter).catch((error) => {
          requestedOffset = null;
          console.error('Failed to query filtered frame pages:', error);
        });
      }, 200);
    },
    { defer: true },
  ));

  createEffect(() => {
    const ft = filterTime().trim().toLowerCase();
    const fc = filterChannel().trim().toLowerCase();
    const fi = filterId().trim().toLowerCase();
    const fy = filterType();
    const fdir = filterDirection();
    const fd = filterDlc().trim();
    const fx = filterData().trim().replace(/\s/g, '').toLowerCase();
    const fn = filterName().trim().toLowerCase();

    const frameOffset = displayFrameOffset();
    const frames = displayFrames().filter((frame, index) => {
      if (!props.traceMode && !isPaused()) return true;
      const absoluteIndex = frameOffset + index;
      if (ft && !formatTimestamp(frame, absoluteIndex).toLowerCase().includes(ft)) return false;
      if (fc && !channelLabel(frame.bus_id).toLowerCase().includes(fc)) return false;
      if (fi) {
        const hexId = formatHex(frame.can_id, frame.is_extended ? 8 : 3).toLowerCase();
        const decId = frame.can_id.toString();
        const hexPrefix = fi.startsWith('0x') ? fi.slice(2) : fi;
        if (!hexId.startsWith(hexPrefix) && !decId.startsWith(fi)) return false;
      }
      if (fy && getFrameTypeLabel(frame) !== fy) return false;
      if (fdir && getDirection(frame) !== fdir) return false;
      if (fd && frame.dlc.toString() !== fd) return false;
      if (fx && !formatDataHex(frame.data, frame.dlc).replace(/\s/g, '').toLowerCase().includes(fx)) return false;
      if (fn && !(frame.message_name ?? '').toLowerCase().includes(fn)) return false;
      return true;
    });
    const expanded = expandedFrames();
    setDisplayedFrames(frames);

    const rows: FlatRow[] = [];
    const activeFrameIndexes = new Set<number>();
    _flatIdxArray = new Array(frames.length);
    let flatIdx = 0;
    for (let i = 0; i < frames.length; i++) {
      const displayIdx = frameOffset + i;
      _flatIdxArray[i] = flatIdx;
      activeFrameIndexes.add(displayIdx);
      let cachedFrameRow = frameRowCache.get(displayIdx);
      if (!cachedFrameRow || cachedFrameRow.frame !== frames[i]) {
        cachedFrameRow = {
          frame: frames[i],
          row: { kind: 'frame', displayIdx, frame: frames[i] },
        };
        frameRowCache.set(displayIdx, cachedFrameRow);
      }
      rows.push(cachedFrameRow.row);
      flatIdx++;
      if (expanded.has(displayIdx)) {
        const sigs = frames[i].signals;
        if (sigs && sigs.length > 0) {
          for (const sig of sigs) {
            rows.push({ kind: 'signal', parentDisplayIdx: displayIdx, signal: sig });
            flatIdx++;
          }
        }
      }
    }
    for (const displayIdx of frameRowCache.keys()) {
      if (!activeFrameIndexes.has(displayIdx)) frameRowCache.delete(displayIdx);
    }
    setFlattenedRows(rows);
  });

  const flatIndexOfDisplayIdx = (displayIdx: number): number => {
    const rowIndex = flattenedRows().findIndex(
      (row) => row.kind === 'frame' && row.displayIdx === displayIdx,
    );
    return displayFrameOffset() + (rowIndex >= 0 ? rowIndex : Math.max(0, displayIdx - displayFrameOffset()));
  };

  // ---- 搜索 ----
  const [isSearchOpen, setIsSearchOpen] = createSignal(false);
  const [searchQuery, setSearchQuery] = createSignal('');
  const [searchCurrentIndex, setSearchCurrentIndex] = createSignal(0);
  const [isCaseSensitive, setIsCaseSensitive] = createSignal(false);
  const [isWholeWord, setIsWholeWord] = createSignal(false);
  let searchInputRef: HTMLInputElement | undefined;

  // ---- 列筛选 ----
  const [showFilters, setShowFilters] = createSignal(false);
  const [filterTime, setFilterTime] = createSignal('');
  const [filterChannel, setFilterChannel] = createSignal('');
  const [filterId, setFilterId] = createSignal('');
  const [filterType, setFilterType] = createSignal('');
  const [filterDirection, setFilterDirection] = createSignal('');
  const [filterDlc, setFilterDlc] = createSignal('');
  const [filterData, setFilterData] = createSignal('');
  const [filterName, setFilterName] = createSignal('');

  const [isTypeFilterOpen, setIsTypeFilterOpen] = createSignal(false);
  const [typeFilterMenuPos, setTypeFilterMenuPos] = createSignal({ left: 0, top: 0 });
  let typeFilterMenuRef!: HTMLDivElement;
  let typeFilterThRef!: HTMLTableCellElement;
  const [isDirectionFilterOpen, setIsDirectionFilterOpen] = createSignal(false);
  const [directionFilterMenuPos, setDirectionFilterMenuPos] = createSignal({ left: 0, top: 0 });
  let directionFilterMenuRef!: HTMLDivElement;
  let directionFilterThRef!: HTMLTableCellElement;

  const handleTypeFilterToggle = (e: MouseEvent | KeyboardEvent) => {
    e.stopPropagation();
    const willOpen = !isTypeFilterOpen();
    if (willOpen && typeFilterThRef) {
      const rect = typeFilterThRef.getBoundingClientRect();
      setTypeFilterMenuPos({ left: rect.left, top: rect.bottom + 2 });
    }
    setIsTypeFilterOpen(willOpen);
  };

  const handleTypeFilterSelect = (type: string) => {
    setFilterType(type);
    setIsTypeFilterOpen(false);
  };

  const closeTypeFilterMenu = (e: MouseEvent) => {
    if (typeFilterThRef && typeFilterThRef.contains(e.target as Node)) return;
    if (typeFilterMenuRef && typeFilterMenuRef.contains(e.target as Node)) return;
    setIsTypeFilterOpen(false);
  };

  const handleDirectionFilterToggle = (e: MouseEvent | KeyboardEvent) => {
    e.stopPropagation();
    const willOpen = !isDirectionFilterOpen();
    if (willOpen && directionFilterThRef) {
      const rect = directionFilterThRef.getBoundingClientRect();
      setDirectionFilterMenuPos({ left: rect.left, top: rect.bottom + 2 });
    }
    setIsDirectionFilterOpen(willOpen);
  };

  const handleDirectionFilterSelect = (direction: string) => {
    setFilterDirection(direction);
    setIsDirectionFilterOpen(false);
  };

  const closeDirectionFilterMenu = (e: MouseEvent) => {
    if (directionFilterThRef && directionFilterThRef.contains(e.target as Node)) return;
    if (directionFilterMenuRef && directionFilterMenuRef.contains(e.target as Node)) return;
    setIsDirectionFilterOpen(false);
  };

  // ---- 右键上下文菜单 ----
  const [contextMenuState, setContextMenuState] = createSignal<{
    x: number; y: number; frame: FrameInfo;
  } | null>(null);

  const formatRowText = (frame: FrameInfo): string => {
    const isBrs = frame.is_brs;
    const typeLabel = frame.is_error
      ? 'ErrorFrame'
      : frame.is_fd
        ? (isBrs ? 'CAN FD(加速)' : 'CAN FD')
        : 'CAN';
    return `${channelLabel(frame.bus_id)}\t${formatHex(frame.can_id, frame.is_extended ? 8 : 3)}\t${typeLabel}\t${getDirection(frame)}\t${frame.dlc}\t${formatDataHex(frame.data, frame.dlc)}`;
  };

  const formatDataBinary = (frame: FrameInfo): string => {
    return frame.data.slice(0, frame.dlc).map(b => b.toString(2).padStart(8, '0')).join(' ');
  };

  const contextMenuItems = (): ContextMenuItem[] => {
    const ctx = contextMenuState();
    if (!ctx) return [];
    const frame = ctx.frame;
    const canIdHex = formatHex(frame.can_id, frame.is_extended ? 8 : 3);
    const hasSignals = frame.signals && frame.signals.length > 0;

    return [
      { id: 'copy-row', label: '复制行', icon: <Copy size={13} />, action: () => navigator.clipboard.writeText(formatRowText(frame)) },
      { id: 'sep1', label: '', separator: true },
      { id: 'copy-canid', label: `复制 CAN ID`, icon: <Hash size={13} />, action: () => navigator.clipboard.writeText(`0x${canIdHex}`) },
      { id: 'copy-data', label: '复制数据 (Hex)', icon: <FileCode size={13} />, action: () => navigator.clipboard.writeText(formatDataHex(frame.data, frame.dlc)) },
      { id: 'copy-binary', label: '复制数据 (Binary)', icon: <Binary size={13} />, action: () => navigator.clipboard.writeText(formatDataBinary(frame)) },
      {
        id: 'copy-signals', label: '复制信号值', icon: <Activity size={13} />,
        disabled: !hasSignals,
        action: () => {
          if (frame.signals) navigator.clipboard.writeText(frame.signals.map(s => formatSignal(s)).join(', '));
        },
      },
      { id: 'sep2', label: '', separator: true },
      { id: 'add-chart', label: '添加到信号曲线', icon: <LineChart size={13} />, action: () => props.onSelectMessage?.(frame.can_id) },
      { id: 'filter-id', label: `按此 CAN ID 过滤`, icon: <Filter size={13} />, action: () => props.onFilterByCanId?.(frame.can_id) },
      { id: 'sep3', label: '', separator: true },
      { id: 'view-prop', label: '查看报文属性', icon: <Info size={13} />, action: () => { setIsPropertiesOpen(true); } },
    ];
  };

  const getFrameTypeLabel = (frame: FrameInfo) => {
    const isBrs = frame.is_brs;
    return frame.is_error
      ? 'ErrorFrame'
      : frame.is_fd
        ? (isBrs ? 'CAN FD(加速)' : 'CAN FD')
        : 'CAN';
  };

  const getDirection = (frame: FrameInfo): 'RX' | 'TX' => frame.is_tx ? 'TX' : 'RX';

  const frameTypeOptions = () => {
    return ['CAN', 'CAN FD', 'CAN FD(加速)', 'ErrorFrame'];
  };

  const searchMatchIndices = (): number[] => {
    const raw = searchQuery().trim().replace(/\s/g, '');
    const q = isCaseSensitive() ? raw : raw.toLowerCase();
    const frames = displayedFrames();
    if (!raw || frames.length === 0) return [];

    const indices: number[] = [];
    let idMatch: ((frame: FrameInfo) => boolean) | null = null;

    if (raw.startsWith('0x')) {
      const hexPart = raw.slice(2);
      if (hexPart.length > 0) {
        idMatch = (f: FrameInfo) =>
          formatHex(f.can_id, f.is_extended ? 8 : 3).toLowerCase() === hexPart.toLowerCase();
      }
    } else if (/^\d+$/.test(raw)) {
      idMatch = (f: FrameInfo) => f.can_id.toString() === raw;
    }

    for (let i = 0; i < frames.length; i++) {
      const frame = frames[i];

      if (idMatch ? idMatch(frame) : false) {
        indices.push(i);
        continue;
      }

      if (!idMatch) {
        let dataStr = formatDataHex(frame.data, frame.dlc).replace(/\s/g, '');
        if (!isCaseSensitive()) dataStr = dataStr.toLowerCase();

        if (isWholeWord()) {
          const bytes: string[] = dataStr.match(/.{1,2}/g) ?? [];
          if (bytes.includes(q)) {
            indices.push(i);
          }
        } else {
          if (dataStr.includes(q)) {
            indices.push(i);
          }
        }
      }
    }

    return indices;
  };

  const searchMatchSet = () => {
    const matches = searchMatchIndices();
    if (matches.length === 0) return new Set<number>();
    return new Set(matches);
  };

  const searchCurrentFrameIndex = (): number | null => {
    const matches = searchMatchIndices();
    if (matches.length === 0) return null;
    const i = searchCurrentIndex();
    if (i < 0 || i >= matches.length) return null;
    return displayFrameOffset() + matches[i];
  };

  const handleScrollToMatch = (frameIndex: number) => {
    const targetFlatIdx = flatIndexOfDisplayIdx(displayFrameOffset() + frameIndex);
    const targetY = targetFlatIdx * ROW_HEIGHT;
    const viewH = containerRef?.clientHeight ?? 600;
    containerRef && (containerRef.scrollTop = Math.max(0, targetY - viewH / 2 + ROW_HEIGHT / 2));
  };

  const openSearch = () => {
    if (isSearchOpen()) {
      closeSearch();
      return;
    }
    setIsSearchOpen(true);
    setSearchQuery('');
    setSearchCurrentIndex(0);
    setIsCaseSensitive(false);
    setIsWholeWord(false);
    queueMicrotask(() => searchInputRef?.focus());
  };

  const closeSearch = () => {
    setIsSearchOpen(false);
    setSearchQuery('');
    setSearchCurrentIndex(0);
    setIsCaseSensitive(false);
    setIsWholeWord(false);
  };

  const searchNext = () => {
    const matches = searchMatchIndices();
    if (matches.length === 0) return;
    const next = (searchCurrentIndex() + 1) % matches.length;
    setSearchCurrentIndex(next);
    handleScrollToMatch(matches[next]);
  };

  const searchPrev = () => {
    const matches = searchMatchIndices();
    if (matches.length === 0) return;
    const prev = (searchCurrentIndex() - 1 + matches.length) % matches.length;
    setSearchCurrentIndex(prev);
    handleScrollToMatch(matches[prev]);
  };

  const handleSearchInputKeyDown = (e: KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      closeSearch();
    } else if (e.key === 'Enter') {
      e.preventDefault();
      if (e.shiftKey) {
        searchPrev();
      } else {
        searchNext();
      }
    }
  };

  const handleSearchInputChange = () => {
    const raw = searchInputRef?.value ?? '';
    setSearchQuery(raw);
    setSearchCurrentIndex(0);
    if (raw.trim()) {
      const matches = searchMatchIndices();
      if (matches.length > 0) {
        handleScrollToMatch(matches[0]);
      }
    }
  };

  const handlePauseToggle = () => {
    if (isPaused()) {
      setIsPaused(false);
      setPausedSnapshot(null);
      if (settings().autoScroll) resumeTraceFollow();
      return;
    }
    setPausedSnapshot({
      frames: props.frames.slice(),
      frameOffset: props.frameOffset,
      totalFrameCount: props.totalFrameCount,
    });
    setIsPaused(true);
  };

  const handleClearClick = () => {
    if (clearConfirm()) {
      props.onClear?.();
      setSelectedRow(null);
      setSelectedRows(new Set<number>());
      setSelectionAnchor(null);
      setIsPaused(false);
      setPausedSnapshot(null);
      setClearConfirm(false);
      if (clearConfirmTimer) clearTimeout(clearConfirmTimer);
      return;
    }
    setClearConfirm(true);
    clearConfirmTimer = setTimeout(() => setClearConfirm(false), 2000);
  };

  const timeFormatOptions = [
    { value: 'absolute' as const, label: '绝对时间 (时:分:秒.毫秒)' },
    { value: 'relative-to-start' as const, label: '相对于测量起始时间 (秒)' },
    { value: 'relative-to-prev' as const, label: '相对于上一帧的时间 (秒)' },
  ];

  const formatTimestamp = (frame: FrameInfo, index: number) => {
    switch (timeFormat()) {
      case 'relative-to-start':
      {
        const origin = props.timeOrigin ?? 0;
        return (frame.timestamp - origin).toFixed(6);
      }
      case 'relative-to-prev': {
        if (frame.relative_time !== undefined && frame.relative_time !== null) {
          return frame.relative_time.toFixed(6);
        }
        if (index > displayFrameOffset()) {
          const prev = sourceFrameAt(index - 1);
          if (!prev) return '0.000000';
          return (frame.timestamp - prev.timestamp).toFixed(6);
        }
        return '0.000000';
      }
      case 'absolute':
      default: {
        const playbackFiles = props.playbackFiles ?? [];
        const playbackFile = (
          frame.source_index !== undefined && frame.source_index !== null
            ? playbackFiles.find((file) => file.index === frame.source_index)
            : undefined
        ) ?? playbackFiles.find((file, index) => {
              if (!file.enabled || frame.timestamp < file.startOffset) return false;
              const nextFileStart = playbackFiles
                .slice(index + 1)
                .find((nextFile) => nextFile.enabled)?.startOffset;
              const endOffset = file.endOffset ?? nextFileStart;
              return endOffset === undefined || frame.timestamp < endOffset;
            });
        const base = playbackFile?.startTime
          ? new Date(playbackFile.startTime)
          : props.startTime
            ? new Date(props.startTime)
            : null;
        if (base && !isNaN(base.getTime())) {
          const fileOffset = playbackFile
            ? playbackFile.timestampOrigin +
              playbackFile.playStartOffset +
              frame.timestamp -
              playbackFile.startOffset
            : frame.timestamp;
          const abs = new Date(
            base.getTime() + fileOffset * 1000,
          );
          const hh = abs.getHours().toString().padStart(2, '0');
          const mm = abs.getMinutes().toString().padStart(2, '0');
          const ss = abs.getSeconds().toString().padStart(2, '0');
          const ms = abs.getMilliseconds().toString().padStart(3, '0');
          return `${hh}:${mm}:${ss}.${ms}`;
        }
        // 无 startTime → 相对时间，显示为 HH:MM:SS.mmm
        const totalSeconds = frame.timestamp;
        const hours = Math.floor(totalSeconds / 3600);
        const minutes = Math.floor((totalSeconds % 3600) / 60);
        const seconds = totalSeconds % 60;
        return `${String(hours).padStart(2, '0')}:${String(minutes).padStart(2, '0')}:${seconds.toFixed(3).padStart(6, '0')}`;
      }
    }
  };

  const handleTimeMenuToggle = () => {
    const willOpen = !isTimeMenuOpen();
    if (willOpen && timeBtnRef) {
      const rect = timeBtnRef.getBoundingClientRect();
      setMenuPos({ left: rect.left, top: rect.bottom + 4 });
    }
    setIsTimeMenuOpen(willOpen);
  };

  const handleTimeFormatSelect = (format: 'absolute' | 'relative-to-start' | 'relative-to-prev') => {
    setTimeFormat(format);
    const s = settings();
    const updated = { ...s, timeFormat: format };
    setSettings(updated);
    saveSettings(props.projectName, updated);
    setIsTimeMenuOpen(false);
  };

  const closeTimeMenu = (e: MouseEvent) => {
    if (timeBtnRef && timeBtnRef.contains(e.target as Node)) return;
    if (timeMenuRef && timeMenuRef.contains(e.target as Node)) return;
    setIsTimeMenuOpen(false);
  };

  onMount(() => {
    props.onMonitorRefreshRateChange(settings().monitorRefreshRate);
    document.addEventListener('click', closeTimeMenu);
    document.addEventListener('click', closeTypeFilterMenu);
    document.addEventListener('click', closeDirectionFilterMenu);
  });

  onCleanup(() => {
    document.removeEventListener('click', closeTimeMenu);
    document.removeEventListener('click', closeTypeFilterMenu);
    document.removeEventListener('click', closeDirectionFilterMenu);
  });

  const totalHeight = () => displayTotalFrameCount() * ROW_HEIGHT;
  const localScrollTop = () => Math.max(0, scrollTop() - displayFrameOffset() * ROW_HEIGHT);
  const startIndex = () => Math.max(0, Math.floor(localScrollTop() / ROW_HEIGHT) - OVERSCAN);
  const endIndex = () => Math.min(
    flattenedRows().length,
    Math.ceil((localScrollTop() + viewHeight()) / ROW_HEIGHT) + OVERSCAN,
  );
  const visibleRows = () => flattenedRows().slice(startIndex(), endIndex());

  createEffect(on(
    () => displayFrameOffset(),
    (offset) => {
      if (!props.traceMode || !containerRef) return;
      if (settings().autoScroll && isFollowingPlayback()) return;
      const firstRetainedRow = offset * ROW_HEIGHT;
      if (containerRef.scrollTop < firstRetainedRow) {
        containerRef.scrollTop = firstRetainedRow;
        setScrollTop(firstRetainedRow);
        setIsFollowingPlayback(false);
      }
    },
  ));

  createEffect(on(
    () => ({
      enabled: settings().autoScroll && props.traceMode && isFollowingPlayback() && !isPaused(),
      frameCount: displayFrames().length,
      offset: displayFrameOffset(),
      totalCount: displayTotalFrameCount(),
    }),
    ({ enabled, frameCount }) => {
      if (!enabled || frameCount === 0) return;
      requestAnimationFrame(() => {
        containerRef.scrollTop = containerRef.scrollHeight;
        setScrollTop(containerRef.scrollTop);
      });
    },
  ));

  const isAtBottom = () =>
    containerRef.scrollHeight - containerRef.clientHeight - containerRef.scrollTop <= ROW_HEIGHT * 2;

  const handleScroll = () => {
    setScrollTop(containerRef.scrollTop);
    const atBottom = isAtBottom();
    setIsFollowingPlayback(atBottom);
  };

  onMount(() => {
    setViewHeight(containerRef.clientHeight);
    resizeObserver = new ResizeObserver((entries) => {
      for (const entry of entries) {
        setViewHeight(entry.contentRect.height);
      }
    });
    resizeObserver.observe(containerRef);

    pauseBtnRef.addEventListener('click', (e) => {
      e.stopPropagation();
      handlePauseToggle();
    });
    timeBtnRef.addEventListener('mousedown', (e) => {
      e.stopPropagation();
      handleTimeMenuToggle();
    });

    const handleGlobalKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'f') {
        const activeEl = document.activeElement;
        const root = containerRef?.closest('.frame-table');
        const isFocusInside = root?.contains(activeEl) ?? false;
        const isBody = activeEl === document.body;
        if (!isFocusInside && !isBody) return;

        e.preventDefault();
        openSearch();
      }
    };
    document.addEventListener('keydown', handleGlobalKeyDown);

    onCleanup(() => {
      resizeObserver?.disconnect();
      pauseBtnRef.removeEventListener('click', handlePauseToggle);
      timeBtnRef.removeEventListener('mousedown', handleTimeMenuToggle);
      document.removeEventListener('keydown', handleGlobalKeyDown);
      if (clearConfirmTimer) clearTimeout(clearConfirmTimer);
      if (filterRequestTimer) clearTimeout(filterRequestTimer);
    });
  });

  const handleRowClick = (idx: number, e?: MouseEvent) => {
    const ctrl = e?.ctrlKey || e?.metaKey;
    const shift = e?.shiftKey;

    if (ctrl) {
      const next = new Set(selectedRows());
      if (next.has(idx)) {
        next.delete(idx);
        const nextSelectedRow = selectedRow() === idx
          ? (Array.from(next).pop() ?? null)
          : selectedRow();
        setSelectedRows(next);
        setSelectedRow(nextSelectedRow);
        if (selectionAnchor() === idx) setSelectionAnchor(nextSelectedRow);
      } else {
        next.add(idx);
        setSelectedRows(next);
        setSelectedRow(idx);
        setSelectionAnchor(idx);
      }
    } else if (shift && selectionAnchor() !== null) {
      const anchor = selectionAnchor()!;
      const lo = Math.min(anchor, idx);
      const hi = Math.max(anchor, idx);
      const next = new Set<number>();
      for (let i = lo; i <= hi; i++) next.add(i);
      setSelectedRows(next);
      setSelectedRow(idx);
    } else {
      setSelectedRow(idx);
      setSelectedRows(new Set([idx]));
      setSelectionAnchor(idx);
    }
  };

  const handleRowContextMenu = (e: MouseEvent, idx: number) => {
    e.preventDefault();
    const frame = frameAt(idx);
    if (!frame) return;
    if (!selectedRows().has(idx)) {
      setSelectedRow(idx);
      setSelectedRows(new Set([idx]));
      setSelectionAnchor(idx);
    } else {
      setSelectedRow(idx);
    }
    setContextMenuState({ x: e.clientX, y: e.clientY, frame });
  };

  const hasError = () => props.errorFrameCount > 0;

  return (
    <div class="frame-table">
      {/* ---- 工具栏 ---- */}
      <div class="frame-table__toolbar">
        <div class="frame-table__toolbar-left">
          {/* 属性 */}
          <button
            class="frame-table__tool-btn"
            classList={{ 'frame-table__tool-btn--active': isPropertiesOpen() }}
            title="查看报文属性"
            aria-label="查看报文属性"
            onClick={toggleProperties}
          >
            <SlidersHorizontal size={14} />
          </button>

          {/* 查找 */}
          <button
            class="frame-table__tool-btn"
            classList={{ 'frame-table__tool-btn--active': isSearchOpen() }}
            title="查找报文 (Ctrl+F)"
            aria-label="查找报文"
            onClick={openSearch}
          >
            <Search size={14} />
          </button>

          {/* 清空 */}
          <button
            class="frame-table__tool-btn"
            classList={{ 'frame-table__tool-btn--danger': clearConfirm() }}
            title={clearConfirm() ? '再次点击确认清空' : '清空报文列表'}
            aria-label={clearConfirm() ? '再次点击确认清空' : '清空报文列表'}
            onClick={handleClearClick}
          >
            {clearConfirm() ? <Check size={14} /> : <Eraser size={14} />}
          </button>

          {/* 暂停 */}
          <button
            ref={pauseBtnRef}
            class="frame-table__tool-btn"
            classList={{ 'frame-table__tool-btn--active': isPaused() }}
            title={isPaused() ? '继续输出' : '暂停输出'}
            aria-label={isPaused() ? '继续输出' : '暂停输出'}
          >
            {isPaused() ? <Play size={14} /> : <Pause size={14} />}
          </button>

          {/* 时间显示格式 */}
          <button
            ref={timeBtnRef}
            class="frame-table__tool-btn"
            title="时间显示格式"
            aria-label="时间显示格式"
          >
            <ListClock size={14} />
            {isTimeMenuOpen() ? <ChevronUp size={12} /> : <ChevronDown size={12} />}
          </button>

          {/* 自动滚动 */}
          <button
            class="frame-table__tool-btn"
            classList={{ 'frame-table__tool-btn--active': settings().autoScroll }}
            title={settings().autoScroll ? '自动滚动: 开' : '自动滚动: 关'}
            aria-label={settings().autoScroll ? '关闭自动滚动' : '开启自动滚动'}
            onClick={handleAutoScrollToggle}
          >
            <ArrowBigDownDash size={14} />
          </button>

          {/* 设置 */}
          <button
            class="frame-table__tool-btn"
            title="报文监控设置"
            aria-label="报文监控设置"
            onClick={() => setIsSettingsOpen(true)}
          >
            <Settings size={14} />
          </button>

            {/* 时间格式下拉菜单 */}
          <Portal>
            <div
              ref={timeMenuRef}
              class="frame-table__time-menu"
              classList={{ 'frame-table__time-menu--open': isTimeMenuOpen() }}
              role="menu"
              style={{
                left: `${menuPos().left}px`,
                top: `${menuPos().top}px`,
                display: isTimeMenuOpen() ? 'flex' : 'none',
              }}
            >
            {timeFormatOptions.map((opt) => (
              <button
                class="frame-table__time-menu-item"
                classList={{ 'frame-table__time-menu-item--selected': timeFormat() === opt.value }}
                role="menuitem"
                onClick={() => handleTimeFormatSelect(opt.value)}
              >
                <span class="frame-table__time-menu-check">
                  {timeFormat() === opt.value && <Check size={12} />}
                </span>
                <span class="frame-table__time-menu-label">{opt.label}</span>
              </button>
            ))}
          </div>
          </Portal>

          {/* 方向筛选下拉菜单 */}
          <Portal>
            <div
              ref={directionFilterMenuRef}
              class="frame-table__type-filter-menu"
              classList={{ 'frame-table__type-filter-menu--open': isDirectionFilterOpen() }}
              role="listbox"
              style={{
                left: `${directionFilterMenuPos().left}px`,
                top: `${directionFilterMenuPos().top}px`,
                display: isDirectionFilterOpen() ? 'flex' : 'none',
              }}
            >
              {[
                { label: '全部', value: '' },
                { label: 'RX', value: 'RX' },
                { label: 'TX', value: 'TX' },
              ].map((option) => (
                <button
                  class="frame-table__type-filter-menu-item"
                  classList={{
                    'frame-table__type-filter-menu-item--selected':
                      filterDirection() === option.value,
                  }}
                  role="option"
                  aria-selected={filterDirection() === option.value}
                  onClick={() => handleDirectionFilterSelect(option.value)}
                >
                  <span class="frame-table__time-menu-check">
                    {filterDirection() === option.value && <Check size={12} />}
                  </span>
                  <span class="frame-table__time-menu-label">{option.label}</span>
                </button>
              ))}
            </div>
          </Portal>

          {/* 类型筛选下拉菜单 */}
          <Portal>
            <div
              ref={typeFilterMenuRef}
              class="frame-table__type-filter-menu"
              classList={{ 'frame-table__type-filter-menu--open': isTypeFilterOpen() }}
              role="listbox"
              style={{
                left: `${typeFilterMenuPos().left}px`,
                top: `${typeFilterMenuPos().top}px`,
                display: isTypeFilterOpen() ? 'flex' : 'none',
              }}
            >
              <button
                class="frame-table__type-filter-menu-item"
                classList={{ 'frame-table__type-filter-menu-item--selected': filterType() === '' }}
                role="option"
                aria-selected={filterType() === ''}
                onClick={() => handleTypeFilterSelect('')}
              >
                <span class="frame-table__time-menu-check">
                  {filterType() === '' && <Check size={12} />}
                </span>
                <span class="frame-table__time-menu-label">全部</span>
              </button>
              {frameTypeOptions().map((t) => (
                <button
                  class="frame-table__type-filter-menu-item"
                  classList={{ 'frame-table__type-filter-menu-item--selected': filterType() === t }}
                  role="option"
                  aria-selected={filterType() === t}
                  onClick={() => handleTypeFilterSelect(t)}
                >
                  <span class="frame-table__time-menu-check">
                    {filterType() === t && <Check size={12} />}
                  </span>
                  <span class="frame-table__time-menu-label">{t}</span>
                </button>
              ))}
            </div>
          </Portal>
        </div>
      </div>

      {/* ---- 内容区：报文表格 + 属性面板 ---- */}
      <div class="split-layout-h" style={{ flex: 1, 'min-height': '0' }}>
        <Show when={isPropertiesOpen()}>
          <div class="property-panel" style={{ width: `${propertiesWidth()}px` }}>
            <div class="property-panel__header">
              <span class="property-panel__title">
                报文属性
                <Show when={selectedRows().size > 1}>
                  <span class="property-panel__badge">{selectedRows().size}</span>
                </Show>
              </span>
              <button
                class="property-panel__close"
                title="关闭属性面板"
                aria-label="关闭属性面板"
                onClick={toggleProperties}
              >
                <X size={12} />
              </button>
            </div>

            {/* 上半部分：属性树 */}
            <div
              class="property-panel__upper"
              style={{ 'flex-basis': `${propertiesSplitPct()}%` }}
            >
              <Show
                when={selectedRow() !== null}
                fallback={
                  <div class="property-panel__empty" style={{ height: '100%' }}>
                    未选中报文
                  </div>
                }
              >
                {renderTree(propertyTree())}
              </Show>
            </div>

            {/* 上下分割拖拽条 */}
            <div class="panel-resizer-v" onMouseDown={handleVerticalResizeStart} />

            {/* 下半部分：字节视图 */}
            <div class="property-panel__lower">
              <Show
                when={selectedRow() !== null}
                fallback={<div class="property-panel__empty">未选中报文</div>}
              >
                {(() => {
                  const frame = frameAt(selectedRow()!);
                  if (!frame) return null;
                  const bytes = frame.data.slice(0, frame.dlc);
                  const rows = Array.from({ length: Math.ceil(bytes.length / 8) }, (_, index) => ({
                    offset: index * 8,
                    bytes: bytes.slice(index * 8, index * 8 + 8).map((value, byteIndex) => ({
                      index: index * 8 + byteIndex,
                      value,
                    })),
                  }));
                  const toAscii = (value: number) =>
                    value >= 0x20 && value <= 0x7e ? String.fromCharCode(value) : '.';

                  return (
                    <div class="property-data">
                      <div class="property-data__toolbar">
                        <span>数据</span>
                        <span>{bytes.length} bytes</span>
                      </div>
                      <Show
                        when={bytes.length > 0}
                        fallback={
                          <div class="property-data__empty">
                            {frame.is_error ? '错误帧，无数据负载' : '无数据负载'}
                          </div>
                        }
                      >
                        <div class="property-data__scroll">
                          <div class="property-data__column-head">
                            <span class="property-data__offset-label">偏移</span>
                            <span class="property-data__hex-label">Hex</span>
                            <span class="property-data__ascii-label">ASCII</span>
                          </div>
                          <For each={rows}>{(row) => (
                            <div class="property-data__row">
                              <span class="property-data__offset">
                                {row.offset.toString(16).padStart(4, '0').toUpperCase()}
                              </span>
                              <div class="property-data__hex">
                                <For each={row.bytes}>{(byte) => (
                                  <button
                                    type="button"
                                    class="property-data__byte"
                                    classList={{
                                      'property-data__byte--selected': selectedByteIndex() === byte.index,
                                    }}
                                    aria-label={`字节 ${byte.index}，十六进制 ${byte.value.toString(16).padStart(2, '0').toUpperCase()}，十进制 ${byte.value}`}
                                    aria-pressed={selectedByteIndex() === byte.index}
                                    title={`偏移 ${byte.index}，0x${byte.value.toString(16).padStart(2, '0').toUpperCase()} (${byte.value})`}
                                    onClick={() => setSelectedByteIndex(byte.index)}
                                  >
                                    {byte.value.toString(16).padStart(2, '0').toUpperCase()}
                                  </button>
                                )}</For>
                              </div>
                              <span class="property-data__divider" />
                              <div class="property-data__ascii">
                                <For each={row.bytes}>{(byte) => (
                                  <span
                                    class="property-data__ascii-byte"
                                    classList={{
                                      'property-data__ascii-byte--selected': selectedByteIndex() === byte.index,
                                    }}
                                  >
                                    {toAscii(byte.value)}
                                  </span>
                                )}</For>
                              </div>
                            </div>
                          )}</For>
                        </div>
                      </Show>
                    </div>
                  );
                })()}
              </Show>
            </div>
          </div>

          {/* 属性面板水平拖拽条 */}
          <div class="panel-resizer-h" onMouseDown={handlePropertiesResizeStart} />
        </Show>

        <div class="frame-panel">
          <Show when={isSearchOpen()}>
            <div class="frame-table__search-bar">
              <input
                ref={searchInputRef}
                class="frame-table__search-input"
                type="text"
                placeholder=""
                spellcheck={false}
                value={searchQuery()}
                onInput={handleSearchInputChange}
                onKeyDown={handleSearchInputKeyDown}
              />

              {/* 结果文字 */}
              <Show when={searchQuery().trim().length > 0}>
                <Show
                  when={searchMatchIndices().length > 0}
                  fallback={<span class="frame-table__search-no-hit">无结果</span>}
                >
                  <span class="frame-table__search-info">
                    第{searchCurrentIndex() + 1}项，共{searchMatchIndices().length}项
                  </span>
                </Show>
              </Show>

              {/* 导航 */}
              <button
                class="frame-table__search-nav"
                title="上一个 (Shift+Enter)"
                disabled={searchMatchIndices().length === 0}
                onClick={searchPrev}
              >
                <ChevronRight size={12} style={{ transform: 'rotate(180deg)' }} />
              </button>
              <button
                class="frame-table__search-nav"
                title="下一个 (Enter)"
                disabled={searchMatchIndices().length === 0}
                onClick={searchNext}
              >
                <ChevronRight size={12} />
              </button>

              {/* Toggle: 区分大小写 */}
              <button
                class="frame-table__search-toggle"
                classList={{ 'frame-table__search-toggle--active': isCaseSensitive() }}
                title="区分大小写"
                onClick={() => setIsCaseSensitive((v) => !v)}
              >
                Aa
              </button>

              {/* Toggle: 全字匹配 */}
              <button
                class="frame-table__search-toggle"
                classList={{ 'frame-table__search-toggle--active': isWholeWord() }}
                title="全字匹配"
                onClick={() => setIsWholeWord((v) => !v)}
              >
                ab
              </button>

              <button
                class="frame-table__search-close"
                title="关闭搜索 (Esc)"
                onClick={closeSearch}
              >
                <X size={13} />
              </button>
            </div>
          </Show>
          <div
            ref={containerRef}
            class="frame-table__body"
            onScroll={handleScroll}
          >
        <table class="frame-table__table">
          <colgroup>
            <col style={{ width: '22px' }} />
            {visibleColumns().map((col) => {
              const w = columnWidths[col.key];
              return <col style={{ width: w > 0 ? `${w}px` : undefined }} />;
            })}
          </colgroup>
          <thead class="frame-table__thead">
            <tr>
              <th class="frame-table__th frame-table__th--icon">
                <span
                  class="frame-table__filter-toggle"
                  onClick={() => setShowFilters((v) => !v)}
                  title={showFilters() ? '关闭筛选' : '打开筛选'}
                >
                  {showFilters()
                    ? <ChevronDown size={11} />
                    : <ChevronRight size={11} />
                  }
                </span>
              </th>
              {visibleColumns().map((col) => (
                <th class={`frame-table__th frame-table__th--${col.key}`}>
                  {col.label}
                  <div
                    class="frame-table__col-resizer"
                    classList={{ 'frame-table__col-resizer--active': activeResizer() === col.key }}
                    onMouseDown={(e) => handleResizeStart(col.key, e)}
                  />
                </th>
              ))}
            </tr>
            {showFilters() && (
              <tr class="frame-table__filter-row">
                <th class="frame-table__th frame-table__th--icon" />
                {visibleColumns().map((col) => {
                  const signals: Record<string, { get: () => string; set: (v: string) => void }> = {
                    time: { get: filterTime, set: setFilterTime },
                    channel: { get: filterChannel, set: setFilterChannel },
                    canid: { get: filterId, set: setFilterId },
                    type: { get: filterType, set: setFilterType },
                    dlc: { get: filterDlc, set: setFilterDlc },
                    data: { get: filterData, set: setFilterData },
                    name: { get: filterName, set: setFilterName },
                  };
                  if (col.key === 'type') {
                    return (
                      <th
                        ref={typeFilterThRef}
                        class="frame-table__th frame-table__th--filter frame-table__th--filter-selectable"
                        classList={{ 'frame-table__th--filter-active': !!filterType() }}
                        data-open={isTypeFilterOpen()}
                        title="按报文类型筛选"
                        onClick={handleTypeFilterToggle}
                        onKeyDown={(e) => {
                          if (e.key === 'Enter' || e.key === ' ') {
                            e.preventDefault();
                            handleTypeFilterToggle(e);
                          }
                        }}
                        role="button"
                        tabIndex={0}
                      >
                        <span class="frame-table__filter-select-trigger">
                          {filterType() || '全部'}
                        </span>
                        <ChevronDown
                          size={10}
                          class="frame-table__filter-select-chevron"
                          classList={{ 'frame-table__filter-select-chevron--open': isTypeFilterOpen() }}
                        />
                      </th>
                    );
                  }
                  if (col.key === 'direction') {
                    return (
                      <th
                        ref={directionFilterThRef}
                        class="frame-table__th frame-table__th--filter frame-table__th--filter-selectable"
                        classList={{ 'frame-table__th--filter-active': !!filterDirection() }}
                        data-open={isDirectionFilterOpen()}
                        title="按报文方向筛选"
                        onClick={handleDirectionFilterToggle}
                        onKeyDown={(e) => {
                          if (e.key === 'Enter' || e.key === ' ') {
                            e.preventDefault();
                            handleDirectionFilterToggle(e);
                          }
                        }}
                        role="button"
                        tabIndex={0}
                      >
                        <span class="frame-table__filter-select-trigger">
                          {filterDirection() || '全部'}
                        </span>
                        <ChevronDown
                          size={10}
                          class="frame-table__filter-select-chevron"
                          classList={{ 'frame-table__filter-select-chevron--open': isDirectionFilterOpen() }}
                        />
                      </th>
                    );
                  }
                  const s = signals[col.key];
                  return (
                    <th class="frame-table__th frame-table__th--filter">
                      <input
                        class="frame-table__filter-input"
                        type="text"
                        value={s?.get() ?? ''}
                        onInput={(e) => s?.set(e.currentTarget.value)}
                        aria-label={`${col.label}筛选`}
                        title={`${col.label}筛选`}
                        spellcheck={false}
                      />
                    </th>
                  );
                })}
              </tr>
            )}
          </thead>
          <tbody>
            <tr style={{ height: `${(displayFrameOffset() + startIndex()) * ROW_HEIGHT}px` }} />
            <For each={visibleRows()}>{(row) => {
              if (row.kind === 'signal') {
                return (
                  <tr
                    class="frame-table__row frame-table__sub-row"
                    style={{ height: `${ROW_HEIGHT}px` }}
                    onClick={(e) => handleRowClick(row.parentDisplayIdx, e)}
                  >
                    <td
                      colspan={1 + visibleColumns().length}
                      class="frame-table__td frame-table__td--signal"
                    >
                      <span class="frame-table__signal-name">{row.signal.name}</span>
                      <span class="frame-table__signal-eq"> = </span>
                      <span class="frame-table__signal-value">
                        {row.signal.physical_value.toFixed(2)}{row.signal.unit ? ` ${row.signal.unit}` : ''}
                      </span>
                      {row.signal.label && (
                        <span class="frame-table__signal-meaning">（{row.signal.label}）</span>
                      )}
                      {row.signal.comment && (
                        <span class="frame-table__signal-description"> · {row.signal.comment}</span>
                      )}
                    </td>
                  </tr>
                );
              }

              const frame = row.frame;
              const idx = row.displayIdx;
              const isBrs = frame.is_brs;
              const typeLabel = frame.is_error
                ? 'ErrorFrame'
                : frame.is_fd
                  ? (isBrs ? 'CAN FD(加速)' : 'CAN FD')
                  : 'CAN';
              const typeClass = frame.is_error
                ? 'error'
                : frame.is_fd
                  ? (isBrs ? 'canfd-brs' : 'canfd')
                  : 'can';
              const hasSignals = !!(frame.signals && frame.signals.length > 0);
              return (
                <tr
                  class="frame-table__row"
                  classList={{
                    'frame-table__row--selected': selectedRow() === idx,
                    'frame-table__row--multi-selected':
                      selectedRows().has(idx) && selectedRow() !== idx,
                    'frame-table__row--even': idx % 2 === 0,
                    'frame-table__row--search-hit':
                      isSearchOpen() && selectedRow() !== idx && searchMatchSet().has(idx),
                    'frame-table__row--search-current': isSearchOpen() && searchCurrentFrameIndex() === idx,
                  }}
                  style={{ height: `${ROW_HEIGHT}px` }}
                  onMouseDown={(e) => {
                    if (e.shiftKey) e.preventDefault();
                  }}
                  onClick={(e) => handleRowClick(idx, e)}
                  onContextMenu={(e) => handleRowContextMenu(e, idx)}
                >
                  <td class="frame-table__td frame-table__td--icon">
                    <span
                      class="frame-table__star"
                      classList={{ 'frame-table__star--marked': markedFrames().has(idx) }}
                      onClick={(e: MouseEvent) => { e.stopPropagation(); toggleMarkFrame(idx); }}
                      title={markedFrames().has(idx) ? '取消标记' : '标记'}
                    >
                      <Star size={13} fill={markedFrames().has(idx) ? 'currentColor' : 'none'} />
                    </span>
                  </td>
                  <td class="frame-table__td frame-table__td--time">
                    <span
                      class={hasSignals ? 'frame-table__expand-toggle' : 'frame-table__expand-spacer'}
                      onClick={hasSignals ? (e: MouseEvent) => { e.stopPropagation(); toggleFrameExpand(idx); } : undefined}
                    >
                      {hasSignals && (expandedFrames().has(idx) ? <ChevronDown size={12} /> : <ChevronRight size={12} />)}
                    </span>
                    {formatTimestamp(frame, idx)}
                  </td>
                  <td class="frame-table__td frame-table__td--channel">{channelLabel(frame.bus_id)}</td>
                  <td class="frame-table__td frame-table__td--canid">
                    {formatCanId(frame.can_id, frame.is_extended)}
                  </td>
                  {visibleColumns().some((c) => c.key === 'name') && (
                    <td class="frame-table__td frame-table__td--name">{frame.message_name ?? ''}</td>
                  )}
                  <td class="frame-table__td frame-table__td--type">
                    <span class={`frame-table__type-badge frame-table__type-badge--${typeClass}`}>
                      {typeLabel}
                    </span>
                  </td>
                  <td class="frame-table__td frame-table__td--direction">
                    <span class={`frame-table__direction-badge${frame.is_tx ? ' frame-table__direction-badge--tx' : ''}`}>{getDirection(frame)}</span>
                  </td>
                  <td class="frame-table__td frame-table__td--dlc">{frame.dlc}</td>
                  <td class="frame-table__td frame-table__td--data">
                    {frame.data.slice(0, frame.dlc).map((byte, byteIdx, arr) => {
                      const origIdx = idx;
                      const key = `${origIdx}-${byteIdx}`;
                      const isFlashing = !!flashingBytes()[key];
                      const hex = byte.toString(16).padStart(2, '0').toUpperCase();
                      return (
                        <span>
                          <span
                            classList={{ 'byte-changed': isFlashing }}
                          >
                            {hex}
                          </span>
                          {byteIdx < arr.length - 1 && ' '}
                        </span>
                      );
                    })}
                  </td>
                </tr>
              );
            }}</For>
            <tr style={{ height: `${Math.max(0, totalHeight() - (displayFrameOffset() + endIndex()) * ROW_HEIGHT)}px` }} />
          </tbody>
        </table>

        {/* 空状态 */}
        <Show when={displayTotalFrameCount() === 0}>
          <div class="frame-table__empty">
            <Activity size={40} stroke-width={1.2} />
          </div>
        </Show>
          </div>

          {/* ---- 状态栏 ---- */}
          <div class="frame-table__statusbar">
            <div class="frame-table__statusbar-left">
              {isPaused() && <span class="frame-table__statusbar-label">已暂停</span>}
              {props.cacheLimitReached && (
                <span class="frame-table__statusbar-label">
                  缓存已满，回放已暂停
                </span>
              )}
              {props.hiddenTraceFrames > 0 && (
                <span class="frame-table__statusbar-label">
                  {props.cacheFullPolicy === 'evict-oldest'
                    ? `缓存达到上限，已淘汰 ${props.hiddenTraceFrames.toLocaleString()} 条最旧报文`
                    : props.cacheFullPolicy === 'clear-all'
                      ? `缓存达到上限，已清理 ${props.hiddenTraceFrames.toLocaleString()} 条历史报文`
                      : `缓存达到上限，${props.hiddenTraceFrames.toLocaleString()} 条超额报文未缓存`}
                </span>
              )}
            </div>
            <div class="frame-table__statusbar-right">
              <span class="frame-table__statusbar-item" title="报文监控与曲线缓存的近似内存占用，不含应用其他内存">
                缓存估算: {((props.estimatedCacheBytes + props.estimatedChartCacheBytes) / (1024 * 1024)).toFixed(1)} MB
              </span>
              <span class="frame-table__statusbar-item" title="本次回放实际输出的接收帧总数">
                RX: {props.receivedFrameCount.toLocaleString()}
              </span>
              <span class="frame-table__statusbar-item" title="本次回放实际输出的发送帧总数">
                TX: {props.transmittedFrameCount.toLocaleString()}
              </span>
              <span class="frame-table__statusbar-item" classList={{ 'frame-table__statusbar-item--error': !hasError(), 'frame-table__statusbar-item--error-active': hasError() }} title="本次回放错误帧总数">
                <span>Err: {props.errorFrameCount.toLocaleString()}</span>
              </span>
            </div>
          </div>
        </div>
      </div>

      {/* 右键上下文菜单 */}
      <Show when={contextMenuState() !== null}>
        <ContextMenu
          x={contextMenuState()!.x}
          y={contextMenuState()!.y}
          items={contextMenuItems()}
          onClose={() => setContextMenuState(null)}
        />
      </Show>

      {/* 设置弹窗 */}
      <Show when={isSettingsOpen()}>
        <FrameTableSettingsDialog
          settings={settings()}
          hasDbc={props.hasDbc ?? false}
          onApply={handleApplySettings}
          onClose={() => setIsSettingsOpen(false)}
        />
      </Show>
    </div>
  );
};

export default FrameTable;