import { isMac, primaryPressed } from './platform';
import { useCallback, useEffect, useMemo, useRef, useState, type DragEvent } from 'react';
import { isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';
import { Plus, Pin, Settings2, X, RefreshCw, Check, CircleAlert, LoaderCircle, ChevronDown, FilePlus2, History } from 'lucide-react';
import { ipc, type CommandName, type CommandArgs, type CommandResult } from './ipc';
import { type Item, type Job, type Collection, type InteractionContext, matches } from './model';
import { ContentStrip, ItemMenu, type ItemMenuState } from './ContentStrip';
import { CollectionTabs, CollectionPicker, type Picker } from './Collections';
import { ShortcutSettings } from './ShortcutSettings';
import { TextComposer } from './TextComposer';
import { ItemEditor } from './ItemEditor';
import { Workspace } from './Workspace';
import { SharedSpace } from './SharedSpace';
import { AutostartSetting } from './AutostartSetting';
import { CodexResets } from './CodexResets';

export function Shelf() {
  const [items, setItems] = useState<Item[]>([]);
  const [collections, setCollections] = useState<Collection[]>([]);
  const [tab, setTab] = useState('all');
  const [query, setQuery] = useState('');
  const [kind, setKind] = useState('all');
  const [held, setHeld] = useState(false);
  const [pasteAccess, setPasteAccess] = useState<boolean>();
  const [recording, setRecording] = useState(true);
  const [expanded, setExpanded] = useState(!isTauri());
  const [panel, setPanel] = useState<'settings' | 'resets' | null>(null);
  useEffect(() => {
    if (!isMac || !isTauri() || !expanded) return;
    const check = () => void ipc('paste_access',{request:false}).then(setPasteAccess).catch(()=>setPasteAccess(false));
    check();
    if(panel!=='settings')return;
    const timer=window.setInterval(check,1500);
    return ()=>clearInterval(timer);
  },[expanded,panel]);
  const [inputFocused, setInputFocused] = useState(false);
  const [collectionBusy, setCollectionBusy] = useState(false);
  const [picker, setPicker] = useState<Picker | null>(null);
  const [itemMenu, setItemMenu] = useState<ItemMenuState | null>(null);
  const [drafts, setDrafts] = useState<Record<string,string>>({});
  const [draftTitles, setDraftTitles] = useState<Record<string,string>>({});
  const [editor,setEditor]=useState<Item|null>(null);
  const [savingText, setSavingText] = useState(false);
  const [drop, setDrop] = useState(false);
  const [dropTarget, setDropTarget] = useState<string | null>(null);
  const [dropPoint, setDropPoint] = useState({x:600,y:190});
  const [absorbed, setAbsorbed] = useState(false);
  const [context, setContext] = useState<InteractionContext>({can_paste:false,target:null});
  const [workspaceBusy,setWorkspaceBusy]=useState(false);
  const [workspaceMode,setWorkspaceMode]=useState('quick');
  const workspaceModeChanged=useCallback((mode:string)=>setWorkspaceMode(mode),[]);
  const [jobs, setJobs] = useState<Record<string, Job>>({});
  const [notice, setNotice] = useState<{ message: string; error: boolean } | null>(null);
  const [selected, setSelected] = useState<string[]>([]);
  const search = useRef<HTMLInputElement>(null);
  const resetsButton = useRef<HTMLButtonElement>(null);
  const closeResets = useCallback(() => {
    setPanel(null);
    resetsButton.current?.focus({ preventScroll: true });
  }, []);
  const noticeTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const hoverTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const absorbTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const hoveredTab = useRef<string|null>(null);
  const dropActive = useRef(false);
  const activationPending = useRef(false);
  const textPending = useRef(false);
  const refreshVersion = useRef(0);
  const collectionVersion = useRef(0);
  const important = tab==='important';
  const collection = tab!=='all'&&!important?tab:undefined;
  const collecting = workspaceMode==='quick'||workspaceMode==='collect';
  const tell = useCallback((message: string, error = true) => {
    setNotice({ message, error }); clearTimeout(noticeTimer.current);
    noticeTimer.current = setTimeout(() => setNotice(null), 3200);
  }, []);
  const call = useCallback(async <K extends CommandName,>(name: K, ...args: CommandArgs<K>): Promise<CommandResult<K> | undefined> => {
    if (!isTauri()) return undefined;
    try { return await ipc(name, ...args); } catch (error) { tell(String(error)); return undefined; }
  }, [tell]);
  const refresh = useCallback(async () => {
    const version = ++refreshVersion.current;
    try { const result = await ipc('list_items'); if (version === refreshVersion.current) setItems(result); } catch (error) { tell(String(error)); }
  }, [tell]);
  const refreshCollections = useCallback(async () => {
    const version=++collectionVersion.current;
    const result=await ipc('list_collections');
    if(version!==collectionVersion.current)return;
    setCollections(result);
    setTab(previous=>previous!=='all'&&previous!=='important'&&!result.some(c=>c.id===previous)?'all':previous);
  },[]);
  const closePicker=useCallback(()=>setPicker(null),[]);
  const closeItemMenu=useCallback(()=>setItemMenu(null),[]);
  const closeEditor=useCallback(()=>setEditor(null),[]);
  const edit=useCallback((item:Item)=>{
    setPanel(null);setPicker(null);
    if(item.kind==='text'){void call('open_text_editor',{id:item.id})}
    else setEditor(items.find(current=>current.id===item.id)??item);
  },[items,call]);

  useEffect(() => {
    if (!isTauri()) return;
    let cancelled = false;
    const cleanups: (() => void)[] = [];
    const timers: ReturnType<typeof setTimeout>[] = [];
    async function on<T>(name: string, handler: (value: T) => void) {
      const stop = await listen<T>(name, event => handler(event.payload));
      if (cancelled) stop(); else cleanups.push(stop);
    }
    void (async () => {
      await Promise.all([
        on('items-changed', refresh),on('collections-changed',()=>{void refreshCollections().catch(error=>tell(String(error)))}),
        on<{error:string|null}>('shared-finished',({error})=>tell(error?`共享任务失败，可在共享空间重试。 ${error}`:'共享空间已更新',!!error)),
        on<boolean>('monitoring-changed', setRecording),on<boolean>('dock-state-changed', setExpanded),
        on<InteractionContext>('interaction-context',setContext),
        on<boolean>('drop-hover',value=>{
          dropActive.current=value;setDrop(value);
          if(!value){clearTimeout(hoverTimer.current);hoveredTab.current=null;setDropTarget(null);}
        }),
        on<{x:number;y:number}>('drop-position',point=>{
          if(!dropActive.current)return;
          setDropPoint(point);
          const target=document.elementFromPoint(point.x,point.y)?.closest<HTMLElement>('[data-collection]')?.dataset.collection??null;
          if(target!==hoveredTab.current){
            clearTimeout(hoverTimer.current);hoveredTab.current=target;setDropTarget(target);
            if(target)hoverTimer.current=setTimeout(()=>setTab(target),320);
          }
        }),
        on('drop-committed',()=>{setAbsorbed(true);clearTimeout(absorbTimer.current);absorbTimer.current=setTimeout(()=>setAbsorbed(false),400)}),
        on<string>('operation-error', tell), on<Job>('import-job', job => {
          setJobs(previous => ({ ...previous, [job.id]: job }));
          if (job.phase === 'done') timers.push(setTimeout(() => setJobs(previous => { const next = { ...previous }; delete next[job.id]; return next; }), 1000));
        }),
      ]);
      if (cancelled) return;
      const [monitoring, hold, visible, interaction] = await Promise.all([ipc('get_monitoring'), ipc('get_dock_hold'), ipc('ui_ready'),ipc('get_interaction_context')]);
      if (cancelled) return;
      setRecording(monitoring);setHeld(hold);setExpanded(visible);setContext(interaction);
      await Promise.all([refresh(),refreshCollections()]);
    })().catch(error => tell(String(error)));
    return () => { cancelled = true;cleanups.forEach(stop => stop());timers.forEach(clearTimeout);clearTimeout(noticeTimer.current);clearTimeout(hoverTimer.current);clearTimeout(absorbTimer.current); };
  }, [refresh, refreshCollections, tell]);
  useEffect(() => { void call('set_editing', { value: expanded && (workspaceBusy || !!panel || inputFocused || collectionBusy || !!picker || !!itemMenu || savingText || !!editor) }); }, [expanded,workspaceBusy,panel, inputFocused,collectionBusy,picker,itemMenu,savingText,editor,call]);
  useEffect(()=>{void call('set_active_collection',{id:collecting?collection??null:null,important:collecting&&important});setSelected([])},[collection,important,collecting,call]);
  useEffect(()=>{
    if(!expanded){if(document.activeElement instanceof HTMLElement)document.activeElement.blur();setInputFocused(false);setPanel(null);setPicker(null);setItemMenu(null);}
  },[expanded]);
  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if (!expanded || editor || event.isComposing || event.keyCode === 229) return;
      if (primaryPressed(event) && !event.altKey && event.key.toLowerCase() === 'k') { event.preventDefault(); search.current?.focus(); }
      if (event.key === 'Escape') {
        if (event.repeat) return;
        event.preventDefault();
        if (panel === 'resets') closeResets();
        else if (panel) setPanel(null);
        else if (itemMenu) setItemMenu(null);
        else if (picker) setPicker(null);
        else {
          setQuery('');
          search.current?.blur();
          void call('hide_drawer');
        }
      }
    };
    const blur=()=>setInputFocused(false);
    window.addEventListener('keydown', key);window.addEventListener('blur',blur);
    return () => {window.removeEventListener('keydown', key);window.removeEventListener('blur',blur)};
  }, [expanded,panel,picker,itemMenu,editor,call,closeResets]);

  const choose = async () => {
    await call('set_dock_hold', { value: true });
    try { const paths = await open({ multiple: true, directory: false });if (paths) await call('import_files', { paths: Array.isArray(paths) ? paths : [paths],collection:collecting?collection??null:null,important:collecting&&important }); }
    catch (error) { tell(String(error)); } finally { await call('set_dock_hold', { value: held }); }
  };
  const saveText = async () => {
    if(!collection||textPending.current)return;
    const id=collection,text=drafts[id]??'',title=draftTitles[id]??'';
    if(!text.trim())return;
    textPending.current=true;setSavingText(true);
    try{
      await ipc('add_collection_text',{collection:id,text,title});
      setDrafts(previous=>{
        if(previous[id]!==text)return previous;
        const next={...previous};delete next[id];return next;
      });
      setDraftTitles(previous=>{if(previous[id]!==title)return previous;const next={...previous};delete next[id];return next});
      tell('已添加',false);
    }catch(error){tell(String(error))}
    finally{textPending.current=false;setSavingText(false)}
  };
  const saveEdit=async(title:string,text:string|null)=>{
    if(!editor)return;
    await ipc('update_item',{id:editor.id,title,text,expectedTitle:editor.title,expectedText:editor.text});
    tell('已保存',false);
  };
  const copy = useCallback(async (item: Item) => {
    try { await ipc('copy_item', { id: item.id });tell('已复制', false); } catch (error) { tell(String(error)); }
  }, [tell]);
  const activate=useCallback(async(item:Item)=>{
    if(activationPending.current)return;activationPending.current=true;
    try {
      const result=await ipc('activate_item',{id:item.id});
      if(result.action==='pasted') tell(`已粘贴到 ${result.target?.name??'原应用'}`,false);
      if(result.action==='copied'){
        const message = pasteAccess===false
          ? '已复制。要直接粘贴，请在设置中开启辅助功能'
          : isMac ? '已复制，回到输入框按 ⌘V' : '已复制';
        tell(message,false);
      }
    }
    catch(error){tell(String(error))}finally{setTimeout(()=>{activationPending.current=false},220)}
  },[tell,pasteAccess]);
  const remove = useCallback(async (item: Item) => { await call('delete_item', { id: item.id });setSelected(previous => previous.filter(id => id !== item.id)); }, [call]);
  const star = useCallback((item: Item) => { void call('mark_important', { id: item.id, value: !item.important }); }, [call]);
  const view = useCallback((item: Item) => { void call('open_image_viewer', { id: item.id }); }, [call]);
  const select = useCallback((item: Item, multiple: boolean) => setSelected(previous => multiple ? previous.includes(item.id) ? previous.filter(id => id !== item.id) : [...previous, item.id] : [item.id]), []);
  const assign=useCallback((item:Item,point:{x:number;y:number})=>setPicker({ids:selected.includes(item.id)?selected:[item.id],...point}),[selected]);
  const share=async(item:Item)=>{
    const ids=selected.includes(item.id)?selected:[item.id];
    try{
      await ipc('shared_send',{source:{kind:'local',ids}});
      setSelected([]);tell(`正在发送 ${ids.length} 项，可在共享空间查看进度`,false);
    }catch(e){tell(String(e))}
  };
  const drag = useCallback((event: DragEvent, item: Item) => {
    event.preventDefault();event.stopPropagation();if (!item.path) return;
    const ids = selected.includes(item.id) ? selected.filter(id => items.find(entry => entry.id === id)?.path) : [item.id];
    void call('start_native_drag', { ids });
  }, [selected, items, call]);
  const filtered = useMemo(() => items.filter(item => matches(item, query, kind, important,collection)), [items, query, kind, important,collection]);
  const quickItems = useMemo(() => items.filter(item => matches(item, '', 'all', important, collection)).slice(0,12), [items, important, collection]);
  const active = Object.values(jobs).filter(job => job.phase === 'queued' || job.phase === 'working');
  const failed = Object.values(jobs).filter(job => job.phase === 'failed');
  const progress = active.length ? active.reduce((sum, job) => sum + (job.progress ?? 0), 0) / active.length : 0;
  const dismissJob = (id: string) => setJobs(previous => { const next = { ...previous };delete next[id];return next; });
  const magnetX=Math.max(-18,Math.min(18,(dropPoint.x-window.innerWidth/2)*.045));
  const magnetY=Math.max(-9,Math.min(9,(dropPoint.y-190)*.06));
  const editingCollectionDraft = collecting && collection && (drafts[collection]?.length || draftTitles[collection]?.length);
  const textComposer=collection&&<TextComposer key={collection} value={drafts[collection]??''} title={draftTitles[collection]??''} pending={savingText} change={value=>setDrafts(previous=>({...previous,[collection]:value}))} changeTitle={value=>setDraftTitles(previous=>({...previous,[collection]:value}))} focus={setInputFocused} save={saveText}/>;

  return <section className={`shelf dock-surface ${expanded?'is-open':''} ${drop?'drop-active':''} ${absorbed?'did-absorb':''}`}>
    <Workspace locateBlocked={!!panel || !!editor || !!picker || !!itemMenu || collectionBusy || savingText || !!editingCollectionDraft} overlayOpen={!!panel} menu={setItemMenu} items={items} query={query} setQuery={setQuery} search={search} context={context} notify={tell} activate={activate} choose={choose} focus={setInputFocused} busy={setWorkspaceBusy} modeChanged={workspaceModeChanged}
      shared={<SharedSpace visible={expanded} blocked={!!panel||!!itemMenu||!!picker||!!editor} query={query} drop={drop?dropPoint:null} notify={tell}/>}
      quickCollections={<nav className="ws-quick-collections" aria-label="速用合集"><CollectionTabs collections={collections} value={tab} allLabel="最近收集" dropTarget={dropTarget} change={setTab} refresh={refreshCollections} error={tell} busy={setCollectionBusy} expanded={expanded}/></nav>}
      recent={quickItems.length||collection?<ContentStrip items={quickItems} leading={textComposer} selected={selected} select={select} copy={copy} view={view} drag={drag} activate={activate} menu={setItemMenu} pasteTarget={context.can_paste?context.target?.name??'原输入框':null}/>:<div className="ws-empty">{important?'暂无重要内容':'复制文字、图片或拖入文件即可收集'}<button onClick={choose}><Plus/>添加文件</button></div>}
      collection={<><div className="ws-collection-toolbar">
      <nav className="collection-nav" aria-label="合集">
        <CollectionTabs collections={collections} value={tab} count={items.length} dropTarget={dropTarget} change={setTab} refresh={refreshCollections} error={tell} busy={setCollectionBusy} expanded={expanded}/>
      </nav>
      <div className="filters"><select aria-label="内容类型" value={kind} onChange={event=>setKind(event.target.value)} onFocus={()=>setInputFocused(true)} onBlur={()=>setInputFocused(false)}>{[['all','全部'],['text','文字'],['image','图片'],['file','文件']].map(([value,label])=><option key={value} value={value}>{label}</option>)}</select><ChevronDown/></div>
      <button className="icon-button" title="添加文件" aria-label="添加文件" onClick={choose}><FilePlus2/></button>
      </div>
      <main className="content">{filtered.length||collection?<ContentStrip items={filtered} selected={selected} select={select} copy={copy} view={view} drag={drag} activate={activate} menu={setItemMenu} pasteTarget={context.can_paste?context.target?.name??'原输入框':null}
      leading={textComposer}/>:<div className="empty"><span>{query?'未找到内容':tab==='important'?'暂无重要内容':'暂无内容'}</span>{!query&&<button onClick={choose} title="添加文件" aria-label="添加文件"><Plus/></button>}</div>}</main></>}
      toolbar={<>{active.length>0&&<span className="import-status" aria-label={`正在收集 ${active.length} 项`}><LoaderCircle className="spin"/><span>{Math.round(progress*100)}%</span></span>}
      <button className={`icon-button ${held?'is-active':''}`} aria-label="保持展开" title="保持展开" aria-pressed={held} onClick={async()=>{try{await ipc('set_dock_hold',{value:!held});setHeld(!held)}catch(error){tell(String(error))}}}><Pin/></button>
      <button ref={resetsButton} className={`resets-button ${panel==='resets'?'is-active':''}`} aria-label="Codex 重置" aria-expanded={panel==='resets'} aria-haspopup="dialog" aria-controls="codex-resets" onClick={()=>setPanel(value=>value==='resets'?null:'resets')}><History/>Codex 重置</button>
      <button className={`icon-button ${panel==='settings'?'is-active':''}`} aria-label="设置" title="设置" aria-expanded={panel==='settings'} onClick={()=>setPanel(value=>value==='settings'?null:'settings')}><Settings2/></button>
      </>}/>
    <div className={`drop-layer ${drop&&workspaceMode!=='shared'?'is-active':''}`} aria-hidden={!drop}><div className="drop-affordance" style={{transform:`translate3d(${magnetX}px,${magnetY}px,0)`}}><span className="drop-magnet"><Plus/></span><span>松开暂存{collecting&&collection?` · ${collections.find(c=>c.id===collection)?.name??''}`:collecting&&important?' · 重要':''}</span></div></div>
    {picker&&<CollectionPicker picker={picker} collections={collections} items={items} close={closePicker} error={tell}/>}
    {itemMenu&&<ItemMenu value={itemMenu} close={closeItemMenu} copy={copy} star={star} remove={remove} view={view} assign={assign} edit={edit} share={share} shareCount={selected.includes(itemMenu.item.id)?selected.length:1}/>}
    {editor&&<ItemEditor key={editor.id} item={editor} close={closeEditor} save={saveEdit}/>}
    <CodexResets open={panel==='resets'} close={closeResets} notify={tell}/>
    {panel==='settings'&&<div className="settings">
      <div className="settings-title"><span>设置</span><button aria-label="关闭设置" onClick={()=>setPanel(null)}><X/></button></div>
      <div className="record-setting"><span>剪贴板记录</span><button className={`record-toggle ${recording?'enabled':''}`} aria-label={recording?'暂停记录':'恢复记录'} aria-pressed={recording} onClick={()=>{void call('set_monitoring',{enabled:!recording})}}><i/></button></div>
      {isMac&&<div className="record-setting"><span>点击粘贴到原输入框</span>{pasteAccess?<small>已授权</small>:<button onClick={()=>void call('paste_access',{request:true})}>开启辅助功能</button>}</div>}
      <AutostartSetting/>
      <ShortcutSettings/>
    </div>}
    {failed.length>0&&<div className="failures">{failed.map(job=><div key={job.id} role="alert"><CircleAlert/><span title={job.message}>{job.name} · {job.message}</span><button onClick={()=>{void call('retry_import',{id:job.id});dismissJob(job.id)}}><RefreshCw/>重试</button><button aria-label="关闭错误" onClick={()=>dismissJob(job.id)}><X/></button></div>)}</div>}
    {notice&&<div className={`toast ${notice.error?'error':''}`} role="status">{notice.error?<CircleAlert/>:<Check/>}<span>{notice.message}</span></div>}
  </section>;
}


