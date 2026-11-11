export type SignalChartTimeFormat = 'relative-seconds' | 'relative-days' | 'absolute';

const STORAGE_PREFIX = 'canscope.signal-chart.settings';
const DEFAULT_TIME_FORMAT: SignalChartTimeFormat = 'relative-seconds';

export function loadTimeFormat(projectName: string): SignalChartTimeFormat {
  const settings = loadSettings(projectName);
  if (
    settings.timeFormat === 'relative-seconds' ||
    settings.timeFormat === 'relative-days' ||
    settings.timeFormat === 'absolute'
  ) {
    return settings.timeFormat;
  }
  return DEFAULT_TIME_FORMAT;
}

export function loadGridEnabled(projectName: string): boolean {
  return loadSettings(projectName).gridEnabled !== false;
}

export function loadYAxisAutoFit(projectName: string): boolean {
  return loadSettings(projectName).yAxisAutoFit !== false;
}

export function saveTimeFormat(projectName: string, timeFormat: SignalChartTimeFormat): void {
  saveSettings(projectName, { timeFormat });
}

export function saveGridEnabled(projectName: string, gridEnabled: boolean): void {
  saveSettings(projectName, { gridEnabled });
}

export function saveYAxisAutoFit(projectName: string, yAxisAutoFit: boolean): void {
  saveSettings(projectName, { yAxisAutoFit });
}

function loadSettings(projectName: string): Record<string, unknown> {
  try {
    const raw = localStorage.getItem(`${STORAGE_PREFIX}.${projectName}`);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    return parsed && typeof parsed === 'object' && !Array.isArray(parsed)
      ? parsed as Record<string, unknown>
      : {};
  } catch {
    return {};
  }
}

function saveSettings(projectName: string, update: Record<string, unknown>): void {
  try {
    const settings = loadSettings(projectName);
    localStorage.setItem(
      `${STORAGE_PREFIX}.${projectName}`,
      JSON.stringify({ ...settings, ...update }),
    );
  } catch {
    // Storage may be full or unavailable.
  }
}
