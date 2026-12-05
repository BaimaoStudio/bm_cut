import { primaryPressed, primaryKey } from './platform';
import { useEffect, useImperativeHandle, useRef, useState, type FormEvent, type Ref } from 'react';
import { Check, LoaderCircle, X } from 'lucide-react';
import type { Item } from './model';

export interface ItemEditorHandle { requestClose:()=>void }

export function ItemEditor({item,close,save,standalone=false,controller}:{item:Item;close:()=>void;save:(title:string,text:string|null)=>Promise<void>;standalone?:boolean;controller?:Ref<ItemEditorHandle>}) {
  const [title,setTitle]=useState(item.title??'');
  const [text,setText]=useState(item.text??'');
  const [pending,setPending]=useState(false);
  const [error,setError]=useState('');
  const form=useRef<HTMLFormElement>(null);
  const saving=useRef(false);
  const isText=item.kind==='text';
  const canTitle=item.collection_ids.length>0||!!item.title;
  useImperativeHandle(controller,()=>({requestClose:()=>form.current?.requestSubmit()}),[]);
  useEffect(()=>{
    const previous=document.activeElement;
    const frame=requestAnimationFrame(()=>form.current?.querySelector<HTMLElement>(isText?'textarea':'input')?.focus());
    return()=>{cancelAnimationFrame(frame);if(previous instanceof HTMLElement&&previous.isConnected)previous.focus({preventScroll:true})};
  },[isText]);
  useEffect(()=>{
    const key=(event:KeyboardEvent)=>{
      if(form.current?.contains(event.target as Node)||event.isComposing||event.keyCode===229)return;
      if(event.key==='Escape'){event.preventDefault();if(!saving.current){if(standalone)form.current?.requestSubmit();else close()}}
      if(primaryPressed(event)&&event.key==='Enter'){event.preventDefault();form.current?.requestSubmit()}
      if(event.key==='Tab'&&!standalone){event.preventDefault();form.current?.querySelector<HTMLElement>('input,textarea,button:not(:disabled)')?.focus()}
    };
    window.addEventListener('keydown',key);return()=>window.removeEventListener('keydown',key);
  },[close,standalone]);
  const cancel=()=>{if(!saving.current)close()};
  const requestClose=()=>{if(!saving.current){if(standalone)form.current?.requestSubmit();else close()}};
  const submit=async(event:FormEvent)=>{
    event.preventDefault();
    if(saving.current)return;
    if(standalone&&title.trim()===(item.title??'')&&text===(item.text??'')){close();return;}
    if(isText&&!text.trim()){setError('正文不能为空，修改尚未保存');return;}
    saving.current=true;setPending(true);setError('');
    try{await save(title,isText?text:null);close()}
    catch(reason){setError(String(reason))}
    finally{saving.current=false;setPending(false)}
  };
  return <div className={`editor-layer ${standalone?'editor-window-layer':''}`} role="dialog" aria-modal={!standalone} aria-label={isText?'编辑文字':'编辑标题'}>
    <form ref={form} className={`item-editor ${isText?'':'title-only'}`} onSubmit={event=>{void submit(event)}} onKeyDown={event=>{
      if(event.nativeEvent.isComposing||event.nativeEvent.keyCode===229)return;
      if(event.key==='Escape'){event.stopPropagation();event.preventDefault();requestClose()}
      if(primaryPressed(event)&&event.key==='Enter'){event.preventDefault();form.current?.requestSubmit()}
      if(event.key==='Tab'&&!standalone){
        const controls=Array.from(form.current?.querySelectorAll<HTMLElement>('input,textarea,button:not(:disabled)')??[]);
        const index=controls.indexOf(document.activeElement as HTMLElement);
        if((event.shiftKey&&index<=0)||(!event.shiftKey&&index===controls.length-1)){
          event.preventDefault();controls[event.shiftKey?controls.length-1:0]?.focus();
        }
      }
    }}>
      {!standalone&&<div className="editor-heading"><span>{isText?'编辑文字':'编辑标题'}</span><button type="button" aria-label="关闭编辑" onClick={cancel} disabled={pending}><X/></button></div>}
      {!isText&&<div className="editor-filename" title={item.name}>{item.name}</div>}
      {canTitle&&<input className="editor-title" aria-label="编辑标题" placeholder="标题（可选）" value={title} maxLength={120} readOnly={pending} onChange={event=>setTitle(event.target.value)}/>}
      {isText&&<textarea className="editor-text" aria-label="编辑正文" value={text} readOnly={pending} onChange={event=>setText(event.target.value)}/>}
      <div className="editor-footer"><span className={error?'editor-error':'editor-shortcut'} role={error?'alert':undefined}>{error||((standalone?'关闭时自动保存 · ':'') + primaryKey + ' ↵')}</span><button type="button" disabled={pending} onClick={cancel}>{standalone?'放弃修改':'取消'}</button><button className="editor-save" type="submit" aria-label="保存修改" disabled={pending||(isText&&!text.trim())}>{pending?<LoaderCircle className="spin"/>:<Check/>}保存</button></div>
    </form>
  </div>;
}
