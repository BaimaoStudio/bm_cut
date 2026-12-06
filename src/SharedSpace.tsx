import { isMac, primaryPressed, primaryKey } from './platform';
import {useCallback,useEffect,useLayoutEffect,useMemo,useRef,useState,type ClipboardEvent} from 'react';
import {convertFileSrc,invoke,isTauri} from '@tauri-apps/api/core';
import {listen} from '@tauri-apps/api/event';
import {open} from '@tauri-apps/plugin-dialog';
import {AlignLeft,ArrowUp,Check,Cloud,CloudOff,ChevronRight,Folder,FolderOpen,Copy,Download,FolderPlus,Image as ImageIcon,LoaderCircle,Paperclip,RefreshCw,Trash2,UploadCloud,X} from 'lucide-react';
import {ipc} from './ipc';
import { DocumentIcon } from './PreviewIcons';
import {formatSize} from './model';
import {maxSharedBytes,sharedRows,sharedTitle,transferLabel,type SharedRow,type SharedSnapshot,type SharedAction} from './shared-model';
import './shared.css';

interface Props {
  visible:boolean;blocked:boolean;query:string;drop:{x:number;y:number}|null;
  notify:(message:string,error?:boolean)=>void;
}
const empty:SharedSnapshot={items:[],tasks:[],last_sync:0};
const stamp=(at:number)=>new Date(at).toLocaleString('zh-CN',{month:'2-digit',day:'2-digit',hour:'2-digit',minute:'2-digit',hour12:false});
const label={copy:'复制',preview:'预览',save:'另存为',collect:'加入本地收集'};
const icons={copy:Copy,save:Download,collect:FolderPlus,preview:ImageIcon};

export function SharedSpace({visible,blocked,query,drop,notify}:Props){
  const [snapshot,setSnapshot]=useState(empty);
  const [ready,setReady]=useState(false);
  const [error,setError]=useState('');
  const [loading,setLoading]=useState(false);
  const [progress,setProgress]=useState<Record<string,number>>({});
  const [draft,setDraft]=useState('');
  const [image,setImage]=useState<{file:File;url:string}|null>(null);
  const [sending,setSending]=useState(false);
  const [toggled,setToggled]=useState(new Set<string>());
  useEffect(()=>setToggled(new Set()),[query]);
  const [receive,setReceive]=useState<{key:string;action:SharedAction}|null>(null);
  const [preview,setPreview]=useState<{entry:SharedRow;content:string}|null>(null);
  const [removing,setRemoving]=useState<string|null>(null);
  const [zoom,setZoom]=useState(false);
  const [over,setOver]=useState(false);
  const target=useRef<HTMLDivElement>(null);
  const space=useRef<HTMLElement>(null);
  const refreshing=useRef(false);
  const version=useRef(0);
  const active=useRef(true);
  const sendingRef=useRef(false);
  const apply=useCallback(async()=>{
    const ticket=++version.current;
    const cached=await ipc('shared_list',{refresh:false});
    if(active.current){setSnapshot(prev=>ticket===version.current||!prev.last_sync?cached:prev);setReady(true)}
  },[]);
  const refresh=useCallback(async()=>{
    if(refreshing.current||!isTauri())return;
    refreshing.current=true;setLoading(true);
    const ticket=++version.current;
    try{
      const next=await ipc('shared_list',{refresh:true});
      if(!active.current)return;
      if(ticket===version.current)setSnapshot(next);else await apply();
      setReady(true);setError('');
    }catch(e){
      if(active.current){setError(String(e));await apply().catch(()=>{});}
    }finally{refreshing.current=false;if(active.current)setLoading(false)}
  },[apply]);
  useEffect(()=>{
    active.current=true;
    if(!isTauri()){setError('请在随手台桌面版中使用共享空间');return}
    void apply().catch(e=>setError(String(e)));
    const changed=listen('shared-changed',()=>void apply().catch(e=>setError(String(e))));
    const updating=listen<{id:string;progress:number}>('shared-progress',({payload:p})=>{
      setProgress(prev=>({...prev,[p.id]:p.progress}));
    });
    const finished=listen<{id:string}>('shared-finished',({payload:p})=>setProgress(prev=>{const next={...prev};delete next[p.id];return next}));
    return()=>{active.current=false;for(const p of [changed,updating,finished])void p.then(stop=>stop())};
  },[apply]);
  useEffect(()=>{
    if(!visible)return;
    void refresh();
    const timer=window.setInterval(()=>void refresh(),15000);
    return()=>window.clearInterval(timer);
  },[visible,refresh]);
  useEffect(()=>()=>{if(image)URL.revokeObjectURL(image.url)},[image]);
  useEffect(()=>()=>{
    if(preview?.entry.kind==='image')void ipc('shared_close_preview',{id:preview.entry.id}).catch(()=>{});
  },[preview]);
  useEffect(()=>{
    if(!preview&&!removing)return;
    const esc=(event:KeyboardEvent)=>{
      if(event.key==='Escape'&&!event.isComposing&&!blocked){
        event.preventDefault();event.stopImmediatePropagation();setPreview(null);setRemoving(null);
      }
    };
    window.addEventListener('keydown',esc,true);
    return()=>window.removeEventListener('keydown',esc,true);
  },[preview,removing,blocked]);
  const enabled=visible&&ready&&!blocked&&!preview&&!removing&&!sending;
  const dropArea=isMac?space:target;
  async function importConfig(){
    try {
      if(await ipc('import_shared_config')){
        await apply();
        setError('');
        await refresh();
      }
    }catch(e){notify(String(e))}
  }
  useLayoutEffect(()=>{
    const el=dropArea.current;
    if(!isTauri()||!el||!enabled)return;
    const sync=()=>{
      const r=el.getBoundingClientRect();
      const zone={left:r.left,right:r.right,top:Math.max(r.top,0),bottom:Math.min(r.bottom,window.innerHeight)};
      void ipc('shared_drop_zone',{zone}).catch(e=>notify(String(e)));
    };
    const resize=new ResizeObserver(sync);resize.observe(el);sync();
    window.addEventListener('resize',sync);window.addEventListener('scroll',sync,true);
    return()=>{
      resize.disconnect();window.removeEventListener('resize',sync);window.removeEventListener('scroll',sync,true);
      void ipc('shared_drop_zone',{zone:null}).catch(()=>{});
    };
  },[enabled,notify]);
  useLayoutEffect(()=>{
    const r=dropArea.current?.getBoundingClientRect();
    setOver(!!(enabled&&drop&&r&&drop.x>=r.left&&drop.x<r.right&&drop.y>=r.top&&drop.y<r.bottom));
  },[drop,enabled]);
  function paste(e:ClipboardEvent){
    const file=Array.from(e.clipboardData.files).find(f=>f.type.startsWith('image/'));
    if(!file)return;
    e.preventDefault();
    if(file.size>maxSharedBytes){notify('单张图片不能超过 100 MB');return}
    if(sendingRef.current)return;
    setImage({file,url:URL.createObjectURL(file)});
  }
  async function send(files:'file'|'folder'|null=null){
    if(sendingRef.current||!ready)return;
    sendingRef.current=true;setSending(true);
    try{
      if(files){
        const paths=await open({multiple:true,directory:files==='folder',title:files==='folder'?'选择要发送的文件夹':'选择要发送到共享空间的文件'});
        if(!paths?.length)return;
        await ipc('shared_send',{source:{kind:'files',paths}});
      }else if(image){
        await invoke('shared_send_image',new Uint8Array(await image.file.arrayBuffer()));setImage(null);
      }else if(draft.trim()){
        await ipc('shared_send',{source:{kind:'text',text:draft}});setDraft(prev=>prev===draft?'':prev);
      }
      await apply();
    }catch(e){notify(String(e))}finally{sendingRef.current=false;setSending(false)}
  }
  async function take(entry:SharedRow,action:SharedAction){
    if(receive)return;
    setReceive({key:entry.key,action});setProgress(p=>({...p,[entry.id]:0}));
    try{
      const result=await ipc('shared_receive',{id:entry.id,member:entry.member,action});
      if(result===null)return;
      if(action==='preview'){
        if(!active.current){if(entry.kind==='image')void ipc('shared_close_preview',{id:entry.id});return}
        setZoom(false);setPreview({entry,content:result});
      }
      else notify(result,false);
    }catch(e){notify(String(e));void refresh()}
    finally{setReceive(null);setProgress(p=>{const n={...p};delete n[entry.id];return n})}
  }
  async function task(id:string,retry=false){
    setRemoving(null);
    try{await ipc(retry?'shared_retry':'shared_remove',{id});await apply()}catch(e){notify(String(e))}
  }
  function actionButton(item:SharedRow,action:SharedAction,showText=false){
    const Icon=icons[action];
    return <button className={showText?'ws-secondary':'ws-row-icon'} disabled={!!receive} title={label[action]} aria-label={label[action]} onClick={()=>void take(item,action)}><Icon/>{showText&&label[action]}</button>;
  }
  const filtered=useMemo(()=>sharedRows(snapshot.items,query,toggled),[snapshot.items,query,toggled]);
  function toggleFolder(key:string){
    setToggled(prev=>{const next=new Set(prev);if(!next.delete(key))next.add(key);return next});
  }
  return <section ref={space} className="shared-space" aria-label="共享空间" onPaste={paste}>
    <div className="shared-head">
      <h2>共享空间</h2>
      <span className={error?'share-offline':''} role="status">
        {error?<><CloudOff/>{ready?'离线 · 显示上次内容':error}</>:loading?<><LoaderCircle className="spin"/>正在同步</>:snapshot.last_sync?<><Check/>已同步 {stamp(snapshot.last_sync)}</>:null}
      </span>
      <button className="ws-row-icon" title="刷新共享空间" aria-label="刷新共享空间" onClick={()=>void refresh()} disabled={loading}><RefreshCw/></button>
    </div>
    
      <div className="shared-feed">
        {error&&ready&&<div className="share-warning" role="alert">{error}，稍后将自动刷新</div>}
        {snapshot.tasks.map(job=><div className="share-transfer" key={job.id}>
          {job.error?<CloudOff/>:<LoaderCircle className="spin"/>}
          <span>{job.name}</span>
          {job.error?<><small title={job.error}>{job.error}</small><button className="ws-secondary" onClick={()=>void task(job.id,true)}><RefreshCw/>重试{job.action==='remove'?'移除':''}</button></>:<small>{transferLabel(job.action,progress[job.id])}</small>}
        </div>)}
        {!filtered.length&&!snapshot.tasks.length&&<div className="shared-empty"><Cloud/><b>{query?'没有匹配的共享内容':!ready&&error?'共享空间暂不可用':loading?'正在获取共享列表':'还没有共享内容'}</b>{isMac&&!ready&&error?.includes('未配置共享空间')?<><span>选择原设备的 shared-space.local.json，连接后即可拖入文件或文件夹。</span><button className="ws-primary" onClick={()=>void importConfig()}>导入共享配置</button></>:<span>{query?'换个关键词试试':error?'可继续使用本地收集':'在发送区添加内容，或右键本地条目选择「发送到共享空间」'}</span>}</div>}
        {filtered.map(item=>{
          const first=item.kind==='file'?'save':'preview';
          const title=sharedTitle(item);
          const busy=receive?.key===item.key;
          const folder=item.kind==='folder';
          const deleting=snapshot.tasks.some(t=>t.id===item.id&&t.action==='remove');
          return <article key={item.key} className={'share-row'+(item.depth?' share-child':'')} style={{paddingLeft:Math.min(item.depth,5)*18}} aria-label={title}>
            <button className="share-main" title={title} disabled={!!receive||deleting} aria-expanded={folder&&item.count?item.expanded:undefined} onClick={()=>folder?toggleFolder(item.key):void take(item,first)}>
              {folder&&<ChevronRight className={'share-chevron'+(item.count?'':' empty')}/>}
              <span className={'share-icon '+item.kind}>{folder?(item.expanded?<FolderOpen/>:<Folder/>):item.thumbnail?<img alt="" src={'data:image/png;base64,'+item.thumbnail}/>:item.kind==='text'?<AlignLeft/>:item.kind==='image'?<ImageIcon/>:<DocumentIcon name={item.name}/>}</span>
              <span><strong>{title}</strong><small>{folder?(item.count?item.count+' 项':'空文件夹')+' · ':''}{!item.depth&&stamp(item.sent_at)+' · '}{formatSize(item.size)}{item.title?' · '+(item.kind==='text'?item.summary:item.name):''}</small></span>
            </button>
            {!item.depth&&removing===item.id?<div className="share-confirm" role="alert">{folder?'所有设备将移除此文件夹及全部内容':'所有设备将看不到这条内容'}<button onClick={()=>void task(item.id)}>确认移除</button><button onClick={()=>setRemoving(null)}>取消</button></div>:
              busy?<small className="share-downloading"><LoaderCircle className="spin"/>{label[receive.action]} {Math.round((progress[item.id]||0)*100)}%</small>:
              <div className={'share-actions'+(folder||item.depth?' share-compact':'')}>
                {folder?<button className="ws-secondary" disabled={!!receive||deleting} onClick={()=>void take(item,'save')} title="下载文件夹" aria-label="下载文件夹"><Download/>下载文件夹</button>:<>
                {item.kind!=='file'&&actionButton(item,'copy',true)}
                {item.kind!=='text'&&actionButton(item,'save',item.kind==='file')}
                {actionButton(item,'collect')}</>}
                {!item.depth&&<button className="ws-row-icon" disabled={!!receive||deleting} title="从共享空间移除" aria-label="从共享空间移除" onClick={()=>setRemoving(item.id)}><Trash2/></button>}
              </div>}
          </article>
        })}
      </div>
      <section className="share-panel"><h3>发送到共享空间</h3>
      <div ref={target} className={'share-composer'+(over?' drag-over':'')} data-shared-drop="">
        <div className="share-write">
        {image?<div className="share-image"><img src={image.url} alt="待发送的截图"/><button className="ws-row-icon" aria-label="取消截图" onClick={()=>setImage(null)}><X/></button></div>:
          <textarea aria-label="共享文字" placeholder="输入文字，或粘贴截图…" value={draft} disabled={sending||!ready}
            onChange={e=>setDraft(e.target.value)} onKeyDown={e=>{
              if(e.key==='Enter'&&primaryPressed(e)&&!e.nativeEvent.isComposing&&e.nativeEvent.keyCode!==229){
                e.preventDefault();void send();
              }
            }}/>}
        <div className="share-send-bar">
          <button className="ws-row-icon" aria-label="选择文件发送" title="选择文件发送" disabled={sending||!ready} onClick={()=>void send('file')}><Paperclip/></button>
          <button className="ws-row-icon" aria-label="选择文件夹发送" title="选择文件夹发送" disabled={sending||!ready} onClick={()=>void send('folder')}><FolderPlus/></button>
          <span>{image?formatSize(image.file.size):primaryKey+' + Enter'}</span>
          <button className="ws-primary" disabled={!ready||sending||(!image&&!draft.trim())} onClick={()=>void send()}>{sending?<LoaderCircle className="spin"/>:<ArrowUp/>}发送</button>
        </div>
        </div>
        <button className="share-file-target" onClick={()=>void send('file')} disabled={sending||!ready}>
          <UploadCloud/><span>{!ready&&error?'请先连接共享空间':over?'松开发送到所有设备':'拖入文件或文件夹'}</span><small>单个文件最多 100 MB</small>
        </button>
        {over&&<div className="share-flow"><UploadCloud/>松开发送到所有设备</div>}
      </div>
      </section>
    {preview&&<div className="shared-viewer" role="dialog" aria-label="共享内容预览">
      <header><strong>{sharedTitle(preview.entry)}</strong>{actionButton(preview.entry,'copy',true)}
        {preview.entry.kind==='image'&&actionButton(preview.entry,'save',true)}
        <button aria-label="关闭预览" onClick={()=>setPreview(null)}><X/></button></header>
      <div className={'share-viewer-content'+(zoom?' zoom':'')}>
        {preview.entry.kind==='text'?<pre>{preview.content}</pre>:<img alt={preview.entry.name} src={convertFileSrc(preview.content)} onClick={()=>setZoom(z=>!z)}/>}
      </div>
    </div>}
  </section>;
}
