import { convertFileSrc } from '@tauri-apps/api/core';
import { AppWindow, ArrowRight, Clipboard, FolderOpen, Pencil } from 'lucide-react';
import type { AppInfo, Item } from './model';

export function AppIdentity({app}:{app:AppInfo}) {
  return <span className="app-identity">{app.icon?<img src={convertFileSrc(app.icon)} alt="" draggable={false}/>:<AppWindow/>}<span>{app.name}</span></span>;
}
export function Provenance({item}:{item:Item}) {
  const origin=item.source_app;
  const destination=item.paste_app;
  const title=[`收集自 ${origin?.name??item.source}`,destination?`最近粘贴到 ${destination.name}${item.pasted_at?' · '+new Date(item.pasted_at).toLocaleString('zh-CN'):''}`:''].filter(Boolean).join('\n');
  return <span className="provenance" title={title} aria-label={title}>
    {origin?<AppIdentity app={origin}/>:<span className="app-identity unknown">{item.source==='手动输入'?<Pencil/>:item.source.includes('文件')||item.source==='拖入'?<FolderOpen/>:<Clipboard/>}<span>{item.source}</span></span>}
    {destination&&<><ArrowRight className="provenance-arrow"/><AppIdentity app={destination}/></>}
  </span>;
}
