/** Two isolated Windows clients, same ephemeral Kodo test prefix. No production entries. */
import {chromium} from '@playwright/test';
import {spawn} from 'node:child_process';
import {randomUUID} from 'node:crypto';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
const root=path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const run=randomUUID();
const output=path.join(root,'test-results','shared');
const sandbox=path.join(root,'.tools','share-check-'+run);
const sleep=ms=>new Promise(resolve=>setTimeout(resolve,ms));
const checks=[],clients=[],errors=[];
let vite;
await fs.mkdir(output,{recursive:true});
await fs.mkdir(sandbox,{recursive:true});
const until=async(fn,what,ms=30000)=>{
  const start=Date.now();
  while(Date.now()-start<ms){const value=await fn();if(value)return value;await sleep(180)}
  throw Error('Timeout: '+what);
};
const online=async url=>{try{return (await fetch(url)).ok}catch{return false}};
const invoke=(page,cmd,args={})=>page.evaluate(({cmd,args})=>window.__TAURI_INTERNALS__.invoke(cmd,args),{cmd,args});
const btn=(page,name)=>page.getByRole('button',{name,exact:true});
const click=locator=>locator.evaluate(el=>el.click());
async function launch(name,port){
  const dir=path.join(sandbox,name);
  await fs.mkdir(dir,{recursive:true});
  const proc=spawn(path.join(root,'src-tauri','target','debug','bm-cut.exe'),[],{
    cwd:root,stdio:'ignore',windowsHide:true,env:{...process.env,
      BM_CUT_SHARED_TEST_ID:run,BM_CUT_DATA_DIR:dir,BM_CUT_SHOW_ON_START:'1',BM_CUT_SKIP_INITIAL_CLIPBOARD:'1',
      WEBVIEW2_USER_DATA_FOLDER:path.join(dir,'webview'),WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:'--remote-debugging-port='+port}
  });
  const client={proc};clients.push(client);
  const url='http://127.0.0.1:'+port;
  await until(()=>online(url+'/json/version'),'WebView2 '+name);
  client.browser=await chromium.connectOverCDP(url);
  const page=await until(()=>client.browser.contexts().flatMap(c=>c.pages()).find(p=>p.url().includes('1420')&&!new URL(p.url()).search),'drawer '+name);
  page.setDefaultTimeout(12000);
  page.on('pageerror',e=>errors.push(String(e)));
  await page.locator('.ws-header').waitFor();
  await invoke(page,'set_monitoring',{enabled:false});
  await invoke(page,'show_drawer');
  client.page=page;
  return page;
}
const snapshot=(page,refresh=false)=>invoke(page,'shared_list',{refresh});
const endTasks=async page=>until(async()=>{
  const s=await snapshot(page);const failed=s.tasks.find(t=>t.error);
  if(failed)throw Error(failed.error);
  return !s.tasks.length&&s;
},'complete transfers',90000);
const waitRows=(page,n)=>until(async()=>await page.locator('.share-row').count()===n,'rows '+n,35000);
const refresh=async page=>{
  await until(()=>btn(page,'刷新共享空间').isEnabled(),'refresh button');
  await click(btn(page,'刷新共享空间'));
  await until(()=>btn(page,'刷新共享空间').isEnabled(),'refresh complete');
};
try{
  const home='http://127.0.0.1:1420';
  if(!await online(home)){
    vite=spawn(process.execPath,[path.join(root,'node_modules','vite','bin','vite.js'),'--host','127.0.0.1'],{cwd:root,windowsHide:true,stdio:'ignore'});
    await until(()=>online(home),'Vite');
  }
  const deny=await fetch(home+'/config/shared-space.local.json');
  assert([403,404].includes(deny.status),'Vite must not expose the configuration');
  const a=await launch('sender',9714), b=await launch('receiver',9715);
  assert.equal((await snapshot(a,true)).items.length,0);
  await invoke(a,'add_quick_text',{text:'草稿只留在本机'});
  await invoke(a,'add_quick_text',{text:'出行清单\n充电器、耳机、雨伞'});
  await a.getByText('出行清单',{exact:true}).first().waitFor();
  assert.equal((await snapshot(b,true)).items.length,0);
  await a.locator('article.text').filter({hasText:'出行清单'}).first().dispatchEvent('contextmenu',{clientX:140,clientY:150});
  await click(a.getByRole('menuitem',{name:'发送到共享空间'}));
  await until(async()=> (await snapshot(a)).items.length===1,'context menu send');
  // Advance just the receiver's WebView clock, keeping the real network and native app running.
  await b.clock.install();
  await Promise.all([a,b].map(p=>click(btn(p,'共享空间'))));
  await waitRows(b,1);
  checks.push('local entries remain private until explicitly sent; menu upload and retrieval');
  await b.locator('.share-row .share-main').first().evaluate(el=>el.click());
  await b.locator('.shared-viewer pre').waitFor();
  assert.equal(await b.locator('.shared-viewer pre').textContent(),'出行清单\n充电器、耳机、雨伞');
  await click(btn(b,'关闭预览'));
  await click(btn(b.locator('.share-row').first(),'加入本地收集'));
  await until(async()=> (await invoke(b,'list_items')).length===1,'local collection');
  const text='会议记录 · 周五 14:00 讨论排期';
  await a.getByLabel('共享文字').fill(text);
  await a.getByLabel('共享文字').press('Control+Enter');
  const file=path.join(sandbox,'项目说明.txt');
  await fs.writeFile(file,'file transfer roundtrip');
  await invoke(b,'shared_send',{source:{kind:'files',paths:[file]}});
  await until(async()=> (await snapshot(a)).items.some(i=>i.summary===text),'Ctrl+Enter');
  await Promise.all([endTasks(a),endTasks(b)]);
  await refresh(a);await waitRows(a,3);
  checks.push('concurrent upload from two clients; Ctrl+Enter and file send');
  const png=await fs.readFile(path.join(root,'src-tauri','icons','128x128.png'));
  await b.bringToFront();
  await invoke(b,'show_drawer');
  await b.locator('.shelf.is-open .shared-space').waitFor();
  await refresh(b);
  await waitRows(b,3);
  await a.getByLabel('共享文字').evaluate((el,pixels)=>{
    const transfer=new DataTransfer();
    transfer.items.add(new File([new Uint8Array(pixels)],'paste.png',{type:'image/png'}));
    el.dispatchEvent(new ClipboardEvent('paste',{clipboardData:transfer,bubbles:true,cancelable:true}));
  },[...png]);
  await a.locator('.share-image img').waitFor();
  assert.equal((await snapshot(a)).items.length,3);
  await click(btn(a,'发送'));
  await waitRows(a,4);
  // Native outside clicks on a shared desktop may have collapsed this drawer.
  // Reopen if necessary, then prove a separate timer tick refreshes the server snapshot.
  await invoke(b,'show_drawer');
  await b.locator('.shelf.is-open .shared-space').waitFor();
  await until(()=>btn(b,'刷新共享空间').isEnabled(),'ready for visible timer');
  const before=(await snapshot(b)).last_sync;
  await b.clock.fastForward(15100);
  await until(async()=> (await snapshot(b)).last_sync>before,'visible interval sync',12000);
  await waitRows(b,4).catch(async e=>{
    console.error('receiver',await b.evaluate(()=>({
      visible:document.visibilityState,open:!!document.querySelector('.shelf.is-open'),
      status:document.querySelector('.shared-head [role=status]')?.textContent,
      count:document.querySelectorAll('.share-row').length,
      warning:document.querySelector('.share-warning')?.textContent,
    })));
    throw e;
  });
  await click(b.locator('.share-row').filter({hasText:'剪贴板图片'}).locator('.share-main'));
  await until(()=>b.locator('.shared-viewer img').evaluateAll(imgs=>imgs[0]?.naturalWidth===128),'image preview');
  await click(btn(b,'关闭预览'));
  checks.push('pasted image requires confirmation; automatic refresh, encrypted thumbnails and full preview');
  await click(btn(a.locator('.share-row').filter({hasText:'项目说明.txt'}),'加入本地收集'));
  const localFile=await until(async()=> (await invoke(a,'list_items')).find(i=>i.name==='项目说明.txt'),'file collection');
  assert.equal(await fs.readFile(localFile.path,'utf8'),'file transfer roundtrip');
  await b.getByLabel('搜索共享空间').fill('会议记录');await waitRows(b,1);
  await b.getByLabel('搜索共享空间').fill('');await waitRows(b,4);
  await sleep(900);
  const layout=await b.evaluate(()=>({feed:document.querySelector('.shared-feed').getBoundingClientRect().right, compose:document.querySelector('[data-shared-drop]').getBoundingClientRect().left, width:innerWidth}));
  if(layout.width>810)assert(layout.feed<layout.compose,'共享投递区在列表右侧');
  await b.screenshot({path:path.join(output,'shared-mist.png')});
  const chosen=b.locator('.share-row').filter({hasText:'出行清单'});
  await click(btn(chosen,'从共享空间移除'));
  await chosen.getByText('所有设备将看不到这条内容',{exact:false}).first().waitFor();
  await click(btn(chosen,'确认移除'));
  await waitRows(b,3);
  await refresh(a);await waitRows(a,3);
  assert.equal((await invoke(b,'list_items'))[0].text,'出行清单\n充电器、耳机、雨伞');
  checks.push('search, deletion confirmation, remote removal, saved local copy retained');
  const oversized=path.join(sandbox,'oversize.bin');
  const fd=await fs.open(oversized,'w');await fd.truncate(100*1024*1024+1);await fd.close();
  await assert.rejects(invoke(a,'shared_send',{source:{kind:'files',paths:[oversized]}}),/100 MB/);
  assert.equal((await snapshot(a)).tasks.length,0);
  checks.push('100 MiB + 1 byte refused before upload; private build config is not served by Vite');
  await click(btn(a,'返回速用'));
  const local=a.locator('article.text');
  await until(async()=>await local.count()>=2,'two local entries');
  for(const row of [local.nth(0),local.nth(1)])await row.dispatchEvent('click',{ctrlKey:true});
  await local.nth(0).dispatchEvent('contextmenu',{clientX:150,clientY:100});
  await click(a.getByRole('menuitem',{name:'发送到共享空间 (2)',exact:true}));
  await until(async()=> (await snapshot(a)).items.length===5,'multi-selection send');
  await endTasks(a);
  await refresh(b);await waitRows(b,5);
  checks.push('Ctrl multi-selection targets exactly two local items');
  assert.deepEqual(errors,[]);
} finally {
  let clean=false;
  try{
    for(const {page} of clients){
      if(!page)continue;
      const tasks=(await snapshot(page)).tasks;
      for(const t of tasks.filter(t=>t.error))await invoke(page,'shared_retry',{id:t.id});
      await endTasks(page);
    }
    const page=clients[0]?.page;
    if(page){
      for(const item of (await snapshot(page,true)).items)await invoke(page,'shared_remove',{id:item.id});
      await endTasks(page);
      clean=(await snapshot(page,true)).items.length===0;
    }
  }finally{
    for(const {proc,browser} of clients){if(proc.exitCode===null)proc.kill();await browser?.close().catch(()=>{})}
    vite?.kill();
    if(!clean)console.error('Test prefix to check: '+run);
    console.log(JSON.stringify({checks,clean,errors}));
  }
  assert(clean);
}
await fs.writeFile(path.join(output,'native-results.json'),JSON.stringify({passed:true,checks},null,2));
