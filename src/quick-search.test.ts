import { describe, expect, it } from 'vitest';
import { emptyResults, sourcesFor, updateResults, type ResultKind, type SearchHit } from './quick-search';

function row(id: string, rank = 0, uses = 0, kind: ResultKind = 'file'): SearchHit {
  return { id, title: id, detail: '', kind, systemApp: false, rank, uses, last: 0 };
}
describe('global search batches', () => {
  it('keeps keyboard selection when a better result arrives and merges duplicate paths', () => {
    let state = updateResults(emptyResults, { type: 'start', requestId: 12, sources: sourcesFor('x', 'all') });
    state = updateResults(state, { type: 'batch', requestId: 12, source: 'custom', hits: [row('alpha', 2), row('beta', 2)] });
    state = updateResults(state, { type: 'select', id: 'beta' });
    state = updateResults(state, { type: 'batch', requestId: 12, source: 'windows', hits: [row('alpha', 2), row('exact'), row('frequent', 2, 9)] });
    expect(state.hits.map(hit => hit.id)).toEqual(['exact', 'frequent', 'alpha', 'beta']);
    expect(state.selected).toBe('beta');
  });
  it('orders mixed results by category as batches arrive, keeping the explicit selection', () => {
    let state = updateResults(emptyResults, { type: 'start', requestId: 17, sources: sourcesFor('x', 'all') });
    state = updateResults(state, { type: 'batch', requestId: 17, source: 'custom', hits: [row('file', 0, 300), row('folder', 1, 0, 'folder')] });
    state = updateResults(state, { type: 'batch', requestId: 17, source: 'shelf', hits: [row('todo', 4, 0, 'todo'), row('attachment', 0, 0, 'attachment')] });
    expect(state.selected).toBe('attachment');
    state = updateResults(state, { type: 'select', id: 'file' });
    state = updateResults(state, { type: 'batch', requestId: 17, source: 'settings', hits: [row('setting', 1, 0, 'setting')] });
    state = updateResults(state, { type: 'batch', requestId: 17, source: 'apps', hits: [row('app', 3, 0, 'app')] });
    expect(state.hits.map(hit => hit.id)).toEqual(['app', 'setting', 'attachment', 'todo', 'file', 'folder']);
    expect(state.selected).toBe('file');
    state = updateResults(state, { type: 'batch', requestId: 17, source: 'custom', hits: [] });
    expect(state.selected).toBe('app');
    expect(state.userSelected).toBe(false);
  });
  it.each(['all', 'apps'] as const)('puts installed apps ahead of Windows apps in %s', category => {
    const state = updateResults(emptyResults, { type: 'start', requestId: 19, sources: sourcesFor('x', category) });
    const results = updateResults(state, { type: 'batch', requestId: 19, source: 'apps', hits: [
      { ...row('system exact', 0, 100, 'app'), systemApp: true },
      row('installed contains', 2, 20, 'app'),
      { ...row('system prefix', 1, 0, 'app'), systemApp: true },
      row('installed exact', 0, 0, 'app'),
    ] });
    expect(results.hits.map(hit => hit.id)).toEqual(['installed exact', 'installed contains', 'system exact', 'system prefix']);
    expect(results.selected).toBe('installed exact');
  });
  it('keeps recent uses in time order across categories and app origins', () => {
    const state = updateResults(emptyResults, { type: 'start', requestId: 18, sources: sourcesFor('', 'all') });
    const recent = updateResults(state, { type: 'batch', requestId: 18, source: 'recent', hits: [
      { ...row('app', 0, 3, 'app'), last: 5 }, { ...row('file'), last: 9 },
      { ...row('system', 0, 1, 'app'), systemApp: true, last: 10 },
    ] });
    expect(recent.hits.map(hit => hit.id)).toEqual(['system', 'file', 'app']);
  });
  it('refreshes changed names while preserving a selection also found by Windows', () => {
    let state = updateResults(emptyResults, { type: 'start', requestId: 7, sources: ['custom', 'windows'] });
    state = updateResults(state, { type: 'batch', requestId: 7, source: 'custom', hits: [row('old'), row('shared')] });
    state = updateResults(state, { type: 'batch', requestId: 7, source: 'windows', hits: [row('shared')] });
    state = updateResults(state, { type: 'select', id: 'shared' });
    state = updateResults(state, { type: 'batch', requestId: 7, source: 'custom', hits: [row('new')] });
    expect(state.hits.map(hit => hit.id)).toEqual(['new', 'shared']);
    expect(state.selected).toBe('shared');
  });
  it('discards old results and errors and keeps other sources when Windows Search fails', () => {
    let state = updateResults(emptyResults, { type: 'start', requestId: 3, sources: sourcesFor('x', 'files') });
    state = updateResults(state, { type: 'batch', requestId: 3, source: 'custom', hits: [row('week')] });
    state = updateResults(state, { type: 'batch', requestId: 3, source: 'windows', error: 'Windows 文件索引暂不可用' });
    expect(state.pending).toEqual([]);
    expect(state.selected).toBe('week');
    const next = updateResults(state, { type: 'start', requestId: 4, sources: sourcesFor('', 'all') });
    expect(next.pending).toEqual(['recent']);
    expect(updateResults(next, { type: 'batch', requestId: 3, source: 'windows', hits: [row('obsolete')] })).toBe(next);
    expect(next.errors).toEqual({});
  });
});

