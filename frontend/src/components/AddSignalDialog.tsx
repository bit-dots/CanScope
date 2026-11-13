import { Component, createSignal, For, onCleanup, onMount, Show } from 'solid-js';
import { invoke } from '@tauri-apps/api/core';
import { X, ChevronRight, ChevronDown, File, Layers, Mail, Cpu, Activity, Search, Check } from 'lucide-solid';
import type { DbcBinding, ChartSignal } from '../types';
import { chartSignalKey } from '../types';
import './AddSignalDialog.css';

/* ============================================
   Types (mirroring DatabaseManagerDialog DBC detail)
   ============================================ */

interface DbcSignalDetail {
  name: string;
  startBit: number;
  bitLength: number;
  byteOrder: string;
  unit: string;
  min: number | null;
  max: number | null;
  multiplexer: string;
  comment: string | null;
}

interface DbcMessageDetail {
  canId: number;
  isExtended: boolean;
  name: string;
  dlc: number;
  sender: string;
  signalCount: number;
  signals: DbcSignalDetail[];
}

interface DbcNodeDetail {
  name: string;
  messageCount: number;
  signalCount: number;
  messages: DbcMessageDetail[];
}

interface DbcDetail {
  messages: DbcMessageDetail[];
  nodes: DbcNodeDetail[];
}

/* ============================================
   Props
   ============================================ */

interface AddSignalDialogProps {
  dbcBindings: DbcBinding[];
  existingSignals: ChartSignal[];
  onConfirm: (signals: ChartSignal[]) => void;
  onApply: (signals: ChartSignal[]) => void;
  onCancel: () => void;
}

/* ============================================
   Helpers
   ============================================ */

function getFileName(path: string): string {
  const parts = path.replace(/\\/g, '/').split('/');
  return parts[parts.length - 1] || path;
}

const DIALOG_SIZE_KEY = 'canscope.add-signal-dialog.size';
const DEFAULT_DIALOG_SIZE = { width: 720, height: 520 };

function clampDialogSize(width: number, height: number) {
  const maxWidth = Math.max(1, window.innerWidth - 32);
  const maxHeight = Math.max(1, window.innerHeight - 32);
  return {
    width: Math.min(Math.max(width, Math.min(560, maxWidth)), maxWidth),
    height: Math.min(Math.max(height, Math.min(360, maxHeight)), maxHeight),
  };
}

function loadDialogSize() {
  try {
    const stored = localStorage.getItem(DIALOG_SIZE_KEY);
    if (!stored) return DEFAULT_DIALOG_SIZE;
    const parsed: unknown = JSON.parse(stored);
    if (
      !parsed ||
      typeof parsed !== 'object' ||
      !('width' in parsed) ||
      !('height' in parsed) ||
      typeof parsed.width !== 'number' ||
      typeof parsed.height !== 'number' ||
      !Number.isFinite(parsed.width) ||
      !Number.isFinite(parsed.height)
    ) {
      return DEFAULT_DIALOG_SIZE;
    }
    return clampDialogSize(parsed.width, parsed.height);
  } catch {
    return DEFAULT_DIALOG_SIZE;
  }
}

/* ============================================
   Component
   ============================================ */

const AddSignalDialog: Component<AddSignalDialogProps> = (props) => {
  const [closing, setClosing] = createSignal(false);
  const [dialogSize, setDialogSize] = createSignal(loadDialogSize());
  const [dialogOffset, setDialogOffset] = createSignal({ x: 0, y: 0 });
  let dialogElement!: HTMLDivElement;
  let resizeObserver: ResizeObserver | undefined;
  let saveSizeTimeout: number | undefined;
  let dragStart: { pointerId: number; x: number; y: number; offsetX: number; offsetY: number } | undefined;

  const keepDialogInViewport = () => {
    if (!dialogElement) return;
    const rect = dialogElement.getBoundingClientRect();
    const offset = dialogOffset();
    const x = offset.x + Math.max(8 - rect.left, Math.min(0, window.innerWidth - 8 - rect.right));
    const y = offset.y + Math.max(8 - rect.top, Math.min(0, window.innerHeight - 8 - rect.bottom));
    if (x !== offset.x || y !== offset.y) setDialogOffset({ x, y });
  };

  onMount(() => {
    resizeObserver = new ResizeObserver(() => {
      const size = clampDialogSize(dialogElement.offsetWidth, dialogElement.offsetHeight);
      setDialogSize(size);
      keepDialogInViewport();
      if (saveSizeTimeout !== undefined) window.clearTimeout(saveSizeTimeout);
      saveSizeTimeout = window.setTimeout(() => {
        try {
          localStorage.setItem(DIALOG_SIZE_KEY, JSON.stringify(size));
        } catch {
          // Storage may be unavailable.
        }
      }, 180);
    });
    resizeObserver.observe(dialogElement);
    window.addEventListener('resize', keepDialogInViewport);
  });

  onCleanup(() => {
    resizeObserver?.disconnect();
    window.removeEventListener('resize', keepDialogInViewport);
    if (saveSizeTimeout !== undefined) window.clearTimeout(saveSizeTimeout);
  });

  const startDialogDrag = (event: PointerEvent & { currentTarget: HTMLDivElement }) => {
    if (event.button !== 0 || (event.target as HTMLElement).closest('button')) return;
    event.preventDefault();
    const offset = dialogOffset();
    dragStart = {
      pointerId: event.pointerId,
      x: event.clientX,
      y: event.clientY,
      offsetX: offset.x,
      offsetY: offset.y,
    };
    event.currentTarget.setPointerCapture(event.pointerId);
  };

  const moveDialog = (event: PointerEvent) => {
    if (!dragStart || event.pointerId !== dragStart.pointerId) return;
    const offset = dialogOffset();
    const rect = dialogElement.getBoundingClientRect();
    const x = dragStart.offsetX + event.clientX - dragStart.x;
    const y = dragStart.offsetY + event.clientY - dragStart.y;
    const deltaX = x - offset.x;
    const deltaY = y - offset.y;
    setDialogOffset({
      x: x + Math.max(8 - rect.left - deltaX, Math.min(0, window.innerWidth - 8 - rect.right - deltaX)),
      y: y + Math.max(8 - rect.top - deltaY, Math.min(0, window.innerHeight - 8 - rect.bottom - deltaY)),
    });
  };

  const stopDialogDrag = (event: PointerEvent) => {
    if (dragStart?.pointerId === event.pointerId) dragStart = undefined;
  };

  // ---- 左栏：通道展开 & DBC 选中 ----
  const [expandedChannels, setExpandedChannels] = createSignal<Set<number>>(new Set());
  const [selectedDbcPath, setSelectedDbcPath] = createSignal<string | null>(null);
  const [selectedDbcBusId, setSelectedDbcBusId] = createSignal<number | null>(null);

  // ---- 右栏：DBC 详情 + 信号树展开 ----
  const [dbcDetail, setDbcDetail] = createSignal<DbcDetail | null>(null);
  const [loadingDbc, setLoadingDbc] = createSignal(false);
  const [expandedSection, setExpandedSection] = createSignal<Set<string>>(new Set());
  const [expandedMsgs, setExpandedMsgs] = createSignal<Set<string>>(new Set());
  const [expandedNodes, setExpandedNodes] = createSignal<Set<string>>(new Set());
  const [signalSearch, setSignalSearch] = createSignal('');

  // ---- DBC 根节点展开/折叠 ----
  const [dbcExpanded, setDbcExpanded] = createSignal(true);

  // ---- 已选信号 ----
  const [selectedSignals, setSelectedSignals] = createSignal<ChartSignal[]>([]);
  let selectionAnchor: { groupKey: string; signalKey: string } | null = null;

  // ---- 通道分组 ----
  const channelGroups = () => {
    const map = new Map<number, DbcBinding[]>();
    for (const b of props.dbcBindings) {
      if (!map.has(b.busId)) map.set(b.busId, []);
      map.get(b.busId)!.push(b);
    }
    return [...map.entries()].sort(([a], [b]) => a - b);
  };

  const toggleChannel = (busId: number) => {
    setExpandedChannels((prev) => {
      const next = new Set<number>(prev);
      if (next.has(busId)) next.delete(busId);
      else next.add(busId);
      return next;
    });
  };

  const selectDbc = async (busId: number, path: string) => {
    if (selectedDbcPath() === path && selectedDbcBusId() === busId) return;
    setSelectedDbcPath(path);
    setSelectedDbcBusId(busId);
    setSelectedSignals([]);
    selectionAnchor = null;
    setSignalSearch('');
    setDbcDetail(null);
    setLoadingDbc(true);
    try {
      const detail = await invoke<DbcDetail>('get_dbc_detail', { path });
      setDbcDetail(detail);
      setExpandedSection(new Set<string>());
      setExpandedMsgs(new Set<string>());
      setExpandedNodes(new Set<string>());
    } catch (e) {
      console.error('Failed to load DBC detail:', e);
    } finally {
      setLoadingDbc(false);
    }
  };

  // ---- 信号选择 ----
  const isExisting = (busId: number, canId: number, isExtended: boolean, sigName: string) =>
    props.existingSignals.some((s) =>
      chartSignalKey(s) === chartSignalKey({ busId, canId, isExtended, signalName: sigName }),
    );

  const isSelected = (busId: number, canId: number, isExtended: boolean, sigName: string) =>
    selectedSignals().some((s) =>
      chartSignalKey(s) === chartSignalKey({ busId, canId, isExtended, signalName: sigName }),
    );

  const matchingSignals = (signals: DbcSignalDetail[]) => {
    const query = signalSearch().trim().toLocaleLowerCase();
    return query
      ? signals.filter((signal) => signal.name.toLocaleLowerCase().includes(query))
      : signals;
  };

  const hasMatchingSignals = (message: DbcMessageDetail) =>
    matchingSignals(message.signals).length > 0;

  const selectSignal = (
    sig: DbcSignalDetail,
    busId: number,
    canId: number,
    isExtended: boolean,
    groupSignals: DbcSignalDetail[],
    groupKey: string,
    event: MouseEvent,
  ) => {
    if (isExisting(busId, canId, isExtended, sig.name)) return;
    const toChartSignal = (signal: DbcSignalDetail): ChartSignal => ({
      busId,
      canId,
      isExtended,
      signalName: signal.name,
      unit: signal.unit,
      min: signal.min,
      max: signal.max,
      visible: true,
    });
    const clickedSignal = toChartSignal(sig);
    const clickedKey = chartSignalKey(clickedSignal);

    if (event.shiftKey && selectionAnchor?.groupKey === groupKey) {
      const anchorIndex = groupSignals.findIndex(
        (signal) => chartSignalKey(toChartSignal(signal)) === selectionAnchor?.signalKey,
      );
      const clickedIndex = groupSignals.findIndex(
        (signal) => chartSignalKey(toChartSignal(signal)) === clickedKey,
      );
      if (anchorIndex >= 0 && clickedIndex >= 0) {
        const [start, end] = [anchorIndex, clickedIndex].sort((a, b) => a - b);
        setSelectedSignals(
          groupSignals
            .slice(start, end + 1)
            .filter((signal) => !isExisting(busId, canId, isExtended, signal.name))
            .map(toChartSignal),
        );
        return;
      }
    }

    if (event.ctrlKey || event.metaKey) {
      setSelectedSignals((prev) =>
        prev.some((signal) => chartSignalKey(signal) === clickedKey)
          ? prev.filter((signal) => chartSignalKey(signal) !== clickedKey)
          : [...prev, clickedSignal],
      );
    } else {
      setSelectedSignals([clickedSignal]);
    }
    selectionAnchor = { groupKey, signalKey: clickedKey };
  };

  // ---- 关闭 ----
  const handleClose = () => {
    setClosing(true);
    setTimeout(() => props.onCancel(), 150);
  };

  const handleConfirm = () => {
    setClosing(true);
    setTimeout(() => props.onConfirm(selectedSignals()), 150);
  };

  const handleApply = () => {
    props.onApply(selectedSignals());
    setSelectedSignals([]);
    selectionAnchor = null;
  };

  // ---- 渲染信号行（匹配 dm-tree-sig 结构） ----
  const renderSignalRow = (
    sig: DbcSignalDetail,
    busId: number,
    canId: number,
    isExtended: boolean,
    groupSignals: DbcSignalDetail[],
    groupKey: string,
  ) => {
    const existing = () => isExisting(busId, canId, isExtended, sig.name);
    return (
      <div
        class="dm-tree-sig"
        classList={{
          'add-signal-dialog__sig--selected': isSelected(busId, canId, isExtended, sig.name),
          'add-signal-dialog__sig--existing': existing(),
        }}
        onMouseDown={(event) => {
          if (!event.shiftKey) return;
          event.preventDefault();
          window.getSelection()?.removeAllRanges();
        }}
        onClick={(event) => selectSignal(sig, busId, canId, isExtended, groupSignals, groupKey, event)}
      >
        <span class="dm-tree-sig__name">
          <Activity size={12} class="dm-tree-sig__icon" />
          {existing() && <Check size={12} class="add-signal-dialog__sig-status-icon" />}
          <span class="add-signal-dialog__sig-name" title={sig.name}>{sig.name}</span>
        </span>
        <span
          class="add-signal-dialog__sig-description"
          title={sig.comment ?? undefined}
        >
          {sig.comment ?? ''}
        </span>
        <span class="dm-tree-sig__bits">
          [{sig.startBit}|{sig.bitLength}]
        </span>
        <span class="dm-tree-sig__order">{sig.byteOrder}</span>
        <Show when={sig.min != null && sig.max != null}>
          <span class="dm-tree-sig__range">{sig.min}..{sig.max}</span>
        </Show>
        <Show when={sig.unit}>
          <span class="dm-tree-sig__unit">{sig.unit}</span>
        </Show>
      </div>
    );
  };

  return (
    <div
      class="add-signal-overlay"
      classList={{ 'add-signal-overlay--closing': closing() }}
      onClick={handleClose}
    >
      {/* eslint-disable-next-line jsx-a11y/no-static-element-interactions */}
      <div
        class="add-signal-dialog"
        ref={dialogElement}
        style={{
          width: `${dialogSize().width}px`,
          height: `${dialogSize().height}px`,
          left: `calc(50% + ${dialogOffset().x}px)`,
          top: `calc(50% + ${dialogOffset().y}px)`,
        }}
        onClick={(e) => e.stopPropagation()}
      >
        {/* ---- 标题栏 ---- */}
        <div
          class="add-signal-dialog__header"
          onPointerDown={startDialogDrag}
          onPointerMove={moveDialog}
          onPointerUp={stopDialogDrag}
          onPointerCancel={stopDialogDrag}
        >
          <span class="add-signal-dialog__title">添加信号</span>
          <button class="add-signal-dialog__close" onClick={handleClose}>
            <X size={14} strokeWidth={2} />
          </button>
        </div>

        {/* ---- 主体 ---- */}
        <div class="add-signal-dialog__body">
          {/* ---- 左栏 ---- */}
          <div class="add-signal-dialog__left">
            <div class="add-signal-dialog__left-header">通道 / DBC</div>
            <div class="add-signal-dialog__left-list">
              <Show
                when={channelGroups().length > 0}
                fallback={
                  <div class="add-signal-dialog__empty-left">
                    暂无绑定的 DBC 文件<br />
                    请先在数据库管理器中导入
                  </div>
                }
              >
                <For each={channelGroups()}>
                  {([busId, bindings]) => {
                    const open = () => expandedChannels().has(busId);
                    return (
                      <div class="add-signal-dialog__channel">
                        <div
                          class="add-signal-dialog__channel-header"
                          onClick={() => toggleChannel(busId)}
                        >
                          <ChevronRight
                            size={12}
                            class="add-signal-dialog__channel-arrow"
                            classList={{ 'add-signal-dialog__channel-arrow--open': open() }}
                          />
                          <span class="add-signal-dialog__channel-name">
                            CAN {busId + 1}
                          </span>
                          <span class="add-signal-dialog__channel-count">
                            {bindings.length} DBC
                          </span>
                        </div>
                        <Show when={open()}>
                          <div class="add-signal-dialog__dbc-list">
                            <For each={bindings}>
                              {(binding) => {
                                const path = binding.path;
                                const isSel = selectedDbcPath() === path && selectedDbcBusId() === busId;
                                return (
                                  <div
                                    class="add-signal-dialog__dbc-item"
                                    classList={{ 'add-signal-dialog__dbc-item--selected': isSel }}
                                    onClick={() => selectDbc(busId, path)}
                                  >
                                    <File size={12} class="add-signal-dialog__dbc-icon" />
                                    <span class="add-signal-dialog__dbc-name">
                                      {getFileName(path)}
                                    </span>
                                  </div>
                                );
                              }}
                            </For>
                          </div>
                        </Show>
                      </div>
                    );
                  }}
                </For>
              </Show>
            </div>
          </div>

          {/* ---- 右栏 ---- */}
          <div class="add-signal-dialog__right">
            <Show
              when={selectedDbcPath()}
              fallback={
                <div class="add-signal-dialog__right-empty">
                  <Layers size={32} class="add-signal-dialog__right-empty-icon" />
                  <span>请在左侧选择一个 DBC 文件</span>
                </div>
              }
            >
              <Show
                when={!loadingDbc() && dbcDetail()}
                fallback={
                  <div class="add-signal-dialog__right-loading">
                    加载中...
                  </div>
                }
              >
                {(detail) => (
                  <>
                    <div class="add-signal-dialog__search">
                      <Search size={14} class="add-signal-dialog__search-icon" />
                      <input
                        class="add-signal-dialog__search-input"
                        type="search"
                        aria-label="搜索当前 DBC 中的信号"
                        placeholder="搜索当前 DBC 中的信号"
                        value={signalSearch()}
                        onInput={(event) => setSignalSearch(event.currentTarget.value)}
                      />
                      <Show when={signalSearch()}>
                        <button
                          class="add-signal-dialog__search-clear"
                          type="button"
                          aria-label="清空信号搜索"
                          title="清空搜索"
                          onClick={() => setSignalSearch('')}
                        >
                          <X size={13} />
                        </button>
                      </Show>
                    </div>
                    <Show
                      when={!signalSearch().trim() ||
                        detail().messages.some(hasMatchingSignals) ||
                        detail().nodes.some((node) => node.messages.some(hasMatchingSignals))}
                      fallback={
                        <div class="add-signal-dialog__search-empty">没有匹配的信号</div>
                      }
                    >
                    <div class="add-signal-dialog__right-tree">
                      {/* ---- DBC 根节点 ---- */}
                      <div
                        class="add-signal-dialog__dbc-root"
                        onClick={() => {
                          if (!signalSearch().trim()) setDbcExpanded((v) => !v);
                        }}
                      >
                        <span class="dm-tree-arrow">
                          {dbcExpanded() || signalSearch().trim()
                            ? <ChevronDown size={12} />
                            : <ChevronRight size={12} />}
                        </span>
                        <File size={12} class="add-signal-dialog__dbc-root-icon" />
                        <span class="add-signal-dialog__dbc-root-name">
                          {getFileName(selectedDbcPath()!)}
                        </span>
                      </div>

                      {/* ---- DBC 子级（Messages + Network Nodes） ---- */}
                      <Show when={dbcExpanded() || signalSearch().trim()}>
                      <div class="add-signal-dialog__dbc-children">
                        {/* ---- Messages 区块 ---- */}
                        <div class="dm-tree-section">
                          <div
                            class="dm-tree-section__header"
                            onClick={() => {
                              if (signalSearch().trim()) return;
                              const key = 'messages';
                              setExpandedSection((prev) => {
                                const next = new Set<string>(prev);
                                if (next.has(key)) next.delete(key);
                                else next.add(key);
                                return next;
                              });
                            }}
                          >
                            <span class="dm-tree-arrow">
                              {expandedSection().has('messages') || signalSearch().trim()
                                ? <ChevronDown size={12} />
                                : <ChevronRight size={12} />}
                            </span>
                            <Layers size={12} class="dm-tree-section__icon" />
                            <span class="dm-tree-section__label">Messages</span>
                            <span class="dm-tree-section__count">
                              {signalSearch().trim()
                                ? detail().messages.filter(hasMatchingSignals).length
                                : detail().messages.length}
                            </span>
                          </div>
                          <Show when={expandedSection().has('messages') || signalSearch().trim()}>
                            <For each={signalSearch().trim()
                              ? detail().messages.filter(hasMatchingSignals)
                              : detail().messages}
                            >
                              {(msg) => {
                                const groupSignals = () => matchingSignals(msg.signals);
                                const groupKey = `messages:${selectedDbcBusId()}:${msg.canId}:${msg.isExtended}`;
                                return (
                                <div class="dm-tree-group">
                                  <div
                                    class="dm-tree-msg"
                                    onClick={() => {
                                      if (signalSearch().trim()) return;
                                      setExpandedMsgs((prev) => {
                                        const next = new Set<string>(prev);
                                        const key = `m:${msg.canId}:${msg.isExtended}`;
                                        if (next.has(key)) next.delete(key);
                                        else next.add(key);
                                        return next;
                                      });
                                    }}
                                  >
                                    <span class="dm-tree-arrow">
                                      {msg.signalCount > 0
                                        ? (signalSearch().trim() || expandedMsgs().has(`m:${msg.canId}:${msg.isExtended}`)
                                          ? <ChevronDown size={12} />
                                          : <ChevronRight size={12} />)
                                        : null}
                                    </span>
                                    <span class="dm-tree-msg__name">
                                      <Mail size={12} class="dm-tree-msg__icon" />
                                      {' '}{msg.name}
                                    </span>
                                    <span class="dm-tree-msg__id">
                                      (0x{msg.canId.toString(16).toUpperCase()} {msg.isExtended ? 'EXT' : 'STD'})
                                    </span>
                                    <span class="dm-tree-msg__meta">
                                      dlc:{msg.dlc} {msg.sender}
                                    </span>
                                  </div>
                                  <Show when={expandedMsgs().has(`m:${msg.canId}:${msg.isExtended}`) || signalSearch().trim()}>
                                    <div class="dm-tree-signals">
                                      <For each={groupSignals()}>
                                        {(sig) => renderSignalRow(sig, selectedDbcBusId()!, msg.canId, msg.isExtended, groupSignals(), groupKey)}
                                      </For>
                                    </div>
                                  </Show>
                                </div>
                              );
                              }}
                            </For>
                          </Show>
                        </div>

                        {/* ---- Network Nodes 区块 ---- */}
                        <Show when={detail().nodes.length > 0}>
                          <div class="dm-tree-section">
                            <div
                              class="dm-tree-section__header"
                              onClick={() => {
                                if (signalSearch().trim()) return;
                                const key = 'nodes';
                                setExpandedSection((prev) => {
                                  const next = new Set<string>(prev);
                                  if (next.has(key)) next.delete(key);
                                  else next.add(key);
                                  return next;
                                });
                              }}
                            >
                              <span class="dm-tree-arrow">
                                {expandedSection().has('nodes') || signalSearch().trim()
                                  ? <ChevronDown size={12} />
                                  : <ChevronRight size={12} />}
                              </span>
                              <Layers size={12} class="dm-tree-section__icon" />
                              <span class="dm-tree-section__label">Network nodes</span>
                              <span class="dm-tree-section__count">
                                {signalSearch().trim()
                                  ? detail().nodes.filter((node) =>
                                      node.messages.some(hasMatchingSignals),
                                    ).length
                                  : detail().nodes.length}
                              </span>
                            </div>
                            <Show when={expandedSection().has('nodes') || signalSearch().trim()}>
                              <For each={signalSearch().trim()
                                ? detail().nodes.filter((node) =>
                                    node.messages.some(hasMatchingSignals),
                                  )
                                : detail().nodes}
                              >
                                {(node) => {
                                  return (
                                  <div class="dm-tree-group">
                                    <div
                                      class="dm-tree-node"
                                      onClick={() => {
                                        if (signalSearch().trim()) return;
                                        setExpandedNodes((prev) => {
                                          const next = new Set<string>(prev);
                                          if (next.has(node.name)) next.delete(node.name);
                                          else next.add(node.name);
                                          return next;
                                        });
                                      }}
                                    >
                                      <span class="dm-tree-arrow">
                                        {node.messageCount > 0
                                          ? (expandedNodes().has(node.name)
                                            ? <ChevronDown size={12} />
                                            : <ChevronRight size={12} />)
                                          : null}
                                      </span>
                                      <span class="dm-tree-node__name">
                                        <Cpu size={12} class="dm-tree-node__icon" />
                                        {' '}{node.name}
                                      </span>
                                      <span class="dm-tree-node__meta">
                                        {signalSearch().trim()
                                          ? `${node.messages.filter(hasMatchingSignals).length} msgs · ${node.messages.reduce(
                                              (count, message) => count + matchingSignals(message.signals).length,
                                              0,
                                            )} sigs`
                                          : `${node.messageCount} msgs · ${node.signalCount} sigs`}
                                      </span>
                                    </div>
                                    <Show when={expandedNodes().has(node.name) || signalSearch().trim()}>
                                      <div class="dm-tree-node-messages">
                                        <For each={signalSearch().trim()
                                          ? node.messages.filter(hasMatchingSignals)
                                          : node.messages}
                                        >
                                          {(msg) => {
                                            const groupSignals = () => matchingSignals(msg.signals);
                                            const groupKey = `node:${node.name}:${selectedDbcBusId()}:${msg.canId}:${msg.isExtended}`;
                                            return (
                                            <div class="dm-tree-group">
                                              <div
                                                class="dm-tree-msg dm-tree-msg--nested"
                                                onClick={() => {
                                                  if (signalSearch().trim()) return;
                                                  setExpandedMsgs((prev) => {
                                                    const next = new Set<string>(prev);
                                                    const key = `n:${msg.canId}:${msg.isExtended}`;
                                                    if (next.has(key)) next.delete(key);
                                                    else next.add(key);
                                                    return next;
                                                  });
                                                }}
                                              >
                                                <span class="dm-tree-arrow">
                                                  {msg.signalCount > 0
                                                    ? (signalSearch().trim() || expandedMsgs().has(`n:${msg.canId}:${msg.isExtended}`)
                                                      ? <ChevronDown size={12} />
                                                      : <ChevronRight size={12} />)
                                                    : null}
                                                </span>
                                                <span class="dm-tree-msg__name">
                                                  <Mail size={12} class="dm-tree-msg__icon" />
                                                  {' '}{msg.name}
                                                </span>
                                                <span class="dm-tree-msg__id">
                                                  (0x{msg.canId.toString(16).toUpperCase()} {msg.isExtended ? 'EXT' : 'STD'})
                                                </span>
                                                <span class="dm-tree-msg__meta">
                                                  dlc:{msg.dlc}
                                                </span>
                                              </div>
                                              <Show when={expandedMsgs().has(`n:${msg.canId}:${msg.isExtended}`) || signalSearch().trim()}>
                                                <div class="dm-tree-signals">
                                                  <For each={groupSignals()}>
                                                    {(sig) => renderSignalRow(sig, selectedDbcBusId()!, msg.canId, msg.isExtended, groupSignals(), groupKey)}
                                                  </For>
                                                </div>
                                              </Show>
                                            </div>
                                          );
                                          }}
                                        </For>
                                      </div>
                                    </Show>
                                  </div>
                                );
                                }}
                              </For>
                            </Show>
                          </div>
                        </Show>
                      </div>
                    </Show>
                    </div>
                    </Show>
                  </>
                )}
              </Show>
            </Show>
          </div>
        </div>

        {/* ---- 底部栏 ---- */}
        <div class="add-signal-dialog__footer">
          <span class="add-signal-dialog__footer-info">
            已选中 {selectedSignals().length} 个信号
            <span class="add-signal-dialog__selection-hint">Ctrl/Cmd 多选，Shift 连选（同一报文内）</span>
          </span>
          <div class="add-signal-dialog__footer-actions">
            <button
              class="add-signal-dialog__btn add-signal-dialog__btn--primary"
              disabled={selectedSignals().length === 0}
              onClick={handleConfirm}
            >
              确定
            </button>
            <button
              class="add-signal-dialog__btn"
              disabled={selectedSignals().length === 0}
              onClick={handleApply}
            >
              应用
            </button>
            <button class="add-signal-dialog__btn" onClick={handleClose}>
              取消
            </button>
          </div>
        </div>
      </div>
    </div>
  );
};

export default AddSignalDialog;