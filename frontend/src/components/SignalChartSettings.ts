export type SignalChartTimeFormat = 'relative-seconds' | 'relative-days' | 'absolute';

const STORAGE_PREFIX = 'canscope.signal-chart.settings';
const DEFAULT_TIME_FORMAT: SignalChartTimeFormat = 'relative-seconds';

export function loadTimeFormat(projectName: string): SignalChartTimeFormat {
  try {
    const raw = localStorage.getItem(`${STORAGE_PREFIX}.${projectName}`);
    if (raw) {
      const settings = JSON.parse(raw);
      if (
        settings.timeFormat === 'relative-seconds' ||
        settings.timeFormat === 'relative-days' ||
        settings.timeFormat === 'absolute'
      ) {
        return settings.timeFormat;
      }
    }
  } catch {
    // Corrupted or unavailable storage falls back to the default.
  }
  return DEFAULT_TIME_FORMAT;
}

export function saveTimeFormat(projectName: string, timeFormat: SignalChartTimeFormat): void {
  try {
    localStorage.setItem(
      `${STORAGE_PREFIX}.${projectName}`,
      JSON.stringify({ timeFormat }),
    );
  } catch {
    // Storage may be full or unavailable.
  }
}
