import { primaryPressed, primaryKey } from './platform';
import { useRef, type FormEvent } from 'react';
import { LoaderCircle, Plus, TextCursorInput } from 'lucide-react';

interface Props {
  value: string;
  title: string;
  pending: boolean;
  change: (value: string) => void;
  changeTitle: (value: string) => void;
  focus: (value: boolean) => void;
  save: () => Promise<void>;
}

export function TextComposer({value,title,pending,change,changeTitle,focus,save}:Props) {
  const form=useRef<HTMLFormElement>(null);
  const submit=(event:FormEvent)=>{event.preventDefault();if(value.trim()&&!pending)void save()};
  return <form className="text-composer" aria-label="添加文字到当前合集" ref={form} onSubmit={submit}>
    <label className="composer-heading" htmlFor="collection-text"><TextCursorInput/>写点文字</label>
    <input className="composer-title" aria-label="文字标题" placeholder="标题（可选）" maxLength={120} value={title} readOnly={pending} onChange={event=>changeTitle(event.target.value)} onFocus={()=>focus(true)} onBlur={()=>focus(false)} onKeyDown={event=>{
      if(event.key==='Enter'&&!event.nativeEvent.isComposing&&event.nativeEvent.keyCode!==229){event.preventDefault();if(primaryPressed(event))form.current?.requestSubmit();else form.current?.querySelector('textarea')?.focus()}
    }}/>
    <textarea id="collection-text" aria-label="合集文字" placeholder="输入内容…" value={value} readOnly={pending} aria-busy={pending}
      onChange={event=>change(event.target.value)} onFocus={()=>focus(true)} onBlur={()=>focus(false)}
      onKeyDown={event=>{
        if(event.key==='Enter'&&primaryPressed(event)&&!event.nativeEvent.isComposing&&event.nativeEvent.keyCode!==229){
          event.preventDefault();form.current?.requestSubmit();
        }
      }}/>
    <div className="composer-footer"><span title={primaryKey + " + Enter 保存"}>{primaryKey} ↵</span><button type="submit" aria-label="添加文字" disabled={!value.trim()||pending}>{pending?<LoaderCircle className="spin"/>:<Plus/>}添加</button></div>
  </form>;
}
