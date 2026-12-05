export type Kind = 'text'|'image'|'file';
export interface AppInfo {id:string;name:string;icon:string|null}
export interface Collection {id:string;name:string;count:number}
export interface InteractionContext {can_paste:boolean;target:AppInfo|null}
export interface Todo {id:string;title:string;scheduled_for:string|null;completed:boolean;url:string|null;updated_at:number;created_at:number}
export interface Bookmark {id:string;title:string;url:string;group:'later'|'pinned';updated_at:number}
export interface ShortcutState {shortcut:string;error:string|null}
export interface Item {id:string;kind:Kind;text:string|null;name:string;title:string|null;path:string|null;thumbnail:string|null;source:string;updated_at:number;size:number;width:number|null;height:number|null;important:boolean;source_app:AppInfo|null;paste_app:AppInfo|null;pasted_at:number|null;collection_ids:string[]}
export interface Job {id:string;name:string;phase:'queued'|'working'|'done'|'failed';message?:string;progress?:number}
export function formatSize(n:number){return n<1024?`${n} B`:n<1048576?`${(n/1024).toFixed(1)} KB`:`${(n/1048576).toFixed(1)} MB`}
export function matches(item:Item,query:string,kind:string,important:boolean,collection?:string){return (!important||item.important)&&(!collection||item.collection_ids.includes(collection))&&(kind==='all'||item.kind===kind)&&`${item.title??''}\n${item.name}\n${item.text??''}`.toLocaleLowerCase().includes(query.toLocaleLowerCase())}
export function isLongImage(item: Pick<Item, 'width' | 'height'>) {
  return !!item.width && !!item.height && item.height / item.width >= 2.2;
}
export function previewWidth(item: Item) {
  if (item.kind === 'text') return 248;
  if (isLongImage(item)) return 210;
  return item.width && item.height ? Math.max(188, Math.min(308, Math.round(206 * item.width / item.height))) : 210;
}
export type StripEntry = { kind: 'item'; item: Item } | { kind: 'files'; items: Item[] };
export function groupEntries(items: Item[]): StripEntry[] {
  const groups: StripEntry[] = [];
  for (const item of items) {
    const last = groups.at(-1);
    if (item.kind === 'file') {
      if (last?.kind === 'files' && last.items.length < 3) last.items.push(item);
      else groups.push({ kind: 'files', items: [item] });
    } else groups.push({ kind: 'item', item });
  }
  return groups;
}
export function imageScale(mode: 'width' | 'fit', width: number, height: number, viewportWidth: number, viewportHeight: number) {
  if (!width || !height) return 1;
  const widthScale = Math.min(1, Math.max(1, viewportWidth - 112) / width);
  return mode === 'width' ? Math.min(widthScale, 960 / width) : Math.min(widthScale, Math.max(1, viewportHeight - 64) / height);
}
