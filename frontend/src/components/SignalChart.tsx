import { Component, createMemo, createSignal, onMount, onCleanup, createEffect, untrack, Show, For } from 'solid-js';
import uPlot from 'uplot';
import 'uplot/dist/uPlot.min.css';
import {
  Plus,
  X,
  Trash2,
  ArrowUp,
  ArrowDown,
  PanelLeft,
  Circle,
  Eye,
  EyeOff,
  ListClock,
  ChevronDown,
  ChevronUp,
  Check,
  Grid3X3,
  ChartScatter,
  Scaling,
  Pause,
  Play,
  PanelsTopLeft,
  RulerDimensionLine,
  Settings,
} from 'lucide-solid';
import type {
  ChartDataPoint,
  ChartSignal,
  DbcBinding,
  DbcSignalInfo,
  DbcTreeInfo,
  PlaylistFileInfo,
} from '../types';
import { chartSignalKey } from '../types';
import {
  loadGridEnabled,
  loadSampleMarkersEnabled,
  loadSnapToSamples,
  loadTimeFormat,
  loadYAxisAutoFit,
  loadYAxisViewportWidth,
  loadViewMode,
  saveGridEnabled,
  saveSampleMarkersEnabled,
  saveSnapToSamples,
  saveTimeFormat,
  saveYAxisAutoFit,
  saveYAxisViewportWidth,
  saveViewMode,
  type SignalChartTimeFormat,
  type SignalChartViewMode,
} from './SignalChartSettings';
import AddSignalDialog from './AddSignalDialog';
import SignalChartSettingsDialog from './SignalChartSettingsDialog';
import './SignalChart.css';

interface SignalChartProps {
  signals: ChartSignal[];
  history: Record<string, ChartDataPoint[]>;
  panelWidth: number;
  panelHeight: number;
  cacheWarning: string | null;
  dbcBindings: DbcBinding[];
  dbcTree: DbcTreeInfo | null;
  projectName: string;
  playbackFiles?: PlaylistFileInfo[];
  onRemoveSignal: (s: ChartSignal) => void;
  onToggleSignalVisibility: (s: ChartSignal) => void;
  onAddSignals: (signals: ChartSignal[]) => void;
  onClearSignals: () => void;
  onMoveSignalUp: (s: ChartSignal) => void;
  onMoveSignalDown: (s: ChartSignal) => void;
}

interface CursorCoordinates {
  timestamp: number | null;
  value: number | null;
  enumDescription: string | null;
  sampleAgeSeconds: number | null;
}

interface LatestValue {
  value: number;
  timestamp: number;
}

type XMeasurementMode = 'time' | 'delta-time' | null;
type XMeasurementCursor = 'time' | 'a' | 'b';

function hashString(str: string): number {
  let hash = 0;
  for (let i = 0; i < str.length; i++) {
    const ch = str.charCodeAt(i);
    hash = ((hash << 5) - hash) + ch;
    hash |= 0;
  }
  return hash;
}

function getAnchorHue(signal: ChartSignal): number {
  const hash = hashString(chartSignalKey(signal));
  return ((Math.abs(hash) * 0.618033988749895) % 1) * 360;
}

function hslToHex(h: number, s: number, l: number): string {
  const a = s * Math.min(l, 1 - l);
  const f = (n: number) => {
    const k = (n + h / 30) % 12;
    return l - a * Math.max(Math.min(k - 3, 9 - k, 1), -1);
  };
  return '#' + [f(0), f(8), f(4)].map(v => 
    Math.round(v * 255).toString(16).padStart(2, '0')
  ).join('');
}

function deconflictHues(signals: ChartSignal[], minGap = 25): number[] {
  const n = signals.length;
  if (n <= 1) return signals.map(getAnchorHue);
  if (n * minGap > 360) minGap = Math.floor(360 / n);

  const indexed = signals.map((s, i) => ({ i, hue: getAnchorHue(s) }));
  indexed.sort((a, b) => a.hue - b.hue);

  const placed = new Array<number>(n);
  placed[indexed[0].i] = indexed[0].hue;

  for (let j = 1; j < n; j++) {
    const prevPlaced = placed[indexed[j - 1].i];
    placed[indexed[j].i] = Math.max(indexed[j].hue, prevPlaced + minGap);
  }

  // fix wrap-around: last placed + minGap must be ≤ first placed + 360
  const lastPlaced = placed[indexed[n - 1].i];
  const firstPlaced = placed[indexed[0].i];
  const overflow = lastPlaced + minGap - (firstPlaced + 360);
  if (overflow > 0) {
    for (let j = 0; j < n; j++) {
      placed[indexed[j].i] -= overflow;
    }
  }

  return placed;
}

function formatHex(id: number): string {
  return '0x' + id.toString(16).toUpperCase();
}

function getAutoYAxisRange(
  dataMin: number,
  dataMax: number,
  physicalMin: number | null,
  physicalMax: number | null,
): [number, number] {
  const hasPhysicalRange =
    physicalMin != null &&
    physicalMax != null &&
    Number.isFinite(physicalMin) &&
    Number.isFinite(physicalMax) &&
    physicalMin < physicalMax;

  if (!Number.isFinite(dataMin) || !Number.isFinite(dataMax)) {
    return hasPhysicalRange ? [physicalMin, physicalMax] : [-1, 1];
  }

  const min = Math.min(dataMin, dataMax);
  const max = Math.max(dataMin, dataMax);
  const span = max - min;
  if (!Number.isFinite(span)) return [min, max];

  const center = min + span / 2;
  let halfSpan = span > 0
    ? span
    : center === 0
      ? 0.5
      : Math.abs(center) * 0.25;

  if (hasPhysicalRange) {
    halfSpan = Math.max(
      halfSpan,
      Math.abs(center - physicalMin),
      Math.abs(physicalMax - center),
    );
  }

  return [center - halfSpan, center + halfSpan];
}

function getNiceYAxisStep(rawStep: number): number {
  if (!Number.isFinite(rawStep) || rawStep <= 0) return 1;

  const magnitude = 10 ** Math.floor(Math.log10(rawStep));
  const normalized = rawStep / magnitude;
  const multiplier = normalized <= 1 ? 1 : normalized <= 2 ? 2 : normalized <= 5 ? 5 : 10;
  const step = multiplier * magnitude;
  return Number.isFinite(step) && step > 0 ? step : rawStep;
}

const TIME_AXIS_INCREMENTS = [
  0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5,
  1, 2, 5, 10, 15, 30,
  60, 120, 300, 600, 900, 1_800,
  3_600, 7_200, 10_800, 21_600, 43_200,
  86_400, 172_800, 432_000, 604_800, 1_209_600,
  2_592_000, 7_776_000, 15_552_000, 31_536_000,
];
const X_AXIS_MIN_LABEL_SPACE = 70;
const X_AXIS_TICK_SIZE = 4;
const X_AXIS_TICK_GAP = 6;
const DEFAULT_X_AXIS_WINDOW_SECONDS = 60;
const MIN_STACKED_LANE_HEIGHT = 120;
const STACKED_CHART_CHROME_HEIGHT = 64;
const SAMPLE_MARKER_MIN_SPACING = 5;
const MAX_CHART_POINTS_PER_PIXEL = 4;

function getTimePrecision(step: number): number {
  if (step <= 0 || step >= 1) return 0;
  const [coefficient, exponent = '0'] = step.toString().toLowerCase().split('e');
  const decimalPlaces = (coefficient.split('.')[1]?.length ?? 0) - Number(exponent);
  return Math.min(6, Math.max(0, decimalPlaces));
}

function lowerBoundChartPoint(points: ChartDataPoint[], timestamp: number): number {
  let low = 0;
  let high = points.length;
  while (low < high) {
    const midpoint = Math.floor((low + high) / 2);
    if (points[midpoint].timestamp < timestamp) low = midpoint + 1;
    else high = midpoint;
  }
  return low;
}

function nearestChartPoint(
  points: ChartDataPoint[],
  timestamp: number,
): ChartDataPoint | undefined {
  const insertion = lowerBoundChartPoint(points, timestamp);
  const before = points[insertion - 1];
  const after = points[insertion];
  return !before
    ? after
    : !after || timestamp - before.timestamp <= after.timestamp - timestamp
      ? before
      : after;
}

function previousChartPoint(
  points: ChartDataPoint[],
  timestamp: number,
): ChartDataPoint | undefined {
  const insertion = lowerBoundChartPoint(points, timestamp);
  const current = points[insertion];
  return current?.timestamp === timestamp ? current : points[insertion - 1];
}

function nearestChartPointInRange(
  points: ChartDataPoint[],
  timestamp: number,
  min: number,
  max: number,
): ChartDataPoint | undefined {
  const first = lowerBoundChartPoint(points, min);
  let low = first;
  let high = points.length;
  while (low < high) {
    const midpoint = Math.floor((low + high) / 2);
    if (points[midpoint].timestamp <= max) low = midpoint + 1;
    else high = midpoint;
  }
  const end = low;
  if (first >= end) return undefined;

  low = first;
  high = end;
  while (low < high) {
    const midpoint = Math.floor((low + high) / 2);
    if (points[midpoint].timestamp < timestamp) low = midpoint + 1;
    else high = midpoint;
  }
  const before = points[low - 1];
  const after = points[low];
  return !before
    ? after
    : !after || timestamp - before.timestamp <= after.timestamp - timestamp
      ? before
      : after;
}

function getEnumDescription(
  dbcSignal: DbcSignalInfo | undefined,
  physicalValue: number,
): string | undefined {
  if (!dbcSignal) return undefined;

  const { factor, offset, bitLength, isSigned, valueDescriptions } = dbcSignal;
  const rawValue = Number.isFinite(factor) && factor !== 0 && Number.isFinite(offset)
    ? (physicalValue - offset) / factor
    : Number.NaN;
  const rawCode = Math.round(rawValue);
  const codeRange = 2 ** Math.min(bitLength, 32);
  const rawRange = 2 ** bitLength;
  const rawInRange = isSigned
    ? rawCode >= -rawRange / 2 && rawCode < rawRange / 2
    : rawCode >= 0 && rawCode < rawRange;
  const rawTolerance = Number.EPSILON * Math.max(1, Math.abs(rawValue)) * 16;
  if (
    !Number.isFinite(rawValue)
    || !rawInRange
    || Math.abs(rawValue - rawCode) > rawTolerance
  ) return undefined;

  const enumCode = ((rawCode % codeRange) + codeRange) % codeRange;
  return valueDescriptions[String(enumCode)];
}

function formatSampleAge(seconds: number): string {
  if (seconds < 60) return `${seconds.toFixed(1)} 秒前`;

  const totalMinutes = Math.floor(seconds / 60);
  if (totalMinutes < 60) return `${totalMinutes} 分钟前`;

  const totalHours = Math.floor(totalMinutes / 60);
  const remainingMinutes = totalMinutes % 60;
  return remainingMinutes > 0
    ? `${totalHours} 小时 ${remainingMinutes} 分钟前`
    : `${totalHours} 小时前`;
}

function formatRelativeSeconds(seconds: number, precision: number): string {
  return seconds.toFixed(precision);
}

function formatRelativeDays(seconds: number, precision: number): string {
  const sign = seconds < 0 ? '-' : '';
  const precisionMs = 10 ** (3 - precision);
  const totalMs = Math.round(Math.abs(seconds) * 1000 / precisionMs) * precisionMs;
  const days = Math.floor(totalMs / 86_400_000);
  const hours = Math.floor((totalMs % 86_400_000) / 3_600_000);
  const minutes = Math.floor((totalMs % 3_600_000) / 60_000);
  const wholeSeconds = Math.floor((totalMs % 60_000) / 1000);
  const milliseconds = totalMs % 1000;
  const time = `${hours.toString().padStart(2, '0')}:${minutes.toString().padStart(2, '0')}:${wholeSeconds.toString().padStart(2, '0')}`;
  if (precision === 0) return `${sign}${days}:${time}`;
  const fraction = (milliseconds / 1000).toFixed(precision).slice(1);
  return `${sign}${days}:${time}${fraction}`;
}

function formatAbsoluteDate(date: Date): string {
  const year = date.getFullYear().toString().padStart(4, '0');
  const month = (date.getMonth() + 1).toString().padStart(2, '0');
  const day = date.getDate().toString().padStart(2, '0');
  const hours = date.getHours().toString().padStart(2, '0');
  const minutes = date.getMinutes().toString().padStart(2, '0');
  const seconds = date.getSeconds().toString().padStart(2, '0');
  const milliseconds = date.getMilliseconds().toString().padStart(3, '0');
  return `${year}-${month}-${day} ${hours}:${minutes}:${seconds}.${milliseconds}`;
}

function formatClockTime(date: Date, precision: number): string {
  const hours = date.getHours().toString().padStart(2, '0');
  const minutes = date.getMinutes().toString().padStart(2, '0');
  const seconds = date.getSeconds().toString().padStart(2, '0');
  const fraction = precision > 0
    ? `.${date.getMilliseconds().toString().padStart(3, '0').slice(0, precision)}`
    : '';
  return `${hours}:${minutes}:${seconds}${fraction}`;
}

function formatCount(n: number): string {
  if (n >= 1_000_000) return (n / 1_000_000).toFixed(2) + 'M';
  if (n >= 1_000) return (n / 1_000).toFixed(1) + 'K';
  return n.toString();
}

const SignalChart: Component<SignalChartProps> = (props) => {
  let containerRef!: HTMLDivElement;
  let plotStageRef!: HTMLDivElement;
  let axisViewportRef!: HTMLDivElement;
  let plot: uPlot | null = null;
  let plotResizeFrame: number | undefined;
  let plotRedrawFrame: number | undefined;
  let yAxisRedrawFrame: number | undefined;
  let seriesCanvas: HTMLCanvasElement | null = null;
  let seriesCanvasContext: CanvasRenderingContext2D | null = null;
  let cursorPointCanvas: HTMLCanvasElement | null = null;
  let cursorPointContext: CanvasRenderingContext2D | null = null;
  let xAxisViewport: HTMLDivElement | null = null;
  let xAxisCanvas: HTMLCanvasElement | null = null;
  let xAxisCanvasContext: CanvasRenderingContext2D | null = null;
  let activeXAxisRange: { min: number; max: number } | null = null;
  let canvasTimeOrigin = 0;
  let canvasTimeSpan = DEFAULT_X_AXIS_WINDOW_SECONDS;
  let canvasOffset = 0;
  let canvasViewportWidth = 0;
  let renderedSeriesRange: { min: number; max: number } | null = null;
  let renderedHistoryState = new Map<string, {
    length: number;
    firstTimestamp: number | null;
    lastTimestamp: number | null;
    lastValue: number | null;
  }>();
  const lastSampleMarkerTimestamps = new Map<string, number>();
  const [plotArea, setPlotArea] = createSignal({ top: 0, height: 0 });
  const [xAxisContext, setXAxisContext] = createSignal({ text: '', left: 0, top: 0 });
  const [xAxisUnit, setXAxisUnit] = createSignal('');
  const [axisRanges, setAxisRanges] = createSignal<Record<string, { min: number; max: number }>>({});
  let xAxisIncrement = 0;
  const [plotStageHeight, setPlotStageHeight] = createSignal(0);

  const [cursorCoordinates, setCursorCoordinates] = createSignal<CursorCoordinates>({
    timestamp: null,
    value: null,
    enumDescription: null,
    sampleAgeSeconds: null,
  });
  const [xMeasurementMode, setXMeasurementMode] = createSignal<XMeasurementMode>(null);
  const [timeCursorTimestamp, setTimeCursorTimestamp] = createSignal<number | null>(null);
  const [timeDifferenceCursors, setTimeDifferenceCursors] = createSignal<{
    a: number | null;
    b: number | null;
  }>({ a: null, b: null });
  const [isHoveringMeasurementCursor, setIsHoveringMeasurementCursor] = createSignal(false);
  const [isDraggingXMeasurementCursor, setIsDraggingXMeasurementCursor] = createSignal(false);
  const [showAddDialog, setShowAddDialog] = createSignal(false);
  const [showSettings, setShowSettings] = createSignal(false);
  const [selectedKey, setSelectedKey] = createSignal<string | null>(null);
  const [sidebarWidth, setSidebarWidth] = createSignal(220);
  const [sidebarVisible, setSidebarVisible] = createSignal(true);
  const [yAxisViewportWidthOverride, setYAxisViewportWidthOverride] = createSignal<number | null>(
    loadYAxisViewportWidth(props.projectName),
  );
  const [timeFormat, setTimeFormat] = createSignal<SignalChartTimeFormat>(
    loadTimeFormat(props.projectName),
  );
  const [gridEnabled, setGridEnabled] = createSignal(loadGridEnabled(props.projectName));
  const [sampleMarkersEnabled, setSampleMarkersEnabled] = createSignal(
    loadSampleMarkersEnabled(props.projectName),
  );
  const [snapToSamples, setSnapToSamples] = createSignal(loadSnapToSamples(props.projectName));
  const [yAxisAutoFit, setYAxisAutoFit] = createSignal(loadYAxisAutoFit(props.projectName));
  const [xAxisFollowingLatest, setXAxisFollowingLatest] = createSignal(true);
  const [isPanningXAxis, setIsPanningXAxis] = createSignal(false);
  const [hasManualYOverrides, setHasManualYOverrides] = createSignal(false);
  const [pausedHistory, setPausedHistory] = createSignal<Record<string, ChartDataPoint[]> | null>(null);
  const [isTimeMenuOpen, setIsTimeMenuOpen] = createSignal(false);
  const [isViewMenuOpen, setIsViewMenuOpen] = createSignal(false);
  const [isMeasurementMenuOpen, setIsMeasurementMenuOpen] = createSignal(false);
  const [viewMode, setViewMode] = createSignal<SignalChartViewMode>(
    loadViewMode(props.projectName),
  );
  let timeMenuRef!: HTMLDivElement;
  let viewMenuRef!: HTMLDivElement;
  let measurementMenuRef!: HTMLDivElement;
  let measurementPointerId: number | null = null;
  let draggingMeasurementCursor: XMeasurementCursor | null = null;
  let measurementSnapAnchorSignalKey: string | null = null;
  let xAxisFollowSpan = DEFAULT_X_AXIS_WINDOW_SECONDS;
  const frozenYRanges = new Map<string, { min: number; max: number }>();

  const visibleSignals = createMemo(() =>
    props.signals.filter(s => s.visible)
  );
  const selectedSignal = createMemo(() =>
    props.signals.find((signal) => chartSignalKey(signal) === selectedKey()) ?? null,
  );
  const primaryAxisSignal = createMemo(() => {
    const signals = visibleSignals();
    return signals.find((signal) => chartSignalKey(signal) === selectedKey()) ?? signals[0] ?? null;
  });
  const axisSignals = createMemo(() => {
    const signals = visibleSignals();
    const primary = primaryAxisSignal();
    return primary
      ? [primary, ...signals.filter((signal) => chartSignalKey(signal) !== chartSignalKey(primary))]
      : [];
  });
  const axisDisplaySignals = createMemo(() =>
    viewMode() === 'stacked' ? visibleSignals() : axisSignals(),
  );
  const getPlotContentHeight = () => Math.max(
    plotStageHeight(),
    visibleSignals().length * MIN_STACKED_LANE_HEIGHT + STACKED_CHART_CHROME_HEIGHT,
  );
  const getSignalLaneHeight = (height = plotArea().height) =>
    visibleSignals().length > 0 ? height / visibleSignals().length : 0;
  const getSignalLaneIndex = (signal: ChartSignal) =>
    visibleSignals().findIndex((item) => chartSignalKey(item) === chartSignalKey(signal));
  const getYAxisContentWidth = () => viewMode() === 'stacked'
    ? Math.max(0, ...axisColumnWidths())
    : axisColumnWidths().reduce((total, width) => total + width, 0);
  const getDbcSignalInfo = (signal: ChartSignal) => {
    const message = props.dbcTree?.messages.find((candidate) =>
      candidate.busId === signal.busId
      && candidate.canId === signal.canId
      && candidate.isExtended === signal.isExtended,
    );
    return message?.signals.find((candidate) => candidate.name === signal.signalName);
  };
  const maxYAxisViewportWidth = () =>
    Math.max(64, Math.min(400, Math.floor((plotStageRef?.clientWidth ?? 800) / 2)));
  const clampYAxisViewportWidth = (width: number) =>
    Math.round(Math.max(64, Math.min(width, maxYAxisViewportWidth())));
  const getYAxisViewportWidth = () => {
    const defaultWidth = Math.min(Math.max(64, getYAxisContentWidth()), 200);
    const override = yAxisViewportWidthOverride();
    return override === null ? defaultWidth : clampYAxisViewportWidth(override);
  };

  const refreshYAxisLayout = (u: uPlot) => {
    const plotRect = containerRef.getBoundingClientRect();
    const overRect = u.over.getBoundingClientRect();
    const nextPlotArea = { top: overRect.top - plotRect.top, height: overRect.height };
    setPlotArea((previous) =>
      Math.abs(previous.top - nextPlotArea.top) < 0.5
        && Math.abs(previous.height - nextPlotArea.height) < 0.5
        ? previous
        : nextPlotArea,
    );

    const ranges: Record<string, { min: number; max: number }> = {};
    for (const signal of visibleSignals()) {
      const key = chartSignalKey(signal);
      const scale = u.scales[`signal:${key}`];
      if (scale.min != null && scale.max != null) {
        ranges[key] = { min: scale.min, max: scale.max };
      }
    }
    setAxisRanges((previous) => {
      const previousKeys = Object.keys(previous);
      const rangeKeys = Object.keys(ranges);
      return previousKeys.length === rangeKeys.length
        && rangeKeys.every((key) => {
          const current = ranges[key];
          const old = previous[key];
          return old
            && Math.abs(old.min - current.min) < 1e-9
            && Math.abs(old.max - current.max) < 1e-9;
        })
        ? previous
        : ranges;
    });
    refreshXAxisContext(u);
  };

  const initializeYAxisRanges = (u: uPlot, signals: ChartSignal[]) => {
    u.batch(() => {
      for (const signal of signals) {
        const key = chartSignalKey(signal);
        const scaleKey = `signal:${key}`;
        const scale = u.scales[scaleKey];
        if (
          scale?.min != null &&
          scale.max != null &&
          Number.isFinite(scale.min) &&
          Number.isFinite(scale.max) &&
          scale.min < scale.max
        ) {
          continue;
        }

        const [min, max] = getAutoYAxisRange(Number.NaN, Number.NaN, signal.min, signal.max);
        u.setScale(scaleKey, { min, max });
      }
    });
    refreshYAxisLayout(u);
  };

  const schedulePlotResize = () => {
    if (plotResizeFrame !== undefined) return;
    plotResizeFrame = requestAnimationFrame(() => {
      plotResizeFrame = undefined;
      const stageHeight = plotStageRef?.clientHeight ?? 0;
      if (stageHeight > 0) setPlotStageHeight(stageHeight);
      const activePlot = plot;
      if (!activePlot || !containerRef) return;
      const width = containerRef.clientWidth;
      const height = containerRef.clientHeight;
      if (width <= 0 || height <= 0) return;

      const currentRange = activeXAxisRange ?? {
        min: activePlot.scales.x.min ?? 0,
        max: activePlot.scales.x.max ?? DEFAULT_X_AXIS_WINDOW_SECONDS,
      };
      const range = xAxisFollowingLatest()
        ? getFollowRange(historyForView(), xAxisFollowSpan) ?? currentRange
        : currentRange;

      // uPlot 的 setSize/setScale 只把更新排进微任务；batch 会同步提交，
      // 否则下面的 drawSeriesWindow 量到的 u.over 仍是旧尺寸。
      activePlot.batch(() => {
        activePlot.setSize({ width, height });
        if (range.max > range.min) activePlot.setScale('x', range);
      });

      if (range.max > range.min) {
        const canvasState = ensureSeriesCanvas(activePlot);
        canvasViewportWidth = canvasState.width;
        canvasTimeOrigin = range.min;
        canvasTimeSpan = range.max - range.min;
        canvasOffset = 0;
        activeXAxisRange = range;
        xAxisIncrement = getXAxisStep(canvasTimeSpan, canvasViewportWidth);
        setXAxisUnit(formatXAxisUnit(xAxisIncrement));
        setCanvasOffset(0);
        const ticks = drawXAxisBufferSegment(activePlot, 0, canvasViewportWidth * 2);
        drawVerticalGridSegment(activePlot, ticks, 0, canvasViewportWidth * 2);
        refreshXAxisContext(activePlot, range);

        if (plotRedrawFrame !== undefined) cancelAnimationFrame(plotRedrawFrame);
        plotRedrawFrame = requestAnimationFrame(() => {
          plotRedrawFrame = undefined;
          if (plot !== activePlot) return;
          drawSeriesWindow(activePlot, historyForView(), visibleSignals(), range);
        });
      }
      refreshYAxisLayout(activePlot);
    });
  };

  createEffect(() => {
    const width = props.panelWidth;
    const height = props.panelHeight;
    if (width > 0 && height > 0) schedulePlotResize();
  });

  const axisTicks = (signal: ChartSignal) => {
    const key = chartSignalKey(signal);
    const range = axisRanges()[key];
    if (!range || !Number.isFinite(range.min) || !Number.isFinite(range.max)) return [];

    const span = range.max - range.min;
    if (!Number.isFinite(span) || span <= 0) return [];

    const laneHeight = getSignalLaneHeight();
    const tickAreaHeight = viewMode() === 'stacked' ? laneHeight : plotArea().height;
    const intervalCount = Math.max(1, Math.floor(tickAreaHeight / 44));
    const step = Math.min(getNiceYAxisStep(span / intervalCount), span);
    const firstIndex = Math.ceil(range.min / step - 1e-10);
    const lastIndex = Math.floor(range.max / step + 1e-10);
    const tickCount = Math.min(128, lastIndex - firstIndex + 1);
    if (tickCount <= 0) return [];

    const scale = `signal:${key}`;
    const precision = Math.max(0, Math.min(12, Math.ceil(-Math.log10(step))));
    const dbcSignal = getDbcSignalInfo(signal);
    return Array.from({ length: tickCount }, (_, index) => {
      const value = Number(((firstIndex + index) * step).toFixed(precision));
      const position = viewMode() === 'stacked'
        ? (range.max - value) / span * laneHeight
        : plot?.valToPos(value, scale) ?? 0;
      const label = getEnumDescription(dbcSignal, value);
      return {
        value: label ?? value.toString(),
        title: label ? `${value} = ${label}` : undefined,
        position,
      };
    });
  };

  const measureYAxisText = (text: string, fontSize: string, fontFamily: string) => {
    if (!plot) return text.length * 9;
    plot.ctx.save();
    plot.ctx.font = `${fontSize} ${fontFamily}`;
    const width = plot.ctx.measureText(text).width;
    plot.ctx.restore();
    return width;
  };

  const axisColumnWidths = createMemo<number[]>((previous = []) => {
    const tickElement = axisViewportRef?.querySelector<HTMLElement>('.signal-chart__y-axis-tick');
    const tickStyle = tickElement ? getComputedStyle(tickElement) : null;
    const fontSize = tickStyle?.fontSize ?? '9px';
    const fontFamily = tickStyle?.fontFamily ?? 'monospace';
    const horizontalPadding = tickStyle
      ? Number.parseFloat(tickStyle.paddingLeft) + Number.parseFloat(tickStyle.paddingRight)
      : 17;
    const widths = axisDisplaySignals().map((signal) => {
      const labelWidth = axisTicks(signal).reduce(
        (widest, tick) => Math.max(
          widest,
          measureYAxisText(tick.value, fontSize, fontFamily),
        ),
        0,
      );
      return Math.max(64, Math.ceil(labelWidth + horizontalPadding + 2));
    });
    return widths.length === previous.length
      && widths.every((width, index) => width === previous[index])
      ? previous
      : widths;
  }, []);

  createEffect(() => {
    getYAxisViewportWidth();
    schedulePlotResize();
  });

  const absoluteTimeMillisecondsAt = (timestamp: number): number | null => {
    const enabledFiles = (props.playbackFiles ?? [])
      .filter((file) => file.enabled)
      .slice()
      .sort((a, b) => a.startOffset - b.startOffset);
    if (enabledFiles.length === 0) return null;

    let fileIndex = enabledFiles.findIndex((file, index) => {
      const nextFileStart = enabledFiles[index + 1]?.startOffset;
      const endOffset = file.endOffset ?? nextFileStart;
      return timestamp >= file.startOffset && (endOffset === undefined || timestamp < endOffset);
    });
    if (fileIndex < 0) {
      fileIndex = timestamp < enabledFiles[0].startOffset ? 0 : enabledFiles.length - 1;
    }

    const file = enabledFiles[fileIndex];
    if (!file.startTime) return null;
    const startTime = new Date(file.startTime);
    if (Number.isNaN(startTime.getTime())) return null;

    const fileOffset = file.timestampOrigin + file.playStartOffset + timestamp - file.startOffset;
    return startTime.getTime() + fileOffset * 1000;
  };

  const absoluteTimeAt = (timestamp: number): Date | null => {
    const absoluteMilliseconds = absoluteTimeMillisecondsAt(timestamp);
    return absoluteMilliseconds === null ? null : new Date(Math.round(absoluteMilliseconds));
  };

  const formatRelativeContext = (
    timestamp: number,
    step: number,
    format: SignalChartTimeFormat = timeFormat(),
  ): string => {
    const sign = timestamp < 0 ? '-' : '';
    const absolute = Math.abs(timestamp);
    const days = Math.floor(absolute / 86_400);
    const hours = Math.floor((absolute % 86_400) / 3_600);
    const minutes = Math.floor((absolute % 3_600) / 60);

    switch (format) {
      case 'relative-days':
        if (step >= 86_400) return '';
        if (step >= 3_600) return `${sign}${days}:`;
        if (step >= 60) return `${sign}${days}:${hours.toString().padStart(2, '0')}:`;
        if (step >= 1) {
          return `${sign}${days}:${hours.toString().padStart(2, '0')}:${minutes.toString().padStart(2, '0')}:`;
        }
        const wholeSeconds = Math.floor(absolute);
        const wholeDays = Math.floor(wholeSeconds / 86_400);
        const wholeHours = Math.floor((wholeSeconds % 86_400) / 3_600);
        const wholeMinutes = Math.floor((wholeSeconds % 3_600) / 60);
        const wholeSecondPart = (wholeSeconds % 60).toString().padStart(2, '0');
        return `${sign}${wholeDays}:${wholeHours.toString().padStart(2, '0')}:${wholeMinutes.toString().padStart(2, '0')}:${wholeSecondPart}.`;
      case 'absolute': {
        const date = absoluteTimeAt(timestamp);
        if (!date) {
          return step >= 86_400 ? '' : `相对 ${formatRelativeContext(timestamp, step, 'relative-days')}`;
        }
        if (step >= 86_400) return '';
        const dateLabel = `${date.getFullYear().toString().padStart(4, '0')}-${(date.getMonth() + 1).toString().padStart(2, '0')}-${date.getDate().toString().padStart(2, '0')}`;
        if (step >= 3_600) return `${dateLabel} `;
        if (step >= 60) return `${dateLabel} ${date.getHours().toString().padStart(2, '0')}:`;
        if (step >= 1) {
          return `${dateLabel} ${date.getHours().toString().padStart(2, '0')}:${date.getMinutes().toString().padStart(2, '0')}:`;
        }
        return `${dateLabel} ${formatClockTime(date, 0)}.`;
      }
      case 'relative-seconds':
      default:
        if (step >= 86_400) return '';
        if (step >= 3_600) return `${sign}${days}d:`;
        if (step >= 60) return `${sign}${Math.floor(absolute / 3_600)}h:`;
        if (step >= 1) return `${sign}${Math.floor(absolute / 60)}m:`;
        return `${sign}${Math.floor(absolute)}.`;
    }
  };

  const formatRelativeTickPart = (timestamp: number, step: number): string => {
    const absolute = Math.abs(timestamp);
    const sign = timestamp < 0 ? '-' : '';
    if (step >= 86_400) return `${sign}${Math.floor(absolute / 86_400)}`;
    if (step >= 3_600) {
      const hours = (Math.floor(absolute / 3_600) % 24).toString().padStart(2, '0');
      const minutes = (Math.floor(absolute / 60) % 60).toString().padStart(2, '0');
      return `${hours}:${minutes}`;
    }
    if (step >= 60) {
      const minutes = (Math.floor(absolute / 60) % 60).toString().padStart(2, '0');
      const seconds = (Math.floor(absolute) % 60).toString().padStart(2, '0');
      return `${minutes}:${seconds}`;
    }
    if (step >= 1) {
      return (absolute % 60).toFixed(3).padStart(6, '0');
    }
    const milliseconds = (absolute - Math.floor(absolute)) * 1000;
    return milliseconds.toFixed(3).padStart(7, '0');
  };

  const formatXAxisUnit = (step: number): string => {
    if (step < 1) return '[ms]';
    if (step < 60) return '[s]';
    if (step < 3_600) return '[min:s]';
    if (step < 86_400) return '[h:min]';
    return '[d]';
  };

  const formatXAxisBoundaryLabel = (
    timestamp: number,
    previousTimestamp: number,
    step: number,
  ): string => {
    if (timeFormat() === 'absolute') {
      const date = absoluteTimeAt(timestamp);
      const previousDate = absoluteTimeAt(previousTimestamp);
      if (date) {
        const year = date.getFullYear().toString().padStart(4, '0');
        const month = (date.getMonth() + 1).toString().padStart(2, '0');
        const day = date.getDate().toString().padStart(2, '0');
        const dateChanged = previousDate?.toDateString() !== date.toDateString();
        const yearChanged = previousDate?.getFullYear() !== date.getFullYear();
        const datePrefix = yearChanged ? `${year}-${month}-${day}` : `${month}/${day}`;
        const hours = date.getHours().toString().padStart(2, '0');
        const minutes = date.getMinutes().toString().padStart(2, '0');
        const seconds = date.getSeconds().toString().padStart(2, '0');
        const milliseconds = date.getMilliseconds().toString().padStart(3, '0');

        if (step < 60) {
          const time = `${hours}:${minutes}:${seconds}.${milliseconds}`;
          return `${dateChanged ? `${datePrefix} ` : ''}${time}`;
        }
        if (step < 3_600) {
          const time = `${hours}:${minutes}:${seconds}`;
          return `${dateChanged ? `${datePrefix} ` : ''}${time}`;
        }
        if (step < 86_400) {
          const time = `${hours}:${minutes}`;
          return `${dateChanged ? `${datePrefix} ` : ''}${time}`;
        }
        return `${year}-${month}-${day} ${hours}:${minutes}`;
      }
    }

    if (timeFormat() === 'relative-days') return formatRelativeDays(timestamp, 3);
    if (step < 1) return timestamp.toFixed(3);

    return `${formatRelativeContext(timestamp, step, 'relative-seconds')}${formatRelativeTickPart(timestamp, step)}`;
  };

  const formatXAxisTicks = (values: (number | null)[], step: number): (string | null)[] => {
    return values.map((timestamp) => {
      if (timestamp === null) return null;
      if (timeFormat() !== 'absolute') return formatRelativeTickPart(timestamp, step);

      const absoluteMilliseconds = absoluteTimeMillisecondsAt(timestamp);
      if (absoluteMilliseconds === null) return formatRelativeTickPart(timestamp, step);
      const preciseAbsoluteMilliseconds = Math.round(absoluteMilliseconds * 1000) / 1000;
      const date = new Date(Math.floor(preciseAbsoluteMilliseconds));
      const milliseconds = ((preciseAbsoluteMilliseconds % 1000) + 1000) % 1000;
      if (step >= 86_400) {
        return `${date.getFullYear().toString().padStart(4, '0')}-${(date.getMonth() + 1).toString().padStart(2, '0')}-${date.getDate().toString().padStart(2, '0')}`;
      }
      if (step >= 3_600) {
        return `${date.getHours().toString().padStart(2, '0')}:${date.getMinutes().toString().padStart(2, '0')}`;
      }
      if (step >= 60) {
        return `${date.getMinutes().toString().padStart(2, '0')}:${date.getSeconds().toString().padStart(2, '0')}`;
      }
      if (step >= 1) {
        const seconds = date.getSeconds() + milliseconds / 1000;
        const [whole, fraction] = seconds.toFixed(3).split('.');
        return `${whole.padStart(2, '0')}.${fraction}`;
      }
      return milliseconds.toFixed(3).padStart(7, '0');
    });
  };

  const measureXAxisText = (u: uPlot, text: string): number => {
    u.ctx.save();
    u.ctx.font = '10px "JetBrains Mono", monospace';
    const width = u.ctx.measureText(text).width;
    u.ctx.restore();
    return width;
  };

  const refreshXAxisContext = (
    u: uPlot,
    range: { min: number; max: number } | null = null,
  ) => {
    const containerRect = containerRef.getBoundingClientRect();
    const overRect = u.over.getBoundingClientRect();
    const legendRect = u.root.querySelector('.u-legend')?.getBoundingClientRect();
    const axisBottom = legendRect?.top ?? u.root.getBoundingClientRect().bottom;
    const left = overRect.left - containerRect.left;
    const top = (overRect.bottom + axisBottom) / 2 - containerRect.top - 6;
    const min = range?.min ?? activeXAxisRange?.min ?? u.scales.x.min;
    const text = min != null && xAxisIncrement > 0
      ? formatRelativeContext(min, xAxisIncrement)
      : '';

    setXAxisContext((previous) =>
      previous.text === text && Math.abs(previous.left - left) < 0.5 && Math.abs(previous.top - top) < 0.5
        ? previous
        : { text, left, top },
    );
  };

  const formatXAxisValue = (timestamp: number, precision = 3): string => {
    switch (timeFormat()) {
      case 'relative-days':
        return formatRelativeDays(timestamp, precision);
      case 'absolute': {
        const absoluteTime = absoluteTimeAt(timestamp);
        return absoluteTime
          ? formatAbsoluteDate(absoluteTime)
          : `相对 ${formatRelativeDays(timestamp, precision)}`;
      }
      case 'relative-seconds':
      default:
        return formatRelativeSeconds(timestamp, precision);
    }
  };

  const handleTimeFormatSelect = (format: SignalChartTimeFormat) => {
    setTimeFormat(format);
    saveTimeFormat(props.projectName, format);
    setIsTimeMenuOpen(false);
    if (plot) redrawChartWindow(plot);
  };

  const toggleGrid = () => {
    const enabled = !gridEnabled();
    setGridEnabled(enabled);
    saveGridEnabled(props.projectName, enabled);
  };

  const toggleSampleMarkers = () => {
    const enabled = !sampleMarkersEnabled();
    setSampleMarkersEnabled(enabled);
    saveSampleMarkersEnabled(props.projectName, enabled);
    if (plot) redrawChartWindow(plot);
  };

  const viewPaused = () => pausedHistory() !== null;
  const historyForView = () => pausedHistory() ?? props.history;
  const captureChartHistorySnapshot = (history: Record<string, ChartDataPoint[]>) =>
    Object.fromEntries(
      Object.entries(history).map(([key, points]) => [key, points.slice()]),
    );
  const resumeViewAtLatest = () => {
    const currentMin = activeXAxisRange?.min ?? plot?.scales.x.min;
    const currentMax = activeXAxisRange?.max ?? plot?.scales.x.max;
    if (currentMin != null && currentMax != null && currentMax > currentMin) {
      xAxisFollowSpan = currentMax - currentMin;
    }

    setPausedHistory(null);
    setXAxisFollowingLatest(true);
    if (!plot) {
      if (yAxisAutoFit()) {
        frozenYRanges.clear();
        setHasManualYOverrides(false);
      }
      return;
    }

    const activePlot = plot;
    const history = props.history;
    const signals = visibleSignals();
    const bounds = getChartDataBounds(history, signals);
    if (bounds) {
      const range = getFollowRangeFromBounds(bounds, xAxisFollowSpan);
      setPlotWindow(range, history, signals);
    } else if (yAxisAutoFit()) {
      autoFitYRanges(activePlot, signals);
    }
  };
  const toggleViewPaused = () => {
    if (pausedHistory() !== null) {
      resumeViewAtLatest();
      return;
    }

    setPausedHistory(captureChartHistorySnapshot(props.history));
  };

  const captureYRanges = (u: uPlot, signals: ChartSignal[]) => {
    for (const signal of signals) {
      const scale = u.scales[`signal:${chartSignalKey(signal)}`];
      if (scale.min != null && scale.max != null) {
        frozenYRanges.set(chartSignalKey(signal), { min: scale.min, max: scale.max });
      }
    }
    setHasManualYOverrides(frozenYRanges.size > 0);
  };

  const freezeYRanges = (u: uPlot, signals: ChartSignal[]) => {
    captureYRanges(u, signals);
    for (const signal of signals) {
      const key = chartSignalKey(signal);
      const scaleKey = `signal:${key}`;
      const frozenRange = frozenYRanges.get(key);
      if (u.scales[scaleKey]) u.scales[scaleKey].auto = () => false;
      if (frozenRange) u.setScale(scaleKey, frozenRange);
    }
  };

  const autoFitYRanges = (
    u: uPlot,
    signals: ChartSignal[],
    range?: { min: number; max: number },
  ) => {
    const xMin = range?.min ?? activeXAxisRange?.min ?? u.scales.x.min;
    const xMax = range?.max ?? activeXAxisRange?.max ?? u.scales.x.max;
    const history = historyForView();
    frozenYRanges.clear();
    u.batch(() => {
      for (const signal of signals) {
        const key = chartSignalKey(signal);
        const points = history[key] ?? [];
        let dataMin = Number.POSITIVE_INFINITY;
        let dataMax = Number.NEGATIVE_INFINITY;
        if (xMin != null && xMax != null) {
          for (let index = lowerBoundChartPoint(points, xMin); index < points.length; index++) {
            const point = points[index];
            if (point.timestamp > xMax) break;
            dataMin = Math.min(dataMin, point.value);
            dataMax = Math.max(dataMax, point.value);
          }
        }

        const [min, max] = getAutoYAxisRange(dataMin, dataMax, signal.min, signal.max);
        const scaleKey = `signal:${key}`;
        if (u.scales[scaleKey]) u.scales[scaleKey].auto = () => false;
        frozenYRanges.set(key, { min, max });
        u.setScale(scaleKey, { min, max });
      }
    });
    setHasManualYOverrides(false);
    if (xMin != null && xMax != null) {
      drawSeriesWindow(u, history, signals, { min: xMin, max: xMax });
    }
  };

  const toggleYAxisAutoFit = () => {
    const enabled = !yAxisAutoFit();
    if (!enabled && plot) captureYRanges(plot, visibleSignals());
    if (enabled) {
      frozenYRanges.clear();
      setHasManualYOverrides(false);
      if (plot) autoFitYRanges(plot, visibleSignals());
    }
    setYAxisAutoFit(enabled);
    saveYAxisAutoFit(props.projectName, enabled);
  };

  const updateCursorCoordinates = (u: uPlot) => {
    const { left, top } = u.cursor;
    if (left == null || top == null) {
      setCursorCoordinates({
        timestamp: null,
        value: null,
        enumDescription: null,
        sampleAgeSeconds: null,
      });
      drawCursorPoints(u);
      return;
    }

    const timestamp = timestampAtPlotX(u, left);
    const signal = selectedSignal();
    const points = signal?.visible
      ? historyForView()[chartSignalKey(signal)] ?? []
      : [];
    const point = signal?.visible && visibleSignals().some(
      (item) => chartSignalKey(item) === chartSignalKey(signal),
    ) ? previousChartPoint(points, timestamp) : undefined;
    const enumDescription = signal && point
      ? getEnumDescription(getDbcSignalInfo(signal), point.value) ?? null
      : null;
    setCursorCoordinates({
      timestamp,
      value: point?.value ?? null,
      enumDescription,
      sampleAgeSeconds: enumDescription && point ? timestamp - point.timestamp : null,
    });
    drawCursorPoints(u);
  };

  const signalColorMap = createMemo(() => {
    const hues = deconflictHues(props.signals);
    const map = new Map<string, string>();
    for (let i = 0; i < props.signals.length; i++) {
      map.set(chartSignalKey(props.signals[i]), hslToHex(hues[i], 0.72, 0.58));
    }
    return map;
  });

  const getChartDataBounds = (
    history: Record<string, ChartDataPoint[]>,
    signals = visibleSignals(),
  ): { min: number; max: number } | null => {
    let min = Infinity;
    let max = -Infinity;
    for (const signal of signals) {
      const points = history[chartSignalKey(signal)];
      if (!points?.length) continue;
      min = Math.min(min, points[0].timestamp);
      max = Math.max(max, points[points.length - 1].timestamp);
    }
    return Number.isFinite(min) && Number.isFinite(max) ? { min, max } : null;
  };

  const getFollowRange = (
    history: Record<string, ChartDataPoint[]>,
    span: number,
    signals = visibleSignals(),
  ): { min: number; max: number } | null => {
    const bounds = getChartDataBounds(history, signals);
    if (!bounds) return null;
    const min = Math.max(bounds.min, bounds.max - span);
    return { min, max: min + span };
  };

  const getFollowRangeFromBounds = (
    bounds: { min: number; max: number },
    span: number,
  ): { min: number; max: number } => {
    const min = Math.max(bounds.min, bounds.max - span);
    return { min, max: min + span };
  };

  const buildChartSeriesPoints = (
    history: Record<string, ChartDataPoint[]>,
    signals: ChartSignal[],
    range: { min: number; max: number },
    width: number,
  ): Map<string, ChartDataPoint[]> => {
    const streams = signals.map((signal) => {
      const points = history[chartSignalKey(signal)] ?? [];
      const firstVisible = lowerBoundChartPoint(points, range.min);
      const afterVisible = lowerBoundChartPoint(points, range.max);
      const start = Math.max(0, firstVisible - 1);
      const end = Math.min(points.length, afterVisible + 1);
      return { key: chartSignalKey(signal), points: points.slice(start, end) };
    });
    const pixelWidth = Math.max(1, Math.floor(width));
    const seriesPoints = new Map<string, ChartDataPoint[]>();

    for (const stream of streams) {
      const pointsByTime = new Map<number, ChartDataPoint>();
      const addPoint = (point: ChartDataPoint) => pointsByTime.set(point.timestamp, point);
      if (stream.points.length <= pixelWidth * MAX_CHART_POINTS_PER_PIXEL) {
        for (const point of stream.points) addPoint(point);
      } else {
        const buckets = new Map<number, {
          first: ChartDataPoint;
          last: ChartDataPoint;
          min: ChartDataPoint;
          max: ChartDataPoint;
        }>();
        for (const point of stream.points) {
          if (point.timestamp < range.min || point.timestamp > range.max) {
            addPoint(point);
            continue;
          }

          const bucketIndex = Math.max(
            0,
            Math.min(
              pixelWidth - 1,
              Math.floor((point.timestamp - range.min) / (range.max - range.min) * pixelWidth),
            ),
          );
          const bucket = buckets.get(bucketIndex);
          if (!bucket) {
            buckets.set(bucketIndex, { first: point, last: point, min: point, max: point });
            continue;
          }
          bucket.last = point;
          if (point.value < bucket.min.value) bucket.min = point;
          if (point.value > bucket.max.value) bucket.max = point;
        }

        for (const bucket of buckets.values()) {
          const selected = [bucket.first, bucket.min, bucket.max, bucket.last]
            .sort((a, b) => a.timestamp - b.timestamp);
          for (const point of selected) addPoint(point);
        }
      }

      seriesPoints.set(
        stream.key,
        [...pointsByTime.values()].sort((a, b) => a.timestamp - b.timestamp),
      );
    }

    return seriesPoints;
  };

  const buildChartData = (
    history: Record<string, ChartDataPoint[]>,
    signals: ChartSignal[],
    range: { min: number; max: number },
    width: number,
  ): uPlot.AlignedData => {
    const seriesPoints = buildChartSeriesPoints(history, signals, range, width);
    const pointsByTime = new Map<number, Map<string, number>>();
    const addPoint = (key: string, point: ChartDataPoint) => {
      const values = pointsByTime.get(point.timestamp) ?? new Map<string, number>();
      values.set(key, point.value);
      pointsByTime.set(point.timestamp, values);
    };
    for (const signal of signals) {
      const key = chartSignalKey(signal);
      for (const point of seriesPoints.get(key) ?? []) addPoint(key, point);
    }

    const timestamps = [...pointsByTime.keys()].sort((a, b) => a - b);
    const series = signals.map((signal) => {
      const key = chartSignalKey(signal);
      return timestamps.map((timestamp) => pointsByTime.get(timestamp)?.get(key) ?? null);
    });
    return [timestamps, ...series];
  };

  const ensureSeriesCanvas = (u: uPlot) => {
    if (!seriesCanvas) {
      seriesCanvas = document.createElement('canvas');
      seriesCanvas.style.position = 'absolute';
      seriesCanvas.style.left = '0';
      seriesCanvas.style.top = '0';
      seriesCanvas.style.height = '100%';
      seriesCanvas.style.pointerEvents = 'none';
      seriesCanvas.style.zIndex = '1';
      seriesCanvasContext = seriesCanvas.getContext('2d');
    }
    if (!cursorPointCanvas) {
      cursorPointCanvas = document.createElement('canvas');
      cursorPointCanvas.style.position = 'absolute';
      cursorPointCanvas.style.inset = '0';
      cursorPointCanvas.style.width = '100%';
      cursorPointCanvas.style.height = '100%';
      cursorPointCanvas.style.pointerEvents = 'none';
      cursorPointCanvas.style.zIndex = '4';
      cursorPointContext = cursorPointCanvas.getContext('2d');
    }
    if (!xAxisViewport) {
      xAxisViewport = document.createElement('div');
      xAxisViewport.style.position = 'absolute';
      xAxisViewport.style.overflow = 'hidden';
      xAxisViewport.style.pointerEvents = 'none';
      xAxisViewport.style.zIndex = '2';
      xAxisViewport.style.background = 'var(--bg-primary)';
      xAxisCanvas = document.createElement('canvas');
      xAxisCanvas.style.position = 'absolute';
      xAxisCanvas.style.left = '0';
      xAxisCanvas.style.top = '0';
      xAxisCanvas.style.pointerEvents = 'none';
      xAxisCanvasContext = xAxisCanvas.getContext('2d');
      xAxisViewport.appendChild(xAxisCanvas);
      containerRef.appendChild(xAxisViewport);
    }

    const shouldAttachCanvas = seriesCanvas.parentElement !== u.over;
    if (shouldAttachCanvas) {
      u.over.appendChild(seriesCanvas);
      u.over.appendChild(cursorPointCanvas);
    }

    const pixelRatio = window.devicePixelRatio || 1;
    const width = Math.max(1, u.over.clientWidth);
    const height = Math.max(1, u.over.clientHeight);
    const backingWidth = Math.max(1, Math.round(width * 2 * pixelRatio));
    const backingHeight = Math.max(1, Math.round(height * pixelRatio));
    const overRect = u.over.getBoundingClientRect();
    const containerRect = containerRef.getBoundingClientRect();
    const legendRect = u.root.querySelector('.u-legend')?.getBoundingClientRect();
    const axisBottom = legendRect?.top ?? u.root.getBoundingClientRect().bottom;
    const axisHeight = Math.max(1, axisBottom - overRect.bottom);
    const axisBackingHeight = Math.max(1, Math.round(axisHeight * pixelRatio));
    const resized = seriesCanvas.width !== backingWidth
      || seriesCanvas.height !== backingHeight
      || xAxisCanvas!.width !== backingWidth
      || xAxisCanvas!.height !== axisBackingHeight
      || cursorPointCanvas.width !== Math.round(width * pixelRatio)
      || cursorPointCanvas.height !== backingHeight;
    if (resized) {
      seriesCanvas.width = backingWidth;
      seriesCanvas.height = backingHeight;
      xAxisCanvas!.width = backingWidth;
      xAxisCanvas!.height = axisBackingHeight;
      cursorPointCanvas.width = Math.round(width * pixelRatio);
      cursorPointCanvas.height = backingHeight;
    }
    seriesCanvas.style.width = `${width * 2}px`;
    seriesCanvas.style.transform = `translate3d(${-canvasOffset}px, 0, 0)`;
    xAxisCanvas!.style.width = `${width * 2}px`;
    xAxisCanvas!.style.height = `${axisHeight}px`;
    xAxisCanvas!.style.transform = `translate3d(${-canvasOffset}px, 0, 0)`;
    xAxisViewport!.style.left = `${overRect.left - containerRect.left}px`;
    xAxisViewport!.style.top = `${overRect.bottom - containerRect.top}px`;
    xAxisViewport!.style.width = `${width}px`;
    xAxisViewport!.style.height = `${axisHeight}px`;

    if (shouldAttachCanvas) {
      for (const cursor of u.over.querySelectorAll<HTMLElement>(
        '.u-cursor-x, .u-cursor-y, .u-cursor-pt',
      )) {
        cursor.style.zIndex = '3';
      }
    }
    xAxisViewport!.style.display = '';

    seriesCanvasContext?.setTransform(pixelRatio, 0, 0, pixelRatio, 0, 0);
    cursorPointContext?.setTransform(pixelRatio, 0, 0, pixelRatio, 0, 0);
    xAxisCanvasContext?.setTransform(pixelRatio, 0, 0, pixelRatio, 0, 0);
    return {
      context: seriesCanvasContext,
      width,
      height,
      axisHeight,
      pixelRatio,
      resized,
    };
  };

  const drawCursorPoints = (u: uPlot) => {
    const canvasState = ensureSeriesCanvas(u);
    const ctx = cursorPointContext;
    if (!ctx) return;

    // ensureSeriesCanvas 调整 backing 尺寸时会清空曲线画布，而这条路径只画游标点；
    // 尺寸刚变化时补一次全量重绘，避免曲线被清空后消失。
    if (canvasState.resized) {
      const range = activeXAxisRange;
      if (range && range.max > range.min) {
        // drawSeriesWindow 末尾会再调用 drawCursorPoints，此时 resized 已为 false。
        drawSeriesWindow(u, historyForView(), visibleSignals(), range);
        return;
      }
    }

    ctx.clearRect(0, 0, canvasState.width, canvasState.height);

    const range = activeXAxisRange;
    if (range && range.max > range.min) {
      const labelPlacements: Array<{
        left: number;
        right: number;
        top: number;
        bottom: number;
      }> = [];
      const drawMeasurementLine = (
        timestamp: number | null,
        label: string,
        color: string,
      ) => {
        if (timestamp == null || timestamp < range.min || timestamp > range.max) return;
        const x = (timestamp - range.min) / (range.max - range.min) * canvasState.width;
        const text = `${label}  ${formatXAxisValue(timestamp)}`;
        ctx.font = '10px "JetBrains Mono", monospace';
        const labelWidth = Math.min(
          ctx.measureText(text).width + 14,
          Math.max(1, canvasState.width - 8),
        );
        const labelLeft = Math.max(
          4,
          Math.min(x + 6, canvasState.width - labelWidth - 4),
        );
        let labelTop = Math.max(2, canvasState.height - 20);
        while (
          labelTop > 2 &&
          labelPlacements.some((placement) =>
            labelLeft < placement.right &&
            labelLeft + labelWidth > placement.left &&
            labelTop < placement.bottom &&
            labelTop + 16 > placement.top
          )
        ) {
          labelTop = Math.max(2, labelTop - 18);
        }
        labelPlacements.push({
          left: labelLeft,
          right: labelLeft + labelWidth,
          top: labelTop,
          bottom: labelTop + 16,
        });

        ctx.save();
        ctx.strokeStyle = color;
        ctx.lineWidth = 1.5;
        ctx.setLineDash([5, 4]);
        ctx.beginPath();
        ctx.moveTo(x, 0);
        ctx.lineTo(x, canvasState.height);
        ctx.stroke();
        ctx.setLineDash([]);
        ctx.beginPath();
        ctx.roundRect(labelLeft, labelTop, labelWidth, 16, 3);
        ctx.fillStyle = 'rgba(25, 30, 34, 0.94)';
        ctx.fill();
        ctx.strokeStyle = color;
        ctx.lineWidth = 1;
        ctx.stroke();
        ctx.fillStyle = color;
        ctx.fillText(text, labelLeft + 7, labelTop + 11, Math.max(1, labelWidth - 14));
        ctx.restore();
      };

      const drawTimeDifference = (a: number | null, b: number | null) => {
        if (a == null || b == null) return;
        const xA = (a - range.min) / (range.max - range.min) * canvasState.width;
        const xB = (b - range.min) / (range.max - range.min) * canvasState.width;
        const text = `Δt  ${Number((b - a).toFixed(6))} s`;
        ctx.font = '10px "JetBrains Mono", monospace';
        const labelWidth = Math.min(
          ctx.measureText(text).width + 14,
          Math.max(1, canvasState.width - 8),
        );
        const midpoint = Math.max(0, Math.min(canvasState.width, (xA + xB) / 2));
        const labelLeft = Math.max(
          4,
          Math.min(midpoint - labelWidth / 2, canvasState.width - labelWidth - 4),
        );
        let labelTop = Math.max(2, canvasState.height - 20);
        while (
          labelTop > 2 &&
          labelPlacements.some((placement) =>
            labelLeft < placement.right &&
            labelLeft + labelWidth > placement.left &&
            labelTop < placement.bottom &&
            labelTop + 16 > placement.top
          )
        ) {
          labelTop = Math.max(2, labelTop - 18);
        }
        labelPlacements.push({
          left: labelLeft,
          right: labelLeft + labelWidth,
          top: labelTop,
          bottom: labelTop + 16,
        });

        ctx.save();
        ctx.beginPath();
        ctx.roundRect(labelLeft, labelTop, labelWidth, 16, 3);
        ctx.fillStyle = 'rgba(25, 30, 34, 0.94)';
        ctx.fill();
        ctx.strokeStyle = '#9ca8b3';
        ctx.lineWidth = 1;
        ctx.stroke();
        ctx.fillStyle = '#e2e8ec';
        ctx.fillText(text, labelLeft + 7, labelTop + 11, Math.max(1, labelWidth - 14));
        ctx.restore();
      };

      if (xMeasurementMode() === 'time') {
        drawMeasurementLine(timeCursorTimestamp(), 'T', '#f4c95d');
      } else if (xMeasurementMode() === 'delta-time') {
        const cursors = timeDifferenceCursors();
        drawMeasurementLine(cursors.a, 'A', '#f4c95d');
        drawMeasurementLine(cursors.b, 'B', '#67c7eb');
        drawTimeDifference(cursors.a, cursors.b);
      }
    }

    const cursorLeft = u.cursor.left;
    if (cursorLeft == null || !range || range.max <= range.min) return;
    const timestamp = timestampAtPlotX(u, cursorLeft);
    const history = historyForView();

    visibleSignals().forEach((signal, signalIndex) => {
      if (u.series[signalIndex + 1]?.show === false) return;
      const points = history[chartSignalKey(signal)] ?? [];
      if (points.length === 0) return;

      const point = nearestChartPoint(points, timestamp);
      if (!point || point.timestamp < range.min || point.timestamp > range.max) return;

      const x = (point.timestamp - range.min) / (range.max - range.min) * canvasState.width;
      const y = signalValueToCanvasY(u, signal, point.value, canvasState.height);
      if (!Number.isFinite(x) || !Number.isFinite(y)) return;
      const color = signalColorMap().get(chartSignalKey(signal)) ?? '#888';
      ctx.beginPath();
      ctx.arc(x, y, 2.25, 0, Math.PI * 2);
      ctx.fillStyle = `${color}33`;
      ctx.fill();
      ctx.strokeStyle = `${color}CC`;
      ctx.lineWidth = 1.2;
      ctx.stroke();
    });
  };

  const timestampToCanvasX = (timestamp: number) =>
    ((timestamp - canvasTimeOrigin) / canvasTimeSpan) * canvasViewportWidth;

  const signalValueToCanvasY = (
    u: uPlot,
    signal: ChartSignal,
    value: number,
    height: number,
  ) => {
    if (viewMode() !== 'stacked') {
      return u.valToPos(value, `signal:${chartSignalKey(signal)}`);
    }

    const scale = u.scales[`signal:${chartSignalKey(signal)}`];
    const laneIndex = getSignalLaneIndex(signal);
    const laneHeight = height / visibleSignals().length;
    if (
      laneIndex < 0 ||
      !scale ||
      scale.min == null ||
      scale.max == null ||
      scale.max <= scale.min
    ) return Number.NaN;

    return laneIndex * laneHeight
      + (scale.max - value) / (scale.max - scale.min) * laneHeight;
  };

  const drawSampleMarkers = (
    ctx: CanvasRenderingContext2D,
    u: uPlot,
    signal: ChartSignal,
    points: ChartDataPoint[],
    height: number,
    color: string,
    previousMarkerTimestamp?: number,
  ): number | null => {
    if (!sampleMarkersEnabled()) return null;

    let lastMarkerX = previousMarkerTimestamp != null
      ? timestampToCanvasX(previousMarkerTimestamp)
      : Number.NEGATIVE_INFINITY;
    let lastMarkerTimestamp = previousMarkerTimestamp ?? null;
    ctx.save();
    ctx.fillStyle = color;
    for (const point of points) {
      const x = timestampToCanvasX(point.timestamp);
      if (x - lastMarkerX < SAMPLE_MARKER_MIN_SPACING) continue;

      const y = signalValueToCanvasY(u, signal, point.value, height);
      if (!Number.isFinite(x) || !Number.isFinite(y)) continue;

      ctx.beginPath();
      ctx.arc(x, y, 2.1, 0, Math.PI * 2);
      ctx.fill();
      lastMarkerX = x;
      lastMarkerTimestamp = point.timestamp;
    }
    ctx.restore();
    return lastMarkerTimestamp;
  };

  const timestampAtPlotX = (u: uPlot, x: number) => {
    const range = activeXAxisRange ?? {
      min: u.scales.x.min ?? 0,
      max: u.scales.x.max ?? DEFAULT_X_AXIS_WINDOW_SECONDS,
    };
    return range.min + x / Math.max(1, u.over.clientWidth) * (range.max - range.min);
  };

  const setCanvasOffset = (offset: number) => {
    canvasOffset = offset;
    if (seriesCanvas) seriesCanvas.style.transform = `translate3d(${-offset}px, 0, 0)`;
    if (xAxisCanvas) xAxisCanvas.style.transform = `translate3d(${-offset}px, 0, 0)`;
  };

  const getXAxisStep = (span: number, width: number) => {
    const targetIncrement = span * X_AXIS_MIN_LABEL_SPACE / Math.max(1, width);
    return TIME_AXIS_INCREMENTS.find((value) => value >= targetIncrement)
      ?? TIME_AXIS_INCREMENTS[TIME_AXIS_INCREMENTS.length - 1];
  };

  const drawXAxisBufferSegment = (
    u: uPlot,
    startX: number,
    endX: number,
  ) => {
    const ctx = xAxisCanvasContext;
    if (!ctx || !xAxisCanvas) return [];
    const canvasState = ensureSeriesCanvas(u);
    const span = canvasTimeSpan;
    if (span <= 0 || endX <= startX) return [];

    const timeStart = canvasTimeOrigin + startX / canvasState.width * span;
    const timeEnd = canvasTimeOrigin + endX / canvasState.width * span;
    const step = xAxisIncrement || getXAxisStep(span, canvasState.width);
    const precision = getTimePrecision(step);
    const firstTick = Number((Math.ceil(timeStart / step - 1e-10) * step).toFixed(precision));
    const tickCount = Math.min(256, Math.ceil((timeEnd - firstTick) / step) + 1);
    const ticks = Array.from({ length: Math.max(0, tickCount) }, (_, index) =>
      Number((firstTick + index * step).toFixed(precision)),
    ).filter((timestamp) => timestamp <= timeEnd + step * 1e-9);
    const labels = formatXAxisTicks(ticks, step);
    const boundaries: Array<{ index: number; label: string; left: number; right: number }> = [];
    let previousTimestamp = ticks.length > 0 ? ticks[0] - step : timeStart;
    let previousContext = formatRelativeContext(previousTimestamp, step);

    ticks.forEach((timestamp, index) => {
      const context = formatRelativeContext(timestamp, step);
      if (context && previousContext && context !== previousContext) {
        const label = formatXAxisBoundaryLabel(timestamp, previousTimestamp, step);
        if (label) {
          const position = timestampToCanvasX(timestamp);
          const textWidth = measureXAxisText(u, label) + 10;
          boundaries.push({
            index,
            label,
            left: position - textWidth / 2,
            right: position + textWidth / 2,
          });
        }
      }
      previousTimestamp = timestamp;
      previousContext = context;
    });

    const fill = getComputedStyle(containerRef).getPropertyValue('--bg-primary').trim() || '#111';
    const textColor = getComputedStyle(containerRef).getPropertyValue('--text-secondary').trim() || '#aaa';
    const top = 0;
    const labelBaseline = X_AXIS_TICK_SIZE + X_AXIS_TICK_GAP + 10;
    ctx.save();
    ctx.beginPath();
    ctx.rect(startX, 0, endX - startX, canvasState.axisHeight);
    ctx.clip();
    ctx.clearRect(startX, 0, endX - startX, canvasState.axisHeight);
    ctx.fillStyle = fill;
    ctx.fillRect(startX, 0, endX - startX, canvasState.axisHeight);
    ctx.strokeStyle = '#666';
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(startX, top + 0.5);
    ctx.lineTo(endX, top + 0.5);
    for (const timestamp of ticks) {
      const x = timestampToCanvasX(timestamp);
      ctx.moveTo(x, top);
      ctx.lineTo(x, top + X_AXIS_TICK_SIZE);
    }
    ctx.stroke();

    const boundaryIntervals = boundaries.map(({ index, label, left, right }) => ({
      index,
      label,
      left,
      right,
    }));
    ctx.font = '10px "JetBrains Mono", monospace';
    ctx.textAlign = 'center';
    ctx.textBaseline = 'alphabetic';
    ctx.fillStyle = textColor;
    ticks.forEach((timestamp, index) => {
      const label = labels[index];
      if (!label) return;
      const x = timestampToCanvasX(timestamp);
      const halfWidth = ctx.measureText(label).width / 2;
      const overlapsBoundary = boundaryIntervals.some((boundary) =>
        x + halfWidth > boundary.left - 4 && x - halfWidth < boundary.right + 4,
      );
      if (!overlapsBoundary) ctx.fillText(label, x, labelBaseline);
    });

    for (const boundary of boundaryIntervals) {
      const x = (boundary.left + boundary.right) / 2;
      const textWidth = ctx.measureText(boundary.label).width;
      ctx.fillStyle = fill;
      ctx.fillRect(x - textWidth / 2 - 3, labelBaseline - 10, textWidth + 6, 12);
      ctx.fillStyle = textColor;
      ctx.fillText(boundary.label, x, labelBaseline);
    }
    ctx.restore();
    return ticks;
  };

  const drawVerticalGridSegment = (
    u: uPlot,
    ticks: number[],
    startX: number,
    endX: number,
  ) => {
    const ctx = seriesCanvasContext;
    if (!ctx || !seriesCanvas) return;
    const canvasState = ensureSeriesCanvas(u);
    ctx.save();
    ctx.beginPath();
    ctx.rect(startX, 0, endX - startX, canvasState.height);
    ctx.clip();
    if (gridEnabled()) {
      ctx.strokeStyle = 'rgba(161, 168, 165, 0.22)';
      ctx.lineWidth = 0.7;
      ctx.setLineDash([3, 3]);
      ctx.beginPath();
      for (const timestamp of ticks) {
        const x = timestampToCanvasX(timestamp);
        ctx.moveTo(x, 0);
        ctx.lineTo(x, canvasState.height);
      }
      ctx.stroke();
      ctx.setLineDash([]);
    }
    ctx.restore();
  };

  const rememberRenderedHistory = (
    history: Record<string, ChartDataPoint[]>,
    signals: ChartSignal[],
  ) => {
    renderedHistoryState = new Map(signals.map((signal) => {
      const points = history[chartSignalKey(signal)] ?? [];
      const first = points[0];
      const last = points[points.length - 1];
      return [chartSignalKey(signal), {
        length: points.length,
        firstTimestamp: first?.timestamp ?? null,
        lastTimestamp: last?.timestamp ?? null,
        lastValue: last?.value ?? null,
      }];
    }));
  };

  const getAddedChartPoints = (
    history: Record<string, ChartDataPoint[]>,
    signals: ChartSignal[],
  ) => {
    const added = new Map<string, ChartDataPoint[]>();
    let reset = renderedHistoryState.size !== signals.length;

    for (const signal of signals) {
      const key = chartSignalKey(signal);
      const points = history[key] ?? [];
      const previous = renderedHistoryState.get(key);
      if (!previous) {
        reset = true;
        if (points.length > 0) added.set(key, points);
        continue;
      }

      const firstTimestamp = points[0]?.timestamp ?? null;
      const previousLast = points[previous.length - 1];
      if (
        points.length < previous.length
        || firstTimestamp !== previous.firstTimestamp
        || (previous.length > 0 && (
          previousLast?.timestamp !== previous.lastTimestamp
          || previousLast?.value !== previous.lastValue
        ))
      ) {
        reset = true;
      } else if (points.length > previous.length) {
        added.set(key, points.slice(previous.length));
      }
    }

    return { added, reset };
  };

  const drawSeriesWindowData = (
    u: uPlot,
    history: Record<string, ChartDataPoint[]>,
    signals: ChartSignal[],
    range: { min: number; max: number },
  ) => {
    const canvasState = ensureSeriesCanvas(u);
    const ctx = canvasState.context;
    if (!ctx || signals.length === 0 || range.max <= range.min) return;

    const seriesPoints = buildChartSeriesPoints(
      history,
      signals,
      range,
      canvasState.width,
    );
    ctx.save();
    ctx.beginPath();
    ctx.rect(0, 0, canvasState.width * 2, canvasState.height);
    ctx.clip();

    if (viewMode() === 'stacked') {
      const laneHeight = canvasState.height / signals.length;
      ctx.lineWidth = 0.7;
      for (let laneIndex = 0; laneIndex < signals.length; laneIndex++) {
        const laneTop = laneIndex * laneHeight;
        if (gridEnabled()) {
          ctx.strokeStyle = 'rgba(161, 168, 165, 0.22)';
          ctx.beginPath();
          for (const tick of axisTicks(signals[laneIndex])) {
            const y = laneTop + tick.position;
            ctx.moveTo(0, y);
            ctx.lineTo(canvasState.width * 2, y);
          }
          ctx.stroke();
        }
        if (laneIndex > 0) {
          ctx.strokeStyle = 'rgba(161, 168, 165, 0.4)';
          ctx.beginPath();
          ctx.moveTo(0, laneTop);
          ctx.lineTo(canvasState.width * 2, laneTop);
          ctx.stroke();
        }
      }
    }

    signals.forEach((signal, signalIndex) => {
      if (u.series[signalIndex + 1]?.show === false) return;
      const points = seriesPoints.get(chartSignalKey(signal)) ?? [];
      const color = signalColorMap().get(chartSignalKey(signal)) ?? '#888';
      const laneIndex = getSignalLaneIndex(signal);
      const laneHeight = canvasState.height / signals.length;
      ctx.save();
      if (viewMode() === 'stacked') {
        ctx.beginPath();
        ctx.rect(0, laneIndex * laneHeight, canvasState.width * 2, laneHeight);
        ctx.clip();
      }
      ctx.beginPath();
      ctx.strokeStyle = color;
      ctx.lineWidth = 1.8;
      ctx.lineJoin = 'round';
      ctx.lineCap = 'round';
      let hasPoint = false;

      for (const point of points) {
        const x = timestampToCanvasX(point.timestamp);
        const y = signalValueToCanvasY(u, signal, point.value, canvasState.height);
        if (!Number.isFinite(x) || !Number.isFinite(y)) {
          hasPoint = false;
          continue;
        }
        if (hasPoint) ctx.lineTo(x, y);
        else ctx.moveTo(x, y);
        hasPoint = true;
      }
      ctx.stroke();
      const lastMarkerTimestamp = drawSampleMarkers(
        ctx,
        u,
        signal,
        points,
        canvasState.height,
        color,
      );
      if (lastMarkerTimestamp == null) {
        lastSampleMarkerTimestamps.delete(chartSignalKey(signal));
      } else {
        lastSampleMarkerTimestamps.set(chartSignalKey(signal), lastMarkerTimestamp);
      }
      ctx.restore();
    });

    ctx.restore();
  };

  const drawAddedChartPoints = (
    u: uPlot,
    history: Record<string, ChartDataPoint[]>,
    signals: ChartSignal[],
    added: Map<string, ChartDataPoint[]>,
  ) => {
    const ctx = seriesCanvasContext;
    if (!ctx) return;
    const canvasState = ensureSeriesCanvas(u);
    ctx.save();
    ctx.beginPath();
    ctx.rect(0, 0, canvasState.width * 2, canvasState.height);
    ctx.clip();

    signals.forEach((signal, signalIndex) => {
      if (u.series[signalIndex + 1]?.show === false) return;
      const points = added.get(chartSignalKey(signal));
      if (!points?.length) return;

      const previousState = renderedHistoryState.get(chartSignalKey(signal));
      const previous = previousState
        ? history[chartSignalKey(signal)]?.[previousState.length - 1]
        : undefined;
      const color = signalColorMap().get(chartSignalKey(signal)) ?? '#888';
      const laneIndex = getSignalLaneIndex(signal);
      const laneHeight = canvasState.height / signals.length;
      ctx.save();
      if (viewMode() === 'stacked') {
        ctx.beginPath();
        ctx.rect(0, laneIndex * laneHeight, canvasState.width * 2, laneHeight);
        ctx.clip();
      }
      ctx.beginPath();
      ctx.strokeStyle = color;
      ctx.lineWidth = 1.8;
      ctx.lineJoin = 'round';
      ctx.lineCap = 'round';
      let hasPoint = false;

      if (previous) {
        const x = timestampToCanvasX(previous.timestamp);
        const y = signalValueToCanvasY(u, signal, previous.value, canvasState.height);
        if (Number.isFinite(x) && Number.isFinite(y)) {
          ctx.moveTo(x, y);
          hasPoint = true;
        }
      }

      for (const point of points) {
        const x = timestampToCanvasX(point.timestamp);
        const y = signalValueToCanvasY(u, signal, point.value, canvasState.height);
        if (!Number.isFinite(x) || !Number.isFinite(y)) {
          hasPoint = false;
          continue;
        }
        if (hasPoint) ctx.lineTo(x, y);
        else ctx.moveTo(x, y);
        hasPoint = true;
      }
      ctx.stroke();
      const key = chartSignalKey(signal);
      const lastMarkerTimestamp = drawSampleMarkers(
        ctx,
        u,
        signal,
        points,
        canvasState.height,
        color,
        lastSampleMarkerTimestamps.get(key),
      );
      if (lastMarkerTimestamp == null) {
        lastSampleMarkerTimestamps.delete(key);
      } else {
        lastSampleMarkerTimestamps.set(key, lastMarkerTimestamp);
      }
      ctx.restore();
    });

    ctx.restore();
  };

  const copyBufferRightHalfToLeft = (
    canvas: HTMLCanvasElement,
    ctx: CanvasRenderingContext2D,
  ) => {
    const halfWidth = Math.floor(canvas.width / 2);
    const copy = document.createElement('canvas');
    copy.width = halfWidth;
    copy.height = canvas.height;
    const copyContext = copy.getContext('2d');
    if (!copyContext) return;
    copyContext.drawImage(canvas, halfWidth, 0, halfWidth, canvas.height, 0, 0, halfWidth, canvas.height);
    ctx.save();
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    ctx.drawImage(copy, 0, 0);
    ctx.restore();
  };

  const rebaseRollingCanvases = (u: uPlot) => {
    const seriesCtx = seriesCanvasContext;
    const axisCtx = xAxisCanvasContext;
    if (!seriesCanvas || !xAxisCanvas || !seriesCtx || !axisCtx) return;

    copyBufferRightHalfToLeft(seriesCanvas, seriesCtx);
    copyBufferRightHalfToLeft(xAxisCanvas, axisCtx);
    canvasTimeOrigin += canvasTimeSpan;
    setCanvasOffset(canvasOffset - canvasViewportWidth);
    const rightStart = canvasViewportWidth;
    const rightEnd = canvasViewportWidth * 2;
    const ticks = drawXAxisBufferSegment(u, rightStart, rightEnd);
    drawVerticalGridSegment(u, ticks, rightStart, rightEnd);
  };

  const drawSeriesWindow = (
    u: uPlot,
    history: Record<string, ChartDataPoint[]>,
    signals: ChartSignal[],
    range: { min: number; max: number },
  ) => {
    const canvasState = ensureSeriesCanvas(u);
    canvasViewportWidth = canvasState.width;
    canvasTimeOrigin = range.min;
    canvasTimeSpan = range.max - range.min;
    canvasOffset = 0;
    activeXAxisRange = range;
    xAxisIncrement = getXAxisStep(canvasTimeSpan, canvasViewportWidth);
    setXAxisUnit(formatXAxisUnit(xAxisIncrement));
    setCanvasOffset(0);

    if (seriesCanvasContext) {
      seriesCanvasContext.clearRect(0, 0, canvasViewportWidth * 2, canvasState.height);
    }
    if (xAxisCanvasContext) {
      xAxisCanvasContext.clearRect(0, 0, canvasViewportWidth * 2, canvasState.axisHeight);
    }

    const ticks = drawXAxisBufferSegment(u, 0, canvasViewportWidth * 2);
    drawVerticalGridSegment(u, ticks, 0, canvasViewportWidth * 2);
    lastSampleMarkerTimestamps.clear();
    drawSeriesWindowData(u, history, signals, range);
    renderedSeriesRange = range;
    rememberRenderedHistory(history, signals);
    refreshXAxisContext(u, range);
    updateCursorCoordinates(u);
  };

  const redrawChartWindow = (u: uPlot) => {
    const range = activeXAxisRange ?? {
      min: u.scales.x.min ?? 0,
      max: u.scales.x.max ?? DEFAULT_X_AXIS_WINDOW_SECONDS,
    };
    u.redraw();
    drawSeriesWindow(u, historyForView(), visibleSignals(), range);
  };

  const scheduleYAxisRedraw = (u: uPlot) => {
    if (yAxisRedrawFrame !== undefined) return;
    yAxisRedrawFrame = requestAnimationFrame(() => {
      yAxisRedrawFrame = undefined;
      if (plot !== u) return;
      const range = activeXAxisRange ?? {
        min: u.scales.x.min ?? 0,
        max: u.scales.x.max ?? DEFAULT_X_AXIS_WINDOW_SECONDS,
      };
      drawSeriesWindow(u, historyForView(), visibleSignals(), range);
    });
  };

  const expandYAxisForNewPoints = (
    u: uPlot,
    signals: ChartSignal[],
    added: Map<string, ChartDataPoint[]>,
    range: { min: number; max: number },
  ) => {
    if (!yAxisAutoFit()) return false;
    let expanded = false;
    u.batch(() => {
      for (const signal of signals) {
        const key = chartSignalKey(signal);
        const scaleKey = `signal:${key}`;
        const scale = u.scales[scaleKey];
        if (scale.min == null || scale.max == null) continue;

        let dataMin = Number.POSITIVE_INFINITY;
        let dataMax = Number.NEGATIVE_INFINITY;
        for (const point of added.get(key) ?? []) {
          if (point.timestamp < range.min || point.timestamp > range.max) continue;
          dataMin = Math.min(dataMin, point.value);
          dataMax = Math.max(dataMax, point.value);
        }
        if (!Number.isFinite(dataMin)) continue;
        if (dataMin >= scale.min && dataMax <= scale.max) continue;

        const currentSpan = Math.max(scale.max - scale.min, Number.EPSILON);
        const headroom = currentSpan * 0.25;
        const min = dataMin < scale.min ? dataMin - headroom : scale.min;
        const max = dataMax > scale.max ? dataMax + headroom : scale.max;
        scale.auto = () => false;
        frozenYRanges.set(key, { min, max });
        u.setScale(scaleKey, { min, max });
        expanded = true;
      }
    });
    return expanded;
  };

  const drawSeriesIncrement = (
    u: uPlot,
    history: Record<string, ChartDataPoint[]>,
    signals: ChartSignal[],
    range: { min: number; max: number },
    added: Map<string, ChartDataPoint[]>,
    reset: boolean,
  ) => {
    const previousRange = renderedSeriesRange;
    const canvasState = ensureSeriesCanvas(u);
    if (!canvasState.context) return;

    if (
      reset
      || !previousRange
      || !Number.isFinite(range.min - previousRange.min)
      || range.min < previousRange.min
      || range.max < previousRange.max
      || Math.abs((range.max - range.min) - (previousRange.max - previousRange.min)) > 1e-6
      || canvasState.resized
    ) {
      drawSeriesWindow(u, history, signals, range);
      return;
    }

    const delta = range.min - previousRange.min;
    const shift = delta / canvasTimeSpan * canvasViewportWidth;
    if (shift >= canvasViewportWidth || canvasOffset + shift >= canvasViewportWidth * 2) {
      drawSeriesWindow(u, history, signals, range);
      return;
    }

    activeXAxisRange = range;
    canvasOffset += shift;
    if (canvasOffset >= canvasViewportWidth) rebaseRollingCanvases(u);
    else setCanvasOffset(canvasOffset);

    refreshXAxisContext(u, range);
    drawAddedChartPoints(u, history, signals, added);
    renderedSeriesRange = range;
    rememberRenderedHistory(history, signals);
    updateCursorCoordinates(u);
  };

  const setPlotWindow = (
    range: { min: number; max: number },
    history = historyForView(),
    signals = visibleSignals(),
  ) => {
    const activePlot = plot;
    if (!activePlot) return;
    activePlot.setScale('x', range);
    if (yAxisAutoFit()) autoFitYRanges(activePlot, signals, range);
    else drawSeriesWindow(activePlot, history, signals, range);
  };

  const dataPointCount = createMemo(() => {
    const history = historyForView();
    return visibleSignals().reduce(
      (total, signal) => total + (history[chartSignalKey(signal)]?.length ?? 0),
      0,
    );
  });

  const latestValues = createMemo(() => {
    const values = new Map<string, LatestValue>();
    const history = historyForView();
    for (const signal of props.signals) {
      const points = history[chartSignalKey(signal)] ?? [];
      const latest = points[points.length - 1];
      if (latest) values.set(chartSignalKey(signal), latest);
    }
    return values;
  });

  const sidebarValues = createMemo(() => {
    const values = new Map<string, LatestValue>();
    const timestamp = xMeasurementMode() === 'time' ? timeCursorTimestamp() : null;
    const history = historyForView();
    for (const signal of props.signals) {
      const points = history[chartSignalKey(signal)] ?? [];
      const point = timestamp == null
        ? points[points.length - 1]
        : previousChartPoint(points, timestamp);
      if (point) values.set(chartSignalKey(signal), point);
    }
    return values;
  });

  const statusBarCoordinates = createMemo(() => {
    const coordinates = cursorCoordinates();
    if (coordinates.timestamp != null) return coordinates;

    const signal = selectedSignal();
    if (!signal?.visible) return coordinates;

    const latest = latestValues().get(chartSignalKey(signal));
    if (!latest) return coordinates;

    return {
      timestamp: latest.timestamp,
      value: latest.value,
      enumDescription: getEnumDescription(getDbcSignalInfo(signal), latest.value) ?? null,
      sampleAgeSeconds: 0,
    };
  });

  const formatStatusSignalValue = () => {
    const signal = selectedSignal();
    if (!signal) return '请先选择信号';
    if (!signal.visible) return '请先显示所选信号';

    const coordinates = statusBarCoordinates();
    if (coordinates.value == null) return '\u2014';

    const value = `${coordinates.value.toFixed(3)}${signal.unit ? ` ${signal.unit}` : ''}`;
    if (!coordinates.enumDescription) return value;

    const sampleAge = cursorCoordinates().timestamp != null
      ? formatSampleAge(coordinates.sampleAgeSeconds ?? 0)
      : '最新';
    return `${value}（${coordinates.enumDescription}） · ${sampleAge}`;
  };

  const toggleVisibility = (e: MouseEvent, key: string) => {
    e.stopPropagation();
    const signal = props.signals.find((item) => chartSignalKey(item) === key);
    if (signal) props.onToggleSignalVisibility(signal);
    setSelectedKey(null);
    if (plot) updateCursorCoordinates(plot);
  };

  const handleSelect = (key: string) => {
    setSelectedKey(prev => prev === key ? null : key);
    if (plot) updateCursorCoordinates(plot);
  };

  const handleRemoveSelected = () => {
    const key = selectedKey();
    if (!key) return;
    const signal = props.signals.find(s => chartSignalKey(s) === key);
    if (signal) props.onRemoveSignal(signal);
    setSelectedKey(null);
    if (plot) updateCursorCoordinates(plot);
  };

  const selectedSignalIndex = () =>
    props.signals.findIndex((signal) => chartSignalKey(signal) === selectedKey());

  const moveSelectedSignal = (direction: -1 | 1) => {
    const signal = props.signals[selectedSignalIndex()];
    if (signal) {
      if (direction < 0) props.onMoveSignalUp(signal);
      else props.onMoveSignalDown(signal);
    }
  };

  const toggleSidebar = () => setSidebarVisible(prev => !prev);

  const selectViewMode = (mode: SignalChartViewMode) => {
    setViewMode(mode);
    saveViewMode(props.projectName, mode);
    setIsViewMenuOpen(false);
  };

  const selectXMeasurementMode = (mode: XMeasurementMode) => {
    setXMeasurementMode(mode);
    setTimeCursorTimestamp(null);
    setTimeDifferenceCursors({ a: null, b: null });
    measurementSnapAnchorSignalKey = null;
    setIsHoveringMeasurementCursor(false);
    setIsDraggingXMeasurementCursor(false);
    setIsMeasurementMenuOpen(false);
    if (plot) drawCursorPoints(plot);
  };

  const getMeasurementSnapAnchor = () => {
    const storedAnchor = measurementSnapAnchorSignalKey
      ? props.signals.find((signal) =>
        chartSignalKey(signal) === measurementSnapAnchorSignalKey
      )
      : null;
    if (measurementSnapAnchorSignalKey && !storedAnchor) {
      setTimeCursorTimestamp(null);
      setTimeDifferenceCursors({ a: null, b: null });
    }
    const anchor = storedAnchor ?? primaryAxisSignal();
    measurementSnapAnchorSignalKey = anchor ? chartSignalKey(anchor) : null;
    return anchor;
  };

  const snapMeasurementTimestamp = (timestamp: number) => {
    const anchor = getMeasurementSnapAnchor();
    const range = activeXAxisRange;
    if (!snapToSamples() || !anchor || !range) return timestamp;

    const point = nearestChartPointInRange(
      historyForView()[chartSignalKey(anchor)] ?? [],
      timestamp,
      range.min,
      range.max,
    );
    return point?.timestamp ?? timestamp;
  };

  const applySnapToSamples = (enabled: boolean) => {
    setSnapToSamples(enabled);
    saveSnapToSamples(props.projectName, enabled);
    if (!enabled) return;

    if (xMeasurementMode() === 'time') {
      const timestamp = timeCursorTimestamp();
      if (timestamp != null) setTimeCursorTimestamp(snapMeasurementTimestamp(timestamp));
    } else if (xMeasurementMode() === 'delta-time') {
      const cursors = timeDifferenceCursors();
      setTimeDifferenceCursors({
        a: cursors.a == null ? null : snapMeasurementTimestamp(cursors.a),
        b: cursors.b == null ? null : snapMeasurementTimestamp(cursors.b),
      });
    }
    if (plot) drawCursorPoints(plot);
  };

  const clearPlot = () => {
    if (plot) {
      plot.destroy();
      plot = null;
    }
    if (xAxisViewport) xAxisViewport.style.display = 'none';
  };

  const buildOpts = (sigs: ChartSignal[]): uPlot.Options => {
    const scales: NonNullable<uPlot.Options['scales']> = {
      x: {
        time: false,
      },
    };
    const axes: NonNullable<uPlot.Options['axes']> = [
      {
        scale: 'x',
        side: 2,
        grid: {
          show: false,
          stroke: 'rgba(161, 168, 165, 0.22)',
          width: 0.7,
          dash: [3, 3],
        },
        ticks: { stroke: '#666', size: X_AXIS_TICK_SIZE },
        border: { show: true, stroke: '#666', width: 1 },
        font: '10px "JetBrains Mono", monospace',
        stroke: '#888',
        gap: X_AXIS_TICK_GAP,
        space: (u, _axisIdx, min, max, plotDim) => {
          const span = max - min;
          if (!Number.isFinite(span) || span <= 0 || plotDim <= 0) {
            return X_AXIS_MIN_LABEL_SPACE;
          }

          const targetIncrement = span * X_AXIS_MIN_LABEL_SPACE / plotDim;
          const increment = TIME_AXIS_INCREMENTS.find((value) => value >= targetIncrement)
            ?? TIME_AXIS_INCREMENTS[TIME_AXIS_INCREMENTS.length - 1];
          const precision = getTimePrecision(increment);
          const firstTick = Number((Math.ceil(min / increment) * increment).toFixed(precision));
          const tickCount = Math.min(128, Math.ceil((max - firstTick) / increment) + 1);
          const tickValues = Array.from({ length: Math.max(0, tickCount) }, (_, index) =>
            Number((firstTick + index * increment).toFixed(precision)),
          ).filter((value) => value <= max + increment * 1e-9);
          const labels = formatXAxisTicks(tickValues, increment);
          if (labels.length === 0) return X_AXIS_MIN_LABEL_SPACE;

          const widestLabel = Math.max(
            ...labels
              .filter((label): label is string => label !== null)
              .map((label) => measureXAxisText(u, label)),
          );
          return Math.max(X_AXIS_MIN_LABEL_SPACE, Math.ceil(widestLabel + 12));
        },
        incrs: TIME_AXIS_INCREMENTS,
        filter: (u, splits, _axisIdx, _foundSpace, foundIncr) => {
          const min = u.scales.x.min;
          const context = min == null ? '' : formatRelativeContext(min, foundIncr);
          const contextWidth = context
            ? measureXAxisText(u, context) + 12 + X_AXIS_MIN_LABEL_SPACE / 2
            : 0;
          const unitWidth = measureXAxisText(u, formatXAxisUnit(foundIncr)) + 14;
          const rightLimit = u.over.clientWidth - unitWidth;
          return splits.map((split) => {
            if (split === null) return null;
            const position = u.valToPos(split, 'x');
            const label = formatXAxisTicks([split], foundIncr)[0] ?? '';
            const labelRight = position + measureXAxisText(u, label) / 2;
            return position < contextWidth || labelRight > rightLimit ? null : split;
          });
        },
        values: (_u, values, _axisIdx, _foundSpace, foundIncr) => {
          xAxisIncrement = foundIncr;
          setXAxisUnit(formatXAxisUnit(foundIncr));
          return formatXAxisTicks(values, foundIncr);
        },
      },
    ];

    sigs.forEach((signal) => {
      const key = chartSignalKey(signal);
      const scale = `signal:${key}`;
      const frozenRange = frozenYRanges.get(key);
      scales[scale] = {
        auto: !frozenRange,
        range: (u, min, max) => {
          if (u.data[0]?.length === 0) {
            if (frozenYRanges.has(key) && min != null && max != null) return [min, max];
            return getAutoYAxisRange(Number.NaN, Number.NaN, signal.min, signal.max);
          }
          return getAutoYAxisRange(min, max, signal.min, signal.max);
        },
        ...(frozenRange ? { min: frozenRange.min, max: frozenRange.max } : {}),
      };
    });

    return {
      width: containerRef.clientWidth,
      height: containerRef.clientHeight,
      cursor: {
        show: true,
        drag: { x: false, y: false },
        points: {
          show: false,
          size: 4.5,
          width: 1.2,
          stroke: (_u, seriesIdx) =>
            (signalColorMap().get(chartSignalKey(sigs[seriesIdx - 1])) ?? '#888') + 'CC',
          fill: (_u, seriesIdx) =>
            (signalColorMap().get(chartSignalKey(sigs[seriesIdx - 1])) ?? '#888') + '33',
        },
      },
      legend: { show: true, live: false },
      scales,
      axes,
      series: [
        {},
        ...sigs.map((signal) => {
          const color = signalColorMap().get(chartSignalKey(signal)) ?? '#888';
          return {
            label: `CAN ${signal.busId + 1} ${signal.signalName}${signal.unit ? ` (${signal.unit})` : ''}`,
            scale: `signal:${chartSignalKey(signal)}`,
            stroke: color,
            width: 1.8,
            paths: () => null,
            points: { show: false },
            spanGaps: false,
            value: (_self: uPlot, rawValue: number | null) =>
              rawValue == null ? '\u2014' : rawValue.toFixed(3) + (signal.unit ? ` ${signal.unit}` : ''),
          };
        }),
      ],
      plugins: [
        {
          hooks: {
            init: (u: uPlot) => {
              u.over.style.overflow = 'hidden';
              ensureSeriesCanvas(u);
              const legendEl = u.root.querySelector('.u-legend');
              if (legendEl) {
                (legendEl as HTMLElement).style.padding = '2px 8px';
                (legendEl as HTMLElement).style.fontSize = '11px';
                (legendEl as HTMLElement).style.fontFamily = '"IBM Plex Sans", sans-serif';
                (legendEl as HTMLElement).style.borderTop = '1px solid var(--border)';
                (legendEl as HTMLElement).style.background = 'var(--bg-secondary)';
              }
            },
            setCursor: (u: uPlot) => {
              updateCursorCoordinates(u);
            },
            setScale: (u: uPlot) => {
              refreshYAxisLayout(u);
            },
            setSeries: (u: uPlot) => {
              const { min, max } = activeXAxisRange ?? {
                min: u.scales.x.min,
                max: u.scales.x.max,
              };
              if (min != null && max != null && max > min) {
                drawSeriesWindow(u, historyForView(), visibleSignals(), { min, max });
              }
            },
            draw: (u: uPlot) => refreshYAxisLayout(u),
          },
        },
      ],
    };
  };

  let splitterRef!: HTMLDivElement;
  let dragging = false;
  let dragStartX = 0;
  let dragStartWidth = 0;
  let yAxisResizeCleanup: (() => void) | undefined;
  let xPanPointerId: number | null = null;
  let xPanStartX = 0;
  let xPanStartMin = 0;
  let xPanStartMax = 0;
  let xPanRedrawFrame: number | undefined;
  let pendingXAxisPanRange: { min: number; max: number } | null = null;
  let yPanPointerId: number | null = null;
  let yPanTarget: HTMLElement | null = null;
  let yPanSignalKey: string | null = null;
  let yPanStartY = 0;
  let yPanStartMin = 0;
  let yPanStartMax = 0;
  let yPanPlotHeight = 0;

  const onSplitterDown = (e: MouseEvent) => {
    e.preventDefault();
    dragging = true;
    dragStartX = e.clientX;
    dragStartWidth = sidebarWidth();
    document.body.style.cursor = 'col-resize';
    document.body.style.userSelect = 'none';

    const onMove = (ev: MouseEvent) => {
      if (!dragging) return;
      const dx = ev.clientX - dragStartX;
      setSidebarWidth(Math.max(160, Math.min(400, dragStartWidth + dx)));
    };
    const onUp = () => {
      dragging = false;
      document.body.style.cursor = '';
      document.body.style.userSelect = '';
      document.removeEventListener('mousemove', onMove);
      document.removeEventListener('mouseup', onUp);
    };
    document.addEventListener('mousemove', onMove);
    document.addEventListener('mouseup', onUp);
  };

  const onYAxisSplitterDown = (e: MouseEvent) => {
    e.preventDefault();
    const startX = e.clientX;
    const startWidth = getYAxisViewportWidth();
    const projectName = props.projectName;
    let resizedWidth = startWidth;
    let didResize = false;
    document.body.style.cursor = 'col-resize';
    document.body.style.userSelect = 'none';

    const onMove = (event: MouseEvent) => {
      didResize = true;
      resizedWidth = clampYAxisViewportWidth(startWidth - (event.clientX - startX));
      setYAxisViewportWidthOverride(resizedWidth);
    };
    const onUp = () => {
      if (didResize) saveYAxisViewportWidth(projectName, resizedWidth);
      document.body.style.cursor = '';
      document.body.style.userSelect = '';
      document.removeEventListener('mousemove', onMove);
      document.removeEventListener('mouseup', onUp);
      yAxisResizeCleanup = undefined;
    };

    yAxisResizeCleanup = onUp;
    document.addEventListener('mousemove', onMove);
    document.addEventListener('mouseup', onUp);
  };

  onMount(() => {
    createEffect(() => {
      setTimeFormat(loadTimeFormat(props.projectName));
      setGridEnabled(loadGridEnabled(props.projectName));
      setSampleMarkersEnabled(loadSampleMarkersEnabled(props.projectName));
      setYAxisAutoFit(loadYAxisAutoFit(props.projectName));
      setYAxisViewportWidthOverride(loadYAxisViewportWidth(props.projectName));
      setViewMode(loadViewMode(props.projectName));
      queueMicrotask(() => plot && redrawChartWindow(plot));
    });

    createEffect(() => {
      props.playbackFiles;
      queueMicrotask(() => plot && redrawChartWindow(plot));
    });

    createEffect(() => {
      selectedSignal();
      const activePlot = plot;
      if (activePlot) untrack(() => updateCursorCoordinates(activePlot));
    });

    createEffect(() => {
      gridEnabled();
      const activePlot = plot;
      if (!activePlot) return;

      untrack(() => {
        activePlot.axes[0].grid!.show = false;
        redrawChartWindow(activePlot);
      });
    });

    createEffect(() => {
      axisSignals();
      if (axisViewportRef) axisViewportRef.scrollLeft = 0;
    });

    createEffect(() => {
      const enabled = yAxisAutoFit();
      const activePlot = plot;
      if (!activePlot) return;
      const signals = untrack(visibleSignals);

      untrack(() => {
        if (enabled) {
          autoFitYRanges(activePlot, signals);
        } else {
          freezeYRanges(activePlot, signals);
          redrawChartWindow(activePlot);
        }
      });
    });

    createEffect(() => {
      viewMode();
      const activePlot = plot;
      if (activePlot) queueMicrotask(() => {
        if (plot === activePlot) schedulePlotResize();
      });
    });

    const handleWheelZoom = (event: WheelEvent) => {
      if (!plot) return;
      const target = event.target instanceof Element ? event.target : null;
      const axisColumn = target?.closest<HTMLElement>('.signal-chart__y-axis-column');
      const signalKey = axisColumn?.dataset.signalKey;

      if (axisColumn && signalKey && plotStageRef.contains(axisColumn)) {
        const signal = visibleSignals().find(
          (item) => chartSignalKey(item) === signalKey,
        );
        if (!signal) return;
        if (!viewPaused() && yAxisAutoFit()) {
          event.preventDefault();
          return;
        }

        const overRect = plot.over.getBoundingClientRect();
        if (event.deltaY === 0) return;

        const scaleKey = `signal:${signalKey}`;
        const scale = plot.scales[scaleKey];
        if (scale?.min == null || scale.max == null) return;

        const currentRange = scale.max - scale.min;
        if (!Number.isFinite(currentRange) || currentRange <= 0) return;
        const stacked = viewMode() === 'stacked';
        const laneHeight = stacked
          ? plot.bbox.height / visibleSignals().length
          : plot.bbox.height;
        const laneTop = stacked ? getSignalLaneIndex(signal) * laneHeight : 0;

        const pointerY = Math.max(
          0,
          Math.min(laneHeight, event.clientY - overRect.top - laneTop),
        );
        const anchor = stacked
          ? scale.max - pointerY / laneHeight * currentRange
          : plot.posToVal(pointerY, scaleKey);
        const anchorRatio = Math.max(0, Math.min(1, (anchor - scale.min) / currentRange));
        const minRange = Math.max(
          Number.MIN_VALUE,
          Math.max(Math.abs(anchor), currentRange) * Number.EPSILON * 16,
        );
        const nextRange = Math.max(
          minRange,
          currentRange * (event.deltaY < 0 ? 0.8 : 1.25),
        );
        const nextMin = anchor - nextRange * anchorRatio;
        const nextMax = nextMin + nextRange;
        if (!Number.isFinite(nextMin) || !Number.isFinite(nextMax)) return;

        frozenYRanges.set(signalKey, { min: nextMin, max: nextMax });
        setHasManualYOverrides(true);
        scale.auto = () => false;
        plot.setScale(scaleKey, { min: nextMin, max: nextMax });
        scheduleYAxisRedraw(plot);
        event.preventDefault();
        return;
      }

      if (!target || !containerRef.contains(target)) return;
      const plotRect = plot.over.getBoundingClientRect();
      const legend = plot.root.querySelector('.u-legend');
      const axisBottom = legend?.getBoundingClientRect().top ?? plot.root.getBoundingClientRect().bottom;
      if (
        event.clientX < plotRect.left ||
        event.clientX > plotRect.right ||
        event.clientY < plotRect.bottom ||
        event.clientY >= axisBottom
      ) return;

      const { min, max } = activeXAxisRange ?? {
        min: plot.scales.x.min,
        max: plot.scales.x.max,
      };
      if (min == null || max == null || max <= min) return;

      const pointerX = Math.max(0, Math.min(
        plot.bbox.width,
        event.clientX - plot.over.getBoundingClientRect().left,
      ));
      const anchor = min + pointerX / Math.max(1, plot.over.clientWidth) * (max - min);
      const anchorRatio = Math.max(0, Math.min(1, (anchor - min) / (max - min)));
      const currentRange = max - min;
      const nextRange = Math.max(
        0.001,
        Math.min(86_400, currentRange * (event.deltaY < 0 ? 0.8 : 1.25)),
      );
      if (xAxisFollowingLatest()) {
        xAxisFollowSpan = nextRange;
        const range = getFollowRange(historyForView(), nextRange);
        if (range) setPlotWindow(range);
      } else {
        const nextMin = anchor - nextRange * anchorRatio;
        setPlotWindow({ min: nextMin, max: nextMin + nextRange });
      }
      event.preventDefault();
    };

    const getMeasurementCursorAtPointer = (
      event: PointerEvent,
    ): XMeasurementCursor | null => {
      if (!plot || xMeasurementMode() === null || !plot.over.contains(event.target as Node)) {
        return null;
      }

      const range = activeXAxisRange;
      const overRect = plot.over.getBoundingClientRect();
      if (!range || range.max <= range.min || overRect.width <= 0) return null;
      const pointerX = event.clientX - overRect.left;
      const cursors: Array<{ key: XMeasurementCursor; timestamp: number | null }> =
        xMeasurementMode() === 'time'
          ? [{ key: 'time', timestamp: timeCursorTimestamp() }]
          : [
              { key: 'a', timestamp: timeDifferenceCursors().a },
              { key: 'b', timestamp: timeDifferenceCursors().b },
            ];

      let nearest: { key: XMeasurementCursor; distance: number } | null = null;
      for (const cursor of cursors) {
        if (cursor.timestamp == null) continue;
        const cursorX = (cursor.timestamp - range.min) / (range.max - range.min) * overRect.width;
        const distance = Math.abs(pointerX - cursorX);
        if (distance <= 8 && (!nearest || distance < nearest.distance)) {
          nearest = { key: cursor.key, distance };
        }
      }
      return nearest?.key ?? null;
    };

    const handleXAxisPointerDown = (event: PointerEvent) => {
      if (!plot || event.button !== 0) return;
      const target = event.target as Node;
      if (xMeasurementMode() !== null) {
        if (!plot.over.contains(target)) return;
        const overRect = plot.over.getBoundingClientRect();
        if (
          event.clientX < overRect.left ||
          event.clientX > overRect.right ||
          event.clientY < overRect.top ||
          event.clientY > overRect.bottom ||
          overRect.width <= 0
        ) return;

        const pointerTimestamp = timestampAtPlotX(
          plot,
          Math.max(0, Math.min(overRect.width, event.clientX - overRect.left)),
        );
        const timestamp = snapMeasurementTimestamp(pointerTimestamp);
        if (xMeasurementMode() === 'time') {
          draggingMeasurementCursor = 'time';
          setTimeCursorTimestamp(timestamp);
        } else {
          const cursors = timeDifferenceCursors();
          const hitCursor = getMeasurementCursorAtPointer(event);
          draggingMeasurementCursor = hitCursor === 'a' || hitCursor === 'b'
            ? hitCursor
            : cursors.a == null
              ? 'a'
              : cursors.b == null
                ? 'b'
                : Math.abs(timestamp - cursors.a) <= Math.abs(timestamp - cursors.b)
                  ? 'a'
                  : 'b';
          setTimeDifferenceCursors({
            ...cursors,
            [draggingMeasurementCursor]: timestamp,
          });
        }
        measurementPointerId = event.pointerId;
        setIsDraggingXMeasurementCursor(true);
        setIsHoveringMeasurementCursor(false);
        plot.over.setPointerCapture(event.pointerId);
        drawCursorPoints(plot);
        event.preventDefault();
        return;
      }

      const inPlot = plot.over.contains(target);
      const plotRect = plot.over.getBoundingClientRect();
      const legend = plot.root.querySelector('.u-legend');
      const axisBottom = legend?.getBoundingClientRect().top ?? plot.root.getBoundingClientRect().bottom;
      const inXAxis = event.clientX >= plotRect.left
        && event.clientX <= plotRect.right
        && event.clientY >= plotRect.bottom
        && event.clientY < axisBottom;
      if (!inPlot && !inXAxis) return;

      const { min, max } = activeXAxisRange ?? {
        min: plot.scales.x.min,
        max: plot.scales.x.max,
      };
      if (min == null || max == null || max <= min || plot.bbox.width <= 0) return;

      xPanPointerId = event.pointerId;
      xPanStartX = event.clientX;
      xPanStartMin = min;
      xPanStartMax = max;
      setIsPanningXAxis(false);
      plot.over.setPointerCapture(event.pointerId);
      event.preventDefault();
    };

    const handleYAxisPointerDown = (event: PointerEvent) => {
      if (!plot || event.button !== 0 || (!viewPaused() && yAxisAutoFit())) return;
      const target = event.target instanceof Element ? event.target : null;
      const axisColumn = target?.closest<HTMLElement>('.signal-chart__y-axis-column');
      const signalKey = axisColumn?.dataset.signalKey;
      if (!axisColumn || !signalKey || !plotStageRef.contains(axisColumn)) return;

      const scale = plot.scales[`signal:${signalKey}`];
      if (
        scale?.min == null ||
        scale.max == null ||
        !Number.isFinite(scale.min) ||
        !Number.isFinite(scale.max) ||
        scale.max <= scale.min ||
        plot.bbox.height <= 0
      ) return;

      yPanPointerId = event.pointerId;
      yPanTarget = axisColumn;
      yPanSignalKey = signalKey;
      yPanStartY = event.clientY;
      yPanStartMin = scale.min;
      yPanStartMax = scale.max;
      yPanPlotHeight = viewMode() === 'stacked'
        ? plot.bbox.height / visibleSignals().length
        : plot.bbox.height;
      axisColumn.setPointerCapture(event.pointerId);
      axisColumn.classList.add('signal-chart__y-axis-column--panning');
      event.preventDefault();
    };

    const handleYAxisPointerMove = (event: PointerEvent) => {
      if (!plot || yPanPointerId !== event.pointerId || !yPanSignalKey) return;
      const deltaY = event.clientY - yPanStartY;
      if (Math.abs(deltaY) < 1) return;

      const span = yPanStartMax - yPanStartMin;
      const deltaValue = deltaY / yPanPlotHeight * span;
      const min = yPanStartMin + deltaValue;
      const max = yPanStartMax + deltaValue;
      if (!Number.isFinite(min) || !Number.isFinite(max)) return;

      const scaleKey = `signal:${yPanSignalKey}`;
      const scale = plot.scales[scaleKey];
      if (!scale) return;

      frozenYRanges.set(yPanSignalKey, { min, max });
      setHasManualYOverrides(true);
      scale.auto = () => false;
      plot.setScale(scaleKey, { min, max });
      scheduleYAxisRedraw(plot);
      event.preventDefault();
    };

    const finishYAxisPan = (event: PointerEvent) => {
      if (yPanPointerId !== event.pointerId) return;
      if (yPanTarget?.hasPointerCapture(event.pointerId)) {
        yPanTarget.releasePointerCapture(event.pointerId);
      }
      yPanTarget?.classList.remove('signal-chart__y-axis-column--panning');
      yPanPointerId = null;
      yPanTarget = null;
      yPanSignalKey = null;
    };

    const handleXAxisPointerMove = (event: PointerEvent) => {
      if (
        plot &&
        measurementPointerId === event.pointerId &&
        draggingMeasurementCursor !== null
      ) {
        const overRect = plot.over.getBoundingClientRect();
        const pointerTimestamp = timestampAtPlotX(
          plot,
          Math.max(0, Math.min(overRect.width, event.clientX - overRect.left)),
        );
        const timestamp = snapMeasurementTimestamp(pointerTimestamp);
        if (draggingMeasurementCursor === 'time') {
          setTimeCursorTimestamp(timestamp);
        } else {
          setTimeDifferenceCursors((cursors) => ({
            ...cursors,
            [draggingMeasurementCursor!]: timestamp,
          }));
        }
        drawCursorPoints(plot);
        event.preventDefault();
        return;
      }

      setIsHoveringMeasurementCursor(getMeasurementCursorAtPointer(event) !== null);

      if (!plot || xPanPointerId !== event.pointerId) return;
      const deltaX = event.clientX - xPanStartX;
      if (Math.abs(deltaX) < 1) return;

      const wasViewPaused = viewPaused();
      const currentHistory = wasViewPaused ? historyForView() : props.history;
      const bounds = getChartDataBounds(currentHistory);
      if (!bounds) return;
      const dataSpan = bounds.max - bounds.min;
      const viewSpan = xPanStartMax - xPanStartMin;
      if (dataSpan <= 0 || viewSpan <= 0) return;

      const requestedMin = xPanStartMin - deltaX / plot.bbox.width * viewSpan;
      const min = viewSpan >= dataSpan
        ? bounds.min
        : Math.max(bounds.min, Math.min(bounds.max - viewSpan, requestedMin));
      const max = min + viewSpan;
      if (activeXAxisRange && activeXAxisRange.min === min && activeXAxisRange.max === max) {
        event.preventDefault();
        return;
      }

      if (!wasViewPaused) setPausedHistory(captureChartHistorySnapshot(props.history));
      setXAxisFollowingLatest(false);
      setIsPanningXAxis(true);
      scheduleXAxisPanRedraw({ min, max });
      event.preventDefault();
    };

    const finishXAxisPan = (event: PointerEvent) => {
      if (xPanPointerId !== event.pointerId) return;
      flushXAxisPanRedraw();
      if (plot?.over.hasPointerCapture(event.pointerId)) {
        plot.over.releasePointerCapture(event.pointerId);
      }
      xPanPointerId = null;
      setIsPanningXAxis(false);
    };

    const finishMeasurementPointer = (event: PointerEvent) => {
      if (measurementPointerId !== event.pointerId) return;
      if (plot?.over.hasPointerCapture(event.pointerId)) {
        plot.over.releasePointerCapture(event.pointerId);
      }
      measurementPointerId = null;
      draggingMeasurementCursor = null;
      setIsDraggingXMeasurementCursor(false);
      setIsHoveringMeasurementCursor(getMeasurementCursorAtPointer(event) !== null);
    };

    const handleMeasurementPointerLeave = () => {
      if (measurementPointerId === null) setIsHoveringMeasurementCursor(false);
    };

    const closeMenus = (event: MouseEvent) => {
      const target = event.target as Node;
      if (!timeMenuRef?.contains(target)) setIsTimeMenuOpen(false);
      if (!viewMenuRef?.contains(target)) setIsViewMenuOpen(false);
      if (!measurementMenuRef?.contains(target)) setIsMeasurementMenuOpen(false);
    };
    const onMenuKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setIsTimeMenuOpen(false);
        setIsViewMenuOpen(false);
        setIsMeasurementMenuOpen(false);
      }
    };
    const flushXAxisPanRedraw = () => {
      if (xPanRedrawFrame !== undefined) cancelAnimationFrame(xPanRedrawFrame);
      xPanRedrawFrame = undefined;
      const range = pendingXAxisPanRange;
      pendingXAxisPanRange = null;
      if (range && plot) setPlotWindow(range, historyForView(), visibleSignals());
    };
    const scheduleXAxisPanRedraw = (range: { min: number; max: number }) => {
      pendingXAxisPanRange = range;
      if (xPanRedrawFrame !== undefined) return;
      xPanRedrawFrame = requestAnimationFrame(() => {
        xPanRedrawFrame = undefined;
        const nextRange = pendingXAxisPanRange;
        pendingXAxisPanRange = null;
        if (nextRange && plot) {
          setPlotWindow(nextRange, historyForView(), visibleSignals());
        }
      });
    };
    plotStageRef.addEventListener('wheel', handleWheelZoom, { passive: false });
    plotStageRef.addEventListener('pointerdown', handleXAxisPointerDown);
    plotStageRef.addEventListener('pointerdown', handleYAxisPointerDown);
    plotStageRef.addEventListener('pointermove', handleXAxisPointerMove);
    plotStageRef.addEventListener('pointermove', handleYAxisPointerMove);
    plotStageRef.addEventListener('pointerleave', handleMeasurementPointerLeave);
    plotStageRef.addEventListener('pointerup', finishXAxisPan);
    plotStageRef.addEventListener('pointerup', finishMeasurementPointer);
    plotStageRef.addEventListener('pointerup', finishYAxisPan);
    plotStageRef.addEventListener('pointercancel', finishXAxisPan);
    plotStageRef.addEventListener('pointercancel', finishMeasurementPointer);
    plotStageRef.addEventListener('pointercancel', finishYAxisPan);
    document.addEventListener('mousedown', closeMenus);
    document.addEventListener('keydown', onMenuKeyDown);

    createEffect(() => {
      const sigs = visibleSignals();
      untrack(() => {
        const history = historyForView();
        xAxisFollowSpan = DEFAULT_X_AXIS_WINDOW_SECONDS;
        const initialRange = getFollowRange(history, xAxisFollowSpan, sigs)
          ?? { min: 0, max: DEFAULT_X_AXIS_WINDOW_SECONDS };
        const initialData = buildChartData(
          history,
          sigs,
          initialRange,
          containerRef.clientWidth,
        );
        const autoFitEnabled = yAxisAutoFit();
        clearPlot();
        xAxisIncrement = 0;
        setXAxisUnit('');
        setXAxisContext((previous) => previous.text ? { text: '', left: 0, top: 0 } : previous);
        setXAxisFollowingLatest(true);
        setIsPanningXAxis(false);
        setCursorCoordinates({
          timestamp: null,
          value: null,
          enumDescription: null,
          sampleAgeSeconds: null,
        });
        if (sigs.length > 0) {
          plot = new uPlot(buildOpts(sigs), initialData, containerRef);
          plot.setScale('x', initialRange);
          initializeYAxisRanges(plot, sigs);
          if (autoFitEnabled) autoFitYRanges(plot, sigs);
          else freezeYRanges(plot, sigs);
          drawSeriesWindow(plot, history, sigs, initialRange);
        }
      });
    });

    createEffect(() => {
      const paused = viewPaused();
      const history = historyForView();
      const signals = visibleSignals();
      const activePlot = plot;
      const followingLatest = untrack(xAxisFollowingLatest);
      if (!activePlot || paused) return;

      untrack(() => {
        const previousRange = activeXAxisRange ?? {
          min: activePlot.scales.x.min ?? 0,
          max: activePlot.scales.x.max ?? DEFAULT_X_AXIS_WINDOW_SECONDS,
        };
        const bounds = getChartDataBounds(history, signals);
        const range = followingLatest && bounds
          ? getFollowRangeFromBounds(bounds, xAxisFollowSpan)
          : previousRange;

        const { added, reset } = getAddedChartPoints(history, signals);
        const rangeChanged = range.min !== previousRange.min
          || range.max !== previousRange.max;
        const requiresScaleSync = reset
          || range.min < previousRange.min
          || Math.abs(
            (range.max - range.min) - (previousRange.max - previousRange.min),
          ) > 1e-6;
        activeXAxisRange = range;
        if (requiresScaleSync) {
          activePlot.setScale('x', range);
        }
        const yExpanded = expandYAxisForNewPoints(activePlot, signals, added, range);
        drawSeriesIncrement(
          activePlot,
          history,
          signals,
          range,
          added,
          reset || yExpanded || (rangeChanged && !followingLatest),
        );
      });
    });

    const onResize = schedulePlotResize;
    const resizeObserver = new ResizeObserver(onResize);
    resizeObserver.observe(containerRef);
    resizeObserver.observe(plotStageRef);
    window.addEventListener('resize', onResize);
    onCleanup(() => {
      resizeObserver.disconnect();
      yAxisResizeCleanup?.();
      if (plotResizeFrame !== undefined) cancelAnimationFrame(plotResizeFrame);
      if (plotRedrawFrame !== undefined) cancelAnimationFrame(plotRedrawFrame);
      if (yAxisRedrawFrame !== undefined) cancelAnimationFrame(yAxisRedrawFrame);
      if (xPanRedrawFrame !== undefined) cancelAnimationFrame(xPanRedrawFrame);
      pendingXAxisPanRange = null;
      window.removeEventListener('resize', onResize);
      plotStageRef.removeEventListener('wheel', handleWheelZoom);
      plotStageRef.removeEventListener('pointerdown', handleXAxisPointerDown);
      plotStageRef.removeEventListener('pointerdown', handleYAxisPointerDown);
      plotStageRef.removeEventListener('pointermove', handleXAxisPointerMove);
      plotStageRef.removeEventListener('pointermove', handleYAxisPointerMove);
      plotStageRef.removeEventListener('pointerleave', handleMeasurementPointerLeave);
      plotStageRef.removeEventListener('pointerup', finishXAxisPan);
      plotStageRef.removeEventListener('pointerup', finishMeasurementPointer);
      plotStageRef.removeEventListener('pointerup', finishYAxisPan);
      plotStageRef.removeEventListener('pointercancel', finishXAxisPan);
      plotStageRef.removeEventListener('pointercancel', finishMeasurementPointer);
      plotStageRef.removeEventListener('pointercancel', finishYAxisPan);
      document.removeEventListener('mousedown', closeMenus);
      document.removeEventListener('keydown', onMenuKeyDown);
      clearPlot();
      seriesCanvas = null;
      seriesCanvasContext = null;
      cursorPointCanvas = null;
      cursorPointContext = null;
      xAxisViewport?.remove();
      xAxisViewport = null;
      xAxisCanvas = null;
      xAxisCanvasContext = null;
      activeXAxisRange = null;
      canvasOffset = 0;
      canvasViewportWidth = 0;
      renderedSeriesRange = null;
      renderedHistoryState.clear();
      lastSampleMarkerTimestamps.clear();
    });
  });

  return (
    <div class="signal-chart">
      {/* ---- 工具栏 ---- */}
      <div class="signal-chart__toolbar">
        <button class="signal-chart__tool-btn" onClick={() => setShowAddDialog(true)} title="添加信号">
          <Plus size={15} strokeWidth={2} />
        </button>
        <button
          class="signal-chart__tool-btn"
          disabled={!selectedKey()}
          onClick={handleRemoveSelected}
          title="移除选中信号"
        >
          <X size={15} strokeWidth={2} />
        </button>
        <button
          class="signal-chart__tool-btn"
          disabled={props.signals.length === 0}
          onClick={props.onClearSignals}
          title="清空信号列表"
        >
          <Trash2 size={14} strokeWidth={2} />
        </button>

        <div class="signal-chart__tool-separator" />

        <button
          class="signal-chart__tool-btn"
          disabled={selectedSignalIndex() <= 0}
          onClick={() => moveSelectedSignal(-1)}
          title="上移"
        >
          <ArrowUp size={14} strokeWidth={2} />
        </button>
        <button
          class="signal-chart__tool-btn"
          disabled={selectedSignalIndex() < 0 || selectedSignalIndex() >= props.signals.length - 1}
          onClick={() => moveSelectedSignal(1)}
          title="下移"
        >
          <ArrowDown size={14} strokeWidth={2} />
        </button>

        <button
          class="signal-chart__tool-btn"
          classList={{ 'signal-chart__tool-btn--active': sidebarVisible() }}
          onClick={toggleSidebar}
          title={sidebarVisible() ? '隐藏侧栏' : '显示侧栏'}
        >
          <PanelLeft size={14} strokeWidth={2} />
        </button>

        <button
          class="signal-chart__tool-btn"
          classList={{ 'signal-chart__tool-btn--active': gridEnabled() }}
          onClick={toggleGrid}
          title={gridEnabled() ? '隐藏网格' : '显示网格'}
          aria-label={gridEnabled() ? '隐藏网格' : '显示网格'}
          aria-pressed={gridEnabled()}
        >
          <Grid3X3 size={14} strokeWidth={2} />
        </button>

        <button
          class="signal-chart__tool-btn"
          classList={{ 'signal-chart__tool-btn--active': sampleMarkersEnabled() }}
          onClick={toggleSampleMarkers}
          title={sampleMarkersEnabled() ? '隐藏采样点' : '显示采样点'}
          aria-label={sampleMarkersEnabled() ? '隐藏采样点' : '显示采样点'}
          aria-pressed={sampleMarkersEnabled()}
        >
          <ChartScatter size={14} strokeWidth={2} />
        </button>

        <div ref={measurementMenuRef} class="signal-chart__time-control">
          <button
            class="signal-chart__tool-btn signal-chart__time-button"
            classList={{
              'signal-chart__tool-btn--active':
                xMeasurementMode() !== null || isMeasurementMenuOpen(),
            }}
            title="X 轴测量游标"
            aria-label="X 轴测量游标"
            aria-haspopup="menu"
            aria-expanded={isMeasurementMenuOpen()}
            onClick={() => setIsMeasurementMenuOpen((open) => !open)}
          >
            <RulerDimensionLine size={14} strokeWidth={2} />
            {isMeasurementMenuOpen() ? <ChevronUp size={12} /> : <ChevronDown size={12} />}
          </button>
          <Show when={isMeasurementMenuOpen()}>
            <div class="signal-chart__time-menu" role="menu" aria-label="X 轴测量游标">
              <For each={[
                { value: 'time' as const, label: '时间游标（读取信号值）' },
                { value: 'delta-time' as const, label: '时间差测量（Δt）' },
                { value: null as XMeasurementMode, label: '关闭测量游标' },
              ]}>
                {(option) => (
                  <button
                    class="signal-chart__time-menu-item"
                    classList={{
                      'signal-chart__time-menu-item--selected':
                        xMeasurementMode() === option.value,
                    }}
                    role="menuitemradio"
                    aria-checked={xMeasurementMode() === option.value}
                    onClick={() => selectXMeasurementMode(option.value)}
                  >
                    <span class="signal-chart__time-menu-check">
                      {xMeasurementMode() === option.value && <Check size={12} />}
                    </span>
                    <span>{option.label}</span>
                  </button>
                )}
              </For>
            </div>
          </Show>
        </div>

        <button
          class="signal-chart__tool-btn"
          classList={{ 'signal-chart__tool-btn--active': yAxisAutoFit() }}
          onClick={toggleYAxisAutoFit}
          title={
            yAxisAutoFit()
              ? hasManualYOverrides() ? 'Y 轴自适应: 开（含手动量程）' : 'Y 轴自适应: 开'
              : 'Y 轴自适应: 关'
          }
          aria-label="Y 轴自适应"
          aria-pressed={yAxisAutoFit()}
        >
          <Scaling size={14} strokeWidth={2} />
        </button>

        <button
          class="signal-chart__tool-btn"
          classList={{ 'signal-chart__tool-btn--active': viewPaused() }}
          onClick={toggleViewPaused}
          title={viewPaused() ? '恢复实时并回到最新' : '暂停曲线视图'}
          aria-label={viewPaused() ? '恢复实时并回到最新' : '暂停曲线视图'}
          aria-pressed={viewPaused()}
        >
          {viewPaused() ? <Play size={14} strokeWidth={2} /> : <Pause size={14} strokeWidth={2} />}
        </button>

        <div ref={viewMenuRef} class="signal-chart__time-control">
          <button
            class="signal-chart__tool-btn signal-chart__time-button"
            classList={{ 'signal-chart__tool-btn--active': isViewMenuOpen() }}
            title="视图模式"
            aria-label="视图模式"
            aria-haspopup="menu"
            aria-expanded={isViewMenuOpen()}
            onClick={() => setIsViewMenuOpen((open) => !open)}
          >
            <PanelsTopLeft size={14} strokeWidth={2} />
            {isViewMenuOpen() ? <ChevronUp size={12} /> : <ChevronDown size={12} />}
          </button>
          <Show when={isViewMenuOpen()}>
            <div class="signal-chart__time-menu" role="menu" aria-label="信号图视图模式">
              <For each={[
                { value: 'overlay' as const, label: '叠加视图' },
                { value: 'stacked' as const, label: '信号分轨' },
              ]}>
                {(option) => (
                  <button
                    class="signal-chart__time-menu-item"
                    classList={{ 'signal-chart__time-menu-item--selected': viewMode() === option.value }}
                    role="menuitemradio"
                    aria-checked={viewMode() === option.value}
                    onClick={() => selectViewMode(option.value)}
                  >
                    <span class="signal-chart__time-menu-check">
                      {viewMode() === option.value && <Check size={12} />}
                    </span>
                    <span>{option.label}</span>
                  </button>
                )}
              </For>
            </div>
          </Show>
        </div>

        <div ref={timeMenuRef} class="signal-chart__time-control">
          <button
            class="signal-chart__tool-btn signal-chart__time-button"
            classList={{ 'signal-chart__tool-btn--active': isTimeMenuOpen() }}
            title="X 轴时间显示格式"
            aria-label="X 轴时间显示格式"
            aria-haspopup="menu"
            aria-expanded={isTimeMenuOpen()}
            onClick={() => setIsTimeMenuOpen((open) => !open)}
          >
            <ListClock size={14} strokeWidth={2} />
            {isTimeMenuOpen() ? <ChevronUp size={12} /> : <ChevronDown size={12} />}
          </button>
          <Show when={isTimeMenuOpen()}>
            <div class="signal-chart__time-menu" role="menu" aria-label="X 轴时间格式">
              <For each={[
                { value: 'relative-seconds' as const, label: '相对时间（秒）' },
                { value: 'relative-days' as const, label: '相对时间（日:时:分:秒）' },
                { value: 'absolute' as const, label: '绝对时间' },
              ]}>
                {(option) => (
                  <button
                    class="signal-chart__time-menu-item"
                    classList={{ 'signal-chart__time-menu-item--selected': timeFormat() === option.value }}
                    role="menuitemradio"
                    aria-checked={timeFormat() === option.value}
                    onClick={() => handleTimeFormatSelect(option.value)}
                  >
                    <span class="signal-chart__time-menu-check">
                      {timeFormat() === option.value && <Check size={12} />}
                    </span>
                    <span>{option.label}</span>
                  </button>
                )}
              </For>
            </div>
          </Show>
        </div>

        <button
          class="signal-chart__tool-btn"
          title="信号图设置"
          aria-label="信号图设置"
          onClick={() => setShowSettings(true)}
        >
          <Settings size={14} strokeWidth={2} />
        </button>
      </div>

      <Show when={props.cacheWarning}>
        {(warning) => <div class="signal-chart__cache-warning" role="status">{warning()}</div>}
      </Show>

      {/* ---- 内容区：侧栏 + 拖拽分隔条 + 图形区 ---- */}
      <div class="signal-chart__content">
        <Show when={sidebarVisible()}>
          <div class="signal-chart__sidebar" style={{ width: sidebarWidth() + 'px' }}>
            <div class="signal-chart__sidebar-header">
              <span>信号</span>
              <span class="signal-chart__sidebar-count">{props.signals.length}</span>
            </div>
            <div class="signal-chart__sidebar-list">
              <For each={props.signals}>
                {(s) => {
                  const key = chartSignalKey(s);
                  const hidden = !s.visible;
                  const isSelected = key === selectedKey();
                  const color = signalColorMap().get(key);
                  const hasRange = s.min != null && s.max != null;
                  return (
                    <div
                      class="signal-chart__sig-row"
                      classList={{
                        'signal-chart__sig-row--selected': isSelected,
                        'signal-chart__sig-row--hidden': hidden,
                      }}
                      onClick={() => handleSelect(key)}
                    >
                      <div class="signal-chart__sig-row-top">
                        <span
                          class="signal-chart__sig-dot"
                          style={{ color, opacity: hidden ? 0.35 : 1 }}
                        >
                          <Circle size={12} fill="currentColor" stroke="none" />
                        </span>
                        <span class="signal-chart__sig-name" title={s.signalName}>{s.signalName}</span>
                        <span class="signal-chart__sig-canid">
                          CAN {s.busId + 1} · {formatHex(s.canId)}
                        </span>
                        <button
                          class="signal-chart__sig-eye"
                          onClick={(e) => toggleVisibility(e, key)}
                          title={hidden ? '显示曲线' : '隐藏曲线'}
                        >
                          {hidden ? <EyeOff size={12} /> : <Eye size={12} />}
                        </button>
                      </div>
                      <div class="signal-chart__sig-row-bottom">
                        <span class="signal-chart__sig-value">
                          {sidebarValues().get(key)?.value.toFixed(3) ?? '\u2014'}
                        </span>
                        <span class="signal-chart__sig-unit">{s.unit || ''}</span>
                        <Show when={xMeasurementMode() === 'time' && timeCursorTimestamp() != null}>
                          <span
                            class="signal-chart__sig-range"
                            title={sidebarValues().has(key)
                              ? `游标时刻前最近采样: ${formatXAxisValue(sidebarValues().get(key)!.timestamp)}`
                              : '游标时刻前没有采样'}
                          >
                            游标值
                          </span>
                        </Show>
                        {hasRange && (
                          <span class="signal-chart__sig-range">[{s.min} .. {s.max}]</span>
                        )}
                      </div>
                    </div>
                  );
                }}
              </For>
            </div>
          </div>

          <div ref={splitterRef} class="signal-chart__splitter" onMouseDown={onSplitterDown} />
        </Show>

        <div
          ref={plotStageRef}
          class="signal-chart__plot-stage"
          classList={{
            'signal-chart__plot-stage--panning': isPanningXAxis(),
            'signal-chart__plot-stage--stacked': viewMode() === 'stacked',
            'signal-chart__plot-stage--measuring': xMeasurementMode() !== null,
            'signal-chart__plot-stage--measurement-handle': isHoveringMeasurementCursor(),
            'signal-chart__plot-stage--measurement-dragging': isDraggingXMeasurementCursor(),
          }}
        >
          <div
            ref={containerRef}
            class="signal-chart__plot"
            style={{ height: viewMode() === 'stacked' ? `${getPlotContentHeight()}px` : '100%' }}
          >
            <Show when={xAxisContext().text}>
              {(context) => (
                <div
                  class="signal-chart__x-axis-context"
                  style={{
                    left: `${xAxisContext().left}px`,
                    top: `${xAxisContext().top}px`,
                    'z-index': '4',
                  }}
                >
                  {context()}
                </div>
              )}
            </Show>
            <Show when={xAxisUnit()}>
              {(unit) => (
                <div
                  class="signal-chart__x-axis-unit"
                  style={{
                    right: '4px',
                    top: `${xAxisContext().top}px`,
                    'z-index': '4',
                  }}
                  aria-label={`横轴时间单位 ${unit()}`}
                >
                  {unit()}
                </div>
              )}
            </Show>
            <Show when={gridEnabled() && viewMode() === 'overlay' && primaryAxisSignal()}>
              {(signal) => (
                <div class="signal-chart__grid-overlay" aria-hidden="true">
                  <For each={axisTicks(signal())}>
                    {(tick) => (
                      <div
                        class="signal-chart__grid-line"
                        style={{ top: `${plotArea().top + tick.position}px` }}
                      />
                    )}
                  </For>
                </div>
              )}
            </Show>
          </div>
          <Show when={axisSignals().length > 0}>
            <>
              <div
                class="signal-chart__splitter"
                onMouseDown={onYAxisSplitterDown}
                role="separator"
                aria-orientation="vertical"
                aria-label="调整 Y 轴区域宽度"
              />
              <div
                ref={axisViewportRef}
                class="signal-chart__y-axis-viewport"
                style={{
                  width: `${getYAxisViewportWidth()}px`,
                  height: viewMode() === 'stacked' ? `${getPlotContentHeight()}px` : '100%',
                }}
                aria-label="信号 Y 轴"
              >
                <div
                  class="signal-chart__y-axis-content"
                  classList={{ 'signal-chart__y-axis-content--stacked': viewMode() === 'stacked' }}
                  style={{ width: `${getYAxisContentWidth()}px` }}
                >
                  <Show when={viewMode() === 'stacked'}>
                    <div
                      class="signal-chart__y-axis-top-spacer"
                      style={{ height: `${plotArea().top}px` }}
                    />
                  </Show>
                  <For each={axisDisplaySignals()}>
                    {(signal, index) => {
                      const key = chartSignalKey(signal);
                      const color = signalColorMap().get(key) ?? '#888';
                      return (
                        <div
                          class="signal-chart__y-axis-column"
                          classList={{
                            'signal-chart__y-axis-column--primary': index() === 0,
                            'signal-chart__y-axis-column--draggable': !yAxisAutoFit() || viewPaused(),
                            'signal-chart__y-axis-column--stacked': viewMode() === 'stacked',
                          }}
                          data-signal-key={key}
                          style={{
                            color,
                            width: `${viewMode() === 'stacked'
                              ? getYAxisContentWidth()
                              : axisColumnWidths()[index()] ?? 64}px`,
                            height: viewMode() === 'stacked'
                              ? `${getSignalLaneHeight()}px`
                              : '100%',
                          }}
                          title={`CAN ${signal.busId + 1} ${signal.signalName}（拖动平移，滚轮缩放 Y 轴）`}
                        >
                          <div
                            class="signal-chart__y-axis-track"
                            style={{
                              top: viewMode() === 'stacked' ? '0px' : `${plotArea().top}px`,
                              height: viewMode() === 'stacked'
                                ? `${getSignalLaneHeight()}px`
                                : `${plotArea().height}px`,
                              'border-color': color,
                            }}
                          >
                            <For each={axisTicks(signal)}>
                              {(tick) => (
                                <span
                                  class="signal-chart__y-axis-tick"
                                  style={{ top: `${tick.position}px` }}
                                  title={tick.title}
                                >
                                  {tick.value}
                                </span>
                              )}
                            </For>
                            <span class="signal-chart__y-axis-name">{signal.signalName}</span>
                          </div>
                        </div>
                      );
                    }}
                  </For>
                </div>
              </div>
            </>
          </Show>
        </div>
      </div>

      {/* ---- 底部状态栏 ---- */}
      <div class="signal-chart__statusbar">
        <div class="signal-chart__statusbar-left">
          <div class="signal-chart__status-item">
            <span class="signal-chart__status-label">X:</span>
            <span class="signal-chart__status-value">
              {statusBarCoordinates().timestamp != null
                ? formatXAxisValue(statusBarCoordinates().timestamp!)
                : '\u2014'}
            </span>
          </div>
          <div class="signal-chart__status-divider" />
          <div class="signal-chart__status-item">
            <span class="signal-chart__status-label">信号值:</span>
            {selectedSignal() ? (
              <>
                <span
                  class="signal-chart__status-label signal-chart__status-signal"
                  style={{ color: signalColorMap().get(chartSignalKey(selectedSignal()!)) }}
                  title={`CAN ${selectedSignal()!.busId + 1} ${selectedSignal()!.signalName}`}
                >
                  CAN {selectedSignal()!.busId + 1} {selectedSignal()!.signalName}
                </span>
                <span class="signal-chart__status-value">
                  {formatStatusSignalValue()}
                </span>
              </>
            ) : (
              <span class="signal-chart__status-label">请先选择信号</span>
            )}
          </div>
        </div>
        <div class="signal-chart__statusbar-right">
          <div class="signal-chart__status-item">
            <span class="signal-chart__status-label">数据点:</span>
            <span class="signal-chart__status-value">{formatCount(dataPointCount())}</span>
          </div>
        </div>
      </div>

      <Show when={showAddDialog()}>
        <AddSignalDialog
          dbcBindings={props.dbcBindings}
          existingSignals={props.signals}
          onConfirm={(signals) => {
            props.onAddSignals(signals);
            setShowAddDialog(false);
          }}
          onApply={(signals) => {
            props.onAddSignals(signals);
          }}
          onCancel={() => setShowAddDialog(false)}
        />
      </Show>

      <Show when={showSettings()}>
        <SignalChartSettingsDialog
          snapToSamples={snapToSamples()}
          onApply={applySnapToSamples}
          onClose={() => setShowSettings(false)}
        />
      </Show>
    </div>
  );
};

export default SignalChart;