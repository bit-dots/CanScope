import { Component, createMemo, createSignal, For, Show } from 'solid-js';
import { ChevronDown, ChevronRight, Database, Network, Plus, Radio, Trash2 } from 'lucide-solid';
import PanelSettingsWindow from './PanelSettingsWindow';
import './ChannelConfigDialog.css';

interface ChannelBinding {
  busId: number;
  path: string;
}

interface ChannelConfigDialogProps {
  channelIds: number[];
  dbcBindings: ChannelBinding[];
  dbcResources: string[];
  onApply: (channelIds: number[], dbcBindings: ChannelBinding[]) => Promise<void>;
  onClose: () => void;
}

const CHANNEL_COUNT = 16;

const ChannelConfigDialog: Component<ChannelConfigDialogProps> = (props) => {
  const [channels, setChannels] = createSignal([...props.channelIds].sort((a, b) => a - b));
  const [bindings, setBindings] = createSignal(props.dbcBindings.map((binding) => ({ ...binding })));
  const [selectedChannel, setSelectedChannel] = createSignal<number | null>(
    props.channelIds[0] ?? null,
  );
  const [databaseExpanded, setDatabaseExpanded] = createSignal(true);
  const [pickerOpen, setPickerOpen] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal('');

  const sortedChannels = createMemo(() => [...new Set(channels())].sort((a, b) => a - b));
  const selectedBindings = createMemo(() =>
    bindings().filter((binding) => binding.busId === selectedChannel()),
  );
  const availableDbcs = createMemo(() => {
    const attachedPaths = new Set(selectedBindings().map((binding) => binding.path));
    return [...new Set(
      props.dbcResources.filter((path) => path.toLowerCase().endsWith('.dbc')),
    )]
      .filter((path) => !attachedPaths.has(path))
      .sort((a, b) => fileName(a).localeCompare(fileName(b)));
  });
  const changed = createMemo(() =>
    JSON.stringify(sortedChannels()) !== JSON.stringify([...props.channelIds].sort((a, b) => a - b))
    || JSON.stringify(bindings()) !== JSON.stringify(props.dbcBindings),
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
    setError('');
  };

  const removeChannel = (channelId: number) => {
    if (bindings().some((binding) => binding.busId === channelId)) {
      setSelectedChannel(channelId);
      setError('该通道仍关联数据库，请先在右侧树中移除 DBC。');
      return;
    }
    setChannels(sortedChannels().filter((id) => id !== channelId));
    if (selectedChannel() === channelId) {
      setSelectedChannel(sortedChannels().find((id) => id !== channelId) ?? null);
    }
    setError('');
  };

  const attachDbc = (path: string) => {
    const busId = selectedChannel();
    if (busId === null || selectedBindings().some((binding) => binding.path === path)) return;
    setBindings([...bindings(), { busId, path }]);
    setPickerOpen(false);
    setDatabaseExpanded(true);
    setError('');
  };

  const removeDbc = (binding: ChannelBinding) => {
    setBindings(bindings().filter((item) =>
      item.busId !== binding.busId || item.path !== binding.path,
    ));
    setError('');
  };

  const apply = async (closeAfterApply: boolean) => {
    setBusy(true);
    setError('');
    try {
      await props.onApply(sortedChannels(), bindings());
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
                      <button
                        type="button"
                        class="channel-config__channel"
                        aria-current={selectedChannel() === channelId ? 'true' : undefined}
                        onClick={() => {
                          setSelectedChannel(channelId);
                          setPickerOpen(false);
                          setError('');
                        }}
                      >
                        <Radio size={15} />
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
                <div class="channel-config__tree-root" role="treeitem" aria-expanded="true">
                  <Radio size={16} />
                  <span>CAN {selectedChannel()! + 1}</span>
                </div>

                <div class="channel-config__tree-node channel-config__tree-node--disabled"
                  role="treeitem" aria-disabled="true">
                  <span class="channel-config__tree-indent" />
                  <span class="channel-config__tree-toggle channel-config__tree-toggle--static" aria-hidden="true">
                    <ChevronRight size={14} />
                  </span>
                  <Network size={15} />
                  <span class="channel-config__tree-label">硬件映射</span>
                  <span class="channel-config__tree-badge">暂未支持</span>
                </div>

                <div class="channel-config__database-group">
                  <div class="channel-config__tree-node" role="treeitem" aria-expanded={databaseExpanded()}>
                    <span class="channel-config__tree-indent" />
                    <button
                      type="button"
                      class="channel-config__tree-toggle"
                      onClick={() => setDatabaseExpanded(!databaseExpanded())}
                      aria-label={databaseExpanded() ? '折叠数据库' : '展开数据库'}
                    >
                      {databaseExpanded() ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
                    </button>
                    <Database size={15} />
                    <button
                      type="button"
                      class="channel-config__tree-label channel-config__database-label"
                      onClick={() => setDatabaseExpanded(!databaseExpanded())}
                    >
                      数据库
                    </button>
                    <button
                      type="button"
                      class="channel-config__tree-add"
                      onClick={() => {
                        setPickerOpen(!pickerOpen());
                        setError('');
                      }}
                      disabled={busy()}
                      title="从已导入的 DBC 中添加"
                      aria-label="从已导入的 DBC 中添加"
                    >
                      <Plus size={15} />
                    </button>
                  </div>

                  <Show when={databaseExpanded()}>
                    <Show
                      when={selectedBindings().length > 0}
                      fallback={
                        <div class="channel-config__tree-empty" role="treeitem">
                          尚未关联 DBC
                        </div>
                      }
                    >
                      <For each={selectedBindings()}>
                        {(binding) => (
                          <div class="channel-config__tree-node channel-config__tree-leaf" role="treeitem">
                            <span class="channel-config__tree-indent channel-config__tree-indent--deep" />
                            <span class="channel-config__tree-spacer" />
                            <Database size={14} />
                            <span class="channel-config__tree-label" title={binding.path}>
                              {fileName(binding.path)}
                            </span>
                            <button
                              type="button"
                              class="channel-config__tree-remove"
                              onClick={() => removeDbc(binding)}
                              disabled={busy()}
                              title="移除 DBC 绑定"
                              aria-label={`移除 ${fileName(binding.path)} 绑定`}
                            >
                              <Trash2 size={13} />
                            </button>
                          </div>
                        )}
                      </For>
                    </Show>
                  </Show>

                  <Show when={pickerOpen()}>
                    <div class="channel-config__picker" role="listbox" aria-label="选择已导入 DBC">
                      <div class="channel-config__picker-heading">选择已导入的 DBC</div>
                      <Show
                        when={availableDbcs().length > 0}
                        fallback={
                          <p class="channel-config__picker-empty">
                            没有可添加的 DBC。请先在项目数据库管理器中导入文件。
                          </p>
                        }
                      >
                        <For each={availableDbcs()}>
                          {(path) => (
                            <button
                              type="button"
                              class="channel-config__picker-option"
                              role="option"
                              onClick={() => attachDbc(path)}
                            >
                              <Database size={14} />
                              <span title={path}>{fileName(path)}</span>
                            </button>
                          )}
                        </For>
                      </Show>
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
    </PanelSettingsWindow>
  );
};

export default ChannelConfigDialog;
