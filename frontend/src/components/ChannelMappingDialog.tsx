import { Component, createSignal, For } from 'solid-js';
import type { PlaylistFileInfo, SourceChannelMapping } from '../types';
import PanelSettingsWindow from './PanelSettingsWindow';
import './ChannelMappingDialog.css';

interface ChannelMappingDialogProps {
  file: PlaylistFileInfo;
  onApply: (mappings: SourceChannelMapping[]) => void;
  onClose: () => void;
}

const LOGICAL_CHANNEL_COUNT = 16;

const ChannelMappingDialog: Component<ChannelMappingDialogProps> = (props) => {
  const sourceChannels = Array.from({ length: props.file.busCount }, (_, index) => index);
  const savedMappings = new Map(
    props.file.channelMapping.map(({ sourceBusId, logicalBusId }) => [sourceBusId, logicalBusId]),
  );
  const [mapping, setMapping] = createSignal<Record<number, number>>(
    Object.fromEntries(sourceChannels.map((sourceBusId) => [
      sourceBusId,
      savedMappings.get(sourceBusId) ?? sourceBusId,
    ])),
  );

  const reset = () => {
    setMapping(Object.fromEntries(sourceChannels.map((sourceBusId) => [sourceBusId, sourceBusId])));
  };

  const apply = () => {
    props.onApply(sourceChannels
      .map((sourceBusId) => ({
        sourceBusId,
        logicalBusId: mapping()[sourceBusId],
      }))
      .filter(({ sourceBusId, logicalBusId }) => sourceBusId !== logicalBusId));
  };

  return (
    <PanelSettingsWindow
      title="通道映射"
      defaultWidth={480}
      defaultHeight={420}
      minWidth={360}
      minHeight={280}
      onClose={props.onClose}
    >
      <div class="npd-body channel-mapping-dialog__body">
        <p class="channel-mapping-dialog__file" title={props.file.filePath}>{props.file.fileName}</p>
        <p class="channel-mapping-dialog__help">
          默认不使用映射，报文监控会显示文件中的所有通道。需要调整通道归属时，再为对应通道选择目标逻辑通道。
        </p>
        <For each={sourceChannels}>
          {(sourceBusId) => (
            <label class="channel-mapping-dialog__row">
              <span>文件中的 CAN {sourceBusId + 1}</span>
              <select
                value={mapping()[sourceBusId]}
                onChange={(event) => setMapping((current) => ({
                  ...current,
                  [sourceBusId]: Number(event.currentTarget.value),
                }))}
              >
                <option value={sourceBusId}>不使用映射，保留 CAN {sourceBusId + 1}</option>
                <For each={Array.from({ length: LOGICAL_CHANNEL_COUNT }, (_, index) => index)}>
                  {(logicalBusId) => logicalBusId !== sourceBusId && (
                    <option value={logicalBusId}>逻辑通道 CAN {logicalBusId + 1}</option>
                  )}
                </For>
              </select>
            </label>
          )}
        </For>
        {sourceChannels.length === 0 && (
          <p class="channel-mapping-dialog__empty">此文件未提供可配置的通道信息。</p>
        )}
      </div>
      <footer class="npd-footer">
        <button type="button" class="npd-btn npd-btn-cancel" onClick={reset}>全部设为不使用映射</button>
        <span class="channel-mapping-dialog__spacer" />
        <button type="button" class="npd-btn npd-btn-cancel" onClick={props.onClose}>取消</button>
        <button type="button" class="npd-btn npd-btn-create" onClick={apply}>应用</button>
      </footer>
    </PanelSettingsWindow>
  );
};

export default ChannelMappingDialog;
