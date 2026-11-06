import { Component, createMemo, createSignal, For, Show } from 'solid-js';
import { Database, FileText, Network, Plus, Radio, Trash2, X } from 'lucide-solid';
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
  const [pickerOpen, setPickerOpen] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal('');

  const sortedChannels = createMemo(() => [...new Set(channels())].sort((a, b) => a - b));
  const selectedBindings = createMemo(() =>
    bindings().filter((binding) => binding.busId === selectedChannel()),
  );
  const availableDbcs = createMemo(() => {
    return [...new Set(
      props.dbcResources.filter((path) => path.toLowerCase().endsWith('.dbc')),
    )]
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
      setError('该通道仍绑定 DBC，请先在右侧数据库区域解除绑定。');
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
    if (busId === null) return;
    if (selectedBindings().length === 1 && selectedBindings()[0].path === path) {
      setPickerOpen(false);
      return;
    }
    setBindings([
      ...bindings().filter((binding) => binding.busId !== busId),
      { busId, path },
    ]);
    setPickerOpen(false);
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
      onEscape={() => {
        if (pickerOpen()) setPickerOpen(false);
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
              <div class="channel-config__detail">
                <header class="channel-config__detail-heading">
                  <Radio size={17} />
                  <h3>CAN {selectedChannel()! + 1}</h3>
                </header>

                <section class="channel-config__section channel-config__section--disabled" aria-labelledby="channel-hardware-heading">
                  <div class="channel-config__section-heading">
                    <Network size={16} />
                    <h4 id="channel-hardware-heading">硬件映射</h4>
                    <span class="channel-config__section-status">暂未支持</span>
                  </div>
                  <p class="channel-config__section-description">
                    硬件通道映射暂不可配置。
                  </p>
                </section>

                <section class="channel-config__section" aria-labelledby="channel-database-heading">
                  <div class="channel-config__section-heading">
                    <Database size={16} />
                    <h4 id="channel-database-heading">数据库</h4>
                  </div>
                  <p class="channel-config__section-description">
                    选择用于解码此逻辑通道报文的 DBC 文件。
                  </p>

                  <Show
                    when={selectedBindings().length > 0}
                    fallback={
                      <div class="channel-config__database-empty">
                        <span>尚未绑定 DBC</span>
                        <button
                          type="button"
                          class="channel-config__action-button channel-config__action-button--primary"
                          onClick={() => setPickerOpen(true)}
                          disabled={busy()}
                        >
                          <Plus size={14} />
                          绑定 DBC
                        </button>
                      </div>
                    }
                  >
                    <Show when={selectedBindings().length > 1}>
                      <p class="channel-config__binding-warning" role="status">
                        当前通道存在多个 DBC 绑定，但解码目前只使用其中一份。更换后将只保留一个绑定。
                      </p>
                    </Show>
                    <div class="channel-config__binding-list">
                      <For each={selectedBindings()}>
                        {(binding) => (
                          <div class="channel-config__binding-row">
                            <FileText size={16} />
                            <div class="channel-config__binding-file">
                              <span title={binding.path}>{fileName(binding.path)}</span>
                              <small title={binding.path}>{binding.path}</small>
                            </div>
                            <button
                              type="button"
                              class="channel-config__icon-button"
                              onClick={() => removeDbc(binding)}
                              disabled={busy()}
                              title="解除绑定"
                              aria-label={`解除 ${fileName(binding.path)} 绑定`}
                            >
                              <Trash2 size={14} />
                            </button>
                          </div>
                        )}
                      </For>
                    </div>
                    <div class="channel-config__database-actions">
                      <button
                        type="button"
                        class="channel-config__action-button"
                        onClick={() => setPickerOpen(true)}
                        disabled={busy()}
                      >
                        更换 DBC
                      </button>
                    </div>
                  </Show>
                </section>
              </div>
            </Show>
            <Show when={error()}>
              <p class="channel-config__error" role="alert">{error()}</p>
            </Show>
          </main>
        </div>

        <Show when={pickerOpen()}>
          <div
            class="channel-config__picker-overlay"
            onMouseDown={(event) => {
              if (event.target === event.currentTarget) setPickerOpen(false);
            }}
          >
            <section
              class="channel-config__picker"
              role="dialog"
              aria-modal="true"
              aria-labelledby="channel-config-picker-title"
            >
              <header class="channel-config__picker-header">
                <div>
                  <h3 id="channel-config-picker-title">
                    {selectedBindings().length > 0 ? '更换 DBC' : '绑定 DBC'}
                  </h3>
                  <p>为 CAN {selectedChannel()! + 1} 选择一个已导入的 DBC。</p>
                </div>
                <button
                  type="button"
                  class="channel-config__icon-button"
                  onClick={() => setPickerOpen(false)}
                  aria-label="关闭 DBC 选择器"
                  title="关闭"
                >
                  <X size={16} />
                </button>
              </header>
              <div class="channel-config__picker-options">
                <Show
                  when={availableDbcs().length > 0}
                  fallback={
                    <p class="channel-config__picker-empty">
                      工程中没有可用的 DBC 资源。请先在数据库管理器中导入文件。
                    </p>
                  }
                >
                  <For each={availableDbcs()}>
                    {(path) => (
                      <button
                        type="button"
                        class="channel-config__picker-option"
                        onClick={() => attachDbc(path)}
                        disabled={busy()}
                      >
                        <Database size={16} />
                        <span>
                          <strong>{fileName(path)}</strong>
                          <small title={path}>{path}</small>
                        </span>
                        <Show when={selectedBindings().some((binding) => binding.path === path)}>
                          <span class="channel-config__picker-current">当前绑定</span>
                        </Show>
                      </button>
                    )}
                  </For>
                </Show>
              </div>
              <footer class="channel-config__picker-footer">
                <button
                  type="button"
                  class="channel-config__action-button"
                  onClick={() => setPickerOpen(false)}
                >
                  取消
                </button>
              </footer>
            </section>
          </div>
        </Show>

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
