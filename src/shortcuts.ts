export function shortcutKey(event: Pick<KeyboardEvent,'key'|'code'|'keyCode'>):string|null {
  if(event.code==='Space'||event.key===' ')return 'Space';
  if(/^(Key[A-Z]|Digit[0-9])$/.test(event.code))return event.code.replace(/^(Key|Digit)/,'');
  if(/^F([1-9]|1\d|2[0-4])$/.test(event.key))return event.key;
  if(/^F([1-9]|1\d|2[0-4])$/.test(event.code))return event.code;
  if(/^[a-z0-9]$/i.test(event.key))return event.key.toUpperCase();
  // Some remote and synthesized Windows input does not populate `code`.
  if(event.keyCode===32)return 'Space';
  if(event.keyCode>=112&&event.keyCode<=135)return `F${event.keyCode-111}`;
  if((event.keyCode>=65&&event.keyCode<=90)||(event.keyCode>=48&&event.keyCode<=57))return String.fromCharCode(event.keyCode);
  return null;
}
