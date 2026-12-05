import type {Todo} from './model';
export function day(offset=0){const d=new Date();d.setDate(d.getDate()+offset);return `${d.getFullYear()}-${String(d.getMonth()+1).padStart(2,'0')}-${String(d.getDate()).padStart(2,'0')}`;}
export function isWebURL(value:string){try{const u=new URL(value.trim());return ['http:','https:'].includes(u.protocol)&&!!u.hostname&&!u.username&&!u.password;}catch{return false;}}
export function websiteTitle(value:string){try{return new URL(value).hostname;}catch{return '';}}
export function dueLabel(date:string|null,today=day()){return !date?'待安排':date===today?'今天':date===day(1)?'明天':date<today?`${date} · 已逾期`:date;}
export function todoGroup(todo:Todo,today=day()):'today'|'next'|'done'{return todo.completed?'done':todo.scheduled_for&&todo.scheduled_for<=today?'today':'next';}
