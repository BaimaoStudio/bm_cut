import {describe,expect,it} from 'vitest';
import {maxSharedBytes,sharedMatches,sharedTitle,sharedRows,transferLabel,type SharedEntry} from './shared-model';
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

describe('共享文件夹',()=>{
  const folder:SharedEntry={...entry,kind:'folder',name:'项目',summary:'',members:[
    {path:'图片',size:0,sha256:null},{path:'空目录',size:0,sha256:null},
    {path:'说明.txt',size:10,sha256:'a'},{path:'图片/说明.txt',size:12,sha256:'b'},
    {path:'图片/海报.png',size:16,sha256:'c'}
  ]};
  it('默认折叠，展开后文件夹排在前面，保留同名文件及原始索引',()=>{
    expect(sharedRows([folder],'',new Set())).toHaveLength(1);
    const rows=sharedRows([folder],'',new Set(['example','example:0']));
    expect(rows.filter(r=>r.depth===1).map(r=>r.kind)).toEqual(['folder','folder','file']);
    expect(rows.filter(r=>r.name==='说明.txt').map(r=>r.member)).toEqual([3,2]);
    expect(rows.find(r=>r.name==='图片')).toMatchObject({count:2,size:28});
    expect(rows.find(r=>r.name==='空目录')).toMatchObject({count:0,expanded:false});
  });
  it('搜索自动展开匹配的路径，隐藏其他分支',()=>{
    const rows=sharedRows([folder],'海报',new Set());
    expect(rows.map(r=>r.name)).toEqual(['项目','图片','海报.png']);
    expect(rows[2]).toMatchObject({kind:'image',depth:2,member:4});
    expect(sharedRows([folder],'不存在',new Set())).toHaveLength(0);
  });
});
