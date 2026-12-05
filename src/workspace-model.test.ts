import {afterEach,describe,expect,it,vi} from 'vitest';
import {day,isWebURL,todoGroup} from './workspace-model';
import type {Todo} from './model';
afterEach(()=>vi.useRealTimers());
describe('workspace scheduling and URLs',()=>{
 it('uses local calendar dates across midnight and month boundaries',()=>{vi.useFakeTimers();vi.setSystemTime(new Date(2026,10,30,23,50));expect(day()).toBe('2026-11-30');expect(day(1)).toBe('2026-12-01');});
 it('keeps overdue tasks visible today and future or unscheduled tasks in next',()=>{const task={completed:false} as Todo;expect(todoGroup({...task,scheduled_for:'2026-11-17'},'2026-11-18')).toBe('today');expect(todoGroup({...task,scheduled_for:'2026-11-19'},'2026-11-18')).toBe('next');expect(todoGroup({...task,scheduled_for:null},'2026-11-18')).toBe('next');expect(todoGroup({...task,completed:true,scheduled_for:null},'2026-11-18')).toBe('done');});
 it('offers website actions only for complete safe HTTP URLs',()=>{for(const value of ['javascript:alert(1)','file:///C:/Windows','https://user:password@example.com','随手记一件事'])expect(isWebURL(value)).toBe(false);expect(isWebURL('https://example.com/path?q=1#part')).toBe(true);});
});
