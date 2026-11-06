import { Component, createEffect, createSignal, For, Show } from 'solid-js';
import { Plus, Trash2, Database } from 'lucide-solid';
import PanelSettingsWindow from './PanelSettingsWindow';
import './ChannelConfigDialog.css';

interface ChannelConfigDialogProps {
  channelIds: number[];
  dbcBindings: { busId: number; path: string }[];
  onChannelsChange: (channelIds: number[]) => Promise<void>;
  onRemoveDbc: (busId: number, path: string) => Promise<void>;
  onOpenDatabaseManager: (busId: number) => void;
  onClose: () => void;
}

const CHANNEL_COUNT = 16;

const ChannelConfigDialog: Component<ChannelConfigDialogProps> = (props) => {
  const [selectedChannel, setSelectedChannel] = createSignal<number | null>(
    props.channelIds[0] ?? null,
  );
  const [error, setError] = createSignal('');
  const channels = () => [...new Set(props.channelIds)].sort((a, b) => a - b);
  const channelDbcs = () =>
    props.dbcBindings.filter((binding) => binding.busId === selectedChannel());
  const openDatabaseManager = () => {
    const channelId = selectedChannel();
    if (channelId !== null) props.onOpenDatabaseManager(channelId);
  };

  createEffect(() => {
    const currentChannels = channels();
    if (selectedChannel() !== null && !currentChannels.includes(selectedChannel()!)) {
      setSelectedChannel(currentChannels[0] ?? null);
    }
  });

  const addChannel = async () => {
    const nextChannel = Array.from({ length: CHANNEL_COUNT }, (_, index) => index)
      .find((channelId) => !channels().includes(channelId));
    if (nextChannel === undefined) return;
    try {
      await props.onChannelsChange([...channels(), nextChannel]);
      setSelectedChannel(nextChannel);
      setError('');
    } catch (reason) {
      setError(`新增通道失败：${String(reason)}`);
    }
  };

  const removeChannel = async () => {
    const channelId = selectedChannel();
    if (channelId === null) return;
    if (channelDbcs().length > 0) {
      setError('该通道仍关联 DBC，请先移除 DBC 绑定。');
      return;
    }
    try {
      await props.onChannelsChange(channels().filter((id) => id !== channelId));
      setSelectedChannel(channels().find((id) => id !== channelId) ?? null);
      setError('');
    } catch (reason) {
      setError(`删除通道失败：${String(reason)}`);
    }
  };

  const removeDbc = async (binding: { busId: number; path: string }) => {
    try {
      await props.onRemoveDbc(binding.busId, binding.path);
      setError('');
    } catch (reason) {
      setError(`移除 DBC 失败：${String(reason)}`);
    }
  };

  const fileName = (path: string) => path.replace(/\\/g, '/').split('/').pop() || path;

  return (
    <PanelSettingsWindow
      title="通道配置"
      defaultWidth={760}
      defaultHeight={500}
      minWidth={560}
      minHeight={360}
      onClose={props.onClose}
    >
      <div class="channel-config">
        <aside class="channel-config__sidebar">
          <div class="channel-config__sidebar-heading">
            <span>逻辑通道</span>
            <button
              type="button"
              class="channel-config__add"
              onClick={addChannel}
              disabled={channels().length >= CHANNEL_COUNT}
              title="新增通道"
              aria-label="新增通道"
            >
              <Plus size={15} />
            </button>
          </div>
          <Show
            when={channels().length > 0}
            fallback={
              <div class="channel-config__empty-list">
                <p>尚未创建通道<br />点击右上角 + 新增</p>
              </div>
            }
          >
            <nav class="channel-config__channels" aria-label="逻辑通道">
              <For each={channels()}>
                {(channelId) => (
                  <button
                    type="button"
                    class="channel-config__channel"
                    classList={{ 'channel-config__channel--selected': selectedChannel() === channelId }}
                    onClick={() => {
                      setSelectedChannel(channelId);
                      setError('');
                    }}
                  >
                    <span>CAN {channelId + 1}</span>
                  </button>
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
                <p>先新增一个逻辑通道，再配置其 DBC。</p>
                <button type="button" onClick={addChannel}>新增通道</button>
              </div>
            }
          >
            <header class="channel-config__header">
              <h3>CAN {selectedChannel()! + 1}</h3>
              <div class="channel-config__actions">
                <button type="button" class="channel-config__manage" onClick={openDatabaseManager}>
                  <Database size={14} />
                  <span>添加 DBC</span>
                </button>
                <button
                  type="button"
                  class="channel-config__remove-channel"
                  onClick={removeChannel}
                  aria-label="删除通道"
                  title="删除通道"
                >
                  <Trash2 size={14} />
                </button>
              </div>
            </header>
            <div class="channel-config__section-title">已关联的 DBC</div>
            <Show
              when={channelDbcs().length > 0}
              fallback={
                <div class="channel-config__empty-dbcs">
                  <p>此通道尚未关联 DBC</p>
                  <button type="button" onClick={openDatabaseManager}>添加 DBC</button>
                </div>
              }
            >
              <div class="channel-config__dbc-list">
                <For each={channelDbcs()}>
                  {(binding) => (
                    <div class="channel-config__dbc-row">
                      <div class="channel-config__dbc-file" title={binding.path}>
                        <Database size={15} />
                        <span>{fileName(binding.path)}</span>
                      </div>
                      <span class="channel-config__dbc-status">已关联</span>
                      <button
                        type="button"
                        class="channel-config__remove-dbc"
                        onClick={() => removeDbc(binding)}
                      >
                        移除
                      </button>
                    </div>
                  )}
                </For>
              </div>
            </Show>
          </Show>
          <Show when={error()}>
            <p class="channel-config__error" role="alert">{error()}</p>
          </Show>
        </main>
      </div>
    </PanelSettingsWindow>
  );
};

export default ChannelConfigDialog;
