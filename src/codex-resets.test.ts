import { describe, expect, it } from 'vitest';
import { parseResetStatus, resetOutlook } from './codex-resets';

const generatedAt = '2026-01-01T12:00:00Z';
const now = Date.parse(generatedAt);
const post = { text: 'A previous announcement.', source: { type: 'x_post', author: 'example', url: 'https://x.com/example/status/1' } };
const latest = { ...post, reset_type: 'banked', announced_at: generatedAt };
const scheduled = { ...latest, text: 'A future announcement.', scheduled_for: '2026-01-02T15:00:00Z' };
const watch = { ...post, text: 'A forecast source.', forecast_window: 'next 24 hours', reset_chance_percent: 0,
  observed_at: generatedAt, expires_at: '2026-01-02T12:00:00Z' };
function status(overrides: Record<string, unknown> = {}) {
  return parseResetStatus({ data: { latest_reset: latest, scheduled_reset: null, active_watch: null,
    stats: { days_since_last: 7.3, avg_interval_days: 5.9 }, ...overrides }, meta: { generated_at: generatedAt } });
}

describe('public reset announcements', () => {
  it('uses the announced schedule and its own original wording ahead of a forecast', () => {
    const result = resetOutlook(status({ scheduled_reset: scheduled, active_watch: watch }), now);
    expect(result.title).toContain('1 天 3 小时');
    expect(result.post?.text).toBe(scheduled.text);
  });
  it('preserves an undated schedule and waits for confirmation after a scheduled time', () => {
    expect(resetOutlook(status({ scheduled_reset: { ...scheduled, scheduled_for: null } }), now).title).toContain('时间待定');
    expect(resetOutlook(status({ scheduled_reset: scheduled }), Date.parse(scheduled.scheduled_for)).title).toContain('等待执行确认');
  });
  it('uses the live forecast window and expires it without predicting from past intervals', () => {
    const feed = status({ active_watch: watch });
    const current = resetOutlook(feed, now);
    expect(current.title).toContain(watch.forecast_window);
    expect(current.detail).toContain('0%');
    expect(current.post?.text).toBe(watch.text);
    const expired = resetOutlook(feed, Date.parse(watch.expires_at));
    expect(expired.title).toBe('暂无下次重置时间');
    expect(expired.post?.text).toBe(latest.text);
  });
  it('accepts empty history and unattributed observations, and flags a changed response', () => {
    expect(resetOutlook(status({ latest_reset: null }), now).post).toBeNull();
    expect(status({ latest_reset: { ...latest, source: { type: 'observed' } } }).latest?.source.url).toBeUndefined();
    expect(() => status({ scheduled_reset: undefined })).toThrow();
    expect(() => status({ active_watch: { ...watch, expires_at: 'invalid' } })).toThrow();
    expect(() => status({ latest_reset: { ...latest, source: { ...post.source, url: 'file:///test' } } })).toThrow();
  });
});
