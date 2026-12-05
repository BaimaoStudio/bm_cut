import { primaryPressed } from './platform';
import { memo, useEffect, useMemo, useRef, useState, type MouseEvent, type DragEvent, type ReactNode } from 'react';
import { convertFileSrc } from '@tauri-apps/api/core';
import { Copy, Star, Trash2, Image as ImageIcon, ArrowUpRight, FolderPlus, MoreHorizontal, Pencil, CloudUpload } from 'lucide-react';
import { type Item, formatSize, isLongImage, previewWidth, groupEntries } from './model';
import { horizontalWheel } from './horizontalWheel';
import { DocumentIcon } from './PreviewIcons';
import { Provenance } from './Provenance';

interface Props {
  items: Item[];
  selected: string[];
  select: (item: Item, multiple: boolean) => void;
  copy: (item: Item) => void;
  view: (item: Item) => void;
  drag: (event: DragEvent, item: Item) => void;
  activate:(item:Item)=>void;
  menu: (value: ItemMenuState) => void;
  pasteTarget:string|null;
  leading?:ReactNode;
}

export interface ItemMenuState { item: Item; x: number; y: number }
interface MenuProps {
  value: ItemMenuState;
  close: () => void;
  copy: (item: Item) => void;
  star: (item: Item) => void;
  remove: (item: Item) => void;
  view: (item: Item) => void;
  assign: (item: Item, point: {x:number;y:number}) => void;
  edit: (item: Item) => void;
  share: (item: Item) => void;
  shareCount: number;
}

export function ItemMenu({value,close,...actions}:MenuProps) {
  const ref=useRef<HTMLDivElement>(null);
  useEffect(()=>{
    const outside=(event:PointerEvent)=>{if(!ref.current?.contains(event.target as Node))close()};
    document.addEventListener('pointerdown',outside,true);
    ref.current?.querySelector<HTMLButtonElement>('button')?.focus({preventScroll:true});
    return()=>document.removeEventListener('pointerdown',outside,true);
  },[close]);
  const {item}=value;
  const editable=item.kind==='text'||item.collection_ids.length>0||!!item.title;
  const menuHeight=(item.kind==='image'?213:183)+(editable?29:0);
  const run=(action:()=>void)=>{close();action()};
  return <div className="item-menu" role="menu" aria-label="内容操作" ref={ref}
    style={{left:Math.max(8,Math.min(value.x-172,window.innerWidth-180)),top:Math.max(8,Math.min(value.y,window.innerHeight-menuHeight))}}
    onKeyDown={event=>{
      if(event.key==='Escape'){event.stopPropagation();close();return;}
      if(!['ArrowDown','ArrowUp','Home','End'].includes(event.key))return;
      event.preventDefault();
      const buttons=Array.from(ref.current?.querySelectorAll('button')??[]);
      const index=buttons.indexOf(document.activeElement as HTMLButtonElement);
      const next=event.key==='Home'?0:event.key==='End'?buttons.length-1:(index+(event.key==='ArrowDown'?1:-1)+buttons.length)%buttons.length;
      buttons[next]?.focus();
    }}>
    <button role="menuitem" onClick={()=>run(()=>actions.copy(item))}><Copy/>复制</button>
    {item.kind==='image'&&<button role="menuitem" onClick={()=>run(()=>actions.view(item))}><ArrowUpRight/>查看图片</button>}
    {editable&&<button role="menuitem" onClick={()=>run(()=>actions.edit(item))}><Pencil/>{item.kind==='text'?'编辑':'编辑标题'}</button>}
    <button role="menuitem" onClick={()=>run(()=>actions.star(item))}><Star/>{item.important?'移出重要':'加入重要'}</button>
    <button role="menuitem" onClick={()=>run(()=>actions.assign(item,{x:value.x,y:value.y}))}><FolderPlus/>加入合集</button>
    <button role="menuitem" onClick={()=>run(()=>actions.share(item))}><CloudUpload/>发送到共享空间{actions.shareCount>1?` (${actions.shareCount})`:''}</button>
    <div className="menu-divider"/>
    <button role="menuitem" className="danger" onClick={()=>run(()=>actions.remove(item))}><Trash2/>删除暂存副本</button>
  </div>;
}

function Metadata({item,long=false}:{item:Item;long?:boolean}) {
  const time=new Intl.DateTimeFormat('zh-CN',{hour:'2-digit',minute:'2-digit'}).format(item.updated_at);
  return <div className="material-meta">
    {item.kind==='image'&&<div className="meta-title"><span className="filename" title={item.title||item.name}>{item.title||item.name}</span>{long&&<span className="long-label">长图</span>}{item.important&&<Star/>}</div>}
    <div className="meta-origin">{item.kind==='text'&&item.important&&<Star className="file-star"/>}<Provenance item={item}/><span className="meta-dot">·</span><time title={new Date(item.updated_at).toLocaleString('zh-CN')}>{time}</time></div>
  </div>;
}

const Entry = memo(function Entry({ item, props }: { item: Item; props: Omit<Props, 'items'|'leading'> }) {
  const movement = useRef({ x: 0, y: 0, dragged: false });
  const long = isLongImage(item);
  const click = (event: MouseEvent) => {
    if (movement.current.dragged) return;
    if (event.ctrlKey || event.metaKey) props.select(item, true);
    else props.activate(item);
  };
  return <article
    className={`${item.kind === 'file' ? 'file-row' : 'material'} ${item.kind} ${long ? 'long-image' : ''} ${props.selected.includes(item.id) ? 'selected' : ''}`}
    style={item.kind !== 'file' ? { width: previewWidth(item) } : undefined}
    tabIndex={0} title={props.pasteTarget?`点击粘贴到 ${props.pasteTarget}`:item.kind==='image'?'点击查看图片':'点击复制'} aria-label={item.title||(item.kind === 'text' ? item.text?.slice(0, 100) : item.name)} draggable={!!item.path}
    onPointerDown={event => { movement.current = { x: event.clientX, y: event.clientY, dragged: false }; }}
    onPointerMove={event => { if (event.buttons === 1 && Math.hypot(event.clientX - movement.current.x, event.clientY - movement.current.y) > 5) movement.current.dragged = true; }}
    onDragStart={event => { movement.current.dragged = true; props.drag(event, item); }}
    onClick={click} onContextMenu={event=>{event.preventDefault();props.menu({item,x:event.clientX,y:event.clientY})}}
    onKeyDown={event => {
      if (event.target !== event.currentTarget) return;
      if (event.key === 'Enter') props.activate(item);
      if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')) { event.preventDefault();const rect=event.currentTarget.getBoundingClientRect();props.menu({item,x:rect.right-6,y:rect.top+32}); }
      if (event.key === ' ' && primaryPressed(event)) { event.preventDefault(); props.select(item, true); }
    }}
  >
    {item.kind === 'image' ? <>
      <div className="image-preview">
        {item.thumbnail ? <img src={convertFileSrc(item.thumbnail)} alt={item.name} loading="lazy" decoding="async" draggable={false} /> : <ImageIcon />}
        <button className="image-open" title="查看图片" aria-label="查看图片" onClick={event => { event.stopPropagation(); props.view(item); }}><ArrowUpRight /></button>
      </div>
      <Metadata item={item} long={long}/>
    </> : item.kind === 'text' ? <>
      <div className="text-preview">{item.title&&<h3 title={item.title}>{item.title}</h3>}<p>{item.text}</p></div>
      <Metadata item={item}/>
    </> : <>
      <DocumentIcon name={item.name}/>
      <div className="file-name" title={new Date(item.updated_at).toLocaleString('zh-CN')}><span title={item.name}>{item.title||item.name}</span><small>{item.title?<span className="original-filename" title={item.name}>{item.name}</span>:formatSize(item.size)}<Provenance item={item}/></small></div>
      {item.important && <Star className="file-star" />}
    </>}
    <div className="item-actions" onClick={event => event.stopPropagation()}>
      <button title="复制" aria-label="复制" onClick={() => props.copy(item)}><Copy /></button>
      <button title="更多" aria-label="更多" aria-haspopup="menu" onClick={event=>{const rect=event.currentTarget.getBoundingClientRect();props.menu({item,x:rect.right,y:rect.bottom+5})}}><MoreHorizontal/></button>
    </div>
  </article>;
});

export const ContentStrip = memo(function ContentStrip({ items, leading, selected,select,copy,view,drag,activate,menu,pasteTarget }: Props) {
  const props=useMemo(()=>({selected,select,copy,view,drag,activate,menu,pasteTarget}),[selected,select,copy,view,drag,activate,menu,pasteTarget]);
  const rail = useRef<HTMLDivElement>(null);
  const [limit, setLimit] = useState(60);
  useEffect(() => { setLimit(60); if (rail.current) rail.current.scrollLeft = 0; }, [items]);
  useEffect(() => horizontalWheel(rail.current), []);
  return <div className="content-rail" ref={rail} onScroll={event => {
    const element = event.currentTarget;
    if (element.scrollLeft + element.clientWidth > element.scrollWidth - 500 && limit < items.length) setLimit(value => value + 60);
  }}>
    {leading}
    {groupEntries(items.slice(0, limit)).map(entry => entry.kind === 'files'
      ? <div className="file-group" key={entry.items[0].id}><div className="file-stack" data-files={entry.items.length}>{entry.items.map(item => <Entry key={item.id} item={item} props={props} />)}</div></div>
      : <Entry key={entry.item.id} item={entry.item} props={props} />)}
  </div>;
});
