import {chromium} from '@playwright/test';
import {spawn} from 'node:child_process';
import {DatabaseSync} from 'node:sqlite';
import fs from 'node:fs/promises';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import assert from 'node:assert/strict';
const root=path.resolve(path.dirname(fileURLToPath(import.meta.url)),'..');
const data=path.join(root,'.tools',`workspace-qa-${Date.now()}`);await fs.mkdir(data,{recursive:true});
const output=path.join(root,'test-results','workspace');await fs.mkdir(output,{recursive:true});
const appPath=path.join(root,'src-tauri','target','debug','bm-cut.exe');
let app,browser,page,devServer;const failures=[],checks=[];const delay=ms=>new Promise(r=>setTimeout(r,ms));
const invoke=(name,args={})=>page.evaluate(({name,args})=>window.__TAURI_INTERNALS__.invoke(name,args),{name,args});
const click=async(name)=>page.getByRole('button',{name,exact:true}).evaluate(el=>el.click());
async function until(fn){for(let i=0;i<100;i++){const result=await fn();if(result)return result;await delay(100);}throw Error('Timed out waiting for native state');}
async function launch(){
 app=spawn(appPath,[],{cwd:root,windowsHide:true,stdio:['ignore','ignore','pipe'],env:{...process.env,BM_CUT_DATA_DIR:data,WEBVIEW2_USER_DATA_FOLDER:path.join(data,'webview'),BM_CUT_SKIP_INITIAL_CLIPBOARD:'1',BM_CUT_SHOW_ON_START:'1',WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:'--remote-debugging-port=9473'}});app.stderr.on('data',chunk=>{const text=chunk.toString();if(/panicked/.test(text))failures.push(text);});
 await until(async()=>{try{await fetch('http://127.0.0.1:9473/json/version');return true;}catch{return false;}});
 browser=await chromium.connectOverCDP('http://127.0.0.1:9473');page=await until(()=>browser.contexts().flatMap(c=>c.pages()).find(p=>p.url().includes('1420')&&!new URL(p.url()).search));page.setDefaultTimeout(10000);page.on('pageerror',e=>failures.push(String(e)));await page.locator('.ws-header').waitFor();await invoke('set_monitoring',{enabled:false});
}
async function stop(){if(app&&app.exitCode===null){const exited=new Promise(resolve=>app.once('exit',resolve));app.kill();await exited;}if(browser)await browser.close().catch(()=>{});await delay(500);}
try{
 try{await fetch('http://127.0.0.1:1420');}catch{devServer=spawn(process.execPath,[path.join(root,'node_modules','vite','bin','vite.js'),'--host','127.0.0.1'],{cwd:root,windowsHide:true,stdio:'ignore'});await until(async()=>{try{await fetch('http://127.0.0.1:1420');return true;}catch{return false;}});}
 await launch();
 const databasePath=path.join(data,'shelf.sqlite3');
 const database=new DatabaseSync(databasePath);
 try { assert.equal(database.prepare("SELECT name FROM sqlite_master WHERE name='vault_state'").get(),undefined); } finally {database.close();}
 await click('新建');
 assert.deepEqual(await page.getByRole('menuitem').allTextContents(),['记待办','收藏网页','保存文字','添加文件']);
 await click('新建');
 const search=page.getByRole('textbox',{name:'搜索内容，或输入后新建'});
 await search.fill('账号');
 await page.getByText('没有找到已有内容',{exact:true}).waitFor();
 await click('清空搜索');
 for(const command of ['vault_status','vault_unlock','vault_lock','save_account','delete_account','fill_account']) await assert.rejects(invoke(command),/not found/i);
 checks.push('vault absent from new menu and search; legacy commands unavailable; fresh database has no vault table');
 await invoke('add_quick_text',{text:'桌面联调记录\n待办与网页关联验证'});await invoke('add_quick_text',{text:'常用说明：保存后再整理'});
 await page.getByRole('textbox',{name:'添加一件事',exact:true}).fill('确认新版首页');await page.getByRole('textbox',{name:'添加一件事',exact:true}).press('Enter');
 const task=await until(async()=>(await invoke('list_todos')).find(t=>t.title==='确认新版首页'));assert.equal(task.scheduled_for,null);assert.equal(await page.locator('.ws-composer').count(),0);
 await page.getByRole('textbox',{name:'搜索内容，或输入后新建'}).fill('搜索直接添加');await click('记为待办');await until(async()=>(await invoke('list_todos')).length===2);assert.equal(await page.locator('.ws-composer').count(),0);
 const positions=await page.locator('.ws-today .ws-task-title').allTextContents();await page.locator('.ws-today input[type=checkbox]').first().evaluate(el=>el.click());await until(async()=>(await invoke('list_todos')).some(t=>t.completed));assert.equal(await page.locator('.ws-today .ws-task.completed').count(),1);assert.deepEqual(await page.locator('.ws-today .ws-task-title').allTextContents(),positions);assert((await page.locator('.ws-today .ws-task.completed .ws-task-title').evaluate(el=>getComputedStyle(el).textDecorationLine)).includes('line-through'));await click('撤销');await until(async()=>(await invoke('list_todos')).every(t=>!t.completed));checks.push('inline Enter add; search adds directly; completion stays in place with strike-through; undo');
 await page.getByRole('textbox',{name:'搜索内容，或输入后新建'}).fill('https://example.com/design');await click('保存并建待办');await page.getByLabel('网页标题',{exact:true}).fill('设计参考');await page.locator('.ws-composer select').selectOption('pinned');assert.equal(await page.getByLabel('同时建待办').isChecked(),true);await click('保存');
 const pages=await until(async()=>{const rows=await invoke('list_bookmarks');return rows.length?rows:null;});assert.equal(pages[0].group,'pinned');assert((await invoke('list_todos')).some(t=>t.url===pages[0].url&&t.scheduled_for===null));checks.push('bookmark + linked plain todo without a date');
 await page.screenshot({path:path.join(output,'quick-mist.png')});await click('整理');assert.deepEqual(await page.getByRole('navigation',{name:'整理内容类型'}).getByRole('button').allTextContents(),['收集','待办','网页','共享空间']);await page.getByText('设计参考',{exact:true}).waitFor();assert.equal(await page.locator('.ws-local-tabs').count(),0);assert.equal(await page.locator('input[type=date]').count(),0);assert.equal(await page.locator('.ws-task').count(),3);await page.screenshot({path:path.join(output,'todo-manager.png')});
 await click('收集');const collection=await invoke('save_collection',{name:'旧功能联调'});await until(async()=>await page.getByRole('button',{name:/旧功能联调/}).count());await page.getByRole('button',{name:/旧功能联调/}).evaluate(el=>el.click());await invoke('add_collection_text',{collection,text:'保留自建合集文字',title:'合集记录'});await until(async()=>(await invoke('list_items')).some(i=>i.title==='合集记录'&&i.collection_ids.includes(collection)));checks.push('existing collection and typed text preserved');
 await invoke('show_drawer');await delay(350);await click('返回速用');await click('设置');assert.equal(await page.locator('.theme-options').count(),0);await click('关闭设置');await page.screenshot({path:path.join(output,'quick-collection.png')});
 const persistedItems=(await invoke('list_items')).length;
 await stop();
 const legacyDatabase=new DatabaseSync(databasePath);
 try { legacyDatabase.exec("CREATE TABLE vault_state(id INTEGER PRIMARY KEY CHECK(id=1),version INTEGER NOT NULL,salt BLOB NOT NULL,nonce BLOB NOT NULL,ciphertext BLOB NOT NULL); INSERT INTO vault_state VALUES(1,1,X'AB',X'CD',X'012345')"); } finally {legacyDatabase.close();}
 await launch();
 assert.equal((await invoke('list_bookmarks')).length,1);assert.equal((await invoke('list_todos')).length,3);assert.equal((await invoke('list_items')).length,persistedItems);
 const reopenedDatabase=new DatabaseSync(databasePath,{readOnly:true});
 try { assert.equal(reopenedDatabase.prepare('SELECT hex(ciphertext) AS ciphertext FROM vault_state WHERE id=1').get().ciphertext,'012345'); } finally {reopenedDatabase.close();}
 checks.push('restart persistence for bookmarks, todos, collection items, and untouched legacy vault data');
 await assert.rejects(invoke('open_webpage',{url:'javascript:alert(1)'}));assert.equal(failures.length,0,failures.join('\n'));
 for(const name of ['failure.json','failure.png'])await fs.unlink(path.join(output,name)).catch(error=>{if(error.code!=='ENOENT')throw error;});
 await fs.writeFile(path.join(output,'results.json'),JSON.stringify({passed:true,checks,failures,data},null,2));console.log(JSON.stringify({passed:true,checks,output},null,2));
}catch(error){await fs.writeFile(path.join(output,'failure.json'),JSON.stringify({error:String(error),checks,failures,data},null,2));if(page)await page.screenshot({path:path.join(output,'failure.png')}).catch(()=>{});throw error;}
finally{await stop();if(devServer)devServer.kill();}
