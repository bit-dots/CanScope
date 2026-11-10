import { Component, createMemo, createSignal, For, onCleanup, onMount, Show } from 'solid-js';
import { ChevronDown, ChevronRight, CircleHelp, FileText, Grip, Link2, Link2Off, Network, Plus, Radio, Settings, Trash2 } from 'lucide-solid';
import PanelSettingsWindow from './PanelSettingsWindow';
import './ChannelConfigDialog.css';

interface ChannelBinding {
  busId: number;
  path: string;
}

interface ChannelConfigDialogProps {
  channelIds: number[];
  disabledChannelIds: number[];
  dbcBindings: ChannelBinding[];
  dbcResources: string[];
  dbcConflictPolicy: 'lastWins' | 'firstWins';
  onApply: (
    channelIds: number[],
    disabledChannelIds: number[],
    dbcBindings: ChannelBinding[],
    dbcConflictPolicy: 'lastWins' | 'firstWins',
  ) => Promise<void>;
  onClose: () => void;
}

const CHANNEL_COUNT = 16;

const ChannelConfigDialog: Component<ChannelConfigDialogProps> = (props) => {
  const [channels, setChannels] = createSignal([...props.channelIds].sort((a, b) => a - b));
  const [disabledChannels, setDisabledChannels] = createSignal([...props.disabledChannelIds]);
  const [bindings, setBindings] = createSignal(props.dbcBindings.map((binding) => ({ ...binding })));
  const [conflictPolicy, setConflictPolicy] = createSignal(props.dbcConflictPolicy);
  const [selectedChannel, setSelectedChannel] = createSignal<number | null>(
    props.channelIds[0] ?? null,
  );
  const [databaseExpanded, setDatabaseExpanded] = createSignal(true);
  const [helpOpen, setHelpOpen] = createSignal(false);
  const [helpPinned, setHelpPinned] = createSignal(false);
  const [resourcePickerOpen, setResourcePickerOpen] = createSignal(false);
  const [settingsOpen, setSettingsOpen] = createSignal(false);
  const [settingsDraft, setSettingsDraft] = createSignal(props.dbcConflictPolicy);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal('');
  const [draggedPath, setDraggedPath] = createSignal<string | null>(null);
  const [dropTargetPath, setDropTargetPath] = createSignal<string | null>(null);
  const dbcSlotRefs = new Map<string, HTMLButtonElement>();
  let addDbcButtonRef: HTMLButtonElement | undefined;
  let dbcPickerRootRef: HTMLDivElement | undefined;
  let helpRootRef: HTMLDivElement | undefined;
  let dragPointerId: number | null = null;
  let dragSourcePath: string | null = null;
  let dragStartX = 0;
  let dragStartY = 0;
  let pointerDragging = false;

  const sortedChannels = createMemo(() => [...new Set(channels())].sort((a, b) => a - b));
  const sortedDisabledChannels = createMemo(() =>
    [...new Set(disabledChannels())]
      .filter((channelId) => channels().includes(channelId))
      .sort((a, b) => a - b),
  );
  const selectedBindings = createMemo(() =>
    bindings().filter((binding) => binding.busId === selectedChannel()),
  );
  const availableDbcs = createMemo(() => {
    const boundPaths = new Set(selectedBindings().map((binding) => binding.path));
    return [...new Set(
      props.dbcResources.filter((path) =>
        path.toLowerCase().endsWith('.dbc') && !boundPaths.has(path),
      ),
    )]
      .sort((a, b) => fileName(a).localeCompare(fileName(b)));
  });
  const changed = createMemo(() =>
    JSON.stringify(sortedChannels()) !== JSON.stringify([...props.channelIds].sort((a, b) => a - b))
    || JSON.stringify(sortedDisabledChannels()) !== JSON.stringify([...props.disabledChannelIds].sort((a, b) => a - b))
    || JSON.stringify(bindings()) !== JSON.stringify(props.dbcBindings)
    || conflictPolicy() !== props.dbcConflictPolicy,
  );

  function fileName(path: string) {
    return path.replace(/\\/g, '/').split('/').pop() || path;
  }

  const addChannel = () => {
    const nextChannel = Array.from({ length: CHANNEL_COUNT }, (_, index) => index)
      .find((channelId) => !sortedChannels().includes(channelId));
    if (nextChannel === undefined) return;
    setChannels([...sortedChannels(), nextChannel]);
    setSelectedChannel(nextChannel);
    setResourcePickerOpen(false);
    setError('');
  };

  const setChannelEnabled = (channelId: number, enabled: boolean) => {
    setDisabledChannels((current) => enabled
      ? current.filter((id) => id !== channelId)
      : [...new Set([...current, channelId])].sort((a, b) => a - b));
  };

  const removeChannel = (channelId: number) => {
    if (bindings().some((binding) => binding.busId === channelId)) {
      setSelectedChannel(channelId);
      setError('该通道仍绑定 DBC，请先在右侧数据库区域解除绑定。');
      return;
    }
    setChannels(sortedChannels().filter((id) => id !== channelId));
    setDisabledChannels((current) => current.filter((id) => id !== channelId));
    if (selectedChannel() === channelId) {
      setSelectedChannel(sortedChannels().find((id) => id !== channelId) ?? null);
    }
    setResourcePickerOpen(false);
    setError('');
  };

  const attachDbc = (path: string) => {
    const busId = selectedChannel();
    if (busId === null) return;
    setBindings([
      ...bindings(),
      { busId, path },
    ]);
    setResourcePickerOpen(false);
    setError('');
    requestAnimationFrame(() => dbcSlotRefs.get(path)?.focus());
  };

  const reorderDbc = (sourcePath: string, targetPath: string) => {
    const busId = selectedChannel();
    if (!sourcePath || busId === null || sourcePath === targetPath) return;

    const current = bindings();
    const channelBindings = current.filter((binding) => binding.busId === busId);
    const from = channelBindings.findIndex((binding) => binding.path === sourcePath);
    const to = channelBindings.findIndex((binding) => binding.path === targetPath);
    if (from < 0 || to < 0) return;
    const [moved] = channelBindings.splice(from, 1);
    channelBindings.splice(to, 0, moved);

    const remaining = current.filter((binding) => binding.busId !== busId);
    const insertAt = current.findIndex((binding) => binding.busId === busId);
    remaining.splice(Math.min(insertAt, remaining.length), 0, ...channelBindings);
    setBindings(remaining);
    setDraggedPath(null);
    setDropTargetPath(null);
  };

  const removeDbc = (target: ChannelBinding) => {
    const remaining = bindings().filter((binding) =>
      binding.busId !== target.busId || binding.path !== target.path,
    );
    setBindings(remaining);
    setResourcePickerOpen(false);
    setError('');
    requestAnimationFrame(() => addDbcButtonRef?.focus());
  };

  const toggleResourcePicker = () => {
    if (busy() || availableDbcs().length === 0) return;
    setResourcePickerOpen(!resourcePickerOpen());
  };

  const openSettings = () => {
    setResourcePickerOpen(false);
    setSettingsDraft(conflictPolicy());
    setSettingsOpen(true);
  };

  const applySettings = () => {
    setConflictPolicy(settingsDraft());
    setSettingsOpen(false);
  };

  const resetSettings = () => setSettingsDraft('lastWins');

  onMount(() => {
    const handlePointerDown = (event: PointerEvent) => {
      if (helpRootRef && !helpRootRef.contains(event.target as Node)) {
        setHelpPinned(false);
        setHelpOpen(false);
      }
      if (dbcPickerRootRef && !dbcPickerRootRef.contains(event.target as Node)) {
        setResourcePickerOpen(false);
      }
    };
    const resetPointerDrag = () => {
      dragPointerId = null;
      dragSourcePath = null;
      pointerDragging = false;
      setDraggedPath(null);
      setDropTargetPath(null);
    };
    const handlePointerMove = (event: PointerEvent) => {
      if (event.pointerId !== dragPointerId || !dragSourcePath) return;
      if (!pointerDragging) {
        const distance = Math.hypot(event.clientX - dragStartX, event.clientY - dragStartY);
        if (distance < 5) return;
        pointerDragging = true;
        setDraggedPath(dragSourcePath);
      }

      event.preventDefault();
      const target = document.elementFromPoint(event.clientX, event.clientY)
        ?.closest<HTMLElement>('.channel-config__dbc-row[data-dbc-path]');
      setDropTargetPath(target?.dataset.dbcPath ?? null);
    };
    const handlePointerUp = (event: PointerEvent) => {
      if (event.pointerId !== dragPointerId) return;
      if (pointerDragging) {
        const target = document.elementFromPoint(event.clientX, event.clientY)
          ?.closest<HTMLElement>('.channel-config__dbc-row[data-dbc-path]');
        const targetPath = target?.dataset.dbcPath;
        if (targetPath && dragSourcePath) reorderDbc(dragSourcePath, targetPath);
      }
      resetPointerDrag();
    };
    const handlePointerCancel = (event: PointerEvent) => {
      if (event.pointerId === dragPointerId) resetPointerDrag();
    };
    document.addEventListener('pointerdown', handlePointerDown);
    document.addEventListener('pointermove', handlePointerMove, { passive: false });
    document.addEventListener('pointerup', handlePointerUp);
    document.addEventListener('pointercancel', handlePointerCancel);
    onCleanup(() => {
      document.removeEventListener('pointerdown', handlePointerDown);
      document.removeEventListener('pointermove', handlePointerMove);
      document.removeEventListener('pointerup', handlePointerUp);
      document.removeEventListener('pointercancel', handlePointerCancel);
    });
  });

  const apply = async (closeAfterApply: boolean) => {
    setBusy(true);
    setError('');
    try {
      await props.onApply(sortedChannels(), sortedDisabledChannels(), bindings(), conflictPolicy());
      if (closeAfterApply) props.onClose();
    } catch (reason) {
      setError(`保存通道配置失败：${String(reason)}`);
    } finally {
      setBusy(false);
    }
  };

  const cancel = () => props.onClose();

  return (
    <PanelSettingsWindow
      title="通道管理"
      titleIcon={<Network class="channel-config__title-icon" size={16} />}
      defaultWidth={780}
      defaultHeight={540}
      minWidth={580}
      minHeight={380}
      onClose={cancel}
      onEscape={() => {
        if (resourcePickerOpen()) setResourcePickerOpen(false);
        else if (settingsOpen()) setSettingsOpen(false);
        else if (helpOpen()) {
          setHelpPinned(false);
          setHelpOpen(false);
        }
        else cancel();
      }}
    >
      <div class="channel-config">
        <div class="channel-config__toolbar" role="toolbar" aria-label="通道管理工具栏">
          <button
            type="button"
            class="channel-config__toolbar-button"
            onClick={addChannel}
            disabled={sortedChannels().length >= CHANNEL_COUNT || busy()}
            title="新增通道"
            aria-label="新增通道"
          >
            <Plus size={16} />
          </button>
          <button
            type="button"
            class="channel-config__toolbar-button channel-config__toolbar-button--settings"
            onClick={openSettings}
            disabled={busy()}
            title="通道配置设置"
            aria-label="通道配置设置"
            aria-expanded={settingsOpen()}
            aria-haspopup="dialog"
          >
            <Settings size={15} />
          </button>
        </div>

        <div class="channel-config__main">
          <aside class="channel-config__sidebar">
            <Show
              when={sortedChannels().length > 0}
              fallback={
                <div class="channel-config__empty-list">
                  <Radio size={20} />
                  <p>尚未添加通道</p>
                  <span>使用上方 + 按钮添加</span>
                </div>
              }
            >
              <nav class="channel-config__channels" aria-label="逻辑通道">
                <For each={sortedChannels()}>
                  {(channelId) => (
                    <div
                      class="channel-config__channel-row"
                      classList={{ 'channel-config__channel-row--selected': selectedChannel() === channelId }}
                    >
                      <label
                        class="channel-config__channel-enable"
                        title={sortedDisabledChannels().includes(channelId) ? '不参与 DBC 解析' : '参与 DBC 解析'}
                        onClick={(event) => event.stopPropagation()}
                      >
                        <input
                          type="checkbox"
                          checked={!sortedDisabledChannels().includes(channelId)}
                          onChange={(event) => setChannelEnabled(channelId, event.currentTarget.checked)}
                          disabled={busy()}
                          aria-label={`CAN ${channelId + 1} 参与 DBC 解析`}
                        />
                      </label>
                      <button
                        type="button"
                        class="channel-config__channel"
                        aria-current={selectedChannel() === channelId ? 'true' : undefined}
                        onClick={() => {
                          setSelectedChannel(channelId);
                          setResourcePickerOpen(false);
                          setError('');
                        }}
                      >
                        <span>CAN {channelId + 1}</span>
                      </button>
                      <button
                        type="button"
                        class="channel-config__delete-channel"
                        onClick={() => removeChannel(channelId)}
                        disabled={busy()}
                        title={`删除 CAN ${channelId + 1}`}
                        aria-label={`删除 CAN ${channelId + 1}`}
                      >
                        <Trash2 size={13} />
                      </button>
                    </div>
                  )}
                </For>
              </nav>
            </Show>
          </aside>

          <main class="channel-config__content">
            <Show
              when={selectedChannel() !== null}
              fallback={
                <div class="channel-config__empty-detail">
                  <p>选择或添加一个通道以查看配置。</p>
                </div>
              }
            >
              <div class="channel-config__tree" role="tree" aria-label={`CAN ${selectedChannel()! + 1} 配置`}>
                <div
                  class="channel-config__tree-node channel-config__tree-node--disabled"
                  role="treeitem"
                  aria-disabled="true"
                >
                  <span class="channel-config__tree-toggle-spacer" />
                  <span class="channel-config__tree-label">硬件映射</span>
                  <span class="channel-config__tree-status">暂未支持</span>
                </div>

                <div
                  class="channel-config__tree-group"
                  role="treeitem"
                  aria-expanded={databaseExpanded()}
                >
                  <div class="channel-config__tree-node">
                    <button
                      type="button"
                      class="channel-config__tree-toggle"
                      onClick={() => {
                        const expanded = databaseExpanded();
                        setDatabaseExpanded(!expanded);
                        if (expanded) setResourcePickerOpen(false);
                      }}
                      aria-label={databaseExpanded() ? '折叠数据库节点' : '展开数据库节点'}
                    >
                      {databaseExpanded() ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
                    </button>
                    <span class="channel-config__tree-label channel-config__tree-label--database">数据库</span>
                    <span
                      class="channel-config__database-count"
                      title={`当前通道绑定 ${selectedBindings().length} 个 DBC`}
                      aria-label={`当前通道绑定 ${selectedBindings().length} 个 DBC`}
                    >
                      {selectedBindings().length}
                    </span>
                    <div
                      class="channel-config__help"
                      ref={(element) => { helpRootRef = element; }}
                      onMouseEnter={() => setHelpOpen(true)}
                      onMouseLeave={() => {
                        if (!helpPinned()) setHelpOpen(false);
                      }}
                      onFocusOut={(event) => {
                        if (!helpPinned() && !event.currentTarget.contains(event.relatedTarget as Node | null)) {
                          setHelpOpen(false);
                        }
                      }}
                    >
                      <button
                        type="button"
                        class="channel-config__help-button"
                        aria-label="数据库节点说明"
                        aria-expanded={helpOpen()}
                        aria-describedby={helpOpen() ? 'channel-config-database-help' : undefined}
                        onFocus={() => setHelpOpen(true)}
                        onClick={() => {
                          const pinned = !helpPinned();
                          setHelpPinned(pinned);
                          setHelpOpen(pinned);
                        }}
                      >
                        <CircleHelp size={14} />
                      </button>
                      <Show when={helpOpen()}>
                        <div
                          id="channel-config-database-help"
                          class="channel-config__help-popover"
                          role="tooltip"
                        >
                          管理当前通道绑定的 DBC。点击添加按钮绑定文件；拖动手柄调整顺序，点击解绑图标移除。
                        </div>
                      </Show>
                    </div>
                  </div>

                  <Show when={databaseExpanded()}>
                    <div class="channel-config__tree-children" role="group">
                      <div
                        class="channel-config__dbc-slot"
                        ref={(element) => { dbcPickerRootRef = element; }}
                        role="group"
                        aria-label="当前通道 DBC 绑定"
                      >
                        <div class="channel-config__dbc-list" role="list">
                          <For each={selectedBindings()}>
                          {(binding, index) => (
                            <div
                              class="channel-config__dbc-row"
                              classList={{
                                'channel-config__dbc-row--dragging': draggedPath() === binding.path,
                                'channel-config__dbc-row--drop-target': dropTargetPath() === binding.path
                                  && draggedPath() !== binding.path,
                              }}
                              data-dbc-path={binding.path}
                              role="listitem"
                            >
                              <span class="channel-config__dbc-index" aria-hidden="true">
                                {String(index() + 1).padStart(2, '0')}
                              </span>
                              <span class="channel-config__dbc-file" title={binding.path}>
                                <FileText size={15} />
                                <span>{fileName(binding.path)}</span>
                              </span>
                              <button
                                type="button"
                                class="channel-config__dbc-action channel-config__dbc-action--drag"
                                ref={(element) => dbcSlotRefs.set(binding.path, element)}
                                aria-label={`拖动 ${fileName(binding.path)} 调整顺序`}
                                title="拖动调整顺序"
                                disabled={busy()}
                                onPointerDown={(event) => {
                                  if (busy() || event.button !== 0) return;
                                  dragSourcePath = binding.path;
                                  dragPointerId = event.pointerId;
                                  dragStartX = event.clientX;
                                  dragStartY = event.clientY;
                                  pointerDragging = false;
                                }}
                                onKeyDown={(event) => {
                                  if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return;
                                  event.preventDefault();
                                  const nextIndex = index() + (event.key === 'ArrowUp' ? -1 : 1);
                                  const target = selectedBindings()[nextIndex];
                                  if (target) {
                                    reorderDbc(binding.path, target.path);
                                    requestAnimationFrame(() => dbcSlotRefs.get(binding.path)?.focus());
                                  }
                                }}
                              >
                                <Grip size={14} />
                              </button>
                              <button
                                type="button"
                                class="channel-config__dbc-action channel-config__dbc-action--remove"
                                aria-label={`解除绑定 ${fileName(binding.path)}`}
                                title="解除绑定"
                                disabled={busy()}
                                onClick={(event) => {
                                  event.stopPropagation();
                                  removeDbc(binding);
                                }}
                              >
                                <Link2Off size={14} />
                              </button>
                            </div>
                          )}
                          </For>
                        </div>
                        <div
                          class="channel-config__dbc-add-row"
                          title={availableDbcs().length === 0 ? '暂无可绑定的 DBC' : undefined}
                        >
                          <button
                            type="button"
                            class="channel-config__dbc-add"
                            ref={(element) => { addDbcButtonRef = element; }}
                            onClick={toggleResourcePicker}
                            disabled={busy() || availableDbcs().length === 0}
                            aria-label="绑定 DBC"
                            aria-expanded={resourcePickerOpen()}
                            title={availableDbcs().length === 0 ? '暂无可绑定的 DBC' : '绑定 DBC'}
                          >
                            <Link2 size={14} />
                          </button>
                        </div>
                        <Show when={resourcePickerOpen() && availableDbcs().length > 0}>
                          <div
                            class="channel-config__resource-picker"
                            role="group"
                            aria-label="选择 DBC 资源"
                          >
                            <div class="channel-config__resource-picker-heading">选择已导入的 DBC</div>
                            <ul>
                              <For each={availableDbcs()}>
                                {(path) => (
                                  <li>
                                    <button
                                      type="button"
                                      class="channel-config__resource-option"
                                      onClick={() => attachDbc(path)}
                                      disabled={busy()}
                                    >
                                      <FileText size={14} />
                                      <span title={path}>{fileName(path)}</span>
                                    </button>
                                  </li>
                                )}
                              </For>
                            </ul>
                          </div>
                        </Show>
                      </div>
                    </div>
                  </Show>
                </div>
              </div>
            </Show>
            <Show when={error()}>
              <p class="channel-config__error" role="alert">{error()}</p>
            </Show>
          </main>
        </div>

        <footer class="npd-footer channel-config__footer">
          <button type="button" class="npd-btn npd-btn-cancel" onClick={cancel} disabled={busy()}>
            取消
          </button>
          <span class="channel-config__footer-spacer" />
          <button
            type="button"
            class="npd-btn npd-btn-cancel"
            onClick={() => void apply(false)}
            disabled={busy() || !changed()}
          >
            应用
          </button>
          <button
            type="button"
            class="npd-btn npd-btn-create"
            onClick={() => void apply(true)}
            disabled={busy()}
          >
            确定
          </button>
        </footer>
      </div>
      <Show when={settingsOpen()}>
        <PanelSettingsWindow
          title="通道设置"
          defaultWidth={680}
          defaultHeight={420}
          minWidth={520}
          minHeight={360}
          onClose={() => setSettingsOpen(false)}
          onEscape={() => setSettingsOpen(false)}
        >
          <div class="npd-body panel-settings-layout">
            <nav class="panel-settings-nav" aria-label="通道设置类别">
              <button
                type="button"
                class="panel-settings-nav__item panel-settings-nav__item--active"
                aria-pressed="true"
              >
                DBC 冲突处理
              </button>
            </nav>
            <div class="panel-settings-content">
              <h3 class="panel-settings-content__title">重复 CAN ID 的处理方式</h3>
              <div class="panel-settings-radio-list">
                <label
                  class="panel-settings-radio-option"
                  classList={{ 'panel-settings-radio-option--selected': settingsDraft() === 'lastWins' }}
                >
                  <input
                    type="radio"
                    name="dbcConflictPolicy"
                    value="lastWins"
                    checked={settingsDraft() === 'lastWins'}
                    onChange={() => setSettingsDraft('lastWins')}
                  />
                  <span class="panel-settings-radio-option__label">后绑定的 DBC 覆盖先绑定的</span>
                  <span class="panel-settings-radio-option__description">
                    同一通道、CAN ID 和帧格式下，列表中靠后的 DBC 定义生效。
                  </span>
                </label>
                <label
                  class="panel-settings-radio-option"
                  classList={{ 'panel-settings-radio-option--selected': settingsDraft() === 'firstWins' }}
                >
                  <input
                    type="radio"
                    name="dbcConflictPolicy"
                    value="firstWins"
                    checked={settingsDraft() === 'firstWins'}
                    onChange={() => setSettingsDraft('firstWins')}
                  />
                  <span class="panel-settings-radio-option__label">先绑定的 DBC 优先</span>
                  <span class="panel-settings-radio-option__description">
                    同一通道、CAN ID 和帧格式下，列表中靠前的 DBC 定义生效。
                  </span>
                </label>
              </div>
              <p class="channel-config__settings-note">
                设置作用于整个工程。标准帧与扩展帧分别处理，不会互相覆盖；拖动通道中的 DBC 可调整列表顺序。
              </p>
            </div>
          </div>

          <div class="npd-footer">
            <button type="button" class="npd-btn npd-btn-cancel" onClick={resetSettings}>
              恢复默认
            </button>
            <div style="flex: 1" />
            <button type="button" class="npd-btn npd-btn-cancel" onClick={() => setSettingsOpen(false)}>
              取消
            </button>
            <button type="button" class="npd-btn npd-btn-create" onClick={applySettings}>
              确定
            </button>
          </div>
        </PanelSettingsWindow>
      </Show>
    </PanelSettingsWindow>
  );
};

export default ChannelConfigDialog;
