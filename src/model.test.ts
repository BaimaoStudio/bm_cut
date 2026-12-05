import {describe,it,expect} from 'vitest';
import {matches,type Item,formatSize,isLongImage,previewWidth,groupEntries,imageScale} from './model';
const item:Item={id:'1',kind:'text',text:' Hello\n世界 ',name:'剪贴板',title:null,path:null,thumbnail:null,source:'clipboard',updated_at:0,size:10,width:null,height:null,important:false,source_app:null,paste_app:null,pasted_at:null,collection_ids:[]};
describe('collection filters',()=>{it('searches text across lines and case',()=>{expect(matches(item,'hello\n世','all',false)).toBe(true)});it('combines type and saved constraints',()=>{expect(matches(item,'','image',false)).toBe(false);expect(matches(item,'','all',true)).toBe(false);expect(matches({...item,important:true},'世界','text',true)).toBe(true)});it('formats payload sizes',()=>{expect(formatSize(1536)).toBe('1.5 KB')})});
describe('content strip and long images', () => {
 it('finds custom titles and keeps original names searchable',()=>{
  const titled={...item,title:'Review Prompt',name:'原文件名'};
  expect(matches(titled,'review prompt','all',false)).toBe(true);
  expect(matches(titled,'原文件名','all',false)).toBe(true);
  expect(matches(titled,'世界','all',false)).toBe(true);
 });
 it('filters custom collections without hiding membership from the main collection',()=>{
  const assigned={...item,collection_ids:['project']};
  expect(matches(assigned,'','all',false,'project')).toBe(true);
  expect(matches(assigned,'','all',false,'other')).toBe(false);
  expect(matches(assigned,'','all',false)).toBe(true);
 });
 it('keeps a useful preview width for very tall images', () => {
  const image:Item = {...item,kind:'image',width:1200,height:18000};
  expect(isLongImage(image)).toBe(true);
  expect(previewWidth(image)).toBe(210);
  expect(isLongImage({...image,width:0})).toBe(false);
 });
 it('stacks only adjacent files and preserves chronological ordering', () => {
  const file = {...item,kind:'file' as const};
  const groups = groupEntries([{...file,id:'a'},{...file,id:'b'},item,{...file,id:'c'},{...file,id:'d'},{...file,id:'e'},{...file,id:'f'}]);
  expect(groups.map(group=>group.kind==='files'?group.items.map(i=>i.id):group.item.id)).toEqual([['a','b'],'1',['c','d','e'],['f']]);
 });
 it('opens long images at readable width while offering a true full-image fit', () => {
  expect(imageScale('width',1200,12000,1200,800)).toBeCloseTo(.8);
  expect(imageScale('fit',1200,12000,1200,800)).toBeCloseTo(736/12000);
  expect(imageScale('width',0,0,1200,800)).toBe(1);
 });
});
