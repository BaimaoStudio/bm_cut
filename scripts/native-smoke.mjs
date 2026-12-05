import {chromium} from '@playwright/test';
import {spawn,execFileSync} from 'node:child_process';
import fs from 'node:fs/promises';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import assert from 'node:assert/strict';
const root=path.resolve(path.dirname(fileURLToPath(import.meta.url)),'..');
const output=path.join(root,'test-results');await fs.mkdir(output,{recursive:true});
const data=path.join(root,'.tools','native-smoke-data');await fs.mkdir(data,{recursive:true});
const inputs=path.join(root,'.tools','smoke-inputs');await fs.mkdir(inputs,{recursive:true});
const appPath=process.env.SHELF_TEST_APP||path.join(root,'src-tauri','target','release','bm-cut.exe');
const python=process.env.SHELF_TEST_PYTHON||'C:/Program Files/WindowsApps/OpenAI.CodexPrimaryRuntime.v26-1112-611-0_26.1112.611.0_x64__3k8sg7r9htsxt/dependencies/python/python.exe';
let snapshot;
try{snapshot=execFileSync(python,[path.join(root,'scripts','clipboard-fixture.py'),'snapshot'],{windowsHide:true,maxBuffer:150*1024*1024});}catch{throw new Error('Set SHELF_TEST_PYTHON to Python 3 to preserve the clipboard.');}
await fs.writeFile(path.join(root,'.tools','clipboard-before-native-smoke.json'),snapshot);
let child,browser,page,editorPage;
let animationMetrics;
const failures=[],checks=[];
const testClipboardTexts=new Set(['把想法先收起来，稍后整理。\n随手台桌面联调']);
function clipboardText(bytes){const data=JSON.parse(bytes.toString('utf8'));return data['13']?Buffer.from(data['13'],'base64').toString('utf16le').replace(/\0+$/,'').replace(/\r\n/g,'\n'):null}
const delay=ms=>new Promise(resolve=>setTimeout(resolve,ms));
function rejectManualText(enabled,operation='INSERT'){
 assert(['INSERT','UPDATE'].includes(operation));
 const script=`import pathlib, sqlite3, sys
database = pathlib.Path(sys.argv[1]).resolve()
assert database == (pathlib.Path.cwd() / '.tools' / 'native-smoke-data' / 'shelf.sqlite3').resolve()
assert database.is_file()
sql = "CREATE TRIGGER IF NOT EXISTS native_smoke_reject_manual_text BEFORE ${operation} ON items WHEN NEW.source = '手动输入' BEGIN SELECT RAISE(ABORT, '测试：保存失败'); END" if sys.argv[2] == '1' else 'DROP TRIGGER IF EXISTS native_smoke_reject_manual_text'
with sqlite3.connect(database, timeout=5) as db:
    db.execute(sql)
`;
 execFileSync(python,['-c',script,path.join(data,'shelf.sqlite3'),enabled?'1':'0'],{cwd:root,windowsHide:true});
}
const invoke=async(name,args={})=>{let timer;try{return await Promise.race([page.evaluate(({name,args})=>window.__TAURI_INTERNALS__.invoke(name,args),{name,args}),new Promise((_,reject)=>timer=setTimeout(()=>reject(new Error(`IPC timed out: ${name}`)),10000))]);}finally{clearTimeout(timer)}};
const click=async name=>page.getByRole('button',{name,exact:true}).evaluate(button=>button.click());
async function launch(){
 child=spawn(appPath,[],{cwd:root,windowsHide:true,stdio:'ignore',env:{...process.env,BM_CUT_DATA_DIR:data,WEBVIEW2_USER_DATA_FOLDER:path.join(data,'webview'),BM_CUT_SKIP_INITIAL_CLIPBOARD:'1',BM_CUT_SHOW_ON_START:'1',WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:'--remote-debugging-port=9471'}});
 for(let i=0;i<100;i++){try{await fetch('http://127.0.0.1:9471/json/version');break}catch{await delay(100)}}
 browser=await chromium.connectOverCDP('http://127.0.0.1:9471');
 for(let i=0;i<60;i++){page=browser.contexts().flatMap(c=>c.pages()).find(p=>/tauri\.localhost|127\.0\.0\.1:1420/.test(p.url())&&!new URL(p.url()).search);if(page)break;await delay(100)}
 if(!page)throw new Error('Tauri webview did not appear');
 page.on('pageerror',error=>failures.push(String(error)));
 await page.locator('.ws-header').waitFor();await click('全部收集');await page.locator('.tabs').waitFor();await page.waitForTimeout(300);
 await page.evaluate(()=>{localStorage.removeItem('shelf-design');localStorage.setItem('shelf-theme','light')});await page.reload();await page.locator('.ws-header').waitFor();await click('全部收集');await page.locator('.tabs').waitFor();await page.waitForTimeout(200);
 assert.match(await page.locator('.shelf').evaluate(el=>getComputedStyle(el).backgroundImage), /radial-gradient/);
}
async function stop(){if(child&&child.exitCode===null){const exited=new Promise(resolve=>child.once('exit',resolve));child.kill();await exited;}if(browser)await browser.close().catch(()=>{});await delay(400);}
async function waitForItems(predicate){for(let i=0;i<100;i++){const items=await invoke('list_items');if(predicate(items))return items;await delay(100)}throw new Error('Import did not finish in time');}
async function fixtureImage(name,long=false,variant=0){
 const base64=await page.evaluate(({long,variant})=>{
  const canvas=document.createElement('canvas');canvas.width=1200;canvas.height=long?8000:760;
  const ctx=canvas.getContext('2d');ctx.fillStyle='#f4f0e8';ctx.fillRect(0,0,canvas.width,canvas.height);
  if(long){
   ctx.fillStyle='#38352d';ctx.font='28px Microsoft YaHei';ctx.fillText('FIELD NOTES  /  2026',70,75);
   ctx.strokeStyle='#d8d1c4';ctx.beginPath();ctx.moveTo(70,115);ctx.lineTo(1130,115);ctx.stroke();
   ctx.font='bold 62px Microsoft YaHei';ctx.fillText('日常之物的设计思考',70,230);
   ctx.font='26px Microsoft YaHei';ctx.fillStyle='#827665';ctx.fillText('从生活中的细节出发，观察人与物的关系。',70,300);
   for(let section=0;section<8;section++){
    const top=380+section*920;ctx.fillStyle=['#d9c9ad','#9b9d88','#c3b3a0'][section%3];ctx.fillRect(70,top,1060,460);
    ctx.fillStyle='#f7f2e8';ctx.beginPath();ctx.arc(500+section*23,top+180,120,0,Math.PI*2);ctx.fill();
    ctx.fillStyle='#454035';ctx.font='bold 34px Microsoft YaHei';ctx.fillText(`${section+1}  从使用出发`,70,top+535);
    ctx.font='25px Microsoft YaHei';ctx.fillStyle='#726b60';
    for(let line=0;line<5;line++)ctx.fillText('关注真实的需求，让内容保持清晰，让使用自然发生。',70,top+595+line*45);
   }
  }else{
   ctx.fillStyle=['#d4c5af','#9aab9a','#bfb3a5','#aab5b0'][variant%4];ctx.fillRect(0,0,1200,760);
   ctx.fillStyle='#ebe3d6';ctx.fillRect(370,130,750,630);ctx.fillStyle='#b7a48b';ctx.fillRect(370,430,750,330);
   ctx.fillStyle='#7f7969';ctx.fillRect(790,310,220,450);ctx.fillStyle='#d4c6ad';ctx.fillRect(815,330,195,430);
   ctx.fillStyle='#665e4c';for(let leaf=0;leaf<25;leaf++){ctx.beginPath();ctx.ellipse((leaf*83+variant*36)%650,leaf*27,70,24,leaf*.4,0,Math.PI*2);ctx.fill();}
   ctx.fillStyle='#f7f3eb';ctx.font='24px Microsoft YaHei';ctx.fillText(`STUDY / ${variant+1}`,50,705);
  }
  return canvas.toDataURL('image/png').split(',')[1];
 },{long,variant});
 const target=path.join(inputs,name);await fs.writeFile(target,Buffer.from(base64,'base64'));return target;
}
try{
 await launch();await invoke('set_monitoring',{enabled:false});
 for(const item of await invoke('list_items'))await invoke('delete_item',{id:item.id});
 for(const collection of await invoke('list_collections'))await invoke('delete_collection',{id:collection.id});
 await invoke('set_monitoring',{enabled:true});
 const image=path.join(inputs,'参考图.png'),file=path.join(inputs,'项目资料.txt');
 await fixtureImage('参考图.png');await fs.writeFile(file,'Native shelf smoke test\n原始文件保留。\n');
 await invoke('import_files',{paths:[image,file]});let items=await waitForItems(items=>items.length===2);
 assert(items.find(i=>i.kind==='image')?.thumbnail);assert(items.find(i=>i.kind==='file')?.path!==file);checks.push('actual backend import + managed copies');
 await invoke('import_files',{paths:[image]});items=await waitForItems(items=>items.length===2&&items[0].kind==='image');checks.push('duplicate image merges and moves to top');
 await page.evaluate(()=>{const area=document.createElement('textarea');area.id='clipboard-test';area.value='把想法先收起来，稍后整理。\n随手台桌面联调';document.body.append(area);area.focus();area.select()});
 await page.keyboard.press('Control+C');await page.evaluate(()=>document.getElementById('clipboard-test').remove());
 items=await waitForItems(items=>items.some(i=>i.kind==='text'&&i.text.includes('随手台桌面联调')));checks.push('real Windows clipboard notification from WebView copy');
 let previousImageTime=items.find(i=>i.kind==='image').updated_at;
 execFileSync(python,[path.join(root,'scripts','clipboard-fixture.py'),'copy-files'],{input:JSON.stringify([image,file]),windowsHide:true});
 items=await waitForItems(items=>items.find(i=>i.kind==='image')?.updated_at>previousImageTime);assert.equal(items.length,3);assert.equal(items.find(i=>i.kind==='file').source,'添加文件');checks.push('real CF_HDROP clipboard collects images and excludes documents');
 previousImageTime=items.find(i=>i.kind==='image').updated_at;
 execFileSync(python,[path.join(root,'scripts','clipboard-fixture.py'),'copy-png'],{input:JSON.stringify(image),windowsHide:true});
 items=await waitForItems(items=>items.find(i=>i.kind==='image')?.updated_at>previousImageTime);assert.equal(items.length,3);checks.push('real PNG clipboard merges with copied image file');
 await page.locator('.search input').fill('项目资料');await page.waitForTimeout(150);assert.equal(await page.locator('.ws-search-results .ws-row-main').count(),1);assert.equal(await page.locator('.material').count(),0);await page.locator('.search input').fill('');
 const imageItem=items.find(i=>i.kind==='image');await invoke('mark_important',{id:imageItem.id,value:true});await page.locator('.tabs button').nth(1).click();await page.waitForTimeout(150);assert.equal(await page.locator('.material').count(),1);await page.locator('.tabs button').first().click();checks.push('search + important UI');
 await click('新建合集');await page.getByRole('textbox',{name:'合集名称',exact:true}).fill('测试合集');await page.getByRole('textbox',{name:'合集名称',exact:true}).press('Enter');
 await page.locator('.tabs button').filter({hasText:'测试合集'}).waitFor();
 let created=(await invoke('list_collections')).find(c=>c.name==='测试合集');assert(created);
 await page.locator('.tabs button').first().click();
 await page.locator('.material.image').first().getByRole('button',{name:'更多',exact:true}).evaluate(e=>e.click());
 await page.getByRole('menuitem',{name:'加入合集',exact:true}).click();
 await page.getByRole('menuitemcheckbox',{name:'测试合集',exact:true}).click();await waitForItems(items=>items.find(i=>i.id===imageItem.id)?.collection_ids.includes(created.id));
 await click('关闭合集选择');await page.locator('.tabs button').filter({hasText:'测试合集'}).click();await page.waitForTimeout(120);assert.equal(await page.locator('.material').count(),1);
 await page.locator('.tabs button').filter({hasText:'测试合集'}).click({button:'right'});await page.getByRole('menuitem',{name:'重命名',exact:true}).click();
 await page.getByRole('textbox',{name:'合集名称',exact:true}).fill('项目素材');await page.getByRole('textbox',{name:'合集名称',exact:true}).press('Enter');await page.locator('.tabs button').filter({hasText:'项目素材'}).waitFor();
 await page.locator('.tabs button').filter({hasText:'项目素材'}).click({button:'right'});await page.getByRole('menuitem',{name:'删除合集',exact:true}).click();await page.waitForTimeout(120);assert.equal((await invoke('list_items')).length,3);assert(!(await invoke('list_collections')).some(c=>c.id===created.id));checks.push('custom collections: UI create/assign/filter/rename/delete keeps content');
 const previousShortcut=await invoke('get_shortcut');await invoke('set_shortcut',{shortcut:'Ctrl+Shift+F9'});assert.equal((await invoke('get_shortcut')).shortcut,'Ctrl+Shift+F9');
 await assert.rejects(invoke('set_shortcut',{shortcut:'Alt+F4'}));assert.equal((await invoke('get_shortcut')).shortcut,'Ctrl+Shift+F9');await invoke('set_shortcut',{shortcut:previousShortcut.shortcut});checks.push('native hotkey registration + invalid shortcut keeps current binding');
 await page.waitForFunction(()=>Array.from(document.querySelectorAll('.image-preview img')).every(img=>img.complete&&img.naturalWidth>0));checks.push('scoped asset protocol thumbnails render');
 await click('设置');assert.equal(await page.locator('.theme-options').count(),0);await click('关闭设置');
 const longPath=await fixtureImage('日常之物的设计思考（长图）.png',true);
 const extraPaths=[longPath];for(let n=1;n<5;n++)extraPaths.push(await fixtureImage(`光影研究-${n}.png`,false,n));
 await invoke('import_files',{paths:extraPaths});items=await waitForItems(items=>items.length===8);
 await page.getByRole('combobox',{name:'内容类型'}).selectOption('image');await page.waitForTimeout(150);
 const rail=page.locator('.content-rail');assert(await rail.evaluate(e=>e.scrollWidth>e.clientWidth));
 await rail.hover();await page.mouse.wheel(0,500);await page.waitForTimeout(120);assert(await rail.evaluate(e=>e.scrollLeft>0));checks.push('horizontal content strip + wheel scrolling');
 await rail.evaluate(e=>e.scrollLeft=0);await page.getByRole('combobox',{name:'内容类型'}).selectOption('all');
 await invoke('import_files',{paths:[file]});await waitForItems(items=>items[0].kind==='file');
 await page.evaluate(()=>{const area=document.createElement('textarea');area.id='clipboard-test';area.value='把想法先收起来，稍后整理。\n随手台桌面联调';document.body.append(area);area.focus();area.select()});
 await page.keyboard.press('Control+C');await page.evaluate(()=>document.getElementById('clipboard-test').remove());await waitForItems(items=>items[0].kind==='text');
 await invoke('import_files',{paths:[longPath,image]});items=await waitForItems(items=>items[0].name==='参考图.png'&&items[1].name.includes('长图'));
 await page.waitForTimeout(150);await page.screenshot({path:path.join(output,'shelf-mist.png')});
 assert.equal(await page.locator('.ws-header').count(),1);
 assert(await page.locator('.image-preview').first().evaluate(e=>e.clientHeight>190));
 assert(await page.locator('.material-meta').first().evaluate(e=>e.getBoundingClientRect().bottom<=document.querySelector('.shelf').getBoundingClientRect().bottom));
 assert(await page.locator('.material.image').first().evaluate(e=>{const r=e.getBoundingClientRect(),meta=e.querySelector('.material-meta').getBoundingClientRect();return meta.top>r.top && meta.bottom<r.bottom}));
 const first=page.locator('.material.image').first();await first.hover();
 assert.equal(await first.locator('.item-actions button').count(),2);
 await first.getByRole('button',{name:'更多',exact:true}).click();
 const menu=page.getByRole('menu',{name:'内容操作'});await menu.waitFor();
 assert(await menu.evaluate(e=>{const r=e.getBoundingClientRect();return r.top>=0&&r.bottom<=innerHeight&&r.left>=0&&r.right<=innerWidth}));
 await page.screenshot({path:path.join(output,'shelf-item-menu.png')});
 await page.keyboard.press('Escape');assert.equal(await menu.count(),0);assert(await page.locator('.shelf').evaluate(e=>e.classList.contains('is-open')));
 await first.click({button:'right'});await page.getByRole('menuitem',{name:'移出重要',exact:true}).click();
 await waitForItems(items=>!items.find(i=>i.id===imageItem.id).important);
 await first.click({button:'right'});await page.getByRole('menuitem',{name:'加入重要',exact:true}).click();
 await waitForItems(items=>items.find(i=>i.id===imageItem.id).important);
 await page.locator('.file-row').first().getByRole('button',{name:'更多',exact:true}).evaluate(e=>e.click());
 assert(await menu.evaluate(e=>e.getBoundingClientRect().bottom<=innerHeight));await page.keyboard.press('Escape');
 checks.push('mist only, image captions inside preview; two hover actions; right-click star and collection menus; captions and menu fit window');
 const longItem=items.find(i=>i.name.includes('长图'));assert(longItem);assert(longItem.width===1200&&longItem.height===8000);
 await invoke('open_image_viewer',{id:longItem.id});
 assert.equal((await invoke('get_interaction_context')).can_paste,false);
 let viewer;
 for(let n=0;n<100;n++){viewer=browser.contexts().flatMap(c=>c.pages()).find(p=>p.url().includes('?viewer='));if(viewer)break;await delay(60)}
 assert(viewer,'Independent image viewer did not open');viewer.on('pageerror',error=>failures.push(String(error)));
 await viewer.locator('.viewer-image').waitFor();await viewer.waitForFunction(()=>document.querySelector('.viewer-image')?.naturalWidth>0);
 const canvas=viewer.locator('.viewer-canvas');
 assert(await canvas.evaluate(e=>e.scrollHeight>e.clientHeight*3));assert(await viewer.getByRole('button',{name:'按宽',exact:true}).evaluate(e=>e.classList.contains('active')));
 await page.waitForTimeout(250);assert.equal(await invoke('plugin:window|is_visible',{label:'main'}),false);
 await viewer.screenshot({path:path.join(output,'long-image-viewer.png')});
 await canvas.evaluate(e=>e.scrollTop=1700);await viewer.waitForTimeout(100);assert(await viewer.locator('.overview-viewport').evaluate(e=>parseFloat(e.style.top)>0));
 await viewer.getByRole('button',{name:'全图',exact:true}).click();await viewer.waitForTimeout(100);assert(await canvas.evaluate(e=>e.scrollHeight<=e.clientHeight+1));
 await viewer.getByRole('button',{name:'原始大小',exact:true}).click();await viewer.waitForTimeout(100);assert.equal(Math.round(await viewer.locator('.viewer-image').evaluate(e=>e.getBoundingClientRect().width)),1200);
 await viewer.getByRole('button',{name:'放大',exact:true}).click();await viewer.waitForTimeout(100);assert(await viewer.locator('.viewer-image').evaluate(e=>e.getBoundingClientRect().width>1200));
 await viewer.getByRole('button',{name:'按宽',exact:true}).click();await viewer.locator('.image-overview').click({position:{x:25,y:300}});assert(await canvas.evaluate(e=>e.scrollTop>100));
 const viewerClosed=viewer.waitForEvent('close');await viewer.keyboard.press('Escape');await viewerClosed;checks.push('long image: readable top crop + independent scrolling viewer + fit/100%/zoom/overview/Escape');
 await invoke('show_drawer');await page.locator('.shelf.is-open').waitFor();await page.waitForTimeout(250);
 const initialPosition=await invoke('plugin:window|outer_position',{label:'main'});
 await invoke('hide_drawer');await page.waitForTimeout(250);
 assert.equal(await invoke('plugin:window|is_visible',{label:'main'}),false);
 animationMetrics=await page.evaluate(async()=>{
  const gaps=[],tops=[];let previous,resizeEvents=0;
  const resized=()=>resizeEvents++;window.addEventListener('resize',resized);
  await window.__TAURI_INTERNALS__.invoke('show_drawer');const started=performance.now();
  while(performance.now()-started<500){const stamp=await new Promise(requestAnimationFrame);if(previous!==undefined)gaps.push(stamp-previous);previous=stamp;tops.push(document.querySelector('.shelf').getBoundingClientRect().top);}
  window.removeEventListener('resize',resized);gaps.sort((a,b)=>a-b);
  return {frames:tops.length,p95FrameMs:Math.round(gaps[Math.floor(gaps.length*.95)]*10)/10,resizeEvents,firstTop:Math.round(Math.min(...tops)),finalTop:Math.round(tops.at(-1))};
 });
 assert(animationMetrics.frames>=10);assert(animationMetrics.p95FrameMs<80);assert.equal(animationMetrics.resizeEvents,0);assert.equal(animationMetrics.finalTop,0);
 assert.deepEqual(await invoke('plugin:window|outer_position',{label:'main'}),initialPosition);checks.push('compositor reveal: fixed native geometry + no WebView resize during animation');
 assert.deepEqual(await opaque(),{background:'rgb(36, 38, 41)',filter:'none'});checks.push('drawer remains opaque after collapse and reveal');
 const noteName=`文字测试-${Date.now().toString().slice(-6)}`,otherName=`草稿测试-${Date.now().toString().slice(-6)}`;
 const noteCollection=await invoke('save_collection',{name:noteName});
 const otherCollection=await invoke('save_collection',{name:otherName});
 const noteTab=page.getByRole('button',{name:noteName,exact:true}),otherTab=page.getByRole('button',{name:otherName,exact:true});
 await noteTab.click();const noteInput=page.getByRole('textbox',{name:'合集文字',exact:true});
 await noteInput.waitFor();assert(await page.getByRole('button',{name:'添加文字',exact:true}).isDisabled());
 await noteInput.fill(' \n\t');assert(await page.getByRole('button',{name:'添加文字',exact:true}).isDisabled());
 const titleInput=page.getByRole('textbox',{name:'文字标题',exact:true});const noteTitle='Prompt 初稿';await titleInput.fill(noteTitle);
 const noteText='  我的常用提示词\n请保留原始换行。\n';
 await noteInput.fill('  我的常用提示词');await noteInput.press('End');await noteInput.press('Enter');await page.keyboard.insertText('请保留原始换行。');await noteInput.press('Enter');
 assert.equal(await noteInput.inputValue(),noteText);
 await otherTab.click();assert.equal(await noteInput.inputValue(),'');assert.equal(await titleInput.inputValue(),'');await noteInput.fill('另一个合集的草稿');await titleInput.fill('独立草稿标题');await noteTab.click();assert.equal(await noteInput.inputValue(),noteText);assert.equal(await titleInput.inputValue(),noteTitle);
 const beforeNotes=(await invoke('list_items')).length;
 await noteInput.evaluate(e=>e.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',ctrlKey:true,isComposing:true,bubbles:true})));
 await page.waitForTimeout(100);assert.equal((await invoke('list_items')).length,beforeNotes);
 await invoke('set_dock_hold',{value:true});rejectManualText(true);
 try{
  await page.getByRole('button',{name:'添加文字',exact:true}).click();await page.getByRole('status').filter({hasText:'保存失败'}).waitFor();
  assert.equal(await noteInput.inputValue(),noteText);assert.equal((await invoke('list_items')).length,beforeNotes);
 }finally{rejectManualText(false)}
 await noteInput.focus();await noteInput.press('Control+Enter');items=await waitForItems(items=>items.some(i=>i.text===noteText));
 const typedItem=items.find(i=>i.text===noteText);assert.equal(typedItem.source,'手动输入');assert.equal(typedItem.title,noteTitle);assert(typedItem.collection_ids.includes(noteCollection));
 await page.waitForFunction(()=>document.querySelector('#collection-text')?.value==='');assert(await noteInput.evaluate(e=>e===document.activeElement));
 await invoke('import_files',{paths:[image],collection:noteCollection});await waitForItems(items=>items.find(i=>i.id===imageItem.id)?.collection_ids.includes(noteCollection));
 await page.screenshot({path:path.join(output,'collection-text-input.png')});
 await otherTab.click();assert.equal(await noteInput.inputValue(),'另一个合集的草稿');assert.equal(await titleInput.inputValue(),'独立草稿标题');await titleInput.fill('');await noteInput.fill(noteText);await page.getByRole('button',{name:'添加文字',exact:true}).click();
 items=await waitForItems(items=>items.find(i=>i.id===typedItem.id)?.collection_ids.includes(otherCollection));assert.equal(items.length,beforeNotes+1);
 await page.locator('.tabs button').first().click();assert.equal(await page.getByRole('textbox',{name:'合集文字',exact:true}).count(),0);
 checks.push('custom collection text: multi-line input + Enter newline + Ctrl+Enter/button save + IME guard + independent drafts + failed save retains draft + cross-collection dedup');
 const revealMain=async()=>{await invoke('show_drawer');await page.locator('.shelf.is-open').waitFor();await page.waitForTimeout(250);await invoke('set_dock_hold',{value:true})};
 const openTextEditor=async()=>{
  await revealMain();const current=await invoke('get_item',{id:typedItem.id});await page.getByRole('article',{name:current.title||noteTitle,exact:true}).click({button:'right'});await page.getByRole('menuitem',{name:'编辑',exact:true}).click();
  for(let n=0;n<100;n++){editorPage=browser.contexts().flatMap(c=>c.pages()).find(p=>p.url().includes('?editor=')&&new URL(p.url()).searchParams.get('editor')===typedItem.id);if(editorPage)break;await delay(60)}
  assert(editorPage,'Independent text editor did not appear');editorPage.on('pageerror',error=>failures.push(String(error)));
  await editorPage.getByRole('dialog',{name:'编辑文字',exact:true}).waitFor();
 };
 const cancelTextEditor=async()=>{const closed=editorPage.waitForEvent('close');const discard=editorPage.getByRole('button',{name:'放弃未保存修改',exact:true});if(await discard.count())await discard.click();else await editorPage.getByRole('button',{name:'关闭编辑窗口',exact:true}).click();await closed;await revealMain()};
 await openTextEditor();let dialog=editorPage.getByRole('dialog',{name:'编辑文字',exact:true});
 assert.equal(await dialog.getByRole('textbox',{name:'编辑正文',exact:true}).inputValue(),noteText);
 await page.waitForTimeout(250);assert.equal(await invoke('plugin:window|is_visible',{label:'main'}),false);
 const initialEditorSize=await editorPage.evaluate(()=>({width:innerWidth,height:innerHeight,body:document.querySelector('.editor-text').clientHeight}));
 assert(initialEditorSize.width>=900&&initialEditorSize.height>=640&&initialEditorSize.body>=440);
 const editorInvoke=(command)=>editorPage.evaluate(command=>window.__TAURI_INTERNALS__.invoke(`plugin:window|${command}`,{label:window.__TAURI_INTERNALS__.metadata.currentWindow.label}),command);
 assert.equal(await editorInvoke('is_resizable'),true);
 const longDraft='未保存的修改\n'+Array.from({length:100},(_,n)=>`${n+1}. 一段需要滚动阅读的长 Prompt 内容。`).join('\n');
 await dialog.getByRole('textbox',{name:'编辑正文',exact:true}).fill(longDraft);
 assert(await dialog.getByRole('textbox',{name:'编辑正文',exact:true}).evaluate(e=>e.scrollHeight>e.clientHeight*2));
 await invoke('open_text_editor',{id:typedItem.id});assert.equal(browser.contexts().flatMap(c=>c.pages()).filter(p=>p.url().includes('?editor=')&&new URL(p.url()).searchParams.get('editor')===typedItem.id).length,1);
 assert.equal(await dialog.getByRole('textbox',{name:'编辑正文',exact:true}).inputValue(),longDraft);
 await editorPage.getByRole('button',{name:'最大化或还原编辑窗口',exact:true}).click();await editorPage.waitForTimeout(250);assert.equal(await editorInvoke('is_maximized'),true);
 assert(await dialog.getByRole('textbox',{name:'编辑正文',exact:true}).evaluate(e=>e.clientHeight)>=initialEditorSize.body);
 await editorPage.getByRole('button',{name:'最大化或还原编辑窗口',exact:true}).click();await editorPage.waitForTimeout(250);assert.equal(await editorInvoke('is_maximized'),false);
 await editorPage.getByRole('button',{name:'最小化编辑窗口',exact:true}).click();await delay(250);assert.equal(await editorInvoke('is_minimized'),true);
 await invoke('open_text_editor',{id:typedItem.id});await delay(250);assert.equal(await editorInvoke('is_minimized'),false);assert.equal(await dialog.getByRole('textbox',{name:'编辑正文',exact:true}).inputValue(),longDraft);
 await dialog.getByRole('textbox',{name:'编辑正文',exact:true}).fill(noteText);await waitForItems(items=>items.find(i=>i.id===typedItem.id)?.text===noteText);await cancelTextEditor();assert.equal((await invoke('get_item',{id:typedItem.id})).text,noteText);
 checks.push('independent text editor: large viewport + resizable + maximize/restore + minimize/reopen + one window per item + long draft retained + shelf hidden');
 const collisionText='已有正文，用于冲突验证';const collision=await invoke('add_collection_text',{collection:noteCollection,text:collisionText,title:'已有条目'});
 await openTextEditor();dialog=editorPage.getByRole('dialog',{name:'编辑文字',exact:true});await dialog.getByRole('textbox',{name:'编辑正文',exact:true}).fill(collisionText);await dialog.getByRole('button',{name:'保存修改',exact:true}).click();
 await dialog.getByRole('alert').filter({hasText:'相同正文'}).waitFor();assert.equal(await dialog.getByRole('textbox',{name:'编辑正文',exact:true}).inputValue(),collisionText);assert.equal((await invoke('get_item',{id:typedItem.id})).text,noteText);
 await cancelTextEditor();await invoke('delete_item',{id:collision.id});
 await invoke('mark_important',{id:typedItem.id,value:true});await openTextEditor();dialog=editorPage.getByRole('dialog',{name:'编辑文字',exact:true});
 const editedTitle='Prompt 评审模板',editedNoteText='你是一名产品设计师。\n请按以下结构评审需求：\n1. 问题与目标\n2. 用户路径\n3. 风险和验收标准\n';
 rejectManualText(true,'UPDATE');
 await dialog.getByRole('textbox',{name:'编辑标题',exact:true}).fill(editedTitle);await dialog.getByRole('textbox',{name:'编辑正文',exact:true}).fill(editedNoteText);
 await editorPage.screenshot({path:path.join(output,'prompt-editor.png')});
 try{await editorPage.getByRole('button',{name:'关闭编辑窗口',exact:true}).click();await dialog.getByRole('alert').filter({hasText:'保存失败'}).waitFor();assert.equal(await dialog.getByRole('textbox',{name:'编辑正文',exact:true}).inputValue(),editedNoteText);assert.equal((await invoke('get_item',{id:typedItem.id})).text,noteText);assert.equal(editorPage.isClosed(),false)}finally{rejectManualText(false)}
 const savedEditor=editorPage.waitForEvent('close');await dialog.getByRole('textbox',{name:'编辑正文',exact:true}).focus();await editorPage.keyboard.press('Control+Enter');await savedEditor;await revealMain();
 items=await waitForItems(items=>items.find(i=>i.id===typedItem.id)?.text===editedNoteText);let saved=items.find(i=>i.id===typedItem.id);assert.equal(saved.title,editedTitle);assert(saved.important);assert(saved.collection_ids.includes(noteCollection)&&saved.collection_ids.includes(otherCollection));
 await page.getByRole('textbox',{name:'搜索内容，或输入后新建',exact:true}).fill('评审模板');assert.equal(await page.locator('.ws-search-results .ws-row-main').count(),1);await page.getByRole('textbox',{name:'搜索内容，或输入后新建',exact:true}).fill('');
 testClipboardTexts.add(editedNoteText);await invoke('copy_item',{id:typedItem.id});
 const copied=execFileSync(python,[path.join(root,'scripts','clipboard-fixture.py'),'snapshot'],{windowsHide:true,maxBuffer:150*1024*1024});assert.equal(clipboardText(copied),editedNoteText);
 await invoke('import_files',{paths:[file],collection:noteCollection});await waitForItems(items=>items.find(i=>i.kind==='file')?.collection_ids.includes(noteCollection));await noteTab.click();
 const originalFile=(await invoke('list_items')).find(i=>i.kind==='file');await page.locator('.file-row').first().click({button:'right'});await page.getByRole('menuitem',{name:'编辑标题',exact:true}).click();
 const titleDialog=page.getByRole('dialog',{name:'编辑标题',exact:true});assert.equal(await titleDialog.getByRole('textbox',{name:'编辑正文',exact:true}).count(),0);await titleDialog.getByRole('textbox',{name:'编辑标题',exact:true}).fill('项目说明');await titleDialog.getByRole('button',{name:'保存修改',exact:true}).click();await titleDialog.waitFor({state:'detached'});
 saved=await invoke('get_item',{id:originalFile.id});assert.equal(saved.name,originalFile.name);assert.equal(saved.path,originalFile.path);assert.equal(saved.title,'项目说明');assert((await fs.readFile(file,'utf8')).includes('原始文件保留'));
 await page.getByRole('textbox',{name:'搜索内容，或输入后新建',exact:true}).fill('项目说明');assert.equal(await page.locator('.ws-search-results .ws-row-main').count(),1);assert((await page.locator('.ws-search-results .ws-row-main small').innerText()).includes(originalFile.name));await page.getByRole('textbox',{name:'搜索内容，或输入后新建',exact:true}).fill('');
 await page.locator('.material.image').first().click({button:'right'});await page.getByRole('menuitem',{name:'编辑标题',exact:true}).click();await titleDialog.getByRole('textbox',{name:'编辑标题',exact:true}).fill('灵感参考');await titleDialog.getByRole('button',{name:'保存修改',exact:true}).click();await titleDialog.waitFor({state:'detached'});assert.equal((await invoke('get_item',{id:imageItem.id})).name,imageItem.name);
 await page.screenshot({path:path.join(output,'collection-titles.png')});
 await page.locator('.file-row').first().click({button:'right'});await page.getByRole('menuitem',{name:'编辑标题',exact:true}).click();await titleDialog.getByRole('textbox',{name:'编辑标题',exact:true}).fill('');await titleDialog.getByRole('button',{name:'保存修改',exact:true}).click();await titleDialog.waitFor({state:'detached'});assert.equal((await invoke('get_item',{id:originalFile.id})).title,null);
 items=await invoke('list_items');checks.push('right-click edit: cancel + duplicate conflict + failed update preserves draft + Ctrl+Enter save + body-only clipboard; text/image/file titles + search + title clear keeps filenames and source files');
 await invoke('set_monitoring',{enabled:false});
 await openTextEditor();dialog=editorPage.getByRole('dialog',{name:'编辑文字',exact:true});await dialog.getByRole('textbox',{name:'编辑正文',exact:true}).fill(' \n\t');
 await editorPage.getByRole('button',{name:'关闭编辑窗口',exact:true}).click();await dialog.getByRole('alert').filter({hasText:'正文不能为空'}).waitFor();assert.equal(editorPage.isClosed(),false);assert.equal((await invoke('get_item',{id:typedItem.id})).text,editedNoteText);await cancelTextEditor();
 const closeButtonText=editedNoteText+'\n通过关闭按钮保存。';
 await openTextEditor();dialog=editorPage.getByRole('dialog',{name:'编辑文字',exact:true});await dialog.getByRole('textbox',{name:'编辑正文',exact:true}).fill(closeButtonText);await dialog.getByRole('textbox',{name:'编辑标题',exact:true}).fill('关闭时保存的标题');
 const closeButtonSaved=editorPage.waitForEvent('close');await editorPage.getByRole('button',{name:'关闭编辑窗口',exact:true}).click();await closeButtonSaved;let autoSaved=await invoke('get_item',{id:typedItem.id});assert.equal(autoSaved.text,closeButtonText);assert.equal(autoSaved.title,'关闭时保存的标题');
 const nativeCloseText=editedNoteText+'\n通过系统关闭请求保存。';
 await openTextEditor();dialog=editorPage.getByRole('dialog',{name:'编辑文字',exact:true});await dialog.getByRole('textbox',{name:'编辑正文',exact:true}).fill(nativeCloseText);await dialog.getByRole('textbox',{name:'编辑标题',exact:true}).fill(editedTitle);
 const nativeClosed=editorPage.waitForEvent('close');await editorPage.evaluate(async()=>{const args={label:window.__TAURI_INTERNALS__.metadata.currentWindow.label};await Promise.all([window.__TAURI_INTERNALS__.invoke('plugin:window|close',args),window.__TAURI_INTERNALS__.invoke('plugin:window|close',args)])});await nativeClosed;assert.equal((await invoke('get_item',{id:typedItem.id})).text,nativeCloseText);
 await openTextEditor();dialog=editorPage.getByRole('dialog',{name:'编辑文字',exact:true});await dialog.getByRole('textbox',{name:'编辑正文',exact:true}).fill(editedNoteText);
 const escapeSaved=editorPage.waitForEvent('close');await editorPage.keyboard.press('Escape');await escapeSaved;autoSaved=await invoke('get_item',{id:typedItem.id});assert.equal(autoSaved.text,editedNoteText);assert.equal(autoSaved.title,editedTitle);
 await openTextEditor();const beforeUnchangedClose=await invoke('get_item',{id:typedItem.id});const unchangedClosed=editorPage.waitForEvent('close');await editorPage.getByRole('button',{name:'关闭编辑窗口',exact:true}).click();await unchangedClosed;assert.equal((await invoke('get_item',{id:typedItem.id})).updated_at,beforeUnchangedClose.updated_at);
 await revealMain();items=await invoke('list_items');checks.push('close autosave: titlebar X + native close request + Escape persist latest title/body; unchanged close does not rewrite; blank/failed save keeps window and draft; explicit discard leaves stored content unchanged');
 await invoke('set_monitoring',{enabled:false});const count=items.length;
 await stop();await launch();items=await invoke('list_items');assert.equal(items.length,count);checks.push('restart persistence');
 assert.equal(items.find(i=>i.id===typedItem.id)?.text,editedNoteText);assert.equal(items.find(i=>i.id===typedItem.id)?.title,editedTitle);assert(items.find(i=>i.id===typedItem.id)?.collection_ids.includes(noteCollection));
 await invoke('delete_collection',{id:noteCollection});await invoke('delete_collection',{id:otherCollection});
 const removed=items.find(i=>i.kind==='file');await invoke('delete_item',{id:removed.id});await assert.rejects(fs.access(removed.path));assert((await fs.readFile(file,'utf8')).includes('原始文件保留'));checks.push('delete only managed copy');
 await invoke('set_monitoring',{enabled:false});assert.deepEqual(failures,[]);
 const report={result:'PASS',checks,animationMetrics,displayScale:await page.evaluate(()=>devicePixelRatio),errors:failures,remainingManualChecks:['Cross-window physical mouse drag to/from Explorer and Chrome/Edge','Other physical monitors and DPI scales']};
 await fs.writeFile(path.join(output,'native-smoke.json'),JSON.stringify(report,null,2));console.log(JSON.stringify(report));
}catch(error){
 if(page){await (editorPage&&!editorPage.isClosed()?editorPage:page).screenshot({path:path.join(output,'failure.png')}).catch(()=>{});console.error(await page.evaluate(()=>({theme:document.documentElement.dataset.theme,settings:!!document.querySelector('.settings')})).catch(()=>null));}
 throw error;
}finally{
 if(page)await invoke('set_monitoring',{enabled:false}).catch(()=>{});
 await stop();
 execFileSync(python,[path.join(root,'scripts','clipboard-fixture.py'),'restore'],{input:snapshot,windowsHide:true,maxBuffer:150*1024*1024});
 await delay(700);
 const restored=execFileSync(python,[path.join(root,'scripts','clipboard-fixture.py'),'snapshot'],{windowsHide:true,maxBuffer:150*1024*1024});
 if(testClipboardTexts.has(clipboardText(restored))&&clipboardText(restored)!==clipboardText(snapshot))execFileSync(python,[path.join(root,'scripts','clipboard-fixture.py'),'restore'],{input:snapshot,windowsHide:true,maxBuffer:150*1024*1024});
}
