import { formatResetTime, remaining } from './codex-resets';

interface QuotaWindow {
  usedPercent: number;
  windowDurationMins: number | null;
  resetsAt: number | null;
}
interface QuotaBucket {
  limitName: string | null;
  primary: QuotaWindow | null;
  secondary: QuotaWindow | null;
}
export interface CodexQuota {
  buckets: Record<string, QuotaBucket>;
  availableResets: number | null;
  checkedAt: number;
}

function periodName(minutes: number | null, primary: boolean) {
  if (!minutes) return primary ? '主要额度' : '次要额度';
  if (minutes === 10080) return '周额度';
  if (minutes === 1440) return '每日额度';
  if (minutes % 1440 === 0) return `${minutes / 1440} 天额度`;
  if (minutes % 60 === 0) return `${minutes / 60} 小时额度`;
  return `${minutes} 分钟额度`;
}

export function quotaRows(buckets: CodexQuota['buckets']) {
  const rows: { key: string; label: string; percent: number; resetsAt: number | null }[] = [];
  for (const [id, bucket] of Object.entries(buckets)) {
    for (const period of ['primary', 'secondary'] as const) {
      const window = bucket[period];
      if (!window) continue;
      const group = bucket.limitName || (id === 'codex' ? '' : id);
      const label = periodName(window.windowDurationMins, period === 'primary');
      rows.push({ key: `${id}/${period}`, label: group ? `${group} · ${label}` : label,
        percent: Math.max(0, Math.min(100, 100 - window.usedPercent)), resetsAt: window.resetsAt });
    }
  }
  return rows;
}

export function quotaResetTiming(seconds: number | null, now: number) {
  if (seconds === null || !Number.isFinite(new Date(seconds * 1000).getTime())) {
    return { at: null, countdown: '重置时间未提供' };
  }
  const at = seconds * 1000;
  return { at, countdown: at > now ? `约 ${remaining(at - now)}后重置` : '已到重置时间，等待额度更新' };
}

export function quotaResetText(seconds: number | null, now: number) {
  const { at, countdown } = quotaResetTiming(seconds, now);
  return at === null ? countdown : `${countdown} · ${formatResetTime(at)}（本地时间）`;
}
