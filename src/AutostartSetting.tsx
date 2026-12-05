import { useEffect, useState } from 'react';
import { isTauri } from '@tauri-apps/api/core';
import { ipc } from './ipc';

export function AutostartSetting() {
  const [enabled, setEnabled] = useState<boolean | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    if (!isTauri()) return;
    let active = true;
    ipc('get_autostart').then(value => {
      if (active) setEnabled(value);
    }).catch(reason => {
      if (active) setError(String(reason));
    });
    return () => { active = false; };
  }, [attempt]);

  async function toggle() {
    if (enabled === null || saving) return;
    setSaving(true);
    setError('');
    try {
      setEnabled(await ipc('set_autostart', { enabled: !enabled }));
    } catch (reason) {
      setEnabled(null);
      setError(String(reason));
    } finally {
      setSaving(false);
    }
  }

  return <>
    <div className="record-setting">
      <span id="autostart-label" title="登录系统时启动随手台">开机自启</span>
      {!isTauri() ? <small>桌面版可用</small> : enabled !== null ?
        <button className={`record-toggle ${enabled ? 'enabled' : ''}`} role="switch"
          aria-labelledby="autostart-label" aria-checked={enabled} disabled={saving} onClick={toggle}><i/></button>
        : error ? <button onClick={() => { setError(''); setAttempt(n => n + 1); }}>重新读取</button> : <small>读取中…</small>}
    </div>
    {error && <p className="shortcut-error" role="alert">{error}</p>}
  </>;
}
