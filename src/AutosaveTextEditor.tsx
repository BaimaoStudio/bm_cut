import { primaryPressed, primaryKey } from './platform';
import { useEffect, useImperativeHandle, useRef, useState, type FormEvent, type Ref } from 'react';
import { Check, LoaderCircle } from 'lucide-react';
import { EditorAutosave, writeLocalEditorDraft, clearLocalEditorDraft, type EditorDraft, type EditorText } from './editor-autosave';
import type { ItemEditorHandle } from './ItemEditor';
import type { Item } from './model';
import { ipc } from './ipc';

interface Props {item:Item;draft:EditorDraft|null;controller:Ref<ItemEditorHandle>;close:()=>void;save:(value:EditorText,base:EditorText)=>Promise<EditorText>}
export function AutosaveTextEditor({item,draft,controller,close,save}:Props) {
  const [model]=useState(()=>new EditorAutosave(item.id,{title:item.title??'',text:item.text??''},draft,{
    save,
    put:draft=>ipc('put_editor_draft',{draft}),
    clear:throughRevision=>ipc('clear_editor_draft',{id:item.id,throughRevision}),
    localPut:draft=>writeLocalEditorDraft(localStorage,draft),
    localClear:revision=>clearLocalEditorDraft(localStorage,item.id,revision),
  }));
  const [view,setView]=useState(model.view);
  const [closing,setClosing]=useState(false);
  const [closeError,setCloseError]=useState('');
  const closingRef=useRef(false);
  const form=useRef<HTMLFormElement>(null);
  const canTitle=item.collection_ids.length>0||!!item.title;
  useEffect(()=>{
    const unsubscribe=model.subscribe(setView);model.start();
    form.current?.querySelector('textarea')?.focus();
    return()=>{unsubscribe();model.dispose()};
  },[model]);
  const finish=async(discard=false)=>{
    if(closingRef.current)return;
    closingRef.current=true;setClosing(true);setCloseError('');
    try{if(discard)await model.discard();else await model.flush();close()}
    catch(error){setCloseError(String(error))}
    finally{closingRef.current=false;setClosing(false)}
  };
  useImperativeHandle(controller,()=>({requestClose:()=>form.current?.requestSubmit()}),[]);
  useEffect(()=>{
    const key=(event:KeyboardEvent)=>{
      if(event.isComposing||event.keyCode===229)return;
      if(event.key==='Escape'||(primaryPressed(event)&&event.key==='Enter')){event.preventDefault();form.current?.requestSubmit()}
      if(primaryPressed(event)&&event.key.toLowerCase()==='s'){event.preventDefault();setCloseError('');void model.flush().catch(error=>setCloseError(String(error)))}
    };
    window.addEventListener('keydown',key);return()=>window.removeEventListener('keydown',key);
  },[model]);
  const submit=(event:FormEvent)=>{event.preventDefault();void finish()};
  const error=closeError||view.error;
  return <div className="editor-layer editor-window-layer" role="dialog" aria-label="编辑文字" aria-modal="false">
    <form className="item-editor" ref={form} onSubmit={submit}>
      {canTitle&&<input className="editor-title" aria-label="编辑标题" placeholder="标题（可选）" maxLength={120} value={view.value.title} readOnly={closing} onChange={event=>{setCloseError('');model.update({...model.view.value,title:event.target.value})}}/>}
      <textarea className="editor-text" aria-label="编辑正文" value={view.value.text} readOnly={closing} onChange={event=>{setCloseError('');model.update({...model.view.value,text:event.target.value})}}/>
      <div className="editor-footer">
        <span className={error?'editor-error':'editor-shortcut'} role={error?'alert':'status'} aria-label={error?undefined:'自动保存状态'}>{error||(view.recovered?'已恢复草稿 · ':'')+view.status}</span>
        {(view.dirty||error)&&<button type="button" disabled={closing} onClick={()=>{void finish(true)}}>放弃未保存修改</button>}
        <button className="editor-save" type="submit" aria-label="保存修改" title={primaryKey + " + Enter"} disabled={closing}>{closing?<LoaderCircle className="spin"/>:<Check/>}完成</button>
      </div>
    </form>
  </div>;
}
