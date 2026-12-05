import { chromium } from '@playwright/test';
import { createHash } from 'node:crypto';
import { spawn, execFileSync } from 'node:child_process';
import { createServer } from 'node:http';
import { createInterface } from 'node:readline';
import { once } from 'node:events';
import fs from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const profile = process.env.SHELF_SEARCH_RELEASE === '1' ? 'release' : 'debug';
const data = await fs.mkdtemp(path.join(root, '.tools', 'global-search-'));
const inputDir = path.join(data, 'fixtures');
const dbDir = path.join(data, 'app-data');
const reportRoot = process.env.SHELF_SEARCH_REPORT_DIR || path.join(root, 'test-results', 'global-search');
const output = path.join(reportRoot, profile === 'release' ? 'release' : '');
await Promise.all([fs.mkdir(inputDir), fs.mkdir(output, { recursive: true })]);
const python = process.env.SHELF_TEST_PYTHON || 'python';
const desktop = spawn(python, [path.join(root,'scripts/fixtures/search-desktop.py')], { windowsHide:true, stdio:['pipe','pipe','inherit'] });
const lines = createInterface({ input: desktop.stdout })[Symbol.asyncIterator]();
const native = async (op, params={}) => {
  desktop.stdin.write(JSON.stringify({op,...params})+'\n');
  const next = await lines.next();
  if (next.done) throw Error('桌面测试工具已退出');
  const response = JSON.parse(next.value);
  if (response.error) throw Error(response.error);
  return response.value;
};
const delay = ms => new Promise(r=>setTimeout(r,ms));
const until = async (fn, label, ms=8000) => {
  const end = Date.now()+ms;
  while (Date.now()<end) { const result=await fn(); if(result) return result; await delay(25); }
  throw Error('等待超时 · '+label);
};
const invoke = (page, name, args={}) => page.evaluate(({name,args})=>window.__TAURI_INTERNALS__.invoke(name,args),{name,args});
const click = (page, name) => page.getByRole('button',{name,exact:true}).evaluate(el=>el.click());
const checks=[], failures=[];
const metrics={ hotkey:[], apps:[], settings:[], shelf:[], fileUi:[], files:[] };
const runId='ShelfSearchQA-'+Date.now();
let endpointVisits=0;
const local=createServer((_req,res)=>{endpointVisits++;res.writeHead(200,{'Content-Type':'text/html; charset=utf-8'});res.end('<title>'+runId+'</title><p>快速搜索桌面联调</p>');});
local.listen(0,'127.0.0.1'); await once(local,'listening');
const loopback='http://127.0.0.1:'+local.address().port+'/search';
let app,browser,main,quick,dev,clipboard;
const port=9487;
async function stop() {
  if(app && app.exitCode===null) {const done=once(app,'exit');app.kill();await done;}
  if(browser) await browser.close().catch(()=>{});
  await delay(180);
}
async function launch() {
  if(profile === 'debug' && !dev) {
    try {await fetch('http://127.0.0.1:1420');} catch {
      dev=spawn(process.execPath,[path.join(root,'node_modules/vite/bin/vite.js'),'--host','127.0.0.1','--port','1420','--strictPort'],{cwd:root,windowsHide:true,stdio:'ignore'});
      await until(async()=>{try{return (await fetch('http://127.0.0.1:1420')).ok;}catch{return false;}},'Vite');
    }
  }
  const appPath = process.env.SHELF_TEST_APP || path.join(root,'src-tauri','target',profile,'bm-cut.exe');
  app=spawn(appPath,[],{cwd:root,windowsHide:true,stdio:['ignore','ignore','pipe'],env:{...process.env,
    BM_CUT_DATA_DIR:dbDir,BM_CUT_SKIP_INITIAL_CLIPBOARD:'1',WEBVIEW2_USER_DATA_FOLDER:path.join(data,'webview'),
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:'--remote-debugging-port='+port}});
  app.stderr.on('data',chunk=>{if(/panicked/.test(String(chunk)))failures.push(String(chunk));});
  await until(async()=>{try{return (await fetch('http://127.0.0.1:'+port+'/json/version')).ok;}catch{return false;}},'WebView2');
  browser=await chromium.connectOverCDP('http://127.0.0.1:'+port);
  const pages=()=>browser.contexts().flatMap(c=>c.pages());
  main=await until(()=>pages().find(p=>/1420|tauri\.localhost/.test(p.url())&&!new URL(p.url()).search),'主窗口');
  quick=await until(()=>pages().find(p=>p.url().includes('?search=1')),'搜索窗口');
  main.setDefaultTimeout(6000);quick.setDefaultTimeout(6000);
  for(const p of [main,quick]) p.on('pageerror',e=>failures.push(String(e)));
  await main.locator('.ws-header').waitFor({state:'attached'});await quick.locator('.qs-head input').waitFor({state:'attached'});
  await invoke(main,'set_monitoring',{enabled:false});
}
const visible=()=>invoke(quick,'plugin:window|is_visible',{label:'quick-search'});
const hide=async()=>{if(await visible())await invoke(quick,'hide_quick_search');await until(async()=>!(await visible()),'搜索收起');};
const show=async()=>{await invoke(main,'show_quick_search');await until(async()=>await visible() && await quick.evaluate(()=>document.hasFocus() && document.activeElement===document.querySelector('.qs-head input')),'搜索框获得焦点');};
async function find(query,title, category) {
  if(category) await click(quick,category);
  await quick.getByRole('combobox').fill(query);
  const row=quick.getByRole('option').filter({has:quick.getByText(title,{exact:true}).first()});
  await row.first().waitFor({state:'attached'});
  return row.first();
}
async function checkIcon(row) {
  const image = row.locator('.qs-glyph img');
  await image.scrollIntoViewIfNeeded();
  await image.evaluate(img => img.decode());
  await row.locator('.qs-glyph[data-loaded]').waitFor();
  const size = await image.evaluate(img => [img.naturalWidth, img.naturalHeight]);
  assert(size.every(n => n > 0 && n <= 64), '系统图标已解码');
  return size;
}
const clip=(action,bytes)=>execFileSync(python,[path.join(root,'scripts/clipboard-fixture.py'),action],{input:bytes,windowsHide:true,maxBuffer:160*1024*1024});
const copiedText=bytes=>Buffer.from(JSON.parse(bytes)['13']||'','base64').toString('utf16le').replace(/\0+$/,'').replace(/\r\n/g,'\n');
const text='随手台全局搜索联调\n剪贴板测试 '+runId;
const task='整理本周搜索验收 '+runId;
const report={profile,checks,failures,metrics};
async function verifyExplorer(folder, selection = '') {
  assert(folder === inputDir || folder.startsWith(inputDir + path.sep));
  const command = [
    '$shell = New-Object -ComObject Shell.Application',
    'foreach($win in $shell.Windows()) {',
    '  try {',
    '    if($win.Document.Folder.Self.Path -ne $env:SHELF_QA_FOLDER) {continue}',
    '    if(!$env:SHELF_QA_SELECTED -or ($win.Document.SelectedItems() | Where-Object {$_.Path -eq $env:SHELF_QA_SELECTED})) {Write-Output $win.HWND; return}',
    '  } catch {}',
    '}',
  ].join('\n');
  const hwnd = await until(() => Number(execFileSync('powershell.exe', ['-NoProfile','-NonInteractive','-Command',command], {
    env: { ...process.env, SHELF_QA_FOLDER: folder, SHELF_QA_SELECTED: selection },
    windowsHide: true, encoding: 'utf8',
  }).trim()), '资源管理器中的实际文件夹与选中项', 8000);
  const front = await native('info');
  if(front.hwnd === hwnd) await native('key', { pid: front.pid, hwnd, keys: [0x11, 0x57] });
}
const closeTab=async()=>until(()=>native('closeMatch',{parts:[runId],tab:true}),'关闭测试标签页',6500);
try {
  await launch();
  const drawer=await invoke(main,'get_shortcut');
  assert.deepEqual(drawer,{shortcut:'Ctrl+左 Alt',error:null});
  const binding=await invoke(main,'get_shortcut',{target:'search'});
  if(binding.error) {
    // Coexist with a daily instance that already owns the shipped binding.
    await invoke(main,'set_shortcut',{target:'search',shortcut:'Ctrl+Shift+F10'});
  }
  const hotkeys=binding.error?[0x11,0x10,0x79]:[0x11,0x12,0x4b];
  report.searchShortcut=binding.error?'Ctrl+Shift+F10':'Ctrl+Alt+K';
  report.drawerDefaultAvailable=true;
  await assert.rejects(invoke(main,'set_shortcut',{target:'search',shortcut:drawer.shortcut}),/另一个快捷键/);
  assert.equal((await invoke(main,'get_shortcut',{target:'search'})).shortcut,report.searchShortcut);
  checks.push('冲突提示并保留绑定');
  const screens=await native('screens');report.monitors=[];
  await quick.evaluate(()=>{
    window.__searchTiming={focus:0,typed:0,matched:0,expect:''};
    const now=()=>performance.timeOrigin+performance.now();
    const focused=()=>{if(!window.__searchTiming.focus && document.hasFocus() && document.activeElement===document.querySelector('.qs-head input'))window.__searchTiming.focus=now();};
    window.addEventListener('focus',()=>{focused();requestAnimationFrame(focused);},true);
    document.addEventListener('focusin',focused,true);
    document.addEventListener('input',e=>{if(e.target.matches('.qs-head input'))window.__searchTiming.typed=now();},true);
    new MutationObserver(()=>{
      const timing=window.__searchTiming;
      if(timing.typed && !timing.matched && [...document.querySelectorAll('.qs-label strong')].some(el=>el.textContent===timing.expect))timing.matched=now();
      focused();
    }).observe(document.querySelector('.qs'),{subtree:true,childList:true,attributes:true,characterData:true});
  });
  for(let i=-1;i<30;i++){
    let monitor=i<0 && screens.length>1 ? 1 : 0;
    let before=await native('info');
    if(i<=0 || before.pid===app.pid || !before.pid) before=await native('focus',{screen:monitor});
    if(i>0) {
      const [x,y,r,b]=before.rect;
      const area=([l,t,right,bottom])=>Math.max(0,Math.min(r,right)-Math.max(x,l))*Math.max(0,Math.min(b,bottom)-Math.max(y,t));
      monitor=screens.reduce((best,s,j)=>area(s)>area(screens[best])?j:best,0);
    }
    await quick.evaluate(()=>{window.__searchTiming.typed=0;});
    const sent=await native('key',{keys:hotkeys,pid:before.pid});
    const after=await until(async()=>{const current=await native('info');return current.pid===app.pid && current.searchWindow && current;},'前台输入目标切换到随手台',2000);
    await until(()=>quick.evaluate(()=>document.hasFocus() && document.activeElement===document.querySelector('.qs-head input')),'输入框获得键盘焦点',2000);
    await native('key',{keys:[0x37],pid:app.pid,hwnd:after.hwnd});
    const stamp=await until(()=>quick.evaluate(()=>window.__searchTiming.typed),'输入框收到真实首字');
    assert.equal((await quick.getByRole('combobox').inputValue()).normalize('NFKC'),'7');
    const [left,top,right,bottom]=screens[monitor];
    assert(after.rect[0]>=left-10 && after.rect[1]>=top-10 && after.rect[2]<=right+10 && after.rect[3]<=bottom+10,JSON.stringify({before,after,screen:screens[monitor]}));
    if(i>=0)metrics.hotkey.push(Math.max(0,stamp-sent));
    if(i+1<screens.length)report.monitors.push({screen:screens[monitor],dpi:after.dpi,window:after.rect});
    await native('key',{keys:i%2===0?[0x1b]:hotkeys,pid:app.pid});
    await until(async()=>!(await visible()),'Esc 或快捷键收起');
  }
  checks.push('从外部原生窗口按键打开、首字输入、连续 30 次延迟、多屏定位、Esc 和再次按键关闭');
  await show();await native('focus',{click:true});await until(async()=>!(await visible()),'外部点击收起');
  const external=await native('focus');
  let drawerChord='Ctrl+Alt+Space';
  try { await invoke(main,'set_shortcut',{shortcut:drawerChord}); }
  catch { drawerChord='Ctrl+Shift+F9';await invoke(main,'set_shortcut',{shortcut:drawerChord}); }
  report.drawerChord=drawerChord;
  await assert.rejects(invoke(main,'set_shortcut',{target:'search',shortcut:drawerChord}),/另一个快捷键/);
  await native('key',{pid:external.pid,keys:drawerChord==='Ctrl+Alt+Space'?[0x11,0x12,0x20]:[0x11,0x10,0x78]});
  await until(()=>invoke(main,'ui_ready'),drawerChord+' 唤出抽屉');
  await click(main,'设置');await click(main,'恢复默认快捷键');
  await until(async()=>(await invoke(main,'get_shortcut')).shortcut===drawer.shortcut,'恢复默认抽屉快捷键');
  await main.getByText('松手后在鼠标所在屏幕展开，在同一屏再按一次收起。',{exact:true}).waitFor();
  await invoke(main,'hide_drawer');await until(async()=>!(await invoke(main,'ui_ready')),'抽屉关闭');
  await native('focus');await native('key',{keys:[0x11,0xa4]});
  await until(()=>invoke(main,'ui_ready'),'轻按 Ctrl+左 Alt');
  assert.equal(await visible(),false);await native('key',{keys:[0x11,0xa4]});
  await until(async()=>!(await invoke(main,'ui_ready')),'再次按默认快捷键收起');
  checks.push('外部点击、自定义抽屉快捷键、恢复默认和两次 Ctrl+左 Alt 切换');
  const item=await invoke(main,'add_quick_text',{text});
  const todo=await invoke(main,'save_todo',{title:task,scheduledFor:null,url:null});
  await invoke(main,'save_bookmark',{title:runId,url:loopback,group:'later',todoDate:null});
  await show();
  for(let n=0;n<30;n++){
    for(const [source,q,title] of [['apps','字符映射表','字符映射表'],['settings','蓝牙','蓝牙'],['shelf',task,task],['fileUi','desktop','desktop.ini']]){
      await quick.evaluate(title=>Object.assign(window.__searchTiming,{expect:title,typed:0,matched:0}),title);
      await find(q,title);
      const elapsed=await quick.evaluate(()=>window.__searchTiming.matched-window.__searchTiming.typed);
      assert(elapsed>=0,'首批结果计时有效'); metrics[source].push(elapsed);
    }
  }
  checks.push('全部分类下应用、设置、随手台和系统文件各 30 次首批结果测量');
  const installedNames = new Set(JSON.parse(execFileSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command',
    '[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false); Get-StartApps | Select-Object -ExpandProperty Name | ConvertTo-Json -Compress',
  ], { encoding: 'utf8', windowsHide: true })));
  report.appLogos = [];
  for (const [query, title, category, origin] of [
    ['calc', '计算器', '全部', 'Windows 系统应用'], ['notepad', '记事本', '应用', 'Windows 系统应用'],
    ['vscode', 'Visual Studio Code', '全部', '已安装应用'], ['wx', '微信 Weixin', '应用', '已安装应用'],
    ['zfysb', '字符映射表', '全部', 'Windows 系统应用'], ['QtScrcpy','QtScrcpy','应用','已安装应用'],
    ['codex', 'Codex', '应用', '已安装应用'], ['Hyper-V 管理器', 'Hyper-V 管理器', '应用', 'Windows 系统应用'],
    ['设置', '设置', '应用', 'Windows 系统应用'],
  ]) {
    if (!installedNames.has(title)) continue;
    const row = await find(query, title, category);
    assert((await row.locator('small').textContent()).startsWith(origin));
    report.appLogos.push({ title, category, origin, size: await checkIcon(row) });
  }
  report.appOrder = [];
  const mixed = [
    ['calc', 'LibreOffice Calc', '计算器'],
    ['win', 'WinSCP', 'Windows PowerShell 5.1'],
    ['w', '微信 Weixin', 'Windows PowerShell 5.1'],
  ].find(([, installed, system]) => installedNames.has(installed) && installedNames.has(system));
  if (mixed) {
    const [query, installed, system] = mixed;
    for (const category of ['全部', '应用']) {
      await find(query, installed, category);
      const systemRow = await find(query, system);
      assert((await systemRow.locator('small').textContent()).startsWith('Windows 系统应用'));
      const rows = await quick.locator('[role=option]').filter({has:quick.locator('.qs-app')}).evaluateAll(options =>
        options.map(row => ({title:row.querySelector('strong').textContent, detail:row.querySelector('small').textContent})));
      const firstSystem = rows.findIndex(row => row.detail.startsWith('Windows 系统应用'));
      assert(rows.slice(0, firstSystem).some(row => row.title === installed));
      assert(rows.slice(firstSystem).every(row => row.detail.startsWith('Windows 系统应用')));
      assert.equal(await quick.locator('[role=option][aria-selected=true] strong').textContent(), rows[0].title);
      report.appOrder.push({ category, query, installed:rows.slice(0,firstSystem).map(r=>r.title), system:rows.slice(firstSystem).map(r=>r.title) });
    }
    await quick.screenshot({path:path.join(output, 'app-order.png')});
    checks.push('全部和应用内已安装软件排在 Windows 系统应用之前，并默认选中首项');
  }
  const mapRow = await find('zfysb', '字符映射表', '应用');
  await checkIcon(mapRow);
  await mapRow.locator('img').evaluate(img => { img.src = window.__TAURI_INTERNALS__.convertFileSrc('app:missing-test-icon', 'search-icon'); });
  await mapRow.locator('.qs-app:not([data-loaded]) svg').waitFor();
  assert.equal(await mapRow.getAttribute('aria-selected'), 'true');
  if (installedNames.has('Microsoft Edge')) {
    const edge = await find('Microsoft', 'Microsoft Edge', '应用');
    assert((await edge.locator('small').textContent()).startsWith('Windows 系统应用'));
    await quick.locator('.qs-list').evaluate(async list => {
      const visible = Array.from(list.querySelectorAll('.qs-app img')).filter(img => img.getBoundingClientRect().top < list.getBoundingClientRect().bottom);
      await Promise.allSettled(visible.map(img => img.decode()));
    });
    await quick.screenshot({path: path.join(output, 'application-logos.png')});
  }
  checks.push('全部和应用分类显示应用自己的图标，图标缺失时仍可选中应用');
  await click(quick,'搜索目录');await quick.getByRole('heading',{name:'搜索目录'}).waitFor();
  const folderName='周报 '+runId.slice(-7);
  const folderPath=path.join(inputDir,folderName);
  await fs.mkdir(folderPath);
  const exampleFiles = ['星桥项目说明.docx', '星桥项目预算.xlsx', '星桥项目交付.pdf'];
  const exampleFolder = '星桥项目归档';
  for (const name of exampleFiles) await fs.writeFile(path.join(inputDir, name), '');
  await fs.mkdir(path.join(inputDir, exampleFolder));
  const orderFile = 'Windows 排序检查.txt';
  const orderTodo = 'Windows 排序检查 ' + runId;
  await fs.writeFile(path.join(inputDir, orderFile), '');
  await invoke(main, 'save_todo', {title:orderTodo, scheduledFor:null, url:null});
  const special="周报 [Q4]_'50%.html";
  await fs.writeFile(path.join(inputDir,special),'<meta charset="utf-8"><title>'+runId+'</title>');
  await fs.writeFile(path.join(folderPath,special),'<meta charset="utf-8"><title>'+runId+'</title>');
  await invoke(quick,'change_search_root',{action:'add',path:inputDir});
  await until(async()=>(await invoke(quick,'search_roots')).some(r=>r.status==='已就绪'),'自选目录索引');
  await click(quick,'返回搜索');
  assert.deepEqual(await quick.locator('.qs-filters button').allTextContents(), ['全部', '应用', '设置', '随手台', '文件']);
  await find('星桥项目', exampleFiles[0], '文件');
  report.fileIcons = [];
  for (const name of [...exampleFiles, exampleFolder]) {
    const row = quick.getByRole('option').filter({has: quick.getByText(name, {exact:true})});
    const size = await checkIcon(row);
    // Compare the rendered glyphs on the same background, independent of the selected row.
    const pixels = await row.locator('.qs-glyph img').screenshot({style: '.qs-row { background: white !important; }'});
    report.fileIcons.push({name, size, sha256:createHash('sha256').update(pixels).digest('hex')});
  }
  await quick.screenshot({path:path.join(output, 'file-icons.png')});
  checks.push('Word、Excel、PDF 和文件夹的系统图标在搜索列表中成功解码');

  await find('Windows', orderTodo, '全部');
  await quick.getByRole('option').filter({has:quick.getByText(orderFile, {exact:true})}).waitFor({state:'attached'});
  await quick.locator('.qs-row .qs-app').first().waitFor({state:'attached'});
  await quick.locator('.qs-row .qs-setting').first().waitFor({state:'attached'});
  await until(async()=>!(await quick.locator('.qs-progress').textContent()).trim(), '等待文件分批合并');
  const labels = await quick.locator('.qs-kind').allTextContents();
  const priorities = labels.map(label => label === '应用' ? 0 : label === '设置' ? 1 : ['文件','文件夹'].includes(label) ? 3 : 2);
  assert.deepEqual([...new Set(priorities)], [0,1,2,3]);
  assert.deepEqual(priorities, [...priorities].sort((a,b)=>a-b));
  assert.equal(await quick.locator('[aria-selected=true] .qs-kind').textContent(), '应用');
  report.categoryCounts = [0,1,2,3].map(group=>priorities.filter(priority=>priority===group).length);
  checks.push('同一次真实查询按应用、设置、随手台、文件排列，首选项为应用');
  await find('50% 周报',special,'全部');
  await find("[Q4]_'50%",special,'文件');await until(async()=>await quick.getByRole('option').count()===2,'同名不同路径');
  await quick.getByRole('combobox').press('ArrowDown');
  const chosen=await quick.locator('[role=option][aria-selected=true] small').textContent();
  await quick.screenshot({path:path.join(output,'files.png')});
  await quick.getByRole('combobox').press('Shift+Enter');
  await until(async()=>!(await visible()),'打开文件所在位置');
  await verifyExplorer(path.dirname(chosen),chosen);
  await show();await find(folderName,folderName,'文件');
  assert.equal(await quick.locator('[aria-selected=true] small').textContent(),folderPath);
  await quick.getByRole('combobox').press('Shift+Enter');
  await until(async()=>!(await visible()),'在父目录中定位文件夹');
  await verifyExplorer(inputDir,folderPath);
  await show();await find(folderName,folderName,'文件');
  await quick.getByRole('combobox').press('Enter');
  await until(async()=>!(await visible()),'打开文件夹');
  await verifyExplorer(folderPath);
  await show();
  const renamed='改名后的周报 '+runId+'.html';
  await fs.rename(path.join(inputDir,special),path.join(inputDir,renamed));
  await until(async()=>{
    const id=Date.now()*1000;
    const batch=await invoke(quick,'search_source',{requestId:id,source:'custom',category:'files',query:renamed});
    return batch.hits.length===1;
  },'文件变更通知');
  // Reload restores the UI request sequence after the direct native query.
  await quick.reload();await quick.getByRole('combobox').waitFor();await show();
  const stale=await find(renamed,renamed,'文件');
  await fs.unlink(path.join(inputDir,renamed));await stale.evaluate(el=>el.click());
  await quick.getByRole('alert').filter({hasText:'已移动'}).waitFor();
  assert.equal(await visible(),true);
  await find("[Q4]_'50%",special);await quick.getByRole('combobox').press('Enter');
  await until(async()=>!(await visible()),'文件打开');await closeTab();
  checks.push('目录管理、特殊字符、同名路径、打开文件与所在位置、改名和删除后的错误保留');
  report.duplicateSelectionVerified=chosen.endsWith(special);
  await show();report.windowsIndexIcon = await checkIcon(await find('desktop','desktop.ini','文件'));
  for(let i=0;i<30;i++){
    const start=performance.now();
    const batch=await invoke(quick,'search_source',{requestId:Date.now()*1000,source:'windows',category:'files',query:'desktop'});
    assert(batch.hits.length);metrics.files.push(performance.now()-start);
  }
  await quick.reload();await quick.getByRole('combobox').waitFor();await show();
  await find(task,task,'随手台');await quick.getByRole('combobox').press('Enter');
  await until(async()=>!(await visible()) && (await main.locator('[data-located=true]').textContent())?.includes(task),'定位待办');
  await main.getByRole('textbox',{name:'添加一件事',exact:true}).fill('未保存草稿');
  await show();await find(task,task);await quick.getByRole('combobox').press('Enter');
  await quick.getByRole('alert').filter({hasText:'正在编辑'}).waitFor();
  assert.equal(await main.getByRole('textbox',{name:'添加一件事',exact:true}).inputValue(),'未保存草稿');
  await main.getByRole('textbox',{name:'添加一件事',exact:true}).evaluate(el=>{const set=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set;set.call(el,'');el.dispatchEvent(new Event('input',{bubbles:true}));});
  await hide();await invoke(main,'show_drawer');await delay(220);
  await click(main,'返回速用');
  const collectionTitle='搜索草稿 '+runId.slice(-6);
  await invoke(main,'save_collection',{name:collectionTitle});
  await click(main,collectionTitle);
  const collectionText=main.getByRole('textbox',{name:'合集文字',exact:true});
  await collectionText.fill('保留合集中的正文');
  await show();await find(task,task,'随手台');await quick.getByRole('combobox').press('Enter');
  await quick.getByRole('alert').filter({hasText:'正在编辑'}).waitFor();
  assert.equal(await collectionText.inputValue(),'保留合集中的正文');
  await collectionText.evaluate(el=>{const set=Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,'value').set;set.call(el,'');el.dispatchEvent(new Event('input',{bubbles:true}));});
  await hide();await show();
  const textRow=await find('剪贴板测试',item.title||item.name,'随手台');
  clipboard=clip('snapshot');
  await textRow.evaluate(el=>el.click());await until(async()=>!(await visible()),'复制收集文字');
  assert.equal(copiedText(clip('snapshot')),text);
  clip('restore',clipboard);clipboard=null;
  await show();await find(runId,runId,'随手台');const count=endpointVisits;
  await quick.getByRole('option').filter({hasText:loopback}).evaluate(el=>el.click());
  await until(()=>endpointVisits>count,'收藏网页由默认浏览器打开');await closeTab();
  const attachment=path.join(inputDir,'搜索收集文件.html');
  await fs.writeFile(attachment,'<title>'+runId+'-attachment</title>');
  await invoke(main,'import_files',{paths:[attachment]});
  await until(async()=>(await invoke(main,'list_items')).some(i=>i.kind==='file' && i.name===path.basename(attachment)),'收集文件');
  await fs.unlink(attachment);
  await show();report.attachmentIcon = await checkIcon(await find(path.basename(attachment),path.basename(attachment),'随手台'));await quick.getByRole('combobox').press('Enter');
  await until(()=>native('closeMatch',{parts:[runId+'-attachment'],tab:true}),'打开随手台保存的文件副本');
  const png=path.join(inputDir,'快速搜索预览.png');
  await fs.writeFile(png,Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jRZkAAAAASUVORK5CYII=','base64'));
  await invoke(main,'import_files',{paths:[png]});
  await until(async()=>(await invoke(main,'list_items')).some(i=>i.kind==='image' && i.name===path.basename(png)),'导入图片');
  await show();await find(path.basename(png),path.basename(png),'随手台');await quick.getByRole('combobox').press('Enter');
  const viewer=await until(()=>browser.contexts().flatMap(c=>c.pages()).find(p=>p.url().includes('?viewer=')),'图片预览');
  const closedViewer=viewer.waitForEvent('close');
  await invoke(viewer,'plugin:window|close',{label:'image-viewer'}).catch(e=>{if(!String(e).includes('closed'))throw e;});
  await closedViewer;
  const powershell = (script, env={}) => execFileSync('powershell.exe',['-NoProfile','-NonInteractive','-Command',script],{
    windowsHide:true, encoding:'utf8', env:{...process.env,...env},
  }).trim();
  const characterMaps = () => powershell("(Get-Process -Name charmap -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0).Id")
    .split(/\s+/).filter(Boolean);
  const existingMaps = new Set(characterMaps());
  await show();await find('zfysb','字符映射表','全部');await quick.getByRole('combobox').press('Enter');
  await until(async()=>!(await visible()),'启动 Windows 应用');
  const openedMap = await until(()=>characterMaps().find(id=>!existingMaps.has(id)),'Windows 新建字符映射表窗口');
  powershell("$app=Get-Process -Id $env:SHELF_QA_MAP -ErrorAction SilentlyContinue; if($app.ProcessName -eq 'charmap'){[void]$app.CloseMainWindow()}",{SHELF_QA_MAP:openedMap});
  await show();await find('lanya','蓝牙','全部');await quick.getByRole('combobox').press('Enter');
  await until(async()=>!(await visible()),'打开 Windows 设置');
  const bluetoothPage = [
    'Add-Type -AssemblyName UIAutomationClient',
    '$name=[System.Windows.Automation.AutomationElement]::NameProperty',
    '$windows=[System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children,[System.Windows.Automation.PropertyCondition]::new($name,"设置"))',
    'foreach($win in $windows){$text=$win.FindFirst([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.PropertyCondition]::new($name,"蓝牙")); if($text){Write-Output "ready";return}}',
  ].join('\n');
  await until(()=>powershell(bluetoothPage)==='ready','Windows 已显示蓝牙设置页');
  checks.push('待办草稿、复制正文、收藏及图片预览，输入 zfysb 回车打开字符映射表，输入 lanya 回车打开蓝牙设置');
  // The development entry point allows fault injection without modifying the production bundle.
  if(profile === 'debug') {
    await quick.route(url=>url.pathname==='/src/ipc.ts',async route=>{
      const response=await route.fetch();
      const body=await response.text();
      assert(body.includes('export function ipc('));
      const wrapped=body.replace('export function ipc(','function nativeIpc(') + '\n' + [
        'export async function ipc(name,...args){',
        ' if(name==="search_source" && args[0].source==="apps" && window.__qaHoldApps) await new Promise(resolve=>{window.__releaseApps=resolve});',
        ' if(name==="search_source" && args[0].source==="windows"){',
        '  if(window.__qaWindows==="offline") throw Error("Windows 文件索引暂不可用");',
        '  if(window.__qaWindows==="slow") await new Promise(resolve=>{window.__releaseFileBatch=resolve});',
        ' } return nativeIpc(name,...args);',
        '}'
      ].join('\n');
      await route.fulfill({response,body:wrapped,contentType:'text/javascript; charset=utf-8'});
    });
    await quick.reload();await quick.getByRole('combobox').waitFor();
    await native('focus');await show();
    await quick.evaluate(()=>{window.__qaWindows='offline';});
    await find('蓝牙','蓝牙');
    await quick.getByRole('alert').filter({hasText:'Windows 文件索引暂不可用'}).waitFor();
    await find('字符映射表','字符映射表');await find(task,task);await find("[Q4]_'50%",special);
    checks.push('隔离注入 Windows 文件源故障，真实应用、设置、待办和自选目录继续返回');
    await quick.evaluate(()=>{window.__qaWindows='slow';});
    await click(quick,'文件');
    await quick.getByRole('combobox').fill('desktop');
    await until(()=>quick.evaluate(()=>typeof window.__releaseFileBatch==='function'),'等待 Windows 文件源');
    for(const suffix of ['A','B']) await fs.writeFile(path.join(inputDir,'Desktop QA '+suffix+'.html'),'<title>'+runId+'-'+suffix+'</title>');
    await quick.getByRole('option').filter({hasText:'Desktop QA A.html'}).waitFor();
    await quick.getByRole('option').filter({hasText:'Desktop QA B.html'}).waitFor();
    await quick.getByRole('combobox').press('ArrowDown');
    const selectedName=await quick.locator('[aria-selected=true] strong').textContent();
    assert.equal(selectedName,'Desktop QA B.html');
    await until(()=>quick.evaluate(()=>typeof window.__releaseFileBatch==='function'),'Windows 分批查询进入等待');
    await quick.evaluate(()=>{window.__qaWindows='normal';window.__releaseFileBatch();});
    await until(async()=>await quick.getByRole('option').count()>2,'迟到的真实 Windows 结果合并');
    assert.equal(await quick.locator('[aria-selected=true] strong').textContent(),selectedName);
    await quick.getByRole('combobox').press('Enter');
    await until(()=>native('closeMatch',{parts:[runId+'-B'],tab:true}),'回车执行已选文件');
    checks.push('当前查询实时显示新增文件，Windows 结果迟到后回车仍打开选中的文件');

    const lateAppFiles = ['字符映射表 A.html', '字符映射表 B.html'];
    for (const name of lateAppFiles) await fs.writeFile(path.join(inputDir, name), '<meta charset="utf-8"><title>'+runId+'-'+name+'</title>');
    await show();
    await quick.evaluate(()=>{window.__qaHoldApps=true; window.__qaWindows='offline';});
    await find('字符映射表', lateAppFiles[0]);
    await quick.getByText(lateAppFiles[1], {exact:true}).waitFor();
    await quick.getByRole('combobox').press('ArrowDown');
    assert.equal(await quick.locator('[aria-selected=true] strong').textContent(), lateAppFiles[1]);
    await until(()=>quick.evaluate(()=>typeof window.__releaseApps==='function'), '应用批次延迟');
    await quick.evaluate(()=>{window.__qaHoldApps=false; window.__qaWindows='normal'; window.__releaseApps();});
    await until(async()=>await quick.getByRole('option').first().locator('strong').textContent()==='字符映射表', '应用补到列表首位');
    assert.equal(await quick.locator('[aria-selected=true] strong').textContent(), lateAppFiles[1]);
    await quick.getByRole('combobox').press('Enter');
    await until(()=>native('closeMatch',{parts:[runId+'-'+lateAppFiles[1]],tab:true}), '高优先级应用迟到后回车仍打开已选文件');
    checks.push('应用后到并排到第一位，回车仍打开方向键已选的文件');
  }
  await show();await quick.getByRole('combobox').fill('');
  {
    const field = quick.getByRole('combobox');
    const before = await native('info');
    report.physicalIme = { language: before.language, composed: false };
    if(before.pid === app.pid && before.language === 0x0804) {
      await field.evaluate(el => {
        window.__qaComposition = { started: false, committed: '' };
        el.addEventListener('compositionstart', () => { window.__qaComposition.started = true; });
        el.addEventListener('compositionend', e => { window.__qaComposition.committed = e.data; });
      });
      const press = key => native('key', { keys: [key], pid: app.pid });
      let switched = false;
      try {
        await press(0x4c);
        await delay(180);
        if(!await quick.evaluate(() => window.__qaComposition.started)) {
          await press(0x08);
          await press(0xa0);
          switched = true;
          await press(0x4c);
          await delay(180);
        }
        if(await quick.evaluate(() => window.__qaComposition.started)) {
          for(const letter of 'ANYA') await press(letter.charCodeAt(0));
          report.physicalIme.preedit = await field.inputValue();
          if(["lanya", "lan'ya", "蓝牙"].includes(report.physicalIme.preedit.toLowerCase())) {
            await quick.getByRole('option').filter({hasText:'蓝牙'}).first().waitFor();
            report.physicalIme.previewedBeforeCommit = true;
          }
          await press(0x20);
          await until(() => quick.evaluate(() => /[\u3400-\u9fff]/u.test(window.__qaComposition.committed)), '实体拼音键确认候选词');
          assert.equal(await visible(), true);
          report.physicalIme.composed = true;
          report.physicalIme.text = await field.inputValue();
          checks.push('Windows 中文输入法实体拼音按键和空格选词');
        }
      } finally {
        if(switched) await press(0xa0);
        await field.fill('');
      }
    }
  }
  const ime=await quick.context().newCDPSession(quick);
  await ime.send('Input.imeSetComposition',{text:"lan'ya",selectionStart:6,selectionEnd:6});
  await quick.getByRole('option').filter({hasText:'蓝牙'}).first().waitFor();
  assert.equal(await quick.getByRole('combobox').inputValue(),"lan'ya");
  await quick.getByRole('combobox').evaluate(el=>el.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',keyCode:229,isComposing:true,bubbles:true})));
  assert.equal(await visible(),true);
  await ime.send('Input.insertText',{text:'蓝牙'});
  await quick.getByRole('option').filter({hasText:'蓝牙'}).waitFor();
  assert.equal(await quick.getByRole('combobox').inputValue(),'蓝牙');
  await ime.detach();await hide();
  checks.push("输入法组合 lan'ya 时已显示蓝牙，确认候选词后搜索窗保持打开");
  await invoke(main,'set_dock_hold',{value:true});await invoke(main,'show_drawer');await delay(240);
  await click(main,'设置');
  const backdrop=(page,selector)=>page.locator(selector).evaluate(el=>getComputedStyle(el).backgroundImage);
  assert.match(await backdrop(quick,'.qs'),/radial-gradient/);
  assert.equal(await backdrop(quick,'.qs'),await backdrop(main,'.shelf'));
  checks.push('主窗口和快速搜索使用同一雾光背景');
  await click(main,'修改快速搜索快捷键');
  await main.getByRole('button',{name:'正在录制快捷键'}).press('Control+Shift+F8');
  await until(async()=>(await invoke(main,'get_shortcut',{target:'search'})).shortcut==='Ctrl+Shift+F8','独立录制搜索组合键');
  const originalDrawer=await invoke(main,'get_shortcut');
  await native('focus');await native('key',{keys:[0x11,0x10,0x77]});await until(()=>visible(),'新组合键唤出');await hide();
  await invoke(main,'show_drawer');await delay(220);
  if(!await main.getByRole('button',{name:'恢复默认搜索快捷键'}).count())await click(main,'设置');
  await click(main,'恢复默认搜索快捷键');
  if(binding.error) {
    await main.getByRole('alert').filter({hasText:'占用'}).last().waitFor();
    assert.equal((await invoke(main,'get_shortcut',{target:'search'})).shortcut,'Ctrl+Shift+F8');
    await invoke(main,'set_shortcut',{target:'search',shortcut:report.searchShortcut});
  }
  await until(async()=>(await invoke(main,'get_shortcut',{target:'search'})).shortcut===report.searchShortcut,'恢复搜索快捷键');
  assert.deepEqual(await invoke(main,'get_shortcut'),originalDrawer);
  await invoke(main,'hide_drawer');
  checks.push('设置录制、真实新组合键唤出、恢复默认及抽屉绑定独立');
  await show();assert((await invoke(quick,'search_roots')).length===1);
  await until(async()=>await quick.getByRole('option').count()>=5,'最近使用');
  await quick.screenshot({path:path.join(output,'recent.png')});
  await stop();await launch();await show();
  await until(async()=>await quick.getByRole('option').count()>=5,'重启恢复最近使用');
  const recentApp = quick.getByRole('option').filter({has: quick.getByText('字符映射表', {exact: true})});
  report.recentAppLogo = await checkIcon(recentApp.first());
  report.recentFolderIcon = await checkIcon(quick.getByRole('option').filter({has:quick.getByText(folderName, {exact:true})}).first());
  checks.push('重启后最近使用中的应用仍显示原图标');
  assert((await invoke(quick,'search_roots')).some(r=>r.path===inputDir));
  await click(quick,'清空最近使用');await until(async()=>await quick.getByRole('option').count()===0,'清空最近');
  const mount = path.join(data,'外接目录');
  const away = path.join(data,'离线目录');
  await fs.mkdir(mount);await fs.writeFile(path.join(mount,'外接盘周报.txt'),'qa');
  const mountStatus = async()=>(await invoke(quick,'search_roots')).find(r=>r.path===mount)?.status || '';
  await invoke(quick,'change_search_root',{action:'add',path:mount});
  await until(async()=>await mountStatus()==='已就绪','加入外接目录');
  await fs.rename(mount,away);
  await invoke(quick,'change_search_root',{action:'rescan',path:mount});
  await until(async()=>(await mountStatus()).includes('离线'),'目录离线状态');
  await fs.rename(away,mount);
  await invoke(quick,'change_search_root',{action:'rescan',path:mount});
  await until(async()=>await mountStatus()==='已就绪','重新索引恢复目录');
  await find('外接盘周报','外接盘周报.txt','文件');
  await invoke(quick,'change_search_root',{action:'remove',path:mount});
  await invoke(quick,'change_search_root',{action:'remove',path:inputDir});
  assert.equal((await invoke(quick,'search_roots')).length,0);
  assert((await fs.stat(path.join(mount,'外接盘周报.txt'))).isFile());
  checks.push('目录离线状态、恢复后的重新索引和移除目录保留原件');
  checks.push('重启恢复配置和最近使用、一键清空、移除目录保留文件');
  assert.deepEqual(failures,[]);
  report.p95=Object.fromEntries(Object.entries(metrics).map(([k,values])=>[k,[...values].sort((a,b)=>a-b)[Math.ceil(values.length*.95)-1]]));
  assert(report.p95.hotkey<=150,'快捷键到收到首字 P95 超过 150 毫秒');
  for(const key of ['apps','settings','shelf']) assert(report.p95[key]<=200,key+' 首批结果 P95 超过 200 毫秒');
  console.log(JSON.stringify({checks,p95:report.p95,monitors:report.monitors}));
  report.passed=true;
  await fs.rm(path.join(output,'failure.png'),{force:true});
} catch(error) {
  report.error=String(error.stack||error);
  if(quick) report.inputState=await quick.evaluate(()=>({ focused:document.hasFocus(), active:document.activeElement?.tagName,
    text:document.querySelector('.qs-head input')?.value, timing:window.__searchTiming })).catch(()=>null);
  if(quick) report.front=await native('info').catch(()=>null);
  if(quick) await quick.screenshot({path:path.join(output,'failure.png'),timeout:3000}).catch(()=>{});
  throw error;
} finally {
  if(clipboard) {try{if(copiedText(clip('snapshot'))===text)clip('restore',clipboard);}catch{}}
  await fs.writeFile(path.join(output,'results.json'),JSON.stringify(report,null,2));
  await stop();if(dev)dev.kill();
  desktop.stdin.end('{"op":"exit"}\n');local.close();
}

