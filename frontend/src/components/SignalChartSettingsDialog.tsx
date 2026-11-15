import { Component } from 'solid-js';
import PanelSettingsWindow from './PanelSettingsWindow';

interface SignalChartSettingsDialogProps {
  onClose: () => void;
}

const SignalChartSettingsDialog: Component<SignalChartSettingsDialogProps> = (props) => (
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
        <p class="signal-chart-settings__description">
          在此配置信号图测量游标的行为选项。
        </p>
      </div>
    </div>
  </PanelSettingsWindow>
);

export default SignalChartSettingsDialog;
