import type {Kind} from './model';

export interface SharedEntry {
  id:string; kind:Kind|'folder'; members?:{path:string;size:number;sha256:string|null}[]; name:string; title:string|null; summary:string;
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

export interface SharedRow extends SharedEntry {
  key:string; depth:number; expanded:boolean; count:number; member?:number;
}

// Keep the original manifest index for native actions even after sorting and filtering.
export function sharedRows(items:SharedEntry[],query:string,toggled:ReadonlySet<string>){
  const rows:SharedRow[]=[];
  const q=query.trim().toLocaleLowerCase();
  for(const root of items){
    const matches=sharedMatches(root,q);
    if(root.kind!=='folder'){
      if(matches)rows.push({...root,key:root.id,depth:0,expanded:false,count:0});
      continue;
    }
    type Node={row:SharedRow;children:Node[];match:boolean};
    const tree:Node={row:{...root,key:root.id,depth:0,expanded:false,count:0},children:[],match:matches};
    const dirs=new Map([['',tree]]);
    const nodes=[tree];
    root.members?.forEach(({path,size,sha256},member)=>{
      const slash=path.lastIndexOf('/');
      const parent=dirs.get(path.substring(0,slash));
      if(!parent)return;
      const name=path.slice(slash+1);
      const kind=sha256===null?'folder':/\.(png|jpg|jpeg|gif|webp|bmp|tiff?|ico)$/i.test(name)?'image':'file';
      const row:SharedRow={id:root.id,key:root.id+':'+member,member,name,kind,size,title:null,thumbnail:null,
        summary:'',sent_at:root.sent_at,depth:parent.row.depth+1,count:0,expanded:false};
      const node:Node={row,children:[],match:parent.match||name.toLocaleLowerCase().includes(q)};
      parent.children.push(node);
      nodes.push(node);
      if(kind==='folder')dirs.set(path,node);
    });
    for(const node of nodes.reverse()){
      node.row.count=node.children.length;
      if(node!==tree)for(const child of node.children)node.row.size+=child.row.size;
      node.match ||= node.children.some(c=>c.match);
    }
    function visit(node:Node){
      if(!node.match)return;
      const {row,children}=node;
      row.expanded=!!children.length && (!!q!==toggled.has(row.key));
      rows.push(row);
      if(row.expanded){
        children.sort((a,b)=>Number(b.row.kind==='folder')-Number(a.row.kind==='folder')||a.row.name.localeCompare(b.row.name,'zh-CN',{numeric:true}));
        children.forEach(visit);
      }
    }
    visit(tree);
  }
  return rows;
}
