import { primaryPressed } from './platform';
import { useCallback, useEffect, useRef, useState, type PointerEvent } from 'react';
import { convertFileSrc } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { listen } from '@tauri-apps/api/event';
import { X, Minus, Plus, Maximize2, Copy, Image as ImageIcon } from 'lucide-react';
import { ipc } from './ipc';
import { type Item, isLongImage, imageScale } from './model';

type Mode = 'width' | 'fit' | 'custom';
export function ImageViewer({ initialId }: { initialId: string }) {
  const [item, setItem] = useState<Item | null>(null);
  const [error, setError] = useState('');
  const [mode, setMode] = useState<Mode>('fit');
  const [manualScale, setManualScale] = useState(1);
  const [natural, setNatural] = useState({ width: 0, height: 0 });
  const [viewport, setViewport] = useState({ width: 1000, height: 700 });
  const [scroll, setScroll] = useState({ top: 0, height: 1 });
  const canvas = useRef<HTMLDivElement>(null);
  const overview = useRef<HTMLDivElement>(null);
  const width = item?.width || natural.width;
  const height = item?.height || natural.height;
  const long = isLongImage({ width, height });
  const scale = mode === 'custom' ? manualScale : imageScale(mode, width, height, viewport.width, viewport.height);
  const source = item?.path ? convertFileSrc(item.path) : undefined;
  const reset = useCallback((next: Item) => {
    setItem(next); setNatural({ width: 0, height: 0 }); setError('');
    setMode(isLongImage(next) ? 'width' : 'fit');
    requestAnimationFrame(() => { if (canvas.current) { canvas.current.scrollTop = 0; canvas.current.scrollLeft = 0; } });
  }, []);
  const close = useCallback(() => { void getCurrentWindow().close().catch(error => setError(String(error))); }, []);

  useEffect(() => {
    document.documentElement.classList.add('viewer-page');
    let cancelled = false;
    let stop: (() => void) | undefined;
    void (async () => {
      stop = await listen<Item>('viewer-item-changed', event => reset(event.payload));
      if (cancelled) { stop(); return; }
      const first = await ipc('get_item', { id: initialId });
      if (!cancelled) reset(first);
    })().catch(error => setError(String(error)));
    return () => { cancelled = true; stop?.(); };
  }, [initialId, reset]);
  useEffect(() => {
    const element = canvas.current;
    if (!element) return;
    const resize = new ResizeObserver(() => {
      setViewport({ width: element.clientWidth, height: element.clientHeight });
      setScroll({ top: element.scrollTop, height: element.scrollHeight });
    });
    resize.observe(element); return () => resize.disconnect();
  }, []);
  useEffect(() => {
    const id = requestAnimationFrame(() => {
      const element = canvas.current;
      if (element) setScroll({ top: element.scrollTop, height: element.scrollHeight });
    });
    return () => cancelAnimationFrame(id);
  }, [scale, height, viewport.height]);
  const zoom = useCallback((requested: number) => {
    const next = Math.max(0.05, Math.min(5, requested));
    const element = canvas.current;
    const centerY = element ? (element.scrollTop + element.clientHeight / 2 - 32) / scale : 0;
    const centerX = element ? (element.scrollLeft + element.clientWidth / 2 - 40) / scale : 0;
    setManualScale(next); setMode('custom');
    requestAnimationFrame(() => {
      if (element) { element.scrollTop = centerY * next - element.clientHeight / 2 + 32; element.scrollLeft = centerX * next - element.clientWidth / 2 + 40; }
    });
  }, [scale]);
  useEffect(() => {
    const element = canvas.current;
    if (!element) return;
    const wheel = (event: WheelEvent) => {
      if (!primaryPressed(event)) return;
      event.preventDefault(); zoom(scale * Math.exp(-event.deltaY * 0.002));
    };
    element.addEventListener('wheel', wheel, { passive: false });
    return () => element.removeEventListener('wheel', wheel);
  }, [zoom, scale]);
  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if (event.key === 'Escape') close();
      if (primaryPressed(event) && ['+', '=', '-'].includes(event.key)) { event.preventDefault(); zoom(scale * (event.key === '-' ? 1 / 1.2 : 1.2)); }
    };
    window.addEventListener('keydown', key); return () => window.removeEventListener('keydown', key);
  }, [close, zoom, scale]);

  const fit = (next: 'width' | 'fit') => {
    setMode(next);
    requestAnimationFrame(() => { if (canvas.current) { canvas.current.scrollTop = 0; canvas.current.scrollLeft = 0; } });
  };
  const navigate = (event: PointerEvent<HTMLDivElement>) => {
    if (!canvas.current || !overview.current) return;
    const rect = overview.current.getBoundingClientRect();
    canvas.current.scrollTop = (event.clientY - rect.top) / rect.height * canvas.current.scrollHeight - canvas.current.clientHeight / 2;
  };
  const portion = Math.min(1, viewport.height / scroll.height);
  return <section className="image-viewer">
    <header className="viewer-toolbar" data-tauri-drag-region>
      <div className="viewer-title" data-tauri-drag-region><ImageIcon /><span data-tauri-drag-region>{item?.title || item?.name || '图片'}</span></div>
      <div className="viewer-tools">
        <button className={mode === 'width' ? 'active' : ''} onClick={() => fit('width')}>按宽</button>
        <button className={mode === 'fit' ? 'active' : ''} onClick={() => fit('fit')}>全图</button>
        <span className="toolbar-divider" />
        <button className="zoom-label" title="原始大小" aria-label="原始大小" onClick={() => zoom(1)}>{Math.round(scale * 100)}%</button>
        <button title="缩小" aria-label="缩小" onClick={() => zoom(scale / 1.2)}><Minus /></button>
        <button title="放大" aria-label="放大" onClick={() => zoom(scale * 1.2)}><Plus /></button>
        <button title="复制图片" aria-label="复制图片" onClick={() => { if (item) void ipc('copy_item', { id: item.id }).catch(error => setError(String(error))); }}><Copy /></button>
        <span className="toolbar-divider" />
        <button title="最大化" aria-label="最大化" onClick={() => { void getCurrentWindow().toggleMaximize(); }}><Maximize2 /></button>
        <button className="viewer-close" title="关闭预览" aria-label="关闭预览" onClick={close}><X /></button>
      </div>
    </header>
    <div className="viewer-canvas" ref={canvas} onScroll={event => setScroll({ top: event.currentTarget.scrollTop, height: event.currentTarget.scrollHeight })}>
      {error ? <div className="viewer-error" role="alert">{error}</div> : source && <div className={`image-stage ${mode === 'fit' ? 'fit-image' : ''}`} style={{ minWidth: width * scale + 112, minHeight: height * scale + 64 }}>
        <img className="viewer-image" src={source} alt={item?.name} draggable={false} decoding="async" style={width ? { width: width * scale, height: height * scale } : undefined}
          onLoad={event => {
            const image = event.currentTarget;
            setNatural({ width: image.naturalWidth, height: image.naturalHeight });
            if (!item?.width) setMode(isLongImage({ width: image.naturalWidth, height: image.naturalHeight }) ? 'width' : 'fit');
          }} onError={() => setError('图片无法读取')} />
      </div>}
    </div>
    {long && source && !error && <div className="image-overview" ref={overview} role="slider" aria-label="长图导航" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(scroll.top / Math.max(1, scroll.height - viewport.height) * 100)} tabIndex={0}
      onPointerDown={event => { event.currentTarget.setPointerCapture(event.pointerId); navigate(event); }} onPointerMove={event => { if (event.buttons === 1) navigate(event); }}
      onKeyDown={event => { if (canvas.current && ['ArrowDown', 'ArrowUp'].includes(event.key)) { event.preventDefault(); canvas.current.scrollTop += event.key === 'ArrowDown' ? viewport.height * 0.7 : -viewport.height * 0.7; } }}>
      <img src={source} alt="" draggable={false} />
      <span className="overview-viewport" style={{ top: `${scroll.top / scroll.height * 100}%`, height: `${Math.max(1.5, portion * 100)}%` }} />
    </div>}
  </section>;
}
