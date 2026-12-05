import { useCallback, useEffect, useRef, useState } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { FilePenLine, LoaderCircle, Maximize2, Minus, X } from 'lucide-react';
import { type ItemEditorHandle } from './ItemEditor';
import { AutosaveTextEditor } from './AutosaveTextEditor';
import { latestEditorDraft, readLocalEditorDraft, type EditorDraft, type EditorText } from './editor-autosave';
import { ipc } from './ipc';
import type { Item } from './model';

export function TextEditorWindow({initialId}:{initialId:string}) {
  const [item,setItem]=useState<Item|null>(null);
  const [error,setError]=useState('');
  const [draft,setDraft]=useState<EditorDraft|null>(null);
  const destroying=useRef(false);
  const controller=useRef<ItemEditorHandle>(null);
  const close=useCallback(()=>{
    if(destroying.current)return;
    destroying.current=true;
    void getCurrentWindow().destroy().catch(reason=>{destroying.current=false;setError(String(reason))});
  },[]);
  const requestClose=useCallback(()=>{
    if(destroying.current)return;
    if(controller.current)controller.current.requestClose();else close();
  },[close]);
  useEffect(()=>{
    document.documentElement.classList.add('text-editor-page');
    let cancelled=false,stop:(()=>void)|undefined;
    void(async()=>{
      stop=await getCurrentWindow().onCloseRequested(event=>{event.preventDefault();requestClose()});
      if(cancelled){stop();return;}
      const [current,nativeDraft]=await Promise.all([ipc('get_item',{id:initialId}),ipc('get_editor_draft',{id:initialId})]);
      if(current.kind!=='text')throw new Error('该内容不支持文字编辑');
      if(!cancelled){setDraft(latestEditorDraft(nativeDraft,readLocalEditorDraft(localStorage,initialId)));setItem(current)}
    })().catch(reason=>{if(!cancelled)setError(String(reason))});
    return()=>{cancelled=true;stop?.();};
  },[initialId,requestClose]);
  const save=useCallback(async(value:EditorText,base:EditorText)=>{
    const saved=await ipc('update_item',{id:initialId,title:value.title,text:value.text,expectedTitle:base.title||null,expectedText:base.text});
    setItem(saved);return {title:saved.title??'',text:saved.text??''};
  },[initialId]);
  const action=(task:()=>Promise<void>)=>{void task().catch(reason=>setError(String(reason)))};
  return <section className="text-editor-window">
    <header className="text-editor-titlebar">
      <div className="text-editor-drag" data-tauri-drag-region><FilePenLine/><span data-tauri-drag-region>文字编辑</span>{item?.title&&<small data-tauri-drag-region>{item.title}</small>}</div>
      <button aria-label="最小化编辑窗口" title="最小化" onClick={()=>action(()=>getCurrentWindow().minimize())}><Minus/></button>
      <button aria-label="最大化或还原编辑窗口" title="最大化 / 还原" onClick={()=>action(()=>getCurrentWindow().toggleMaximize())}><Maximize2/></button>
      <button className="text-editor-close" aria-label="关闭编辑窗口" title="保存并关闭" onClick={requestClose}><X/></button>
    </header>
    {error&&<div className="text-editor-window-error" role="alert">{error}</div>}
    {item?<AutosaveTextEditor key={item.id} item={item} draft={draft} close={close} save={save} controller={controller}/>:!error&&<div className="text-editor-loading"><LoaderCircle className="spin"/></div>}
  </section>;
}
