import { primaryPressed, primaryKey } from './platform';
import {useCallback,useEffect,useRef,useState,type ReactNode,type RefObject,type FormEvent} from 'react';
import {isTauri} from '@tauri-apps/api/core';
import {listen} from '@tauri-apps/api/event';
import {Cloud,Layers,Info,Search,Plus,PanelLeft,ChevronUp,ListTodo,Globe,ArrowUpRight,BookmarkPlus,ListPlus,AlignLeft,FilePlus2,ExternalLink,Pencil,Trash2,X,Check,LoaderCircle,Undo2,MoreHorizontal} from 'lucide-react';
import { horizontalWheel } from './horizontalWheel';
import { SiteIcon } from './PreviewIcons';
import {ipc} from './ipc';
import {matches,type Bookmark,type InteractionContext,type Item,type Todo} from './model';
import type {ItemMenuState} from './ContentStrip';
import {isWebURL,websiteTitle} from './workspace-model';

type Mode='quick'|'collect'|'todo'|'web'|'shared';
type Composer={kind:'web'|'text';id?:string;title:string;text:string;url:string;group:'later'|'pinned';linked:boolean};
const blank=(kind:Composer['kind']):Composer=>({kind,title:'',text:'',url:'',group:'later',linked:false});
interface Props {locateBlocked:boolean;overlayOpen:boolean;menu:(value:ItemMenuState)=>void;items:Item[];query:string;setQuery:(value:string)=>void;search:RefObject<HTMLInputElement|null>;shared:ReactNode;quickCollections:ReactNode;recent:ReactNode;collection:ReactNode;toolbar:ReactNode;context:InteractionContext;notify:(message:string,error?:boolean)=>void;activate:(item:Item)=>void;choose:()=>void;focus:(value:boolean)=>void;busy:(value:boolean)=>void;modeChanged:(mode:Mode)=>void}
export function Workspace({locateBlocked,overlayOpen,menu,items,query,setQuery,search,shared,quickCollections,recent,collection,toolbar,context,notify,activate,choose,focus,busy,modeChanged}:Props){
 const [mode,setMode]=useState<Mode>('quick');
 const [todos,setTodos]=useState<Todo[]>([]);const [bookmarks,setBookmarks]=useState<Bookmark[]>([]);
 const [composer,setComposer]=useState<Composer|null>(null);const [newMenu,setNewMenu]=useState(false);const [pending,setPending]=useState(false);const [error,setError]=useState('');
 const [todoDraft,setTodoDraft]=useState('');const [todoFocus,setTodoFocus]=useState(false);const todoInput=useRef<HTMLInputElement|null>(null);const [webFilter,setWebFilter]=useState<'all'|'pinned'|'later'>('all');
 const [deleteTarget,setDeleteTarget]=useState<string|null>(null);
 const [feedback,setFeedback]=useState<{text:string;undo?:()=>Promise<void>}|null>(null);
 useEffect(()=>{if(todoFocus&&!query&&!composer){todoInput.current?.focus();setTodoFocus(false);}},[todoFocus,mode,query,composer]);
 const [loading,setLoading]=useState(true);const request=useRef(0);const saving=useRef(false);const feedbackTimer=useRef<ReturnType<typeof setTimeout>>(undefined);
 const [locatedTodo, setLocatedTodo] = useState<string | null>(null);
 const locateGuard = useRef(false);
 locateGuard.current = locateBlocked || !!composer || !!deleteTarget || pending || todoDraft.length > 0;
 useEffect(() => {
  if (!isTauri()) return;
  let alive = true;
  const subscribed = listen<{ticket:string;id:string}>('locate-search-todo', async ({payload}) => {
   if (!alive) return;
   let error: string | null = null;
   try {
    if (locateGuard.current || saving.current) throw Error('工作台正在编辑，请先完成当前操作');
    const rows = await ipc('list_todos');
    if (!alive || locateGuard.current || saving.current) throw Error('工作台正在编辑，请先完成当前操作');
    if (!rows.some(row => row.id === payload.id)) throw Error('这条待办已删除');
    setTodos(rows); setMode('todo'); setQuery(''); setNewMenu(false); setDeleteTarget(null); setLocatedTodo(payload.id);
    requestAnimationFrame(() => {
     const row = document.querySelector<HTMLElement>('[data-located="true"]');
     row?.scrollIntoView({block:'center'});
     row?.focus({preventScroll:true});
    });
   } catch(e) { error = e instanceof Error ? e.message : String(e); }
   await ipc('search_todo_located', {ticket: payload.ticket, error});
  });
  return () => { alive = false; void subscribed.then(stop => stop()); };
 }, [setQuery]);
 const refresh=useCallback(async()=>{if(!isTauri()){setLoading(false);return;}const version=++request.current;
  try{const [t,b]=await Promise.all([ipc('list_todos'),ipc('list_bookmarks')]);if(version!==request.current)return;setTodos(t);setBookmarks(b);}catch(e){notify(String(e));}finally{setLoading(false);}
 },[notify]);
 useEffect(()=>{let closed=false;const stops:(()=>void)[]=[];void(async()=>{if(isTauri()){const stopRefresh=await listen('workspace-changed',()=>{void refresh();});if(closed)stopRefresh();else stops.push(stopRefresh);const stop=await listen<string>('bookmark-capture',event=>{setQuery('');setComposer({...blank('web'),url:event.payload,title:websiteTitle(event.payload)});});if(closed)stop();else stops.push(stop);}if(!closed)await refresh();})().catch(e=>notify(String(e)));return()=>{closed=true;stops.forEach(stop=>stop());clearTimeout(feedbackTimer.current);};},[refresh,notify,setQuery]);
 useEffect(()=>{modeChanged(mode);if(isTauri())void ipc('set_panel_mode',{managing:mode!=='quick',shared:mode==='shared'}).catch(e=>notify(String(e)));},[mode,modeChanged,notify]);
 useEffect(()=>{busy(!!composer||newMenu||pending||mode!=='quick');return()=>busy(false);},[composer,newMenu,pending,mode,busy]);
 useEffect(() => {
  const handler = (event: KeyboardEvent) => {
   if (overlayOpen || event.key !== 'Escape' || event.isComposing || event.keyCode === 229 || !(composer || newMenu || deleteTarget)) return;
   event.preventDefault();
   event.stopImmediatePropagation();
   if (!event.repeat && !pending) {
    setComposer(null);
    setNewMenu(false);
    setDeleteTarget(null);
    setError('');
   }
  };
  window.addEventListener('keydown', handler, true);
  return () => window.removeEventListener('keydown', handler, true);
 }, [overlayOpen, composer, newMenu, pending, deleteTarget]);
 const show=useCallback((text:string,undo?:()=>Promise<void>)=>{clearTimeout(feedbackTimer.current);setFeedback({text,undo});feedbackTimer.current=setTimeout(()=>setFeedback(null),undo?8000:3500);},[]);
 const perform=async(fn:()=>Promise<unknown>,success?:string)=>{if(saving.current)return;saving.current=true;setPending(true);setError('');try{await fn();if(success)show(success);await refresh();}catch(e){setError(String(e));notify(String(e));}finally{saving.current=false;setPending(false);}};
 const navigate=(next:Mode)=>{if(saving.current)return;setMode(next);setQuery('');setNewMenu(false);setDeleteTarget(null);setError('');};
 const addTodo=async(value=todoDraft)=>{const title=value.trim();if(!title)return;await perform(async()=>{await ipc('save_todo',{title,scheduledFor:null,url:null});setTodoDraft(previous=>previous===value?'':previous);setQuery('');show('已添加');});};
 const start=(kind:Composer['kind']|'todo',source?:Bookmark,linked=false)=>{if(saving.current)return;setNewMenu(false);if(kind==='todo'){setComposer(null);setMode('todo');setTodoDraft(isWebURL(query)?'':query.trim());setQuery('');setTodoFocus(true);return;}setError('');const form=blank(kind);if(source){form.id=source.id;form.title=source.title;form.url=source.url;form.group=source.group;}else if(kind==='web'){form.url=isWebURL(query)?query.trim():'';form.title=websiteTitle(form.url);form.linked=linked;}else form.text=query;setComposer(form);};
 const update=(value:Partial<Composer>)=>setComposer(previous=>previous?{...previous,...value}:null);
 const openPage=async(url:string)=>{try{await ipc('open_webpage',{url});show('已用默认浏览器打开');}catch(e){notify(String(e));}};
 const toggleTodo=async(todo:Todo)=>{await perform(async()=>{await ipc('complete_todo',{id:todo.id,value:!todo.completed});show(todo.completed?'已恢复待办':`已完成「${todo.title}」`,async()=>{await ipc('complete_todo',{id:todo.id,value:todo.completed});await refresh();});});};
 const save=async(event:FormEvent)=>{event.preventDefault();if(!composer)return;const current=composer;await perform(async()=>{
  if(current.kind==='web')await ipc('save_bookmark',{id:current.id??null,title:current.title,url:current.url,group:current.group,todoDate:null,addTodo:current.linked});
  else await ipc('add_quick_text',{text:current.text});
  setComposer(null);setQuery('');show(current.kind==='web'&&current.linked?'网页已收藏，并已建立关联待办':'已保存');
 });};
 const remove=async(type:'todo'|'web',id:string)=>{await perform(async()=>{if(type==='todo')await ipc('delete_todo',{id});else await ipc('delete_bookmark',{id});setDeleteTarget(null);show('已删除');});};
 const text=query.trim().toLocaleLowerCase();const matchingPages=bookmarks.filter(p=>`${p.title} ${p.url}`.toLocaleLowerCase().includes(text));const matchingTodos=todos.filter(t=>`${t.title} ${t.url??''}`.toLocaleLowerCase().includes(text));const matchingItems=items.filter(item=>matches(item,query,'all',false));const searching=!!text&&!composer&&mode!=='shared';
 const quickTodos=todos.slice(0,4);
 const todoAdder=(compact=false)=><form className={`ws-todo-add ${compact?'compact':''}`} onSubmit={event=>{event.preventDefault();void addTodo();}}><input ref={todoInput} aria-label="添加一件事" placeholder="添加一件事" autoComplete="off" maxLength={120} required value={todoDraft} disabled={pending} onChange={event=>setTodoDraft(event.target.value)} onKeyDown={event=>{if(event.key==='Enter'&&(event.nativeEvent.isComposing||event.nativeEvent.keyCode===229))event.preventDefault();}}/><button type="submit" className={compact?'ws-todo-add-button':'ws-primary'} aria-label="添加待办" disabled={pending||!todoDraft.trim()}>{compact?<Plus/>:'添加'}</button></form>;
 const deleteButtons=(type:'todo'|'web',id:string)=>deleteTarget===id?<span className="ws-delete-confirm">删除？<button disabled={pending} onClick={()=>void remove(type,id)}>确认</button><button onClick={()=>setDeleteTarget(null)}>取消</button></span>:<button className="ws-row-icon" aria-label="删除" title="删除" disabled={pending} onClick={()=>setDeleteTarget(id)}><Trash2/></button>;
 const todoRow=(todo:Todo,full=false)=><div tabIndex={locatedTodo===todo.id ? -1 : undefined} data-located={locatedTodo===todo.id || undefined} className={`ws-task ${todo.completed?'completed':''}`} key={todo.id}><label><input type="checkbox" checked={todo.completed} disabled={pending} onChange={()=>void toggleTodo(todo)}/><span><span className="ws-task-title">{todo.title}</span>{todo.url&&<small>{websiteTitle(todo.url)}</small>}</span></label>{todo.url&&<button className="ws-row-icon" title="打开关联网页" aria-label="打开关联网页" onClick={()=>void openPage(todo.url!)}><ExternalLink/></button>}{full&&<>{deleteButtons('todo',todo.id)}</>}</div>;
 const pageRow=(page:Bookmark)=><div className="ws-list-row" key={page.id}><SiteIcon url={page.url}/><button className="ws-row-main" onClick={()=>void openPage(page.url)}><span>{page.title}</span><small>{page.group==='pinned'?'常用':'稍后看'} · {page.url}</small></button><button className="ws-row-icon" title="编辑网页" aria-label="编辑网页" onClick={()=>start('web',page)}><Pencil/></button>{deleteButtons('web',page.id)}<button className="ws-secondary" onClick={()=>void openPage(page.url)}>打开</button></div>;
 const composerView=()=>composer&&<form className="ws-composer" onSubmit={event=>void save(event)}><div className="ws-section-head"><h2>{composer.id?'编辑':composer.kind==='web'?'收藏网页':'保存文字'}</h2><button type="button" aria-label="取消编辑" disabled={pending} onClick={()=>{setComposer(null);setError('');}}><X/></button></div>{composer.kind==='text'?<label>内容<textarea autoFocus required maxLength={1000000} value={composer.text} onChange={e=>update({text:e.target.value})}/></label>:<label>网页标题<input autoFocus required maxLength={120} value={composer.title} onChange={e=>update({title:e.target.value})}/></label>}{composer.kind==='web'&&<label>网址<input type="url" required maxLength={8192} placeholder="https://…" value={composer.url} onChange={e=>update({url:e.target.value})}/></label>}{composer.kind==='web'&&<div className="ws-form-row"><label>放入<select aria-label="放入" value={composer.group} onChange={e=>update({group:e.target.value as Composer['group']})}><option value="later">稍后看</option><option value="pinned">常用网页</option></select></label><label className="ws-check"><input type="checkbox" checked={composer.linked} onChange={e=>update({linked:e.target.checked})}/>同时建待办</label></div>}{error&&<p className="ws-error" role="alert">{error}</p>}<div className="ws-form-footer"><span>可先保存，之后再整理</span><button type="button" className="ws-quiet" disabled={pending} onClick={()=>{setComposer(null);setError('');}}>取消</button><button className="ws-primary" disabled={pending}>{pending&&<LoaderCircle className="spin"/>}保存</button></div></form>;
 const resultsView=()=><div className="ws-search-results"><div className="ws-section-head"><span>搜索结果</span><small>收集 · 待办 · 网页</small></div>{matchingPages.slice(0,4).map(pageRow)}{matchingTodos.slice(0,4).map(t=>todoRow(t,true))}{matchingItems.slice(0,5).map(item=><div className="ws-list-row" key={item.id} onContextMenu={event=>{event.preventDefault();menu({item,x:event.clientX,y:event.clientY});}}><Layers/><button className="ws-row-main" onClick={()=>activate(item)}><span>{item.title||item.name}</span><small>收集 · {item.kind==='text'?'文字':item.kind==='image'?'图片':'文件'}{item.title&&` · ${item.name}`}</small></button><button className="ws-row-icon" aria-label="内容操作" title="内容操作" onClick={event=>menu({item,x:event.clientX,y:event.clientY})}><MoreHorizontal/></button><button className="ws-secondary" onClick={()=>activate(item)}>使用</button></div>)}{!matchingPages.length&&!matchingTodos.length&&!matchingItems.length&&<div className="ws-empty">没有找到已有内容</div>}<div className="ws-create-actions">{isWebURL(query)?<><button className="ws-primary" onClick={()=>start('web')}><BookmarkPlus/>收藏这个网址</button><button className="ws-secondary" onClick={()=>start('web',undefined,true)}><ListPlus/>保存并建待办</button></>:<><button className="ws-primary" disabled={pending} onClick={()=>void addTodo(query)}><ListPlus/>记为待办</button><button className="ws-secondary" onClick={()=>start('text')}><AlignLeft/>保存文字</button></>}</div></div>;
 return <>
  <header className={mode==='quick'?'ws-header':'ws-header managing'}><button className="ws-brand" disabled={!!composer||pending} onClick={()=>navigate('quick')} aria-label="回到速用"><i aria-hidden="true"/><span>随手台</span></button><label className="search ws-search" title={context.can_paste&&mode!=='shared'?`点击素材粘贴到 ${context.target?.name??'原输入框'}`:undefined}><Search/><input ref={search} readOnly={!!composer||pending} value={query} onChange={e=>{setQuery(e.target.value);setNewMenu(false);}} onFocus={()=>focus(true)} onBlur={()=>focus(false)} placeholder={mode==='shared'?'搜索共享文件和文字':'搜索内容，或输入后新建'} aria-label={mode==='shared'?'搜索共享空间':'搜索内容，或输入后新建'} onKeyDown={e=>{if(e.nativeEvent.isComposing||mode==='shared')return;if(e.key==='Enter'&&primaryPressed(e)){e.preventDefault();if(isWebURL(query))start('web',undefined,true);else if(query.trim())void addTodo(query);else start('todo');}else if(e.key==='Enter'&&matchingPages.length){e.preventDefault();void openPage(matchingPages[0].url);}}}/>{!query&&!composer&&<span className="ws-key">{context.can_paste&&mode!=='shared'&&<span className="ws-target">点击粘贴到 {context.target?.name??'原输入框'}</span>}<kbd>{primaryKey}</kbd><kbd>K</kbd></span>}{query&&<button aria-label="清空搜索" onClick={()=>setQuery('')}><X/></button>}</label><div className="ws-tools">{mode==='quick'&&<button className="ws-manage-button shared-entry" disabled={!!composer||pending} onClick={()=>navigate('shared')}><Cloud/>共享空间</button>}{mode!=='shared'&&<button className="icon-button ws-add" aria-expanded={newMenu} disabled={!!composer||pending} aria-label="新建" title="新建" onClick={()=>{setNewMenu(v=>!v);setError('');}}><Plus/></button>}<button className={`ws-manage-button ${mode!=='quick'?'is-active':''}`} disabled={!!composer||pending} onClick={()=>navigate(mode==='quick'?'todo':'quick')}><PanelLeft/>{mode==='quick'?'整理':'返回速用'}</button><i className="toolbar-divider" aria-hidden="true"/>{toolbar}<button className="icon-button" title="收起" aria-label="收起" onClick={()=>void ipc('hide_drawer')}><ChevronUp/></button></div></header>
  {newMenu&&<div className="ws-new-menu" role="menu"><button role="menuitem" onClick={()=>start('todo')}><ListPlus/>记待办</button><button role="menuitem" onClick={()=>start('web')}><BookmarkPlus/>收藏网页</button><button role="menuitem" onClick={()=>start('text')}><AlignLeft/>保存文字</button><button role="menuitem" onClick={()=>{setNewMenu(false);choose();}}><FilePlus2/>添加文件</button></div>}
  <div className={`ws-body ${mode==='shared'?'is-shared':''} ${mode!=='quick'&&!composer&&!searching?'is-managing':''}`} onFocusCapture={()=>focus(true)} onBlurCapture={event=>{if(!event.currentTarget.contains(event.relatedTarget as Node|null))focus(false);}}>
  {composer?composerView():searching?resultsView():mode==='quick'?<div className="ws-quick"><section className="ws-recent"><div className="ws-section-head">{quickCollections}<button onClick={()=>navigate('collect')}>全部收集<ArrowUpRight/></button></div>{recent}</section><section className="ws-today"><div className="ws-section-head"><span>待办</span><button onClick={()=>navigate('todo')}>全部待办<ArrowUpRight/></button></div>{todoAdder(true)}{loading?<div className="ws-empty">正在加载…</div>:quickTodos.length?quickTodos.map(t=>todoRow(t)):<div className="ws-empty">还没有待办</div>}</section><div className="ws-shortcuts" ref={horizontalWheel}><span>常用网页</span>{bookmarks.filter(p=>p.group==='pinned').slice(0,4).map(p=><button key={p.id} onClick={()=>void openPage(p.url)} className="ws-site" title={p.title+' · '+p.url}><SiteIcon url={p.url}/><span>{p.title}</span></button>)}<button onClick={()=>start('web')}><Plus/>收藏网页</button><button className="ws-all-web" onClick={()=>navigate('web')}>全部网页<ArrowUpRight/></button></div></div>:<><nav className="ws-side" ref={horizontalWheel} aria-label="整理内容类型">{([['collect','收集',Layers],['todo','待办',ListTodo],['web','网页',Globe],['shared','共享空间',Cloud]] as const).map(([value,label,Icon])=><button key={value} className={mode===value?'active':''} aria-pressed={mode===value} onClick={()=>navigate(value)}><Icon/>{label}</button>)}</nav><div className={`ws-management ${mode==='collect'?'ws-collect-management':mode==='shared'?'ws-shared-management':''}`}>{mode==='shared'?shared:mode==='collect'?collection:mode==='todo'?<><div className="ws-section-head"><h2>待办</h2></div>{todoAdder()}<div className="ws-task-list">{todos.map(t=>todoRow(t,true))}{!todos.length&&<div className="ws-empty">输入一件事，回车添加</div>}</div></>:<><div className="ws-section-head"><h2>网页</h2><button className="ws-secondary" onClick={()=>start('web')}><Plus/>收藏网页</button></div><div className="ws-local-tabs">{([['all','全部'],['pinned','常用'],['later','稍后看']] as const).map(([value,label])=><button key={value} className={webFilter===value?'active':''} onClick={()=>setWebFilter(value)}>{label}</button>)}</div>{bookmarks.filter(p=>webFilter==='all'||p.group===webFilter).map(pageRow)}{!bookmarks.length&&<div className="ws-empty">粘贴或拖入网址即可收藏</div>}</>}</div></>}
  </div>
  <footer className={mode==='shared'?'ws-footer shared-footer':'ws-footer'}><div className="ws-footer-message" role="status">{feedback?<><Check/><span>{feedback.text}</span>{feedback.undo&&<button disabled={pending} onClick={()=>void perform(async()=>{await feedback.undo!();show('已撤销');})}><Undo2/>撤销</button>}</>:mode==='shared'?<><Info/><span>所有设备均可取用和移除，内容长期保留</span></>:null}</div></footer>
 </>;
}
