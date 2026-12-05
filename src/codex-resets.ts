import { isWebURL } from './workspace-model';

export const resetsSite = 'https://codex-resets.com/zh-CN';
const statusEndpoint = 'https://codex-resets.com/api/v1/status';

type Source = { type: 'x_post' | 'observed'; url?: string; author?: string };
type Post = { text: string; source: Source };
type Reset = Post & { reset_type: 'regular' | 'banked'; announced_at: string };
type Scheduled = Reset & { scheduled_for: string | null };
type Watch = Post & {
  forecast_window: string; reset_chance_percent: number | null; observed_at: string; expires_at: string;
};
export interface ResetStatus {
  latest: Reset | null;
  scheduled: Scheduled | null;
  watch: Watch | null;
  averageDays: number | null;
  daysSinceLast: number | null;
  generatedAt: string;
}

function object(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object';
}
function timestamp(value: unknown): value is string {
  return typeof value === 'string' && Number.isFinite(Date.parse(value));
}
function nonnegative(value: unknown): value is number {
  return typeof value === 'number' && Number.isFinite(value) && value >= 0;
}
function post(value: unknown): value is Post {
  if (!object(value) || typeof value.text !== 'string' || !object(value.source)) return false;
  const { type, url, author } = value.source;
  if (url !== undefined && (typeof url !== 'string' || !isWebURL(url))) return false;
  return type === 'observed' || (type === 'x_post' && typeof author === 'string' && typeof url === 'string');
}
function reset(value: unknown): value is Reset {
  return object(value) && timestamp(value.announced_at)
    && (value.reset_type === 'banked' || value.reset_type === 'regular') && post(value);
}
function scheduled(value: unknown): value is Scheduled {
  return object(value) && (value.scheduled_for === null || timestamp(value.scheduled_for)) && reset(value);
}
function watch(value: unknown): value is Watch {
  return object(value) && typeof value.forecast_window === 'string'
    && timestamp(value.observed_at) && timestamp(value.expires_at)
    && (value.reset_chance_percent === null || (nonnegative(value.reset_chance_percent) && value.reset_chance_percent <= 100))
    && post(value);
}

export function parseResetStatus(payload: unknown): ResetStatus {
  const invalid = '站点返回的数据格式已变化，请打开来源网站查看。';
  if (!object(payload) || !object(payload.data) || !object(payload.meta) ||
      !timestamp(payload.meta.generated_at)) throw new Error(invalid);
  const { latest_reset, scheduled_reset, active_watch, stats } = payload.data;
  if ((latest_reset !== null && !reset(latest_reset)) ||
      (scheduled_reset !== null && !scheduled(scheduled_reset)) ||
      (active_watch !== null && !watch(active_watch)) ||
      !object(stats) || (stats.avg_interval_days !== null && !nonnegative(stats.avg_interval_days)) ||
      (stats.days_since_last !== null && !nonnegative(stats.days_since_last))) throw new Error(invalid);
  return {
    latest: latest_reset, scheduled: scheduled_reset, watch: active_watch,
    averageDays: stats.avg_interval_days, daysSinceLast: stats.days_since_last,
    generatedAt: payload.meta.generated_at,
  };
}

export async function fetchResetStatus(signal: AbortSignal): Promise<ResetStatus> {
  const response = await fetch(statusEndpoint, { signal, credentials: 'omit', referrerPolicy: 'no-referrer', cache: 'no-store' });
  if (!response.ok) throw new Error(`站点暂时无法提供数据（HTTP ${response.status}）`);
  return parseResetStatus(await response.json());
}

const localTime = new Intl.DateTimeFormat('zh-CN', {
  year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hourCycle: 'h23',
});
export function formatResetTime(value: string | number) {
  return localTime.format(new Date(value));
}
export function remaining(ms: number) {
  const minutes = Math.ceil(ms / 60_000);
  const hours = Math.floor(minutes / 60);
  const days = Math.floor(hours / 24);
  if (days) return `${days} 天${hours % 24 ? ` ${hours % 24} 小时` : ''}`;
  if (hours) return `${hours} 小时${minutes % 60 ? ` ${minutes % 60} 分钟` : ''}`;
  return `${minutes} 分钟`;
}
function resetKind(value: Reset) {
  return value.reset_type === 'banked' ? '发放重置券' : '常规重置';
}

export function resetOutlook(status: ResetStatus, now: number) {
  const { scheduled, watch, latest } = status;
  if (scheduled) {
    const due = scheduled.scheduled_for;
    const wait = due ? Date.parse(due) - now : null;
    const title = wait === null ? '已公告，具体时间待定'
      : wait > 0 ? `预计 ${remaining(wait)}后` : '预计时间已到，等待执行确认';
    return { kind: 'scheduled' as const, title, detail: due ? `排期 · ${formatResetTime(due)}（本地时间）` : '',
      quoteLabel: `排期公告 · ${resetKind(scheduled)}`, post: scheduled, postedAt: scheduled.announced_at };
  }
  if (watch && Date.parse(watch.expires_at) > now) {
    const chance = watch.reset_chance_percent === null ? '' : ` · 概率 ${watch.reset_chance_percent}%`;
    return { kind: 'watch' as const, title: `站点预测 · ${watch.forecast_window}`,
      detail: `预测有效至 ${formatResetTime(watch.expires_at)}（本地时间）${chance}`,
      quoteLabel: '预测依据', post: watch, postedAt: watch.observed_at };
  }
  return { kind: 'unscheduled' as const, title: '暂无下次重置时间', detail: '站点尚无排期或有效预测。',
    quoteLabel: latest ? `最近一次 · ${resetKind(latest)}` : '', post: latest, postedAt: latest?.announced_at };
}
