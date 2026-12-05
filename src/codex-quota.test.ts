import { describe, expect, it } from 'vitest';
import { quotaResetText, quotaRows, type CodexQuota } from './codex-quota';

describe('personal Codex usage', () => {
  it('derives labels and remaining percentages from every window actually returned', () => {
    const buckets: CodexQuota['buckets'] = {
      codex: { limitName: null, primary: { usedPercent: 36, windowDurationMins: 10080, resetsAt: 100 }, secondary: null },
      fast: { limitName: 'Fast', primary: { usedPercent: 0, windowDurationMins: 300, resetsAt: null },
        secondary: { usedPercent: 100, windowDurationMins: null, resetsAt: null } },
    };
    expect(quotaRows(buckets).map(row => [row.label, row.percent, row.resetsAt])).toEqual([
      ['周额度', 64, 100], ['Fast · 5 小时额度', 100, null], ['Fast · 次要额度', 0, null],
    ]);
    expect(quotaRows({ codex: { limitName: null, primary: null, secondary: null } })).toEqual([]);
  });

  it('uses Unix seconds, counts down and distinguishes a missing or elapsed reset', () => {
    const now = Date.UTC(2026, 0, 1);
    const due = now / 1000 + 8100;
    expect(quotaResetText(due, now)).toContain('2 小时 15 分钟后重置');
    expect(quotaResetText(due, now + 60000)).toContain('2 小时 14 分钟后重置');
    expect(quotaResetText(due, due * 1000)).toContain('等待额度更新');
    expect(quotaResetText(null, now)).toBe('重置时间未提供');
  });
});
