import { afterEach, expect, it, vi } from 'vitest';

afterEach(() => { vi.unstubAllGlobals(); vi.resetModules(); });

it('uses Command for Mac editing without interpreting Option as the primary key', async () => {
  vi.stubGlobal('navigator', { platform: 'MacIntel' });
  const { primaryKey, primaryPressed, displayShortcut } = await import('./platform');
  expect(primaryKey).toBe('⌘');
  expect(primaryPressed({ ctrlKey: false, metaKey: true })).toBe(true);
  expect(primaryPressed({ ctrlKey: false, metaKey: false })).toBe(false);
  expect(displayShortcut('Ctrl+Alt+Space')).toBe('Control + Option + Space');
  expect(displayShortcut('Cmd+Shift+K')).toBe('⌘ + Shift + K');
});

it('retains the Windows Control labels and shortcuts', async () => {
  vi.stubGlobal('navigator', { platform: 'Win32' });
  const { primaryKey, primaryPressed, displayShortcut } = await import('./platform');
  expect(primaryKey).toBe('Ctrl');
  expect(primaryPressed({ ctrlKey: false, metaKey: true })).toBe(false);
  expect(primaryPressed({ ctrlKey: true, metaKey: false })).toBe(true);
  expect(displayShortcut('Ctrl+左 Alt')).toBe('Ctrl + 左 Alt');
});
