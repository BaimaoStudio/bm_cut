import { useEffect, useRef, useState } from 'react';
import { Layers, Star, Plus, Pencil, Trash2, Check, FolderPlus, X } from 'lucide-react';
import { horizontalWheel } from './horizontalWheel';
import { ipc } from './ipc';
import type { Collection, Item } from './model';

interface Props {
  collections:Collection[];value:string;count?:number;dropTarget:string|null;allLabel?:string;
  change:(value:string)=>void;refresh:()=>Promise<void>;error:(message:string)=>void;busy:(value:boolean)=>void;expanded:boolean;
}
export function CollectionTabs({collections,value,count,dropTarget,allLabel='收集',change,refresh,error,busy,expanded}:Props) {
  const [editor,setEditor]=useState<{id?:string;name:string}|null>(null);
  const [menu,setMenu]=useState<{id:string;x:number;y:number}|null>(null);
  const input=useRef<HTMLInputElement>(null);
  const popup=useRef<HTMLDivElement>(null);
  useEffect(()=>{busy(!!editor||!!menu);return()=>busy(false)},[editor,menu,busy]);
  useEffect(()=>{if(editor){input.current?.focus();input.current?.select();}},[editor?.id,!!editor]);
  useEffect(()=>{if(!expanded){setMenu(null);setEditor(null)}},[expanded]);
  useEffect(()=>{
    if(!menu)return;
    const dismiss=(event:PointerEvent)=>{if(!popup.current?.contains(event.target as Node))setMenu(null)};
    window.addEventListener('pointerdown',dismiss);return()=>window.removeEventListener('pointerdown',dismiss);
  },[menu]);
  const save=async()=>{
    if(!editor)return;
    try{const id=await ipc('save_collection',{id:editor.id??null,name:editor.name});await refresh();setEditor(null);change(id)}catch(reason){error(String(reason))}
  };
  const tab=(id:string,label:string,small?:number)=><button key={id} data-collection={id} aria-pressed={value===id} className={`${value===id?'active':''} ${dropTarget===id?'drop-tab-target':''}`} onClick={()=>change(id)} onContextMenu={event=>{
    if(id==='all'||id==='important')return;
    event.preventDefault();setMenu({id,x:Math.min(event.clientX,window.innerWidth-180),y:Math.min(event.clientY,180)});
  }} title={label}>{id==='all'?<Layers/>:id==='important'?<Star/>:null}<span>{label}</span>{small!==undefined&&<small>{small||''}</small>}</button>;
  return <>
    <div className="tabs" ref={horizontalWheel}>
      {tab('all',allLabel,count)}{tab('important','重要')}{collections.length>0&&<span className="collection-divider" aria-hidden="true"/>}
      {collections.map(collection=>editor?.id===collection.id?<input key={collection.id} ref={input} className="collection-name-input" aria-label="合集名称" value={editor.name} maxLength={24} onChange={event=>setEditor({...editor,name:event.target.value})} onKeyDown={event=>{event.stopPropagation();if(event.key==='Enter')void save();if(event.key==='Escape')setEditor(null)}}/>:tab(collection.id,collection.name))}
      {editor&&!editor.id?<input ref={input} className="collection-name-input" aria-label="合集名称" value={editor.name} maxLength={24} onChange={event=>setEditor({...editor,name:event.target.value})} onKeyDown={event=>{event.stopPropagation();if(event.key==='Enter')void save();if(event.key==='Escape')setEditor(null)}}/>:<button className="add-collection" title="新建合集" aria-label="新建合集" onClick={()=>setEditor({name:''})}><Plus/></button>}
    </div>
    {menu&&<div ref={popup} className="collection-menu" style={{left:menu.x,top:menu.y}} role="menu">
      <button role="menuitem" onClick={()=>{const collection=collections.find(c=>c.id===menu.id);if(collection)setEditor({id:collection.id,name:collection.name});setMenu(null)}}><Pencil/>重命名</button>
      <button role="menuitem" title="删除合集，保留其中内容" onClick={async()=>{try{await ipc('delete_collection',{id:menu.id});if(value===menu.id)change('all');setMenu(null);await refresh()}catch(reason){error(String(reason))}}}><Trash2/>删除合集</button>
    </div>}
  </>;
}

export interface Picker {ids:string[];x:number;y:number}
export function CollectionPicker({picker,collections,items,close,error}:{picker:Picker;collections:Collection[];items:Item[];close:()=>void;error:(message:string)=>void}) {
  const popup=useRef<HTMLDivElement>(null);
  useEffect(()=>{const outside=(event:PointerEvent)=>{if(!popup.current?.contains(event.target as Node))close()};window.addEventListener('pointerdown',outside);return()=>window.removeEventListener('pointerdown',outside)},[close]);
  return <div ref={popup} className="collection-picker" style={{left:Math.max(12,Math.min(picker.x,window.innerWidth-220)),top:Math.max(72,Math.min(picker.y,112))}}>
    <div className="picker-title"><span><FolderPlus/>加入合集{picker.ids.length>1?` · ${picker.ids.length}`:''}</span><button aria-label="关闭合集选择" onClick={close}><X/></button></div>
    <div className="picker-options" role="menu">{collections.length?collections.map(collection=>{
      const checked=picker.ids.every(id=>items.find(item=>item.id===id)?.collection_ids.includes(collection.id));
      return <button key={collection.id} role="menuitemcheckbox" aria-checked={checked} onClick={async()=>{try{await ipc('set_collection',{ids:picker.ids,collection:collection.id,value:!checked})}catch(reason){error(String(reason))}}}><span>{collection.name}</span>{checked&&<Check/>}</button>;
    }):<span className="picker-empty">先用「＋」新建合集</span>}</div>
  </div>;
}

