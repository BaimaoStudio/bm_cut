import type {Kind} from './model';

export interface SharedEntry {
  id:string; kind:Kind; name:string; title:string|null; summary:string;
  thumbnail:string|null; size:number; sent_at:number;
}
export interface SharedTask {id:string; name:string; action:'send'|'remove'; error:string|null}
export interface SharedSnapshot {items:SharedEntry[]; tasks:SharedTask[]; last_sync:number}
export type SharedSource={kind:'text';text:string}|{kind:'files';paths:string[]}|{kind:'local';ids:string[]};
export type SharedAction='copy'|'preview'|'save'|'collect';
export const maxSharedBytes=100*1024*1024;
export const sharedTitle=(entry:SharedEntry)=>entry.title||(entry.kind==='text'?entry.summary.trim().split(/\r?\n/)[0]||'文字':entry.name);
export function sharedMatches(item:SharedEntry,query:string){
  return [item.title,item.summary,item.name].join('\n').toLocaleLowerCase().includes(query.trim().toLocaleLowerCase());
}
export function transferLabel(action:SharedTask['action'],progress:number|undefined){
  if(action==='remove')return '正在移除';
  return progress===undefined?'等待上传':progress>=0.96?'正在发布':Math.floor(progress*100)+'%';
}
