// Run only against a disposable emulator: node scripts/android-overlay-smoke.mjs emulator-5586
import { execFileSync } from 'node:child_process';
import { mkdirSync, writeFileSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { resolve, dirname, join } from 'node:path';
import { createHash } from 'node:crypto';
import assert from 'node:assert/strict';

const repo = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const serial = process.argv[2];
if (!serial?.startsWith('emulator-')) throw new Error('Specify the serial of a disposable emulator; physical devices are not supported by this test.');
const sdk = process.env.ANDROID_SDK_ROOT || process.env.ANDROID_HOME;
if (!sdk) throw new Error('ANDROID_SDK_ROOT or ANDROID_HOME is required.');
const adb = join(sdk, 'platform-tools', process.platform === 'win32' ? 'adb.exe' : 'adb');
const pkg = 'com.bmcut.shelf.overlaytest';
const apk = join(repo, 'android-overlay/app/build/outputs/apk/debug/app-debug.apk');
const probeApk = join(repo, 'android-overlay/test-support/window-probe/build/outputs/apk/debug/probe-debug.apk');
const output = join(repo, 'test-results/android-overlay');
mkdirSync(output, { recursive: true });
const results = [];
const wait = ms => new Promise(r => setTimeout(r, ms));
const run = (...args) => execFileSync(adb, ['-s', serial, ...args], { encoding: 'utf8', maxBuffer: 8 * 1024 * 1024, timeout: 30000, windowsHide: true });
const shell = (...args) => run('shell', ...args);
const decode = value => value.replace(/&#(\d+);/g, (_, n) => String.fromCharCode(+n))
  .replace(/&quot;/g, '"').replace(/&apos;/g, "'").replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&amp;/g, '&');
function nodes(xml) {
  return [...xml.matchAll(/<node\s+([^>]+)>/g)].map(match => {
    const node = Object.fromEntries([...match[1].matchAll(/([\w-]+)="([^"]*)"/g)].map(m => [m[1], decode(m[2])]));
    node.box = [...(node.bounds || '').matchAll(/\d+/g)].map(m => +m[0]);
    return node;
  });
}
async function ui() {
  await wait(250);
  const output = shell('am', 'instrument', '-w', 'com.bmcut.shelf.overlayprobe/.WindowProbe');
  const xml = output.match(/INSTRUMENTATION_RESULT: xml=([\s\S]*?)\r?\nINSTRUMENTATION_CODE:/)?.[1];
  assert(xml, `Window probe did not return a hierarchy: ${output}`);
  return nodes(xml);
}
function clickNode(n) {
  assert(n, 'Expected UI element was not found.');
  assert(n.box.length === 4 && n.box[2] > n.box[0] && n.box[3] > n.box[1], 'Element has invalid bounds.');
  shell('input', 'tap', String(Math.round((n.box[0] + n.box[2]) / 2)), String(Math.round((n.box[1] + n.box[3]) / 2)));
}
async function clickText(text) {
  const all = await ui();
  const target = all.find(n => n.text === text && n.enabled !== 'false');
  assert(target, `Missing text: ${text}; saw ${all.filter(n => n.text).map(n => n.text).join(' | ')}`);
  clickNode(target);
}
async function handle() {
  const target = (await ui()).find(n => n['content-desc'] === '展开随手台');
  assert(target, 'Collapsed overlay must remain accessible over the foreground app.');
  assert(target.box[2] - target.box[0] < 500 && target.box[3] - target.box[1] <= 150, 'Collapsed overlay must be a small bounded window.');
  return target;
}
async function openPanel() {
  clickNode(await handle());
  const all = await ui();
  assert(all.some(n => n.text === '点按测试'), 'Panel must expand and expose a working test button.');
  return all;
}
function screenshot(name) {
  const png = execFileSync(adb, ['-s', serial, 'exec-out', 'screencap', '-p'], { maxBuffer: 32 * 1024 * 1024, timeout: 30000, windowsHide: true });
  writeFileSync(join(output, `${name}.png`), png);
}
async function step(name, fn) {
  await fn();
  results.push({ name, passed: true });
  console.log(`PASS ${name}`);
}
function noOverlay() {
  assert(!/Window #\d+ Window\{[^\n]*ShelfOverlay:/.test(shell('dumpsys', 'window', 'windows')), 'An overlay window remains after stopping.');
}
async function waitForNoOverlay() {
  for (let attempt = 0; attempt < 20; attempt++) {
    const windows = shell('dumpsys', 'window', 'windows');
    if (!/Window #\d+ Window\{[^\n]*ShelfOverlay:/.test(windows)) return;
    await wait(250);
  }
  noOverlay();
}
async function startFromApp() {
  shell('am', 'start', '-W', '-f', '0x14000000', '-n', `${pkg}/.MainActivity`);
  await clickText('开启顶部悬浮条');
  const all = await ui();
  const allow = all.find(n => n['resource-id'] === 'com.android.permissioncontroller:id/permission_allow_button');
  if (allow) clickNode(allow);
  await handle();
}

try {
  run('install', '-r', apk);
  run('install', '-r', probeApk);
  shell('am', 'force-stop', pkg);
  shell('pm', 'clear', pkg);
  shell('appops', 'set', pkg, 'SYSTEM_ALERT_WINDOW', 'deny');
  shell('settings', 'put', 'system', 'accelerometer_rotation', '0');
  shell('settings', 'put', 'system', 'user_rotation', '0');
  shell('settings', 'put', 'system', 'font_scale', '1.0');
  shell('settings', 'put', 'system', 'screen_off_timeout', '1800000');
  shell('input', 'keyevent', 'KEYCODE_WAKEUP');
  shell('wm', 'dismiss-keyguard');
  run('logcat', '-c');
  await step('onboarding-and-system-overlay-permission', async () => {
    shell('am', 'start', '-n', `${pkg}/.MainActivity`);
    await clickText('允许悬浮显示');
    let all = await ui();
    const app = all.find(n => n.text === '随手台悬浮测试');
    if (app && !all.some(n => n.checkable === 'true')) {
      clickNode(app);
      all = await ui();
    }
    const toggle = all.find(n => n.checkable === 'true');
    assert(toggle, 'The app must open the real system overlay permission screen.');
    if (toggle.checked !== 'true') clickNode(toggle);
    shell('input', 'keyevent', 'KEYCODE_BACK');
    await wait(300);
    shell('input', 'keyevent', 'KEYCODE_BACK');
    await clickText('开启顶部悬浮条');
    all = await ui();
    const allow = all.find(n => n['resource-id'] === 'com.android.permissioncontroller:id/permission_allow_button');
    if (allow) clickNode(allow);
    await handle();
    screenshot('01-enabled');
  });
  await step('expand-and-interact', async () => {
    await openPanel();
    await clickText('点按测试');
    assert((await ui()).some(n => n.text.includes('点按 1 次')));
    screenshot('02-expanded');
  });
  await step('collapse-button-and-outside-touch', async () => {
    await clickText('收起');
    await handle();
    await openPanel();
    shell('input', 'tap', '60', '1000');
    await handle();
  });
  await step('protected-settings-hides-overlay-and-leaving-restores-it', async () => {
    shell('am', 'start', '-a', 'android.settings.SETTINGS');
    await wait(600);
    const windows = shell('dumpsys', 'window', 'windows');
    const overlay = windows.split(/Window #\d+ /).find(part => part.startsWith('Window{') && part.split('\n')[0].includes('ShelfOverlay:handle'));
    assert(overlay?.includes('mForceHideNonSystemOverlayWindow=true'), 'Settings should hide overlays by system policy on this image.');
    shell('input', 'keyevent', 'KEYCODE_HOME');
    await openPanel();
    await clickText('点按测试');
    assert((await ui()).some(n => n.text.includes('点按 2 次')));
    screenshot('03-restored-after-settings');
    await clickText('收起');
  });
  await step('switch-to-clock-underlying-touch-and-launcher', async () => {
    shell('am', 'start', '-n', 'com.google.android.deskclock/com.android.deskclock.DeskClock');
    await handle();
    await clickText('Stopwatch');
    assert((await ui()).some(n => n['content-desc'] === 'Start'), 'The underlying clock must still receive touches outside the handle.');
    await openPanel();
    await clickText('点按测试');
    assert((await ui()).some(n => n.text.includes('点按 3 次')));
    screenshot('04-over-clock');
    await clickText('收起');
    shell('input', 'keyevent', 'KEYCODE_HOME');
    await handle();
    screenshot('05-over-launcher');
  });
  await step('swipe-open-and-swipe-close', async () => {
    const h = await handle();
    const x = Math.round((h.box[0] + h.box[2]) / 2), y = Math.round((h.box[1] + h.box[3]) / 2);
    shell('input', 'swipe', `${x}`, `${y}`, `${x}`, `${y + 160}`, '300');
    const title = (await ui()).find(n => n['content-desc'] === '向上滑动或点按标题收起');
    assert(title, 'Swipe down must expand.');
    const tx = Math.round((title.box[0] + title.box[2]) / 2), ty = Math.round((title.box[1] + title.box[3]) / 2);
    shell('input', 'swipe', `${tx}`, `${ty}`, `${tx}`, `${Math.max(1, ty - 120)}`, '250');
    await handle();
  });
  await step('rotation-preserves-overlay-and-interaction', async () => {
    await openPanel();
    shell('settings', 'put', 'system', 'user_rotation', '1');
    await wait(1000);
    await clickText('点按测试');
    assert((await ui()).some(n => n.text.includes('点按 4 次')));
    screenshot('06-portrait');
    await clickText('收起');
    await handle();
  });
  await step('screen-off-hides-and-unlock-restores', async () => {
    shell('input', 'keyevent', 'KEYCODE_SLEEP');
    await waitForNoOverlay();
    shell('input', 'keyevent', 'KEYCODE_WAKEUP');
    shell('wm', 'dismiss-keyguard');
    await wait(700);
    await openPanel();
    await clickText('点按测试');
    assert((await ui()).some(n => n.text.includes('点按 5 次')));
    await clickText('收起');
  });
  await step('large-text-panel-remains-usable', async () => {
    shell('settings', 'put', 'system', 'font_scale', '1.3');
    await wait(700);
    await openPanel();
    await clickText('点按测试');
    assert((await ui()).some(n => n.text.includes('点按 6 次')));
    screenshot('07-large-text');
    await clickText('收起');
    shell('settings', 'put', 'system', 'font_scale', '1.0');
  });
  await step('stop-removes-window-and-service', async () => {
    await openPanel();
    await clickText('停止悬浮');
    await wait(500);
    noOverlay();
    assert(!shell('dumpsys', 'activity', 'services', pkg).includes('isForeground=true'));
  });
  await step('revoking-overlay-permission-removes-window', async () => {
    await startFromApp();
    shell('appops', 'set', pkg, 'SYSTEM_ALERT_WINDOW', 'deny');
    await wait(700);
    noOverlay();
    shell('appops', 'set', pkg, 'SYSTEM_ALERT_WINDOW', 'allow');
    await startFromApp();
    await openPanel();
    await clickText('停止悬浮');
    await wait(500);
    noOverlay();
  });
  await step('no-app-crashes', async () => {
    const log = run('logcat', '-d', '-s', 'AndroidRuntime:E', 'ShelfOverlay:E');
    writeFileSync(join(output, 'runtime.log'), log);
    assert(!log.includes('FATAL EXCEPTION') && !log.includes('Unable to'), log);
  });
} catch (error) {
  results.push({ name: 'failure', passed: false, error: error.stack });
  try { screenshot('failure'); } catch {}
  try { writeFileSync(join(output, 'failure-logcat.txt'), run('logcat', '-d', '-t', '500')); } catch {}
  throw error;
} finally {
  writeFileSync(join(output, 'results.json'), JSON.stringify({
    serial,
    android: shell('getprop', 'ro.build.version.release').trim(),
    api: shell('getprop', 'ro.build.version.sdk').trim(),
    apkSha256: createHash('sha256').update(readFileSync(apk)).digest('hex'),
    recordedAt: new Date().toISOString(),
    results
  }, null, 2));
}
