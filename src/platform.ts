export const isMac = typeof navigator !== 'undefined' && /Mac/.test(navigator.platform);
export const primaryKey = isMac ? '⌘' : 'Ctrl';

export function primaryPressed(event: { ctrlKey: boolean; metaKey: boolean }) {
  return event.ctrlKey || (isMac && event.metaKey);
}

export function displayShortcut(value: string) {
  const label = isMac ? value.replace('Alt', 'Option').replace('Cmd', '⌘').replace('Ctrl', 'Control') : value;
  return label.replaceAll('+', ' + ');
}
