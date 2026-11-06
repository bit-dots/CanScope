import { Component, JSX, createSignal, onCleanup, onMount } from 'solid-js';
import { Portal } from 'solid-js/web';
import { X } from 'lucide-solid';
import './PanelSettingsWindow.css';

interface PanelSettingsWindowProps {
  title: string;
  titleIcon?: JSX.Element;
  defaultWidth: number;
  defaultHeight: number;
  minWidth: number;
  minHeight: number;
  onClose: () => void;
  onEscape?: () => void;
  children: JSX.Element;
}

type WindowRect = { x: number; y: number; width: number; height: number };
type ResizeDirection = 'n' | 's' | 'e' | 'w' | 'nw' | 'ne' | 'sw' | 'se';

const PanelSettingsWindow: Component<PanelSettingsWindowProps> = (props) => {
  const [rect, setRect] = createSignal<WindowRect>({
    x: 0,
    y: 0,
    width: props.defaultWidth,
    height: props.defaultHeight,
  });
  let stopPointerTracking: (() => void) | null = null;

  const clampRect = (next: WindowRect): WindowRect => {
    const maxWidth = Math.max(1, window.innerWidth - 24);
    const maxHeight = Math.max(1, window.innerHeight - 24);
    const width = Math.min(maxWidth, Math.max(Math.min(props.minWidth, maxWidth), next.width));
    const height = Math.min(maxHeight, Math.max(Math.min(props.minHeight, maxHeight), next.height));
    return {
      x: Math.max(12, Math.min(next.x, window.innerWidth - width - 12)),
      y: Math.max(12, Math.min(next.y, window.innerHeight - height - 12)),
      width,
      height,
    };
  };

  onMount(() => {
    setRect(clampRect({
      ...rect(),
      x: (window.innerWidth - rect().width) / 2,
      y: (window.innerHeight - rect().height) / 2,
    }));

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        (props.onEscape ?? props.onClose)();
      }
    };
    const onWindowResize = () => setRect(clampRect(rect()));
    window.addEventListener('keydown', onKeyDown);
    window.addEventListener('resize', onWindowResize);
    onCleanup(() => {
      stopPointerTracking?.();
      window.removeEventListener('keydown', onKeyDown);
      window.removeEventListener('resize', onWindowResize);
    });
  });

  const startDrag = (event: MouseEvent) => {
    if (event.button !== 0 || (event.target as HTMLElement).closest('button')) return;
    event.preventDefault();
    const start = rect();
    const startX = event.clientX;
    const startY = event.clientY;

    const onMove = (moveEvent: MouseEvent) => {
      setRect(clampRect({
        ...start,
        x: start.x + moveEvent.clientX - startX,
        y: start.y + moveEvent.clientY - startY,
      }));
    };
    const onUp = () => {
      stopPointerTracking?.();
    };

    document.body.style.cursor = 'grabbing';
    document.body.style.userSelect = 'none';
    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
    stopPointerTracking = () => {
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
      document.body.style.cursor = '';
      document.body.style.userSelect = '';
      stopPointerTracking = null;
    };
  };

  const startResize = (event: MouseEvent, direction: ResizeDirection) => {
    event.preventDefault();
    event.stopPropagation();
    const start = rect();
    const startX = event.clientX;
    const startY = event.clientY;
    const onMove = (moveEvent: MouseEvent) => {
      const dx = moveEvent.clientX - startX;
      const dy = moveEvent.clientY - startY;
      let { x, y, width, height } = start;

      if (direction.includes('e')) width = start.width + dx;
      if (direction.includes('s')) height = start.height + dy;
      if (direction.includes('w')) {
        width = start.width - dx;
        x = start.x + dx;
      }
      if (direction.includes('n')) {
        height = start.height - dy;
        y = start.y + dy;
      }

      const minWidth = Math.min(props.minWidth, window.innerWidth - 24);
      const minHeight = Math.min(props.minHeight, window.innerHeight - 24);
      if (width < minWidth) {
        if (direction.includes('w')) x -= minWidth - width;
        width = minWidth;
      }
      if (height < minHeight) {
        if (direction.includes('n')) y -= minHeight - height;
        height = minHeight;
      }
      setRect(clampRect({ x, y, width, height }));
    };
    const onUp = () => {
      stopPointerTracking?.();
    };

    document.body.style.cursor = `${direction}-resize`;
    document.body.style.userSelect = 'none';
    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
    stopPointerTracking = () => {
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
      document.body.style.cursor = '';
      document.body.style.userSelect = '';
      stopPointerTracking = null;
    };
  };

  return (
    <Portal>
      <div class="panel-settings-overlay" onMouseDown={(event) => {
        if (event.target === event.currentTarget) props.onClose();
      }}>
        <section
          class="panel-settings-window"
          style={{
            left: `${rect().x}px`,
            top: `${rect().y}px`,
            width: `${rect().width}px`,
            height: `${rect().height}px`,
          }}
          role="dialog"
          aria-modal="true"
          aria-label={props.title}
        >
          <header
            class="panel-settings-window__titlebar"
            classList={{ 'panel-settings-window__titlebar--with-icon': !!props.titleIcon }}
            onMouseDown={startDrag}
          >
            {props.titleIcon}
            <h2 class="panel-settings-window__title">{props.title}</h2>
            <button
              class="panel-settings-window__close"
              type="button"
              onClick={props.onClose}
              aria-label="关闭"
              title="关闭"
            >
              <X size={15} />
            </button>
          </header>
          {props.children}
          {(['n', 's', 'e', 'w', 'nw', 'ne', 'sw', 'se'] as ResizeDirection[]).map((direction) => (
            <div
              class={`panel-settings-window__resize panel-settings-window__resize--${direction}`}
              onMouseDown={(event) => startResize(event, direction)}
              aria-hidden="true"
            />
          ))}
        </section>
      </div>
    </Portal>
  );
};

export default PanelSettingsWindow;
