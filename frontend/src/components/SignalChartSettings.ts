export type SignalChartTimeFormat = 'relative-seconds' | 'relative-days' | 'absolute';
export type SignalChartViewMode = 'overlay' | 'stacked';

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

export function loadSampleMarkersEnabled(projectName: string): boolean {
  return loadSettings(projectName).sampleMarkersEnabled === true;
}

export function loadSnapToSamples(projectName: string): boolean {
  return loadSettings(projectName).snapToSamples !== false;
}

export function loadYAxisAutoFit(projectName: string): boolean {
  return loadSettings(projectName).yAxisAutoFit !== false;
}

export function loadYAxisViewportWidth(projectName: string): number | null {
  const width = loadSettings(projectName).yAxisViewportWidth;
  return typeof width === 'number' && Number.isFinite(width) && width >= 64 && width <= 400
    ? width
    : null;
}

export function loadViewMode(projectName: string): SignalChartViewMode {
  const viewMode = loadSettings(projectName).viewMode;
  return viewMode === 'stacked' ? 'stacked' : 'overlay';
}

export function saveTimeFormat(projectName: string, timeFormat: SignalChartTimeFormat): void {
  saveSettings(projectName, { timeFormat });
}

export function saveViewMode(projectName: string, viewMode: SignalChartViewMode): void {
  saveSettings(projectName, { viewMode });
}

export function saveGridEnabled(projectName: string, gridEnabled: boolean): void {
  saveSettings(projectName, { gridEnabled });
}

export function saveSampleMarkersEnabled(projectName: string, enabled: boolean): void {
  saveSettings(projectName, { sampleMarkersEnabled: enabled });
}

export function saveSnapToSamples(projectName: string, enabled: boolean): void {
  saveSettings(projectName, { snapToSamples: enabled });
}

export function saveYAxisAutoFit(projectName: string, yAxisAutoFit: boolean): void {
  saveSettings(projectName, { yAxisAutoFit });
}

export function saveYAxisViewportWidth(projectName: string, yAxisViewportWidth: number): void {
  saveSettings(projectName, { yAxisViewportWidth });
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
