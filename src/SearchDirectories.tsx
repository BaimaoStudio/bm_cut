import { isMac } from './platform';
import { useCallback, useEffect, useRef, useState } from 'react';
import { open } from '@tauri-apps/plugin-dialog';
import { ArrowLeft, Folder, FolderPlus, RefreshCw, X } from 'lucide-react';
import { ipc } from './ipc';
import type { SearchRoot } from './quick-search';

interface Props { back: () => void; modal: (open: boolean) => void }
export function SearchDirectories({ back, modal }: Props) {
  const [roots, setRoots] = useState<SearchRoot[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const alive = useRef(true);
  const readVersion = useRef(0);
  const refresh = useCallback(async () => {
    const version = ++readVersion.current;
    try {
      const list = await ipc('search_roots');
      if (alive.current && version === readVersion.current) { setRoots(list); setLoaded(true); }
    } catch (e) { if (alive.current) setError(String(e)); }
  }, []);
  useEffect(() => {
    alive.current = true;
    void refresh();
    const timer = setInterval(refresh, 1500);
    return () => { alive.current = false; clearInterval(timer); };
  }, [refresh]);
  const change = async (action: 'add' | 'remove' | 'rescan', existing?: string) => {
    if (busy) return;
    setBusy(true); setError('');
    try {
      let path = existing;
      if (action === 'add') {
        modal(true);
        try { path = (await open({ directory: true, multiple: false, title: '添加搜索目录' })) ?? undefined; }
        finally { modal(false); }
      }
      if (path) { await ipc('change_search_root', { action, path }); await refresh(); }
    } catch (e) { if (alive.current) setError(String(e)); }
    finally { if (alive.current) setBusy(false); }
  };
  return <section className="qs-directories">
    <header><button className="qs-icon" aria-label="返回搜索" onClick={back}><ArrowLeft/></button><h1>搜索目录</h1>
      <button className="qs-add" disabled={busy} onClick={() => void change('add')}><FolderPlus/>添加目录</button></header>
    <p>添加常用文件夹后，可以按名称搜索其中的文件和子文件夹。</p>
    {error && <div className="qs-error" role="alert">{error}</div>}
    <div className="qs-root-list">{roots.map(root => <div className="qs-root" key={root.path}>
      <Folder/><div><strong title={root.path}>{root.path}</strong><small>{root.status}</small></div>
      <button className="qs-icon" aria-label={'重新索引 ' + root.path} title="重新索引" disabled={busy} onClick={() => void change('rescan', root.path)}><RefreshCw/></button>
      <button className="qs-icon" aria-label={'移除搜索目录 ' + root.path} title="移除搜索目录" disabled={busy} onClick={() => void change('remove', root.path)}><X/></button>
    </div>)}</div>
    {loaded && !roots.length && <div className="qs-empty"><Folder/><span>当前使用 {isMac ? 'Spotlight' : 'Windows 索引'}</span></div>}
  </section>;
}

