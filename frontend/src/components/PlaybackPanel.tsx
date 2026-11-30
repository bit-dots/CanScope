import { Component, createSignal, createEffect, onCleanup, onMount, For, Show } from 'solid-js';
import { Portal } from 'solid-js/web';
import { invoke } from '@tauri-apps/api/core';
import { Play, Pause, Square, StepBack, StepForward, Gauge, Repeat, FilePlusCorner, FolderPlus, FileXCorner, Trash2, Settings, ChevronDown, ChevronUp, Check, Network } from 'lucide-solid';
import type { LoopScope, PlaybackMode, PlaylistFileInfo, PlaylistInfo, PlaybackState, SourceChannelMapping } from '../types';
import PanelSettingsWindow from './PanelSettingsWindow';
import ChannelMappingDialog from './ChannelMappingDialog';
import './PlaybackPanel.css';

interface PlaybackPanelProps {
  playlistInfo: PlaylistInfo | null;
  playbackState: PlaybackState;
  isActive: boolean;
  playbackMode: PlaybackMode;
  loopScope: LoopScope;
  speed: number;
  loopEnabled: boolean;
  onPlaybackControl: (action: string) => void;
  onSetPlaybackOptions: (mode: PlaybackMode, scope: LoopScope) => Promise<boolean>;
  onSetSpeed: (speed: number) => void;
  onSetLoop: (enabled: boolean) => void;
  onStepForward: () => Promise<number | null>;
  onStepBack: () => Promise<number | null>;
  onSeek: (timestamp: number) => Promise<void> | void;
  onClearPlaylist: () => Promise<boolean>;
  onRefreshPlaylist: () => Promise<void> | void;
  onSetFileChannelMapping: (filePath: string, mappings: SourceChannelMapping[]) => Promise<void>;
}

function formatDuration(seconds: number | null): string {
  if (seconds === null || seconds === undefined) return '--';
  const m = Math.floor(seconds / 60);
  const s = Math.floor(seconds % 60);
  return `${m}:${s.toString().padStart(2, '0')}`;
}

function formatTime(seconds: number | null): string {
  if (seconds === null || seconds === undefined) return '00:00:00.000';
  const totalMs = Math.max(0, Math.round(seconds * 1000));
  const h = Math.floor(totalMs / 3_600_000);
  const m = Math.floor((totalMs % 3_600_000) / 60_000);
  const s = Math.floor((totalMs % 60_000) / 1000);
  const ms = totalMs % 1000;
  return `${h.toString().padStart(2, '0')}:${m.toString().padStart(2, '0')}:${s.toString().padStart(2, '0')}.${ms.toString().padStart(3, '0')}`;
}

function formatBoundaryTime(
  offsetSec: number | null,
  timestampOrigin: number,
  startTime: string | null,
  includeDate = false,
): string {
  if (offsetSec === null || offsetSec === undefined) return '--:--:--.---';
  const timestampSec = timestampOrigin + offsetSec;
  if (!startTime) return formatTime(timestampSec);
  const base = new Date(startTime);
  if (isNaN(base.getTime())) return formatTime(timestampSec);
  const abs = new Date(base.getTime() + Math.round(timestampSec * 1000));
  const h = abs.getHours().toString().padStart(2, '0');
  const m = abs.getMinutes().toString().padStart(2, '0');
  const s = abs.getSeconds().toString().padStart(2, '0');
  const ms = abs.getMilliseconds().toString().padStart(3, '0');
  const date = includeDate
    ? `${abs.getFullYear().toString().padStart(4, '0')}-${(abs.getMonth() + 1).toString().padStart(2, '0')}-${abs.getDate().toString().padStart(2, '0')} `
    : '';
  return `${date}${h}:${m}:${s}.${ms}`;
}

function formatFrameCount(count: number | null): string {
  if (count === null || count === undefined) return '--';
  if (count >= 1_000_000) {
    return (count / 1_000_000).toFixed(2) + 'M';
  }
  if (count >= 1_000) {
    return (count / 1_000).toFixed(1) + 'K';
  }
  return count.toString();
}

const PlaybackPanel: Component<PlaybackPanelProps> = (props) => {
  const [currentTime, setCurrentTime] = createSignal<number>(0);
  const [isDragging, setIsDragging] = createSignal(false);
  const [mappingFile, setMappingFile] = createSignal<PlaylistFileInfo | null>(null);
  let timelineRef!: HTMLDivElement;

  // 倍速下拉菜单
  const SPEED_OPTIONS = [0.1, 0.25, 0.5, 0.75, 1, 1.5, 2, 4, 8, 16, 32];
  const [isSpeedMenuOpen, setIsSpeedMenuOpen] = createSignal(false);
  const [speedMenuPos, setSpeedMenuPos] = createSignal({ left: 0, top: 0 });
  let speedBtnRef!: HTMLButtonElement;
  let speedMenuRef!: HTMLDivElement;

  // 文件列表多选
  const [selectedFiles, setSelectedFiles] = createSignal<Set<number>>(new Set());
  const [selectedFileAnchor, setSelectedFileAnchor] = createSignal<number | null>(null);

  // 全局时间轴 hover 提示
  const [timelineHover, setTimelineHover] = createSignal<{ time: number; x: number; y: number } | null>(null);

  // 回放设置模态框
  const [showSettings, setShowSettings] = createSignal(false);
  const [settingsCategory, setSettingsCategory] = createSignal<'playbackMode' | 'loopScope'>('playbackMode');
  const [settingsDraft, setSettingsDraft] = createSignal<{
    playbackMode: PlaybackMode;
    loopScope: LoopScope;
  }>({
    playbackMode: 'continuous',
    loopScope: 'all',
  });

  // 当前播放到的文件索引 (基于 currentTime 估算)
  const currentFileIndex = () => {
    const t = currentTime();
    const fls = files();
    if (fls.length === 0) return -1;
    let acc = 0;
    for (let i = 0; i < fls.length; i++) {
      const f = fls[i];
      if (!f.enabled) continue;
      const dur = (f.playEndOffset ?? f.duration ?? 0) - f.playStartOffset;
      if (t >= acc && t < acc + dur) return i;
      acc += dur;
    }
    return -1;
  };

  // 获取每个文件的播放游标位置 (% of full file duration) 和 全局时间偏移
  const getFilePlayheadInfo = (fileIndex: number) => {
    const fls = files();
    const t = currentTime();
    let globalAcc = 0;
    for (let i = 0; i < fls.length; i++) {
      const f = fls[i];
      if (!f.enabled) continue;
      const effDur = (f.playEndOffset ?? f.duration ?? 0) - f.playStartOffset;
      if (i === fileIndex) {
        if (!f.duration || f.duration <= 0) return { percent: -1, state: 'none' as const };
        const localTime = t - globalAcc + f.playStartOffset;
        if (t < globalAcc) return { percent: -1, state: 'pending' as const };
        if (t >= globalAcc + effDur) return { percent: 100, state: 'completed' as const };
        return { percent: (localTime / f.duration) * 100, state: 'playing' as const };
      }
      globalAcc += effDur;
    }
    return { percent: -1, state: 'none' as const };
  };

  const handleSpeedMenuToggle = (e: MouseEvent) => {
    e.stopPropagation();
    const willOpen = !isSpeedMenuOpen();
    if (willOpen && speedBtnRef) {
      const rect = speedBtnRef.getBoundingClientRect();
      setSpeedMenuPos({ left: rect.left, top: rect.bottom + 4 });
    }
    setIsSpeedMenuOpen(willOpen);
  };

  const handleSpeedSelect = (speed: number) => {
    props.onSetSpeed(speed);
    setIsSpeedMenuOpen(false);
  };

  const handleStepForward = async () => {
    const timestamp = await props.onStepForward();
    if (timestamp !== null) setCurrentTime(timestamp);
  };

  const handleStepBack = async () => {
    const timestamp = await props.onStepBack();
    if (timestamp !== null) setCurrentTime(timestamp);
  };

  const closeSpeedMenu = (e: MouseEvent) => {
    if (speedBtnRef && speedBtnRef.contains(e.target as Node)) return;
    if (speedMenuRef && speedMenuRef.contains(e.target as Node)) return;
    setIsSpeedMenuOpen(false);
  };

  const clearTimelineHover = () => {
    setHoverTip(null);
    setTimelineHover(null);
  };
  const handleWindowBlur = () => clearTimelineHover();
  const handleVisibilityChange = () => {
    if (document.hidden) clearTimelineHover();
  };

  let handleKeyDown: (e: KeyboardEvent) => void;

  onMount(() => {
    document.addEventListener('click', closeSpeedMenu);
    window.addEventListener('blur', handleWindowBlur);
    document.addEventListener('visibilitychange', handleVisibilityChange);
    handleKeyDown = (e: KeyboardEvent) => {
      if (showSettings()) {
        if (e.key === 'Escape') {
          e.preventDefault();
          handleSettingsCancel();
        }
        return;
      }

      if (e.key === 'Escape' && isSpeedMenuOpen()) {
        e.preventDefault();
        setIsSpeedMenuOpen(false);
        return;
      }

      if (!props.isActive) return;

      const target = e.target;
      if (
        target instanceof HTMLElement &&
        (target.isContentEditable ||
          target.closest('input, textarea, select, button, a, [role="button"]'))
      ) {
        return;
      }

      if (e.code === 'Space' && !e.repeat && !e.ctrlKey && !e.metaKey && !e.altKey) {
        e.preventDefault();
        if (props.playbackState === 'playing') {
          props.onPlaybackControl('pause');
        } else {
          props.onPlaybackControl('play');
        }
      } else if (e.key === 'Escape' && props.playbackState !== 'stopped') {
        e.preventDefault();
        props.onPlaybackControl('stop');
      }
    };
    document.addEventListener('keydown', handleKeyDown);
  });

  onCleanup(() => {
    document.removeEventListener('click', closeSpeedMenu);
    document.removeEventListener('keydown', handleKeyDown!);
    window.removeEventListener('blur', handleWindowBlur);
    document.removeEventListener('visibilitychange', handleVisibilityChange);
  });

  const progress = () => {
    const dur = props.playlistInfo?.totalDuration;
    if (!dur || dur <= 0) return 0;
    return Math.min(currentTime() / dur, 1);
  };

  const files = () => props.playlistInfo?.files ?? [];
  const totalDuration = () => props.playlistInfo?.totalDuration ?? null;
  const enabledCount = () => props.playlistInfo?.enabledCount ?? 0;
  const fileCount = () => props.playlistInfo?.fileCount ?? 0;

  // --- Sync currentTime from playback progress ---
  createEffect(() => {
    if (props.playbackState === 'playing') {
      const interval = setInterval(async () => {
        if (isDragging() || fileTimelineDrag()) return;
        try {
          const p: number | null = await invoke('get_progress');
          if (!isDragging() && !fileTimelineDrag() && p !== null && props.playlistInfo?.totalDuration) {
            setCurrentTime(p * props.playlistInfo.totalDuration);
          }
        } catch {
          // ignore
        }
      }, 200);
      onCleanup(() => clearInterval(interval));
    }
  });

  // --- IPC helpers ---
  const handleAddFile = async () => {
    try {
      const { open } = await import('@tauri-apps/plugin-dialog');
      const selected = await open({
        title: '添加回放文件',
        filters: [
          { name: 'ASC CAN 日志文件', extensions: ['asc'] },
          { name: 'CSV CAN 日志文件', extensions: ['csv'] },
        ],
        multiple: true,
      });
      if (!selected) return;

      const paths = Array.isArray(selected) ? selected : [selected];
      const duplicates: string[] = [];
      const failures: string[] = [];
      for (const path of paths) {
        if (typeof path === 'string') {
          try {
            await invoke('playlist_add', { path });
          } catch (e) {
            const msg = String(e);
            if (msg.includes('文件已存在')) {
              duplicates.push(path);
            } else {
              console.error('Failed to add file:', e);
              failures.push(`${path}: ${msg}`);
            }
          }
        }
      }
      props.onRefreshPlaylist();
      const messages: string[] = [];
      if (duplicates.length > 0) {
        messages.push(`以下文件已存在，已跳过：\n${duplicates.join('\n')}`);
      }
      if (failures.length > 0) {
        messages.push(`以下文件未能添加。回放目前支持 ASC 和 CSV 格式：\n${failures.join('\n')}`);
      }
      if (messages.length > 0) {
        alert(messages.join('\n\n'));
      }
    } catch (e) {
      console.error('Failed to add file:', e);
      alert(`添加回放文件失败：${String(e)}`);
    }
  };

  const handleAddFolder = async () => {
    try {
      const { open } = await import('@tauri-apps/plugin-dialog');
      const selected = await open({
        title: '选择包含 CAN 日志的文件夹',
        directory: true,
        multiple: false,
      });
      if (!selected) return;

      const folderPath = typeof selected === 'string' ? selected : null;
      if (!folderPath) return;

      const result: { addedCount: number; failedFiles: string[] } = await invoke(
        'playlist_add_folder',
        { folderPath },
      );
      props.onRefreshPlaylist();
      if (result.failedFiles.length > 0) {
        const summary = `已添加 ${result.addedCount} 个文件，${result.failedFiles.length} 个文件未能导入：`;
        alert(`${summary}\n${result.failedFiles.join('\n')}`);
      }
    } catch (e) {
      console.error('Failed to add folder:', e);
      alert(`添加文件夹失败：${String(e)}`);
    }
  };

  const handleClearAll = async () => {
    if (!await props.onClearPlaylist()) return;
    setCurrentTime(0);
    setSelectedFiles(new Set<number>());
    setSelectedFileAnchor(null);
  };

  const handleApplyChannelMapping = async (mappings: SourceChannelMapping[]) => {
    const file = mappingFile();
    if (!file) return;
    try {
      await props.onSetFileChannelMapping(file.filePath, mappings);
      setMappingFile(null);
    } catch (error) {
      console.error('Failed to set channel mapping:', error);
      alert(`保存通道映射失败：${String(error)}`);
    }
  };

  const handleSelectAll = async () => {
    const allEnabled = files().every((f) => f.enabled);
    try {
      if (allEnabled) {
        // 全不选
        for (let i = 0; i < files().length; i++) {
          await invoke('playlist_toggle', { index: i, enabled: false });
        }
      } else {
        // 全选
        for (let i = 0; i < files().length; i++) {
          await invoke('playlist_toggle', { index: i, enabled: true });
        }
      }
      props.onRefreshPlaylist();
    } catch (e) {
      console.error('Failed to toggle all files:', e);
    }
  };

  // 单文件时间轴拖拽
  const [draggingOffset, setDraggingOffset] = createSignal<{
    fileIndex: number;
    handle: 'start' | 'end';
  } | null>(null);

  // 拖拽中的实时预览偏移量 — 驱动 handle 和游标跟随鼠标
  const [dragPreview, setDragPreview] = createSignal<{
    fileIndex: number;
    handle: 'start' | 'end';
    offset: number;
  } | null>(null);

  // 文件时间轴拖拽跳转
  const [fileTimelineDrag, setFileTimelineDrag] = createSignal<{ fileIndex: number } | null>(null);

  // 时间轴 hover 时间提示
  const [hoverTip, setHoverTip] = createSignal<{ fileIndex: number; time: number; x: number; y: number } | null>(null);

  const handleTimelineMouseMove = (e: MouseEvent, fileIndex: number) => {
    const file = files()[fileIndex];
    if (!file || file.duration == null || file.duration === 0) { setHoverTip(null); return; }
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    setHoverTip({ fileIndex, time: ratio * file.duration, x: e.clientX, y: rect.top });
  };

  const handleTimelineMouseLeave = () => setHoverTip(null);

  // 文件时间轴点击/拖拽 → 设置该文件的播放起点
  const handleFileTimelineMouseDown = (e: MouseEvent, fileIndex: number) => {
    e.preventDefault();
    e.stopPropagation();
    if (e.button !== 0) return;

    const bar = (e.currentTarget as HTMLElement).closest('.playback-panel__file-timeline') as HTMLElement | null;
    if (!bar) return;

    const file = files()[fileIndex];
    if (!file || file.duration == null || file.duration <= 0) return;
    const fileDuration = file.duration;
    const end = file.playEndOffset ?? fileDuration;
    const minSpan = Math.min(0.1, fileDuration);
    const maxStart = Math.max(0, Math.min(end, fileDuration) - minSpan);

    const computeOffset = (ev: MouseEvent): number => {
      const rect = bar.getBoundingClientRect();
      if (rect.width <= 0) return file.playStartOffset;
      const ratio = Math.max(0, Math.min(1, (ev.clientX - rect.left) / rect.width));
      return Math.min(ratio * fileDuration, maxStart);
    };

    const getGlobalStartOffset = (): number | null => {
      let globalOffset = 0;
      for (const previous of files().slice(0, fileIndex)) {
        if (!previous.enabled) continue;
        if (previous.duration == null || previous.duration <= 0) return null;
        const previousStart = Math.max(0, Math.min(previous.playStartOffset, previous.duration));
        const previousEnd = Math.max(
          previousStart,
          Math.min(previous.playEndOffset ?? previous.duration, previous.duration),
        );
        globalOffset += previousEnd - previousStart;
      }
      return globalOffset;
    };

    const initialOffset = computeOffset(e);
    setDraggingOffset({ fileIndex, handle: 'start' });
    setDragPreview({ fileIndex, handle: 'start', offset: initialOffset });
    setFileTimelineDrag({ fileIndex });
    document.body.style.cursor = 'col-resize';
    document.body.style.userSelect = 'none';

    const onMove = (ev: MouseEvent) => {
      setDragPreview({ fileIndex, handle: 'start', offset: computeOffset(ev) });
    };

    const onUp = async (ev: MouseEvent) => {
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
      document.body.style.cursor = '';
      document.body.style.userSelect = '';
      const newStart = computeOffset(ev);
      const globalStart = getGlobalStartOffset();

      try {
        await invoke('playlist_set_offset', {
          index: fileIndex,
          playStartOffset: newStart,
          playEndOffset: file.playEndOffset ?? fileDuration,
        });
        await props.onRefreshPlaylist();
        if (file.enabled && globalStart !== null) {
          setCurrentTime(globalStart);
          await props.onSeek(globalStart);
        }
      } catch (err) {
        console.error('Failed to set playback start offset:', err);
      } finally {
        setDraggingOffset(null);
        setDragPreview(null);
        setFileTimelineDrag(null);
      }
    };

    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
  };

  // 列宽拖拽调整
  const [nameColumnWidth, setNameColumnWidth] = createSignal(200);
  const [timelineColumnWidth, setTimelineColumnWidth] = createSignal(180);
  const [isResizing, setIsResizing] = createSignal(false);
  let resizeStartX = 0;
  let resizeStartWidth = 0;

  const handleNameResizeStart = (e: MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    resizeStartX = e.clientX;
    resizeStartWidth = nameColumnWidth();
    setIsResizing(true);

    const onMove = (ev: MouseEvent) => {
      const delta = ev.clientX - resizeStartX;
      setNameColumnWidth(Math.max(100, Math.min(600, resizeStartWidth + delta)));
    };
    const onUp = () => {
      document.removeEventListener('mousemove', onMove);
      document.removeEventListener('mouseup', onUp);
      setIsResizing(false);
    };
    document.addEventListener('mousemove', onMove);
    document.addEventListener('mouseup', onUp);
  };

  const handleTimelineResizeStart = (e: MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    resizeStartX = e.clientX;
    resizeStartWidth = timelineColumnWidth();
    setIsResizing(true);

    const onMove = (ev: MouseEvent) => {
      const delta = ev.clientX - resizeStartX;
      setTimelineColumnWidth(Math.max(80, Math.min(400, resizeStartWidth + delta)));
    };
    const onUp = () => {
      document.removeEventListener('mousemove', onMove);
      document.removeEventListener('mouseup', onUp);
      setIsResizing(false);
    };
    document.addEventListener('mousemove', onMove);
    document.addEventListener('mouseup', onUp);
  };

  createEffect(() => {
    if (isResizing()) {
      document.body.style.cursor = 'col-resize';
      document.body.style.userSelect = 'none';
    } else {
      document.body.style.cursor = '';
      document.body.style.userSelect = '';
    }
  });

  const handleOffsetMouseDown = (e: MouseEvent, fileIndex: number, handle: 'start' | 'end') => {
    e.stopPropagation();
    e.preventDefault();

    const file = files()[fileIndex];
    if (!file || file.duration == null || file.duration === 0) return;
    const fileDuration = file.duration;

    // 缓存时间轴条引用，避免 onMove 中 ev.currentTarget 指向 document
    const bar = (e.currentTarget as HTMLElement).closest('.playback-panel__file-timeline') as HTMLElement | null;
    if (!bar) return;

    const initialOffset = handle === 'start' ? file.playStartOffset : (file.playEndOffset ?? fileDuration);
    setDraggingOffset({ fileIndex, handle });
    setDragPreview({ fileIndex, handle, offset: initialOffset });
    document.body.style.cursor = 'col-resize';
    document.body.style.userSelect = 'none';

    const onMove = (ev: MouseEvent) => {
      const rect = bar.getBoundingClientRect();
      const ratio = Math.max(0, Math.min(1, (ev.clientX - rect.left) / rect.width));
      const newOffset = ratio * fileDuration;
      const current = draggingOffset();
      if (!current) return;

      if (current.handle === 'start') {
        const end = file.playEndOffset ?? fileDuration;
        const clamped = Math.max(0, Math.min(newOffset, end - 0.1));
        setDragPreview({ fileIndex, handle: 'start', offset: clamped });
      } else {
        const minEnd = file.playStartOffset + 0.1;
        const clamped = Math.min(fileDuration, Math.max(minEnd, newOffset));
        setDragPreview({ fileIndex, handle: 'end', offset: clamped });
      }
    };

    const onUp = async () => {
      document.removeEventListener('mousemove', onMove);
      document.removeEventListener('mouseup', onUp);
      document.body.style.cursor = '';
      document.body.style.userSelect = '';

      const preview = dragPreview();
      if (!preview) {
        setDraggingOffset(null);
        document.body.style.cursor = '';
        document.body.style.userSelect = '';
        return;
      }

      const newOffset = preview.offset;
      let startOffset = file.playStartOffset;
      let endOffset = file.playEndOffset;
      const safeEnd = endOffset ?? fileDuration;

      if (preview.handle === 'start') {
        startOffset = Math.max(0, Math.min(newOffset, safeEnd - 0.1));
      } else {
        const minEnd = startOffset + 0.1;
        endOffset = Math.min(fileDuration, Math.max(minEnd, newOffset));
      }

      setDraggingOffset(null);
      setDragPreview(null);

      try {
        await invoke('playlist_set_offset', {
          index: preview.fileIndex,
          playStartOffset: startOffset,
          playEndOffset: endOffset,
        });
        props.onRefreshPlaylist();
      } catch (e) {
        console.error('Failed to set offset:', e);
      }
    };

    document.addEventListener('mousemove', onMove);
    document.addEventListener('mouseup', onUp);
  };

  const handleFileClick = (index: number, e?: MouseEvent) => {
    const ctrl = e?.ctrlKey || e?.metaKey;
    const shift = e?.shiftKey;

    if (ctrl) {
      setSelectedFiles((prev) => {
        const next = new Set(prev);
        if (next.has(index)) {
          next.delete(index);
        } else {
          next.add(index);
        }
        return next;
      });
      setSelectedFileAnchor(index);
    } else if (shift && selectedFileAnchor() !== null) {
      const anchor = selectedFileAnchor()!;
      const lo = Math.min(anchor, index);
      const hi = Math.max(anchor, index);
      const next = new Set<number>();
      for (let i = lo; i <= hi; i++) next.add(i);
      setSelectedFiles(next);
    } else {
      setSelectedFileAnchor(index);
      setSelectedFiles(new Set([index]));
    }
  };

  const handleRemoveSelected = async () => {
    const indices = [...selectedFiles()]
      .filter((index) => index >= 0 && index < files().length)
      .sort((a, b) => b - a);
    if (indices.length === 0) return;

    try {
      for (const index of indices) {
        await invoke('playlist_remove', { index });
      }
      props.onRefreshPlaylist();
    } catch (e) {
      console.error('Failed to remove selected files:', e);
      props.onRefreshPlaylist();
    } finally {
      setSelectedFiles(new Set<number>());
      setSelectedFileAnchor(null);
    }
  };

  const handleSettings = () => {
    setSettingsCategory('playbackMode');
    setSettingsDraft({
      playbackMode: props.playbackMode,
      loopScope: props.loopScope,
    });
    setShowSettings(true);
  };

  const handleSettingsApply = async () => {
    const d = settingsDraft();
    if (await props.onSetPlaybackOptions(d.playbackMode, d.loopScope)) {
      setShowSettings(false);
    }
  };

  const handleSettingsCancel = () => {
    setShowSettings(false);
  };

  const handleSettingsReset = () => {
    setSettingsDraft({
      playbackMode: 'continuous',
      loopScope: 'all',
    });
  };

  const handleToggleFile = async (index: number, enabled: boolean) => {
    try {
      await invoke('playlist_toggle', { index, enabled });
      props.onRefreshPlaylist();
    } catch (e) {
      console.error('Failed to toggle file:', e);
    }
  };

  // --- Timeline interaction ---
  const computeTimestamp = (e: MouseEvent): number => {
    const dur = props.playlistInfo?.totalDuration;
    if (!dur) return 0;
    const rect = timelineRef.getBoundingClientRect();
    const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    return ratio * dur;
  };

  const handleTimelineMouseDown = (e: MouseEvent) => {
    const ts = computeTimestamp(e);
    setCurrentTime(ts);
    setIsDragging(true);

    const onMouseMove = (ev: MouseEvent) => {
      setCurrentTime(computeTimestamp(ev));
    };
    const onMouseUp = async (ev: MouseEvent) => {
      const finalTs = computeTimestamp(ev);
      setCurrentTime(finalTs);
      window.removeEventListener('mousemove', onMouseMove);
      window.removeEventListener('mouseup', onMouseUp);
      try {
        await props.onSeek(finalTs);
      } finally {
        setIsDragging(false);
      }
    };
    window.addEventListener('mousemove', onMouseMove);
    window.addEventListener('mouseup', onMouseUp);
  };

  return (
    <div class="playback-panel">
      {/* ---- 工具栏 ---- */}
      <div class="playback-panel__toolbar">
        {/* 播放控制 */}
        <button
          class="playback-panel__tool-btn"
          title="上一帧"
          aria-label="上一帧"
          disabled={enabledCount() === 0 || props.playbackState === 'playing'}
          onClick={handleStepBack}
        >
          <StepBack size={14} />
        </button>

        <Show
          when={props.playbackState === 'playing'}
          fallback={
            <button
              class="playback-panel__tool-btn"
              classList={{ 'playback-panel__tool-btn--accent': true }}
              title="播放"
              aria-label="播放"
              onClick={() => props.onPlaybackControl('play')}
            >
              <Play size={14} />
            </button>
          }
        >
          <button
            class="playback-panel__tool-btn"
            classList={{ 'playback-panel__tool-btn--active': true }}
            title="暂停"
            aria-label="暂停"
            onClick={() => props.onPlaybackControl('pause')}
          >
            <Pause size={14} />
          </button>
        </Show>

        <button
          class="playback-panel__tool-btn"
          title="下一帧"
          aria-label="下一帧"
          disabled={enabledCount() === 0 || props.playbackState === 'playing'}
          onClick={handleStepForward}
        >
          <StepForward size={14} />
        </button>

        <button
          class="playback-panel__tool-btn"
          title="停止"
          aria-label="停止"
          disabled={props.playbackState === 'stopped'}
          onClick={() => props.onPlaybackControl('stop')}
        >
          <Square size={14} />
        </button>

        <button
          ref={speedBtnRef}
          class="playback-panel__tool-btn"
          classList={{ 'playback-panel__tool-btn--active': isSpeedMenuOpen() }}
          title={`播放速度: ${props.speed}x`}
          aria-label="播放速度"
          onClick={handleSpeedMenuToggle}
        >
          <Gauge size={14} />
          {isSpeedMenuOpen() ? <ChevronUp size={10} /> : <ChevronDown size={10} />}
        </button>

        <button
          class="playback-panel__tool-btn"
          classList={{ 'playback-panel__tool-btn--active': props.loopEnabled }}
          title={props.loopEnabled ? '循环播放: 开' : '循环播放: 关'}
          aria-label="循环播放"
          onClick={() => props.onSetLoop(!props.loopEnabled)}
        >
          <Repeat size={14} />
        </button>

        <div class="playback-panel__tool-sep" />

        {/* 文件管理 */}
        <button
          class="playback-panel__tool-btn"
          title="添加文件"
          aria-label="添加文件"
          onClick={handleAddFile}
        >
          <FilePlusCorner size={14} />
        </button>
        <button
          class="playback-panel__tool-btn"
          title="添加文件夹"
          aria-label="添加文件夹"
          onClick={handleAddFolder}
        >
          <FolderPlus size={14} />
        </button>
        <button
          class="playback-panel__tool-btn"
          title="移除选中文件"
          aria-label="移除选中文件"
          disabled={selectedFiles().size === 0}
          onClick={handleRemoveSelected}
        >
          <FileXCorner size={14} />
        </button>
        <button
          class="playback-panel__tool-btn"
          title="清空列表"
          aria-label="清空列表"
          disabled={files().length === 0}
          onClick={handleClearAll}
        >
          <Trash2 size={14} />
        </button>

        <div class="playback-panel__tool-sep" />

        {/* 设置 */}
        <button
          class="playback-panel__tool-btn"
          title="回放设置"
          aria-label="回放设置"
          onClick={handleSettings}
        >
          <Settings size={14} />
        </button>
      </div>

      {/* 倍速下拉菜单 */}
      <Portal>
        <div
          ref={speedMenuRef}
          class="playback-panel__speed-menu"
          classList={{ 'playback-panel__speed-menu--open': isSpeedMenuOpen() }}
          role="menu"
          style={{
            left: `${speedMenuPos().left}px`,
            top: `${speedMenuPos().top}px`,
            display: isSpeedMenuOpen() ? 'flex' : 'none',
          }}
        >
          {SPEED_OPTIONS.map((speed) => (
            <button
              class="playback-panel__speed-menu-item"
              classList={{ 'playback-panel__speed-menu-item--selected': props.speed === speed }}
              role="menuitem"
              onClick={() => handleSpeedSelect(speed)}
            >
              <span class="playback-panel__speed-menu-check">
                {props.speed === speed && <Check size={12} />}
              </span>
              <span class="playback-panel__speed-menu-label">{speed}x</span>
            </button>
          ))}
        </div>
      </Portal>

      {/* ---- 文件列表 ---- */}
      <div class="playback-panel__file-list">
        <Show when={files().length === 0}>
          <div class="playback-panel__file-list-empty">
            暂无回放文件
            <br />
            点击工具栏 <FilePlusCorner size={12} style="display:inline;vertical-align:middle" /> 添加 CAN 日志文件
            <br />
            支持 ASC / CSV 格式
          </div>
        </Show>
        <Show when={files().length > 0}>
          <table class="playback-panel__table">
            <colgroup>
              <col style={{ width: '40px' }} />
              <col style={{ width: `${nameColumnWidth()}px` }} />
              <col style={{ width: `${timelineColumnWidth()}px` }} />
            </colgroup>
            <thead class="playback-panel__thead">
              <tr>
                <th class="playback-panel__th playback-panel__th--check">
                  <input
                    type="checkbox"
                    checked={files().every((f) => f.enabled)}
                    onChange={handleSelectAll}
                    title="全选 / 全不选"
                  />
                </th>
                <th class="playback-panel__th playback-panel__th--name">
                  文件名
                  <div class="playback-panel__col-resizer" onMouseDown={handleNameResizeStart} />
                </th>
                <th class="playback-panel__th playback-panel__th--timeline">
                  时间轴
                  <div class="playback-panel__col-resizer" onMouseDown={handleTimelineResizeStart} />
                </th>
              </tr>
            </thead>
            <tbody>
              <For each={files()}>
                {(file, index) => (
                  <tr
                    class="playback-panel__row"
                    classList={{
                      'playback-panel__row--disabled': !file.enabled,
                      'playback-panel__row--selected': selectedFiles().has(index()),
                      'playback-panel__row--playing': props.playbackState === 'playing' && currentFileIndex() === index(),
                    }}
                    onClick={(e) => handleFileClick(index(), e)}
                  >
                    <td class="playback-panel__td playback-panel__td--check">
                      <label onClick={(e) => e.stopPropagation()}>
                        <input
                          type="checkbox"
                          checked={file.enabled}
                          onChange={(e) => handleToggleFile(index(), e.currentTarget.checked)}
                        />
                      </label>
                    </td>
                    <td class="playback-panel__td playback-panel__td--name">
                      <div class="playback-panel__file-name-row">
                        <span class="playback-panel__file-name">{file.fileName}</span>
                        <button
                          type="button"
                          class="playback-panel__channel-mapping-btn"
                          title={props.playbackState !== 'stopped'
                            ? '必须先停止回放，才能修改通道映射'
                            : '配置来源通道到逻辑通道的映射'}
                          aria-label={`配置 ${file.fileName} 的通道映射`}
                          disabled={props.playbackState !== 'stopped'}
                          onClick={(event) => {
                            event.stopPropagation();
                            setMappingFile(file);
                          }}
                        >
                          <Network size={13} />
                        </button>
                      </div>
                      <span class="playback-panel__file-meta">
                        {formatDuration(file.duration)} · {formatFrameCount(file.totalFrames)} 帧
                        {' · '}
                        {formatBoundaryTime(0, file.timestampOrigin, file.startTime, true)}
                      </span>
                    </td>
                    <td class="playback-panel__td playback-panel__td--timeline">
                      <div
                        class="playback-panel__file-timeline"
                        classList={{
                          'playback-panel__file-timeline--dragging': draggingOffset()?.fileIndex === index(),
                          'playback-panel__file-timeline--seeking': fileTimelineDrag()?.fileIndex === index(),
                          'playback-panel__file-timeline--completed':
                            props.playbackState === 'playing' && getFilePlayheadInfo(index()).state === 'completed',
                        }}
                        data-index={index()}
                        onClick={(e) => e.stopPropagation()}
                        onMouseDown={(e) => handleFileTimelineMouseDown(e, index())}
                        onMouseMove={(e) => handleTimelineMouseMove(e, index())}
                        onMouseLeave={handleTimelineMouseLeave}
                      >
                        {(() => {
                          if (file.duration == null || file.duration <= 0) return null;
                          const dp = dragPreview();
                          const effStart =
                            dp?.fileIndex === index() && dp?.handle === 'start'
                              ? dp.offset
                              : file.playStartOffset;
                          const effEnd =
                            dp?.fileIndex === index() && dp?.handle === 'end'
                              ? dp.offset
                              : (file.playEndOffset ?? file.duration);
                          const isDraggingThis = draggingOffset()?.fileIndex === index();
                          const playhead = getFilePlayheadInfo(index());
                          const showPlayhead =
                            !isDraggingThis &&
                            props.playbackState !== 'stopped' &&
                            playhead.state === 'playing';
                          const displayedStart = showPlayhead
                            ? (playhead.percent / 100) * file.duration
                            : effStart;
                          return (
                            <>
                              {/* 已跳过部分：文件开头到设定回放起点 */}
                              <div
                                class="playback-panel__file-timeline-fill playback-panel__file-timeline-fill--skipped"
                                style={{
                                  left: '0%',
                                  width: `${(effStart / file.duration) * 100}%`,
                                }}
                              />
                              {/* 已播放部分：从设定起点到当前播放位置 */}
                              <div
                                class="playback-panel__file-timeline-fill"
                                style={{
                                  left: `${(effStart / file.duration) * 100}%`,
                                  width: `${
                                    showPlayhead
                                      ? (Math.max(0, Math.min(displayedStart, effEnd) - effStart) / file.duration) * 100
                                      : 0
                                  }%`,
                                }}
                              />
                              {/* 左游标 — 开始位置，可拖动 */}
                              <div
                                class="playback-panel__file-timeline-thumb playback-panel__file-timeline-thumb--start"
                                classList={{
                                  'playback-panel__file-timeline-thumb--active':
                                    isDraggingThis && draggingOffset()!.handle === 'start',
                                }}
                                style={{ left: `${(displayedStart / file.duration) * 100}%` }}
                                onMouseDown={(e) => handleFileTimelineMouseDown(e, index())}
                                title={showPlayhead ? '当前播放位置（拖拽调整回放起点）' : '拖拽设置回放起点'}
                              />
                              {/* 右游标 — 结束位置，可拖动 */}
                              <div
                                class="playback-panel__file-timeline-thumb playback-panel__file-timeline-thumb--end"
                                classList={{
                                  'playback-panel__file-timeline-thumb--active':
                                    isDraggingThis && draggingOffset()!.handle === 'end',
                                }}
                                style={{ left: `${(effEnd / file.duration) * 100}%` }}
                                onMouseDown={(e) => handleOffsetMouseDown(e, index(), 'end')}
                                title="拖拽设置播放结束点"
                              />
                            </>
                          );
                        })()}
                      </div>
                      {/* 时间范围标签始终显示到毫秒 */}
                      {(() => {
                        const draggingStart =
                          dragPreview()?.fileIndex === index() && dragPreview()?.handle === 'start';
                        const draggingEnd =
                          dragPreview()?.fileIndex === index() && dragPreview()?.handle === 'end';
                        const startVal = draggingStart ? dragPreview()!.offset : file.playStartOffset;
                        const endVal = draggingEnd
                          ? dragPreview()!.offset
                          : (file.playEndOffset ?? file.duration!);

                        const isStartCustom = draggingStart
                          ? dragPreview()!.offset > 0
                          : file.playStartOffset > 0;
                        const isEndCustom =
                          draggingEnd || (file.playEndOffset != null && file.playEndOffset !== file.duration);

                        return (
                          <div class="playback-panel__file-timeline-labels">
                            <span
                              class="playback-panel__file-timeline-label"
                              classList={{
                                'playback-panel__file-timeline-label--custom': isStartCustom,
                              }}
                            >
                              {formatBoundaryTime(startVal, file.timestampOrigin, file.startTime)}
                            </span>
                            <span
                              class="playback-panel__file-timeline-label"
                              classList={{
                                'playback-panel__file-timeline-label--custom': isEndCustom,
                              }}
                            >
                              {formatBoundaryTime(endVal, file.timestampOrigin, file.startTime)}
                            </span>
                          </div>
                        );
                      })()}
                    </td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </Show>
      </div>

      {/* 文件时间轴 hover 时间提示 — Portal 避免被表格单元格 overflow 裁剪 */}
      <Portal>
        <Show when={hoverTip() && !fileTimelineDrag() && !draggingOffset()}>
          <div
            class="playback-panel__file-timeline-tip"
            style={{
              left: `clamp(70px, ${hoverTip()!.x}px, calc(100vw - 70px))`,
              top: `${hoverTip()!.y}px`,
              position: 'fixed',
              transform: 'translate(-50%, calc(-100% - 6px))',
            }}
          >
            {(() => {
              const file = files()[hoverTip()!.fileIndex];
              return file
                ? formatBoundaryTime(hoverTip()!.time, file.timestampOrigin, file.startTime)
                : '--:--:--.---';
            })()}
          </div>
        </Show>
      </Portal>

      {/* ---- 底部栏: 时间轴 + 摘要 ---- */}
      <div class="playback-panel__footer">
        <div
          ref={timelineRef}
          class="playback-panel__timeline"
          onMouseDown={handleTimelineMouseDown}
          onMouseMove={(e) => {
            const dur = props.playlistInfo?.totalDuration;
            if (!dur) { setTimelineHover(null); return; }
            const rect = timelineRef.getBoundingClientRect();
            const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
            setTimelineHover({ time: ratio * dur, x: rect.left + ratio * rect.width, y: rect.top });
          }}
          onMouseLeave={() => setTimelineHover(null)}
        >
          <div
            class="playback-panel__timeline-track"
            style={{ width: `${progress() * 100}%` }}
          />
          <div
            class="playback-panel__timeline-thumb"
            classList={{ 'playback-panel__timeline-thumb--active': isDragging() }}
            style={{ left: `${progress() * 100}%` }}
          />
        </div>
        <div class="playback-panel__footer-info">
          <span class="playback-panel__footer-time">{formatTime(currentTime())}</span>
          <span class="playback-panel__footer-summary">
            {enabledCount()}/{fileCount()} 个文件 · {formatDuration(totalDuration())}
          </span>
        </div>
      </div>

      {/* 全局时间轴 hover 提示 — Portal 避免被 overflow:hidden 裁剪 */}
      <Portal>
        <Show when={timelineHover()}>
          <div
            class="playback-panel__timeline-tooltip"
            style={{
              left: `clamp(70px, ${timelineHover()!.x}px, calc(100vw - 70px))`,
              top: `${timelineHover()!.y}px`,
              position: 'fixed',
              transform: 'translate(-50%, calc(-100% - 6px))',
            }}
          >
            {formatTime(timelineHover()!.time)}
          </div>
        </Show>
      </Portal>

      {/* 回放设置模态框 */}
      <Show when={showSettings()}>
        <PanelSettingsWindow
          title="回放设置"
          defaultWidth={680}
          defaultHeight={500}
          minWidth={520}
          minHeight={360}
          onClose={handleSettingsCancel}
        >
          <div class="npd-body panel-settings-layout">
            <nav class="panel-settings-nav" aria-label="回放设置类别">
              <button
                type="button"
                class="panel-settings-nav__item"
                classList={{ 'panel-settings-nav__item--active': settingsCategory() === 'playbackMode' }}
                aria-pressed={settingsCategory() === 'playbackMode'}
                onClick={() => setSettingsCategory('playbackMode')}
              >播放模式</button>
              <button
                type="button"
                class="panel-settings-nav__item"
                classList={{ 'panel-settings-nav__item--active': settingsCategory() === 'loopScope' }}
                aria-pressed={settingsCategory() === 'loopScope'}
                onClick={() => setSettingsCategory('loopScope')}
              >循环范围</button>
            </nav>

            <div class="panel-settings-content">
              <Show when={settingsCategory() === 'playbackMode'}>
                <h3 class="panel-settings-content__title">播放模式</h3>
                <div class="panel-settings-radio-list">
                  <label
                    class="panel-settings-radio-option"
                    classList={{ 'panel-settings-radio-option--selected': settingsDraft().playbackMode === 'continuous' }}
                  >
                    <input
                      type="radio"
                      name="playbackMode"
                      value="continuous"
                      checked={settingsDraft().playbackMode === 'continuous'}
                      onChange={() => setSettingsDraft({ ...settingsDraft(), playbackMode: 'continuous' })}
                    />
                    <span class="panel-settings-radio-option__label">连续播放</span>
                    <span class="panel-settings-radio-option__description">当前文件结束后继续播放下一个启用文件</span>
                  </label>
                  <label
                    class="panel-settings-radio-option"
                    classList={{ 'panel-settings-radio-option--selected': settingsDraft().playbackMode === 'single' }}
                  >
                    <input
                      type="radio"
                      name="playbackMode"
                      value="single"
                      checked={settingsDraft().playbackMode === 'single'}
                      onChange={() => setSettingsDraft({ ...settingsDraft(), playbackMode: 'single' })}
                    />
                    <span class="panel-settings-radio-option__label">单文件播放</span>
                    <span class="panel-settings-radio-option__description">当前文件结束后停止</span>
                  </label>
                </div>
              </Show>
              <Show when={settingsCategory() === 'loopScope'}>
                <h3 class="panel-settings-content__title">循环范围</h3>
                <div class="panel-settings-radio-list">
                  <label
                    class="panel-settings-radio-option"
                    classList={{ 'panel-settings-radio-option--selected': settingsDraft().loopScope === 'all' }}
                  >
                    <input
                      type="radio"
                      name="loopScope"
                      value="all"
                      checked={settingsDraft().loopScope === 'all'}
                      onChange={() => setSettingsDraft({ ...settingsDraft(), loopScope: 'all' })}
                    />
                    <span class="panel-settings-radio-option__label">全部循环</span>
                    <span class="panel-settings-radio-option__description">播放列表结束后从头开始</span>
                  </label>
                  <label
                    class="panel-settings-radio-option"
                    classList={{ 'panel-settings-radio-option--selected': settingsDraft().loopScope === 'single' }}
                  >
                    <input
                      type="radio"
                      name="loopScope"
                      value="single"
                      checked={settingsDraft().loopScope === 'single'}
                      onChange={() => setSettingsDraft({ ...settingsDraft(), loopScope: 'single' })}
                    />
                    <span class="panel-settings-radio-option__label">单文件循环</span>
                    <span class="panel-settings-radio-option__description">当前文件结束后从头重播</span>
                  </label>
                </div>
                <p class="playback-settings-radio-desc">开启工具栏循环播放后，此范围优先于播放模式。</p>
              </Show>
            </div>
          </div>

          <div class="npd-footer">
            <button class="npd-btn npd-btn-cancel" onClick={handleSettingsReset}>
              恢复默认
            </button>
            <div style="flex: 1" />
            <button class="npd-btn npd-btn-cancel" onClick={handleSettingsCancel}>
              取消
            </button>
            <button class="npd-btn npd-btn-create" onClick={handleSettingsApply}>
              确定
            </button>
          </div>
        </PanelSettingsWindow>
      </Show>
      <Show when={mappingFile()}>
        {(file) => (
          <ChannelMappingDialog
            file={file()}
            onApply={handleApplyChannelMapping}
            onClose={() => setMappingFile(null)}
          />
        )}
      </Show>
    </div>
  );
};

export default PlaybackPanel;