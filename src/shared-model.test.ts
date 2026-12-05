import {describe,expect,it} from 'vitest';
import {maxSharedBytes,sharedMatches,sharedTitle,transferLabel,type SharedEntry} from './shared-model';
const entry:SharedEntry={id:'example',kind:'text',name:'共享文字.txt',summary:'产品反馈\n细节 2026',title:null,thumbnail:null,size:32,sent_at:20};
describe('共享空间',()=>{
  it('保留原文搜索，优先显示自定义标题',()=>{
    expect(sharedTitle(entry)).toBe('产品反馈');
    const titled={...entry,title:'Project Review'};
    expect(sharedTitle(titled)).toBe('Project Review');
    expect(sharedMatches(titled,'  REVIEW ')).toBe(true);
    expect(sharedMatches(titled,'细节')).toBe(true);
    expect(sharedMatches(titled,'无此内容')).toBe(false);
  });
  it('文件名与传输边界',()=>{
    const file={...entry,kind:'file' as const,summary:'',name:'Documents.ZIP'};
    expect(sharedMatches(file,'.zip')).toBe(true);
    expect(sharedTitle(file)).toBe('Documents.ZIP');
    expect(maxSharedBytes).toBe(104857600);
    expect(transferLabel('send',undefined)).toBe('等待上传');
    expect(transferLabel('send',0.45)).toBe('45%');
    expect(transferLabel('send',0.96)).toBe('正在发布');
    expect(transferLabel('remove',0)).toBe('正在移除');
  });
});
