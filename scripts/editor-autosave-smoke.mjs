import {chromium} from '@playwright/test';
import {spawn,execFileSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import fs from 'node:fs/promises';
import path from 'node:path';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';

const root=path.resolve(path.dirname(fileURLToPath(import.meta.url)),'..');
const data=path.join(root,'.tools','editor-autosave-smoke-data');
const output=path.join(root,'test-results');await fs.mkdir(data,{recursive:true});await fs.mkdir(output,{recursive:true});
const executable=process.env.SHELF_AUTOSAVE_EXE||path.join(root,'src-tauri','target','debug','bm-cut.exe');
const executableHash=createHash('sha256').update(await fs.readFile(executable)).digest('hex');
const python=process.env.SHELF_TEST_PYTHON||'C:/Program Files/WindowsApps/OpenAI.CodexPrimaryRuntime.v26-1112-611-0_26.1112.611.0_x64__3k8sg7r9htsxt/dependencies/python/python.exe';
const delay=ms=>new Promise(resolve=>setTimeout(resolve,ms));
let child,browser,page,editor,id,collection;
const errors=[],checks=[];
async function launch(){
 child=spawn(executable,[],{cwd:root,stdio:'ignore',windowsHide:true,env:{...process.env,BM_CUT_DATA_DIR:data,BM_CUT_SKIP_INITIAL_CLIPBOARD:'1',BM_CUT_SHOW_ON_START:'1',WEBVIEW2_USER_DATA_FOLDER:path.join(data,'webview'),WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:'--remote-debugging-port=9483'}});
 for(let n=0;n<150;n++){try{await fetch('http://127.0.0.1:9483/json/version');break}catch{if(child.exitCode!==null)throw new Error(`QA process exited: ${child.exitCode}`);await delay(100)}}
 browser=await chromium.connectOverCDP('http://127.0.0.1:9483');
 for(let n=0;n<100;n++){page=browser.contexts().flatMap(c=>c.pages()).find(p=>p.url().includes('tauri.localhost')&&!p.url().includes('?'));if(page)break;await delay(100)}
 assert(page,'Main QA webview missing');page.on('pageerror',error=>errors.push(String(error)));await page.waitForFunction(()=>!!window.__TAURI_INTERNALS__);await invoke('set_monitoring',{enabled:false});
}
async function stop(){
 if(child&&child.exitCode===null){const exited=new Promise(resolve=>child.once('exit',resolve));child.kill();await exited;}
 await browser?.close().catch(()=>{});browser=null;await delay(500);
}
const invoke=(name,args={})=>page.evaluate(({name,args})=>window.__TAURI_INTERNALS__.invoke(name,args),{name,args});
async function until(check){for(let n=0;n<120;n++){const value=await check();if(value)return value;await delay(100)}throw new Error('Autosave condition timed out')}
async function open(){
 await invoke('open_text_editor',{id});editor=null;
 for(let n=0;n<100;n++){editor=browser.contexts().flatMap(c=>c.pages()).find(p=>p.url().includes('?editor=')&&new URL(p.url()).searchParams.get('editor')===id);if(editor)break;await delay(60)}
 assert(editor,'Text editor missing');editor.on('pageerror',error=>errors.push(String(error)));await editor.getByRole('textbox',{name:'编辑正文',exact:true}).waitFor();
}
const body=()=>editor.getByRole('textbox',{name:'编辑正文',exact:true});
const title=()=>editor.getByRole('textbox',{name:'编辑标题',exact:true});
const stored=()=>invoke('get_item',{id});
async function close(){const closed=editor.waitForEvent('close');await editor.getByRole('button',{name:'关闭编辑窗口',exact:true}).click();await closed}
function reject(mode='none'){
 const script=`import pathlib,sqlite3,sys
database=pathlib.Path(sys.argv[1]).resolve()
assert database==(pathlib.Path.cwd()/'.tools'/'editor-autosave-smoke-data'/'shelf.sqlite3').resolve()
assert database.is_file()
with sqlite3.connect(database,timeout=5) as db:
    for name in ['autosave_qa_model','autosave_qa_insert','autosave_qa_update']:
        db.execute('DROP TRIGGER IF EXISTS '+name)
    if sys.argv[2]=='model':
        db.execute("CREATE TRIGGER autosave_qa_model BEFORE UPDATE ON items BEGIN SELECT RAISE(ABORT,'测试：正文写入失败'); END")
    if sys.argv[2]=='journal':
        for operation,name in [('INSERT','autosave_qa_insert'),('UPDATE','autosave_qa_update')]:
            db.execute("CREATE TRIGGER "+name+" BEFORE "+operation+" ON text_editor_drafts BEGIN SELECT RAISE(ABORT,'测试：草稿写入失败'); END")
`;
 assert(['none','model','journal'].includes(mode));execFileSync(python,['-c',script,path.join(data,'shelf.sqlite3'),mode],{cwd:root,windowsHide:true});
}
try{
 await launch();reject();
 collection=await invoke('save_collection',{name:`自动保存-${Date.now().toString().slice(-7)}`});
 const initial=await invoke('add_collection_text',{collection,text:'autosave baseline',title:'自动保存测试'});id=initial.id;await open();
 await title().fill('第一次自动保存');await body().fill('first automatic save\n保留换行');await until(async()=>(await stored()).text==='first automatic save\n保留换行');
 assert.equal(editor.isClosed(),false);assert.equal((await stored()).title,'第一次自动保存');assert.equal(await body().evaluate(e=>e.readOnly),false);
 await body().fill('second automatic save');await until(async()=>(await stored()).text==='second automatic save');assert.equal(await editor.getByRole('alert').count(),0);
 checks.push('pause-to-save while window remains open; repeated saves use updated baseline; input remains editable');
 reject('model');await title().fill('恢复标题');await body().fill('native recovery draft\n新内容');
 await until(async()=>(await invoke('get_editor_draft',{id}))?.value.text==='native recovery draft\n新内容');
 await editor.getByRole('alert').filter({hasText:'正文写入失败'}).waitFor();assert.equal((await stored()).text,'second automatic save');assert.equal(editor.isClosed(),false);
 // Remove the browser copy to prove the native journal can recover by itself.
 await editor.evaluate(id=>localStorage.removeItem(`shelf.text-draft.v1:${id}`),id);
 await stop();reject();await launch();await open();
 assert.equal(await body().inputValue(),'native recovery draft\n新内容');assert.equal(await title().inputValue(),'恢复标题');
 await until(async()=>(await stored()).text==='native recovery draft\n新内容');assert.equal(editor.isClosed(),false);
 await until(async()=>(await invoke('get_editor_draft',{id}))===null);checks.push('forced process exit: native draft survives and is restored, then autosaved without closing');
 await body().fill('after recovery, keep editing');await until(async()=>(await stored()).text==='after recovery, keep editing');
 reject('journal');await body().fill('latest browser recovery\n立即输入的文字');
 assert(await editor.evaluate(id=>JSON.parse(localStorage.getItem(`shelf.text-draft.v1:${id}`)).value.text==='latest browser recovery\n立即输入的文字',id));
 await stop();reject();await launch();await open();assert.equal(await body().inputValue(),'latest browser recovery\n立即输入的文字');
 await until(async()=>(await stored()).text==='latest browser recovery\n立即输入的文字');
 await until(()=>editor.evaluate(id=>localStorage.getItem(`shelf.text-draft.v1:${id}`)===null,id));
 checks.push('forced process exit: immediate browser recovery copy survives when native journal cannot write');
 await body().fill('saved by Ctrl+S');await editor.keyboard.press('Control+s');await until(async()=>(await stored()).text==='saved by Ctrl+S');assert.equal(editor.isClosed(),false);
 await body().fill('last input before close');await close();assert.equal((await stored()).text,'last input before close');
 await open();const before=await stored();await close();assert.equal((await stored()).updated_at,before.updated_at);
 checks.push('Ctrl+S saves without closing; closing flushes the final input; unchanged close does not rewrite');
 const revision=Date.now()*1000;
 await invoke('put_editor_draft',{draft:{version:1,id,revision,value:{title:'冲突恢复草稿',text:'keep conflict draft'},base:{title:'old title',text:'old external version'},pending:null}});
 await open();assert.equal(await body().inputValue(),'keep conflict draft');await editor.getByRole('alert').filter({hasText:'原内容已更新'}).waitFor();await delay(1200);assert.equal((await stored()).text,'last input before close');
 await editor.screenshot({path:path.join(output,'autosave-conflict-recovery.png')});
 const discarded=editor.waitForEvent('close');await editor.getByRole('button',{name:'放弃未保存修改',exact:true}).click();await discarded;assert.equal((await stored()).text,'last input before close');
 checks.push('recovery conflict pauses autosave, preserves the recovered draft, and never overwrites external content');
 await open();await until(async()=>(await editor.getByRole('status',{name:'自动保存状态',exact:true}).textContent()).includes('已保存'));
 await editor.screenshot({path:path.join(output,'prompt-live-autosave.png')});await close();
 assert.deepEqual(errors,[]);
 await invoke('delete_item',{id});await invoke('delete_collection',{id:collection});
 assert.equal(createHash('sha256').update(await fs.readFile(executable)).digest('hex'),executableHash,'Executable changed during verification');
 await fs.writeFile(path.join(output,'editor-autosave-smoke.json'),JSON.stringify({result:'PASS',checks,errors,executableHash},null,2));console.log(JSON.stringify({result:'PASS',checks,errors,executableHash}));
}catch(error){if(editor&&!editor.isClosed())await editor.screenshot({path:path.join(output,'editor-autosave-failure.png')}).catch(()=>{});throw error}
finally{await stop();try{reject()}catch{}}
