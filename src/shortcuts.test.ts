import {it,expect} from 'vitest';
import {shortcutKey} from './shortcuts';
it('records physical and Windows input with missing key codes',()=>{
 expect(shortcutKey({key:'K',code:'KeyK',keyCode:75})).toBe('K');
 expect(shortcutKey({key:'F8',code:'',keyCode:119})).toBe('F8');
 expect(shortcutKey({key:'Unidentified',code:'',keyCode:119})).toBe('F8');
 expect(shortcutKey({key:' ',code:'Unidentified',keyCode:32})).toBe('Space');
 expect(shortcutKey({key:'ArrowDown',code:'ArrowDown',keyCode:40})).toBeNull();
});
