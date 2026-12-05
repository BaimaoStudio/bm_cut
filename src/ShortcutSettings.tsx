import { isMac, displayShortcut } from './platform';
import { useEffect, useState, type KeyboardEvent } from 'react';
import { listen } from '@tauri-apps/api/event';
import { RotateCcw } from 'lucide-react';
import { ipc, type Binding } from './ipc';
import type { ShortcutState } from './model';
import { shortcutKey } from './shortcuts';

const defaults: Record<Binding,string> = { drawer: isMac ? 'Ctrl+Alt+Space' : 'Ctrl+左 Alt', search: 'Ctrl+Alt+K' };
const titles = { drawer: '唤出快捷键', search: '快速搜索快捷键' };
export function ShortcutSettings() {
  const [keys, setKeys] = useState<Record<Binding,ShortcutState>>({
    drawer: { shortcut: defaults.drawer, error: null }, search: { shortcut: defaults.search, error: null },
  });
  const [capture, setCapture] = useState<Binding | null>(null);
  const [error, setError] = useState('');
  const update = (target: Binding, value: ShortcutState) => setKeys(old => ({ ...old, [target]: value }));
  useEffect(() => {
    let alive = true;
    const stops: (() => void)[] = [];
    async function subscribe<T>(event: string, handler: (data: T) => void) {
      const stop = await listen<T>(event, data => { if (alive) handler(data.payload); });
      if (alive) stops.push(stop); else stop();
    }
    void (async () => {
      await Promise.all([
        subscribe<ShortcutState>('shortcut-changed', key => update('drawer', key)),
        subscribe<ShortcutState>('search-shortcut-changed', key => update('search', key)),
        subscribe('shortcut-capture-ended', () => { setCapture(null); setError(''); }),
        subscribe<string>('shortcut-record-error', setError),
      ]);
      await Promise.all((['drawer','search'] as const).map(async target => {
        const key = await ipc('get_shortcut', { target });
        if (alive) update(target, key);
      }));
    })().catch(e => { if (alive) setError(String(e)); });
    return () => { alive = false; stops.forEach(stop => stop()); void ipc('set_shortcut_capture', { value: false }); };
  }, []);
  const recording = (target: Binding | null) => {
    setCapture(target); setError('');
    void ipc('set_shortcut_capture', { value: target !== null, target: target ?? undefined }).catch(e => setError(String(e)));
  };
  const save = async (target: Binding, shortcut: string) => {
    try { update(target, await ipc('set_shortcut', { target, shortcut })); recording(null); }
    catch (e) {
      setError(String(e));
      if (capture === target) await ipc('set_shortcut_capture', { value: true, target });
    }
  };
  const record = (event: KeyboardEvent<HTMLButtonElement>, target: Binding) => {
    if (target !== capture) return;
    event.preventDefault(); event.stopPropagation();
    if (event.key === 'Escape') { recording(null); return; }
    if (['Control','Alt','Shift','Meta'].includes(event.key)) return;
    if ((!isMac && event.metaKey) || !(event.ctrlKey || event.altKey || event.metaKey)) { setError(isMac ? '请使用 Control、Option 或 Command 组合键' : '请使用 Ctrl 或 Alt 组合键'); return; }
    const key = shortcutKey(event.nativeEvent);
    if (!key) { setError('可使用字母、数字、空格或功能键'); return; }
    const shortcut = [event.metaKey && 'Cmd',event.ctrlKey && 'Ctrl',event.altKey && 'Alt',event.shiftKey && 'Shift',key].filter(Boolean).join('+');
    void save(target, shortcut);
  };
  return <>{(['drawer','search'] as const).map(target => {
    const resetLabel = target === 'drawer' ? '恢复默认快捷键' : '恢复默认搜索快捷键';
    return <div key={target} className="shortcut-setting"><span>{titles[target]}</span>
      <button className={capture === target ? 'recording' : ''} aria-label={capture === target ? '正在录制快捷键' : '修改' + titles[target]}
        aria-describedby={target === 'drawer' ? 'drawer-shortcut-note' : undefined}
        onClick={() => recording(target)} onBlur={() => { if (capture === target) recording(null); }}
        onKeyDown={e => record(e, target)}>{capture === target ? '请按组合键…' : displayShortcut(keys[target].shortcut)}</button>
      <button className="reset-shortcut" aria-label={resetLabel} title={resetLabel} onClick={() => void save(target, defaults[target])}><RotateCcw/></button>
      {target === 'drawer' && <p className="shortcut-note" id="drawer-shortcut-note">
        {isMac ? '在鼠标所在屏幕展开。同屏再按收起，换屏再按移到该屏。' : keys.drawer.shortcut === defaults.drawer ? '松手后在鼠标所在屏幕展开，在同一屏再按一次收起。' : '在鼠标所在屏幕展开，同屏再按收起。也可轻按 Ctrl + 左 Alt。'}
      </p>}
      {keys[target].error && <small className="shortcut-error" role="alert">{keys[target].error}</small>}
    </div>;
  })}
    {error && <p className="shortcut-error" role="alert">{error}</p>}
  </>;
}

