import { Component, createSignal } from 'solid-js';
import PanelSettingsWindow from './PanelSettingsWindow';

interface SignalChartSettingsDialogProps {
  snapToSamples: boolean;
  onApply: (snapToSamples: boolean) => void;
  onClose: () => void;
}

const SignalChartSettingsDialog: Component<SignalChartSettingsDialogProps> = (props) => {
  const [snapToSamples, setSnapToSamples] = createSignal(props.snapToSamples);

  const handleApply = () => {
    props.onApply(snapToSamples());
    props.onClose();
  };

  return (
    <PanelSettingsWindow
      title="信号图设置"
      defaultWidth={640}
      defaultHeight={420}
      minWidth={480}
      minHeight={300}
      onClose={props.onClose}
    >
      <div class="npd-body panel-settings-layout">
        <nav class="panel-settings-nav" aria-label="信号图设置类别">
          <button
            type="button"
            class="panel-settings-nav__item panel-settings-nav__item--active"
            aria-pressed="true"
          >
            游标
          </button>
        </nav>
        <div class="panel-settings-content">
          <h3 class="panel-settings-content__title">游标</h3>
          <div class="frame-settings-row">
            <label class="frame-settings-toggle-label">
              <span class="frame-settings-toggle-text">吸附到采样点</span>
              <span class="frame-settings-toggle-desc">
                游标放置或拖动时吸附到开始测量时选中信号在可视范围内最近的采样点；未选中时使用主信号。
              </span>
            </label>
            <label class="frame-settings-switch">
              <input
                class="frame-settings-switch-input"
                type="checkbox"
                checked={snapToSamples()}
                onChange={(event) => setSnapToSamples(event.currentTarget.checked)}
              />
              <span class="frame-settings-switch-track" />
            </label>
          </div>
          <p class="signal-chart-settings__description">
            可视范围内没有采样点时，游标保留在用户放置的位置。
          </p>
        </div>
      </div>
      <div class="npd-footer">
        <button
          class="npd-btn npd-btn-cancel"
          onClick={() => setSnapToSamples(true)}
        >
          恢复默认
        </button>
        <div style="flex: 1" />
        <button class="npd-btn npd-btn-cancel" onClick={props.onClose}>
          取消
        </button>
        <button class="npd-btn npd-btn-create" onClick={handleApply}>
          确定
        </button>
      </div>
    </PanelSettingsWindow>
  );
};

export default SignalChartSettingsDialog;
