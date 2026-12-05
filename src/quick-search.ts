export type SearchCategory = 'all' | 'apps' | 'files' | 'settings' | 'shelf';
export type SearchSource = 'recent' | 'apps' | 'settings' | 'shelf' | 'custom' | 'windows';
export type ResultKind = 'app' | 'setting' | 'file' | 'folder' | 'text' | 'image' | 'attachment' | 'todo' | 'bookmark';
export interface SearchHit {
  id: string;
  kind: ResultKind;
  systemApp: boolean;
  title: string;
  detail: string;
  rank: number;
  uses: number;
  last: number;
}
export interface SearchBatch { requestId: number; hits: SearchHit[] }
export interface SearchRoot { path: string; status: string }

export function sourcesFor(query: string, category: SearchCategory): SearchSource[] {
  if (!query.trim()) return ['recent'];
  if (category === 'all') return ['apps', 'settings', 'shelf', 'custom', 'windows'];
  if (category === 'files') return ['custom', 'windows'];
  return [category];
}
export interface Results {
  requestId: number;
  recent: boolean;
  hits: SearchHit[];
  batches: Partial<Record<SearchSource, SearchHit[]>>;
  selected: string | null;
  userSelected: boolean;
  pending: SearchSource[];
  errors: Partial<Record<SearchSource, string>>;
}
type Update =
  | { type: 'start'; requestId: number; sources: SearchSource[] }
  | { type: 'batch'; requestId: number; source: SearchSource; hits?: SearchHit[]; error?: string }
  | { type: 'select'; id: string };
const collate = new Intl.Collator('zh-CN', { numeric: true, sensitivity: 'base' });
const categoryPriority: Record<ResultKind, number> = {
  app: 0, setting: 1,
  text: 2, image: 2, attachment: 2, todo: 2, bookmark: 2,
  file: 3, folder: 3,
};
export const emptyResults: Results = { requestId: 0, recent: true, hits: [], batches: {}, selected: null, userSelected: false, pending: [], errors: {} };
export function updateResults(state: Results, update: Update): Results {
  if (update.type === 'start') return { ...emptyResults, requestId: update.requestId, recent: update.sources.includes('recent'), pending: update.sources };
  if (update.type === 'select') return { ...state, selected: update.id, userSelected: true };
  if (update.requestId !== state.requestId) return state;
  const batches = { ...state.batches, [update.source]: update.hits ?? [] };
  const rows = new Map<string, SearchHit>();
  for (const batch of Object.values(batches)) for (const hit of batch) rows.set(hit.id, hit);
  const errors = { ...state.errors };
  if (update.error) errors[update.source] = update.error;
  else delete errors[update.source];
  const hits = [...rows.values()].sort((a, b) => {
    const order = state.recent ? b.last - a.last :
      categoryPriority[a.kind] - categoryPriority[b.kind] ||
      Number(a.systemApp) - Number(b.systemApp) || a.rank - b.rank || b.uses - a.uses || b.last - a.last;
    return order || collate.compare(a.title, b.title) || a.id.localeCompare(b.id);
  });
  const userSelected = state.userSelected && state.selected !== null && rows.has(state.selected);
  return {
    ...state, batches, errors, hits, userSelected, selected: userSelected ? state.selected : hits[0]?.id ?? null,
    pending: state.pending.filter(source => source !== update.source),
  };
}

