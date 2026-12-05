import { createRoot } from 'react-dom/client';
import { isTauri } from '@tauri-apps/api/core';
import { ipc } from './ipc';
import { Shelf } from './Shelf';
import { QuickSearch } from './QuickSearch';
import { ImageViewer } from './ImageViewer';
import { TextEditorWindow } from './TextEditorWindow';
import './style.css';
import './workspace.css';

const params=new URLSearchParams(window.location.search);
const viewerId=params.get('viewer'),editorId=params.get('editor');
// A warm WebView can load before Tauri has attached the SQLite-backed app state.
async function mount() {
  if (isTauri() && !params.size) {
    for (let attempt=0; attempt<150; attempt++) {
      try { await ipc('get_monitoring'); break; }
      catch (error) {
        if (!String(error).includes('state not managed')) break;
        await new Promise(resolve=>setTimeout(resolve,40));
      }
    }
  }
  createRoot(document.getElementById('root')!).render(params.has('search')?<QuickSearch/>:editorId?<TextEditorWindow initialId={editorId}/>:viewerId ? <ImageViewer initialId={viewerId} /> : <Shelf />);
}
void mount();
