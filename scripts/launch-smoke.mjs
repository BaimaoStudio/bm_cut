import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, rm } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { chromium, expect } from '@playwright/test';

const executable = path.resolve(process.argv[2] ?? 'src-tauri/target/release/bm-cut.exe');
const processes = execFileSync('tasklist.exe', ['/FI', 'IMAGENAME eq bm-cut.exe', '/FO', 'CSV'], {
  encoding: 'utf8',
  windowsHide: true
});
assert(!/^"bm-cut\.exe"/im.test(processes), '先从托盘退出正在运行的随手台，再执行启动回归测试');

const profile = await mkdtemp(path.join(os.tmpdir(), 'bm-cut-launch-'));
const port = 9488;
const endpoint = `http://127.0.0.1:${port}`;
const children = new Set();
let browser;

function launch(args = []) {
  const child = spawn(executable, args, {
    windowsHide: true,
    stdio: 'ignore',
    env: {
      ...process.env,
      BM_CUT_DATA_DIR: path.join(profile, 'data'),
      BM_CUT_SHOW_ON_START: '0',
      BM_CUT_SKIP_INITIAL_CLIPBOARD: '1',
      WEBVIEW2_USER_DATA_FOLDER: path.join(profile, 'webview'),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`
    }
  });
  const exited = once(child, 'exit');
  exited.catch(() => {});
  children.add(child);
  child.once('close', () => children.delete(child));
  return { child, exited };
}

async function drawer() {
  await expect.poll(() => fetch(`${endpoint}/json/version`)
    .then(response => response.ok, () => false), { timeout: 15_000 }).toBe(true);
  browser = await chromium.connectOverCDP(endpoint, { timeout: 15_000 });
  const [context] = browser.contexts();
  const findDrawer = () => context.pages().find(page => {
    const url = new URL(page.url());
    return url.hostname === 'tauri.localhost' && !url.searchParams.has('search');
  });
  await expect.poll(() => Boolean(findDrawer()), { timeout: 10_000 }).toBe(true);
  const page = findDrawer();
  await page.locator('.shelf').waitFor({ state: 'attached', timeout: 10_000 });
  return page;
}

function nativeVisible(page) {
  return page.evaluate(() => window.__TAURI_INTERNALS__
    .invoke('plugin:window|is_visible', { label: 'main' }));
}

async function staysOpen(page) {
  const visible = page.locator('.shelf.is-open');
  await visible.waitFor({ state: 'attached', timeout: 5_000 });
  await delay(1_000);
  assert.equal(await visible.count(), 1, '主动打开后，鼠标在抽屉外时抽屉应保持展开');
  assert.equal(await nativeVisible(page), true);
}

function checkSensor(instance, check) {
  const probe = fileURLToPath(new URL('./fixtures/ShelfSensor.cs', import.meta.url));
  const command = `
    $ErrorActionPreference = 'Stop'
    Add-Type -LiteralPath $env:BM_CUT_SENSOR_PROBE
    $processId = [uint32]$env:BM_CUT_PROBE_PID
    ${check}
  `;
  execFileSync('powershell.exe', ['-NoProfile', '-Command', command], {
    windowsHide: true,
    stdio: 'inherit',
    env: {
      ...process.env,
      BM_CUT_SENSOR_PROBE: probe,
      BM_CUT_PROBE_PID: String(instance.child.pid)
    }
  });
}

async function stop(instance) {
  instance.child.kill();
  await instance.exited;
  await browser?.close();
  browser = undefined;
  await expect.poll(() => fetch(`${endpoint}/json/version`)
    .then(response => !response.ok, () => true), { timeout: 10_000 }).toBe(true);
}

try {
  const foreground = launch();
  const firstPage = await drawer();
  await staysOpen(firstPage);
  checkSensor(foreground, `
    if (![ShelfSensor]::UsesArrow($processId)) {
      throw 'The top-edge sensor must use the system arrow cursor.'
    }
  `);
  await stop(foreground);

  const background = launch(['--background']);
  const page = await drawer();
  await delay(1_000);
  assert.equal(await page.locator('.shelf.is-open').count(), 0, '后台启动应保持抽屉收起');
  assert.deepEqual(await launch(['--background']).exited, [0, null]);
  await delay(800);
  assert.equal(await page.locator('.shelf.is-open').count(), 0, '后台重复启动应保持抽屉收起');
  assert.equal(await nativeVisible(page), false);
  // The HWND remains visible during CSS closing transitions. Check the
  // surface too, so interrupted animation loops cannot pass as a stable hover.
  await page.locator('.shelf').evaluate(el => {
    window.hoverChanges = [];
    let open = el.classList.contains('is-open');
    new MutationObserver(() => {
      const next = el.classList.contains('is-open');
      if (open !== next) window.hoverChanges.push(open = next);
    }).observe(el, { attributes: true, attributeFilter: ['class'] });
  });
  checkSensor(background, '[ShelfSensor]::VerifyHover($processId)');
  assert.deepEqual(await page.evaluate(() => window.hoverChanges), [true, false],
    '碰顶停留期间应只展开一次，移开后只收起一次');
  checkSensor(background, `
    $count = [ShelfSensor]::VerifyMonitors($processId, 0)
    if ($count -ge 2) { Write-Output "Verified hover and keyboard placement on $count displays." }
    else { Write-Output "Cross-screen checks skipped (one display)." }
  `);
  await page.evaluate(() => window.__TAURI_INTERNALS__.invoke('set_shortcut', { target: 'drawer', shortcut: 'Ctrl+Alt+F20' }));
  checkSensor(background, `
    $count = [ShelfSensor]::VerifyMonitors($processId, 0x83)
    if ($count -ge 2) { Write-Output "Verified the registered shortcut on $count displays." }
  `);

  assert.deepEqual(await launch().exited, [0, null]);
  await staysOpen(page);
  await page.evaluate(() => window.__TAURI_INTERNALS__.invoke('hide_drawer'));
  await page.locator('.shelf.is-open').waitFor({ state: 'detached', timeout: 5_000 });
  assert.deepEqual(await launch().exited, [0, null]);
  await staysOpen(page);
  await stop(background);
  console.log('通过：首次主动打开、感应区光标、碰顶持续悬停不抢焦点且仅开合一次、后台启动和重复后台启动、收起后再次打开');
} finally {
  for (const child of children) child.kill();
  await browser?.close();
  await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 150 });
}
