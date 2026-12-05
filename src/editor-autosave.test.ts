import {afterEach,beforeEach,describe,expect,it,vi} from 'vitest';
import {EditorAutosave,latestEditorDraft,readLocalEditorDraft,writeLocalEditorDraft,clearLocalEditorDraft,type EditorDraft,type EditorText} from './editor-autosave';
const original:EditorText={title:'Prompt',text:'original\nbody'};
const next=(text:string):EditorText=>({title:'Prompt',text});
const clone=<T,>(value:T):T=>structuredClone(value);
function fixture(){
  const env={saved:clone(original),local:null as EditorDraft|null,native:null as EditorDraft|null,fail:false,journalFail:false,gate:null as Promise<void>|null,calls:[] as {value:EditorText;base:EditorText}[]};
  const ports={
    save:async(value:EditorText,base:EditorText)=>{env.calls.push({value:clone(value),base:clone(base)});if(env.gate)await env.gate;if(env.fail)throw new Error('disk full');expect(base).toEqual(env.saved);env.saved=clone(value);return clone(value)},
    put:async(draft:EditorDraft)=>{if(env.journalFail)throw new Error('journal unavailable');if(!env.native||draft.revision>=env.native.revision)env.native=clone(draft)},
    clear:async(revision:number)=>{if(env.native&&env.native.revision<=revision)env.native=null},
    localPut:(draft:EditorDraft)=>{env.local=clone(draft)},
    localClear:(revision:number)=>{if(env.local&&env.local.revision<=revision)env.local=null},
  };
  return {env,ports,model:new EditorAutosave('note',original,null,ports)};
}
beforeEach(()=>{vi.useFakeTimers();vi.setSystemTime(new Date('2026-11-18T00:00:00Z'))});
afterEach(()=>vi.useRealTimers());
describe('continuous editor saves and crash recovery',()=>{
  it('checkpoints each input and debounces the primary record without closing',async()=>{
    const {env,model}=fixture();model.start();model.update(next('a'));expect(env.local?.value.text).toBe('a');
    await vi.advanceTimersByTimeAsync(400);model.update(next('latest'));await vi.advanceTimersByTimeAsync(799);expect(env.calls).toHaveLength(0);
    await vi.advanceTimersByTimeAsync(1);expect(env.saved.text).toBe('latest');expect(model.view.dirty).toBe(false);expect(env.local).toBeNull();expect(env.native).toBeNull();model.dispose();
  });
  it('accepts typing during a save and flushes the latest value with the new baseline',async()=>{
    const {env,model}=fixture();let release!:()=>void;env.gate=new Promise(resolve=>{release=resolve});
    model.start();model.update(next('first'));await vi.advanceTimersByTimeAsync(800);expect(model.view.saving).toBe(true);
    model.update(next('second'));expect(model.view.value.text).toBe('second');expect(env.local?.pending?.text).toBe('first');
    const flushed=model.flush();release();await flushed;
    expect(env.saved.text).toBe('second');expect(env.calls.map(call=>call.base.text)).toEqual([original.text,'first']);expect(model.view.dirty).toBe(false);model.dispose();
  });
  it('recovers the newest draft when a crash happened after the model commit',async()=>{
    const {env,ports,model}=fixture();env.gate=new Promise(()=>{});model.start();model.update(next('first'));await vi.advanceTimersByTimeAsync(800);model.update(next('second'));
    const recovery=clone(env.local!);expect(recovery.pending?.text).toBe('first');model.dispose();
    env.gate=null;env.saved=next('first');const restored=new EditorAutosave('note',env.saved,recovery,ports);restored.start();
    expect(restored.view.recovered).toBe(true);expect(restored.view.value.text).toBe('second');await restored.flush();expect(env.saved.text).toBe('second');restored.dispose();
  });
  it('keeps a conflicting recovery draft without overwriting an external edit',async()=>{
    const {env,ports}=fixture();env.saved=next('external');const draft:EditorDraft={version:1,id:'note',revision:10,value:next('recovered'),base:original,pending:next('first')};
    const model=new EditorAutosave('note',env.saved,draft,ports);model.start();await vi.advanceTimersByTimeAsync(3000);expect(env.calls).toHaveLength(0);await expect(model.flush()).rejects.toThrow('原内容已更新');
    expect(env.local?.value.text).toBe('recovered');expect(env.local?.base).toEqual(original);
    const restored=new EditorAutosave('note',env.saved,env.local,ports);expect(restored.view.error).toContain('原内容已更新');model.dispose();restored.dispose();
  });
  it('retains failed writes and discards only changes since the last successful save',async()=>{
    const {env,model}=fixture();model.start();env.fail=true;model.update(next('first'));await vi.advanceTimersByTimeAsync(800);
    expect(env.saved).toEqual(original);expect(env.local?.value.text).toBe('first');expect(model.view.error).toContain('disk full');
    env.fail=false;await model.flush();expect(env.saved.text).toBe('first');model.update(next('unsaved'));await model.discard();
    expect(env.saved.text).toBe('first');expect(model.view.value.text).toBe('first');expect(env.native).toBeNull();expect(env.local).toBeNull();model.dispose();
  });
  it('retains blank drafts without replacing the saved body',async()=>{
    const {env,model}=fixture();model.start();model.update(next(' \n'));await vi.advanceTimersByTimeAsync(2000);expect(env.calls).toHaveLength(0);expect(env.native?.value.text).toBe(' \n');
    await expect(model.flush()).rejects.toThrow('正文不能为空');expect(env.saved).toEqual(original);model.dispose();
  });
  it('keeps the synchronous recovery copy when the native journal fails',async()=>{
    const {env,model}=fixture();model.start();env.journalFail=true;model.update(next('latest'));await vi.advanceTimersByTimeAsync(1000);
    expect(env.calls).toHaveLength(0);expect(env.local?.value.text).toBe('latest');expect(model.view.error).toContain('journal unavailable');model.dispose();
  });
  it('ignores malformed browser drafts and never clears a newer revision',()=>{
    const map=new Map<string,string>();const storage={getItem:(k:string)=>map.get(k)??null,setItem:(k:string,v:string)=>{map.set(k,v)},removeItem:(k:string)=>{map.delete(k)}} as Storage;
    const a:EditorDraft={version:1,id:'note',revision:10,value:next('a'),base:original,pending:null},b={...a,revision:20,value:next('b')};
    writeLocalEditorDraft(storage,b);clearLocalEditorDraft(storage,'note',10);expect(readLocalEditorDraft(storage,'note')).toEqual(b);expect(latestEditorDraft(a,b)).toEqual(b);
    clearLocalEditorDraft(storage,'note',20);expect(readLocalEditorDraft(storage,'note')).toBeNull();map.set('shelf.text-draft.v1:note','broken');expect(readLocalEditorDraft(storage,'note')).toBeNull();
  });
});
