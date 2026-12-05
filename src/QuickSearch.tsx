import { useCallback, useEffect, useReducer, useRef, useState, type KeyboardEvent } from 'react';
import { convertFileSrc, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { AppWindow, ArrowDown, ArrowUp, Bookmark, CheckSquare, Clock3, CornerDownLeft, File, FileImage, FileText, Folder, FolderSearch, LoaderCircle, Search, Settings2, X } from 'lucide-react';
import { ipc } from './ipc';
import { emptyResults, sourcesFor, updateResults, type ResultKind, type SearchCategory, type SearchHit, type SearchSource } from './quick-search';
import { SearchDirectories } from './SearchDirectories';
import './quick-search.css';

const categories: [SearchCategory, string][] = [['all', '全部'], ['apps', '应用'], ['settings', '设置'], ['shelf', '随手台'], ['files', '文件']];
const kindUI: Record<ResultKind, [typeof File, string, string]> = {
  app: [AppWindow, '应用', '打开'], setting: [Settings2, '设置', '打开'],
  file: [File, '文件', '打开'], folder: [Folder, '文件夹', '打开'],
  attachment: [File, '收集文件', '打开'], text: [FileText, '收集文字', '复制'],
  image: [FileImage, '收集图片', '预览'], todo: [CheckSquare, '待办', '定位'], bookmark: [Bookmark, '收藏', '打开'],
};

function ResultIcon({ hit }: { hit: SearchHit }) {
  const [loaded, setLoaded] = useState(false);
  const [Fallback] = kindUI[hit.kind];
  const native = hit.kind === 'app' || hit.kind === 'file' || hit.kind === 'folder' || hit.kind === 'attachment';
  return <span className={'qs-glyph qs-' + hit.kind} aria-hidden="true" data-loaded={loaded || undefined}>
    {!loaded && <Fallback/>}
    {native && <img src={convertFileSrc(hit.id, 'search-icon') + '?kind=' + hit.kind} alt="" width={32} height={32}
      draggable={false} loading="lazy" decoding="async"
      onLoad={() => setLoaded(true)} onError={() => setLoaded(false)}/>}
  </span>;
}

export function QuickSearch() {
  const [query, setQuery] = useState('');
  const [category, setCategory] = useState<SearchCategory>('all');
  const [directories, setDirectories] = useState(false);
  const [state, dispatch] = useReducer(updateResults, emptyResults);
  const [failure, setFailure] = useState('');
  const [working, setWorking] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const selectedRow = useRef<HTMLDivElement>(null);
  const generation = useRef(Date.now() * 1000);
  const opening = useRef(0);
  const composing = useRef(false);
  const inputText = useRef('');
  const actionInFlight = useRef(false);
  const dialogOpen = useRef(false);
  const fileTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const refreshCustom = useRef<(() => void) | undefined>(undefined);
  const hasNative = isTauri();

  const run = useCallback((text: string, filter: SearchCategory) => {
    clearTimeout(fileTimer.current);
    const id = ++generation.current;
    const sources = sourcesFor(text, filter);
    setFailure('');
    dispatch({ type: 'start', requestId: id, sources });
    const versions: Partial<Record<SearchSource, number>> = {};
    const fetchSource = async (source: SearchSource) => {
      const version = (versions[source] ?? 0) + 1;
      versions[source] = version;
      try {
        const batch = await ipc('search_source', { source, query: text, category: filter, requestId: id });
        if (versions[source] === version) dispatch({ type: 'batch', requestId: batch.requestId, source, hits: batch.hits });
      } catch (e) {
        if (versions[source] === version) dispatch({ type: 'batch', requestId: id, source, error: String(e) });
      }
    };
    refreshCustom.current = sources.includes('custom') ? () => void fetchSource('custom') : undefined;
    for (const source of sources) {
      if (source === 'windows') fileTimer.current = setTimeout(() => void fetchSource(source), 75);
      else void fetchSource(source);
    }
  }, []);
  const close = useCallback(async (restoreFocus = true) => {
    clearTimeout(fileTimer.current);
    refreshCustom.current = undefined;
    if (hasNative) {
      try { await ipc('hide_quick_search', { restoreFocus }); } catch (e) { setFailure(String(e)); }
    }
  }, [hasNative]);
  const show = useCallback(() => {
    opening.current++;
    actionInFlight.current = false;
    composing.current = false;
    inputText.current = '';
    setWorking(false); setDirectories(false); setQuery(''); setCategory('all');
    run('', 'all');
    input.current?.focus({ preventScroll: true });
    requestAnimationFrame(() => input.current?.focus({ preventScroll: true }));
  }, [run]);

  useEffect(() => {
    let dead = false;
    const stops: (() => void)[] = [];
    let blurTimer: ReturnType<typeof setTimeout>;
    let indexTimer: ReturnType<typeof setTimeout> | undefined;
    if (hasNative) void (async () => {
      const win = getCurrentWindow();
      const registered = await Promise.all([
        listen('quick-search-open', show),
        listen('search-index-changed', () => {
          if (!refreshCustom.current || indexTimer !== undefined) return;
          indexTimer = setTimeout(async () => {
            indexTimer = undefined;
            if (!dead && await win.isVisible().catch(() => false)) refreshCustom.current?.();
          }, 100);
        }),
        win.onFocusChanged(({ payload: focused }) => {
          clearTimeout(blurTimer);
          if (!focused && !dialogOpen.current && !actionInFlight.current) {
            blurTimer = setTimeout(async () => {
              if (!dead && !dialogOpen.current && !actionInFlight.current && !(await win.isFocused())) await close(false);
            }, 60);
          }
        }),
      ]);
      if (dead) registered.forEach(stop => stop());
      else { stops.push(...registered); if (await win.isVisible()) show(); }
    })().catch(e => setFailure(String(e)));
    return () => {
      dead = true; stops.forEach(stop => stop()); clearTimeout(blurTimer); clearTimeout(indexTimer); clearTimeout(fileTimer.current);
    };
  }, [hasNative, show, close]);
  useEffect(() => { selectedRow.current?.scrollIntoView({ block: 'nearest' }); }, [state.selected, state.hits]);
  const changeText = (value: string) => {
    if (inputText.current === value) return;
    inputText.current = value;
    setQuery(value);
    run(value, category);
  };
  const chooseCategory = (value: SearchCategory) => {
    setCategory(value); run(query, value); input.current?.focus();
  };
  const selectedIndex = state.hits.findIndex(hit => hit.id === state.selected);
  const selected = state.hits[selectedIndex];
  const useResult = async (hit: SearchHit, reveal = false) => {
    if (actionInFlight.current || generation.current !== state.requestId) return;
    if (reveal && !['file', 'folder', 'attachment'].includes(hit.kind)) return;
    const session = opening.current;
    actionInFlight.current = true; setWorking(true); setFailure('');
    try {
      await ipc('use_search_result', { requestId: state.requestId, id: hit.id, action: reveal ? 'reveal' : 'open' });
      if (opening.current === session) await close(hit.kind === 'text');
    } catch (e) { if (opening.current === session) { setFailure(String(e)); input.current?.focus(); } }
    finally { if (opening.current === session) { actionInFlight.current = false; setWorking(false); } }
  };
  const keyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (composing.current || event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (event.key === 'Escape') { event.preventDefault(); if (!dialogOpen.current) void close(); return; }
    if (directories || working) return;
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      const step = event.key === 'ArrowDown' ? 1 : -1;
      const hit = state.hits[Math.max(0, Math.min(state.hits.length - 1, selectedIndex + step))];
      if (hit) dispatch({ type: 'select', id: hit.id });
      input.current?.focus();
    } else if (event.key === 'Enter' && event.target === input.current && selected) {
      event.preventDefault();
      if (!event.repeat) void useResult(selected, event.shiftKey);
    }
  };
  const clearRecent = async () => {
    try { await ipc('clear_search_history'); run(query, category); input.current?.focus(); }
    catch (e) { setFailure(String(e)); }
  };
  const errors = [failure, ...Object.values(state.errors)].filter(Boolean);
  return <main className="qs" onKeyDown={keyDown} aria-label="快速搜索">
    {directories ? <SearchDirectories modal={open => { dialogOpen.current = open; }} back={() => {
      setDirectories(false); run(query, category); requestAnimationFrame(() => input.current?.focus());
    }}/> : <>
      <header className="qs-head"><Search aria-hidden="true"/><input ref={input} autoFocus role="combobox" aria-label="快速搜索"
        aria-autocomplete="list" aria-controls="qs-results" aria-expanded="true"
        aria-activedescendant={selected ? 'qs-hit-' + selectedIndex : undefined}
        placeholder="搜索应用、文件或随手台…" spellCheck={false} autoComplete="off" maxLength={512}
        value={query} readOnly={working} onChange={e => changeText(e.currentTarget.value)}
        onCompositionStart={() => { composing.current = true; }}
        onCompositionEnd={e => { composing.current = false; changeText(e.currentTarget.value); }}/>
        <button className="qs-icon" aria-label="搜索目录" title="管理搜索目录" disabled={working} onClick={() => setDirectories(true)}><FolderSearch/></button>
        <button className="qs-icon" title="关闭" aria-label="关闭快速搜索" onClick={() => void close()}><X/></button>
      </header>
      <nav className="qs-filters" aria-label="搜索分类">{categories.map(([value, label]) =>
        <button key={value} aria-pressed={category === value} disabled={working} onClick={() => chooseCategory(value)}>{label}</button>)}</nav>
      <section className="qs-content">
        <div className="qs-section-title"><span>{query.trim() ? '搜索结果' : '最近使用'}</span>
          {!query.trim() && state.hits.length > 0 && <button onClick={() => void clearRecent()}>清空最近使用</button>}
        </div>
        <div id="qs-results" role="listbox" aria-label="搜索结果" className="qs-list">{state.hits.map((hit, i) => {
          const [, label] = kindUI[hit.kind];
          const active = hit.id === state.selected;
          return <div role="option" id={'qs-hit-' + i} aria-selected={active} key={hit.id} ref={active ? selectedRow : undefined}
            className={'qs-row' + (active ? ' selected' : '')} onMouseDown={e => e.preventDefault()}
            onClick={() => { dispatch({ type: 'select', id: hit.id }); void useResult(hit); }}>
            <ResultIcon key={hit.kind} hit={hit}/>
            <div className="qs-label"><strong title={hit.title}>{hit.title}</strong><small title={hit.detail}>{hit.detail}</small></div>
            <span className="qs-kind">{label}</span>
          </div>;
        })}</div>
        {!state.hits.length && <div className="qs-empty">{state.pending.length ? <LoaderCircle className="spin"/> : query.trim() ? <Search/> : <Clock3/>}
          <span>{state.pending.length ? '正在搜索…' : query.trim() ? '没有匹配的结果' : '打开过的项目会显示在这里'}</span></div>}
      </section>
      {errors.length > 0 && <div className="qs-error" role="alert">{errors.join(' · ')}</div>}
      <footer className="qs-footer"><span className="qs-progress" role="status">{(state.pending.includes('windows') || state.pending.includes('custom')) && <><LoaderCircle className="spin"/>正在查找文件</>}</span>
        {selected && <><span><ArrowUp/><ArrowDown/>选择</span><span><CornerDownLeft/>{kindUI[selected.kind][2]}</span>
          {['file', 'folder', 'attachment'].includes(selected.kind) && <span><kbd>Shift ↵</kbd>所在位置</span>}</>}
      </footer>
    </>}
  </main>;
}

