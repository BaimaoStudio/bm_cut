export interface EditorText { title:string; text:string }
export interface EditorDraft { version:1; id:string; revision:number; value:EditorText; base:EditorText; pending:EditorText|null }
export interface AutosavePorts {
  save:(value:EditorText,base:EditorText)=>Promise<EditorText>;
  put:(draft:EditorDraft)=>Promise<void>;
  clear:(revision:number)=>Promise<void>;
  localPut:(draft:EditorDraft)=>void;
  localClear:(revision:number)=>void;
}
export interface AutosaveView { value:EditorText; dirty:boolean; saving:boolean; recovered:boolean; status:string; error:string }
const copy=(value:EditorText):EditorText=>({...value});
export const sameEditorText=(a:EditorText,b:EditorText)=>a.title.trim()===b.title.trim()&&a.text===b.text;
const normalized=(value:EditorText):EditorText=>({title:value.title.trim(),text:value.text});
const key=(id:string)=>`shelf.text-draft.v1:${id}`;
export function readLocalEditorDraft(storage:Storage,id:string):EditorDraft|null {
  try{
    const value=JSON.parse(storage.getItem(key(id))??'null') as EditorDraft|null;
    const valid=(text:unknown):text is EditorText=>!!text&&typeof (text as EditorText).title==='string'&&typeof (text as EditorText).text==='string';
    return value?.version===1&&value.id===id&&Number.isSafeInteger(value.revision)&&value.revision>0&&valid(value.value)&&valid(value.base)&&(value.pending===null||valid(value.pending))?value:null;
  }catch{return null}
}
export function writeLocalEditorDraft(storage:Storage,draft:EditorDraft){storage.setItem(key(draft.id),JSON.stringify(draft))}
export function clearLocalEditorDraft(storage:Storage,id:string,revision:number){
  const current=readLocalEditorDraft(storage,id);
  if(current&&current.revision<=revision)storage.removeItem(key(id));
}
export function latestEditorDraft(a:EditorDraft|null,b:EditorDraft|null){return !a?b:!b?a:a.revision>=b.revision?a:b}

/** Serializes database writes while allowing new input during a save. */
export class EditorAutosave {
  private value:EditorText;
  private base:EditorText;
  private pending:EditorText|null=null;
  private revision:number;
  private recoveryBase:EditorDraft|null=null;
  private recovered=false;
  private error='';
  private saving=false;
  private disposed=false;
  private safeRevision=0;
  private tail:Promise<void>=Promise.resolve();
  private modelQueued=false;
  private attempt:EditorText|null=null;
  private modelTimer:ReturnType<typeof setTimeout>|undefined;
  private draftTimer:ReturnType<typeof setTimeout>|undefined;
  private listeners=new Set<(view:AutosaveView)=>void>();
  constructor(private id:string,current:EditorText,draft:EditorDraft|null,private ports:AutosavePorts){
    this.base=normalized(current);this.value=copy(current);
    this.revision=Math.max(Date.now()*1000,draft?.revision??0);
    if(draft&&!sameEditorText(draft.value,current)){
      this.value=copy(draft.value);this.recovered=true;
      if(!sameEditorText(draft.base,current)&&!(draft.pending&&sameEditorText(draft.pending,current))){
        this.recoveryBase=draft;this.error='原内容已更新，自动保存已暂停。恢复的草稿仍保留在此窗口。';
      }
    }
  }
  get view():AutosaveView {
    const dirty=!sameEditorText(this.value,this.base);
    const status=this.error?(this.safeRevision>=this.revision?'保存失败，草稿已保留':'保存失败，输入仍保留在窗口中'):this.saving?'保存中…':dirty?(this.safeRevision>=this.revision?'草稿已保存':'正在保存草稿…'):'已保存';
    return {value:copy(this.value),dirty,saving:this.saving,recovered:this.recovered,status,error:this.error};
  }
  subscribe(listener:(view:AutosaveView)=>void){this.listeners.add(listener);listener(this.view);return()=>{this.listeners.delete(listener)}}
  private emit(){if(!this.disposed)for(const listener of this.listeners)listener(this.view)}
  private record():EditorDraft {return {version:1,id:this.id,revision:this.revision,value:copy(this.value),base:copy(this.recoveryBase?.base??this.base),pending:this.recoveryBase?.pending??(this.pending?copy(this.pending):null)}}
  private checkpoint(){
    this.revision=Math.max(this.revision+1,Date.now()*1000);
    try{this.ports.localPut(this.record());this.safeRevision=this.revision}catch{/* The native journal remains available when browser storage is full. */}
  }
  private enqueue<T>(task:()=>Promise<T>):Promise<T>{
    const work=this.tail.then(task);this.tail=work.then(()=>{},()=>{});return work;
  }
  private async journal(strict=false){
    const revision=this.revision;
    if(this.view.dirty||this.pending){
      await this.ports.put(this.record());this.safeRevision=Math.max(this.safeRevision,revision);
    }else{
      try{await this.ports.clear(revision);this.ports.localClear(revision)}catch(error){if(strict)throw error}
    }
    this.emit();
  }
  start(){
    if(this.view.dirty){this.checkpoint();this.schedule()}
    else void this.enqueue(()=>this.journal()).catch(()=>{});
    this.emit();
  }
  update(value:EditorText){
    if(value.title===this.value.title&&value.text===this.value.text)return;
    this.value=copy(value);this.recovered=false;if(!this.recoveryBase)this.error='';
    this.checkpoint();this.schedule();this.emit();
  }
  private schedule(){
    if(!this.draftTimer)this.draftTimer=setTimeout(()=>{
      this.draftTimer=undefined;
      void this.enqueue(()=>this.journal()).catch(error=>{this.error=`草稿写入失败：${String(error)}`;this.emit()});
    },250);
    clearTimeout(this.modelTimer);
    if(!this.recoveryBase&&this.value.text.trim())this.modelTimer=setTimeout(()=>{this.modelTimer=undefined;this.queueSave()},800);
  }
  private queueSave(){
    if(this.disposed||this.modelQueued)return;
    this.modelQueued=true;
    const work=this.enqueue(()=>this.commit());
    const finish=()=>{
      this.modelQueued=false;
      if(!this.disposed&&this.view.dirty&&this.value.text.trim()&&(!this.error||(this.attempt&&!sameEditorText(this.value,this.attempt))))this.schedule();
    };
    void work.then(finish,finish);
  }
  private async commit(){
    if(this.recoveryBase)throw new Error(this.error);
    if(!this.view.dirty){await this.journal();return;}
    if(!this.value.text.trim()){this.error='正文不能为空，草稿已保留';this.emit();throw new Error(this.error)}
    const target=normalized(this.value);this.attempt=copy(target);this.pending=copy(target);this.saving=true;this.error='';
    this.checkpoint();this.emit();
    try{
      // Persist the in-flight snapshot before changing the primary record. A crash
      // after the commit can then distinguish it from an unrelated external edit.
      await this.ports.put(this.record());
      this.base=normalized(await this.ports.save(target,copy(this.base)));
      this.pending=null;this.checkpoint();await this.journal();
    }catch(error){
      this.pending=null;this.checkpoint();this.error=String(error);
      try{await this.journal()}catch{/* Keep the synchronous local recovery copy. */}
      throw error;
    }finally{this.saving=false;this.emit()}
  }
  private stopTimers(){clearTimeout(this.modelTimer);clearTimeout(this.draftTimer);this.modelTimer=undefined;this.draftTimer=undefined}
  async flush(){
    this.stopTimers();await this.tail;
    if(this.recoveryBase)throw new Error(this.error);
    while(this.view.dirty){await this.enqueue(()=>this.commit());await this.tail;}
    this.stopTimers();await this.enqueue(()=>this.journal());
  }
  async discard(){
    this.stopTimers();await this.tail;this.stopTimers();
    await this.ports.clear(this.revision);this.ports.localClear(this.revision);
    this.value=copy(this.base);this.pending=null;this.recoveryBase=null;this.error='';this.emit();
  }
  dispose(){this.stopTimers();this.disposed=true;this.listeners.clear()}
}
