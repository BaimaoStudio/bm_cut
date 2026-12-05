import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import { isTauri } from '@tauri-apps/api/core';
import { ArrowUpRight, ChevronDown, Clock3, Quote, RefreshCw, X } from 'lucide-react';
import { fetchResetStatus, formatResetTime, resetOutlook, resetsSite, type ResetStatus } from './codex-resets';
import { quotaResetTiming, quotaRows, type CodexQuota } from './codex-quota';
import { ipc } from './ipc';
import './codex-resets.css';

let lastStatus: ResetStatus | null = null;
let pendingQuota: Promise<CodexQuota> | null = null;

function readMyQuota() {
  // A close and immediate reopen can share the read already in progress.
  pendingQuota ??= ipc('get_codex_quota').finally(() => { pendingQuota = null; });
  return pendingQuota;
}

type QuotaState = { kind: 'desktopOnly' } | { kind: 'loading'; data?: CodexQuota }
  | { kind: 'error'; message: string } | { kind: 'ready'; data: CodexQuota };
type PanelProps = { open: boolean; close: () => void; notify: (message: string) => void };
const numberFormat = new Intl.NumberFormat('zh-CN', { maximumFractionDigits: 1, useGrouping: false });
const shortDate = new Intl.DateTimeFormat('zh-CN', { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });
const shortTime = new Intl.DateTimeFormat('zh-CN', { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });
const digits = '0\n1\n2\n3\n4\n5\n6\n7\n8\n9';

function RollingNumber({ value }: { value: number }) {
  const text = numberFormat.format(value);
  const point = text.includes('.') ? text.indexOf('.') : text.length;
  return <span className="quota-number">
    <span className="reset-sr">{text}</span>
    <span aria-hidden="true" className="quota-wheels">
      {Array.from(text, (digit, i) => digit === '.' ? <span key="point">.</span> :
        <span className="quota-digit" key={i - point}>
          <span className="quota-wheel" style={{ transform: `translateY(-${digit}em)` }}>{digits}</span>
        </span>)}
    </span>
  </span>;
}

function ResetTickets({ count }: { count: number | null }) {
  return <div className="quota-tickets" data-empty={count === 0 || count === null}>
    <span className="ticket-art" aria-hidden="true" key={count ?? 'unknown'}>
      {count !== null && count > 1 && <i className="ticket-back"/>}
      <i className="ticket-front"/>
    </span>
    <span className="ticket-caption">可用重置券</span>
    <strong>{count === null ? '未提供' : <><RollingNumber value={count}/><small> 张</small></>}</strong>
  </div>;
}

function MyQuota({ state, now }: { state: QuotaState; now: number }) {
  const data = 'data' in state ? state.data : undefined;
  const rows = data ? quotaRows(data.buckets) : [];
  return <section className="my-quota" aria-labelledby="my-quota-title" aria-busy={state.kind === 'loading'}>
    <h3 id="my-quota-title">我的额度</h3>
    {state.kind === 'desktopOnly' && <p>请在随手台桌面版查看本机 Codex 额度。</p>}
    {state.kind === 'error' && <p className="reset-error" role="alert">{state.message}</p>}
    {state.kind === 'loading' && !data && <div className="quota-loading" role="status">
      <p>正在读取本机 Codex 额度…</p><i aria-hidden="true"/>
    </div>}
    {data && <>
      <ResetTickets count={data.availableResets}/>
      {rows.length ? rows.map(row => {
        const { at, countdown } = quotaResetTiming(row.resetsAt, now);
        const valueText = `${numberFormat.format(row.percent)}%`;
        return <div className="quota-window" key={row.key}>
          <div className="quota-amount">
            <strong><RollingNumber value={row.percent}/><small>%</small></strong>
            <span>{row.label}剩余</span>
          </div>
          <div className="quota-ribbon" role="meter" aria-label={`${row.label}剩余`}
            aria-valuemin={0} aria-valuemax={100} aria-valuenow={row.percent} aria-valuetext={valueText}
            style={{ '--quota-level': `${row.percent}%` } as CSSProperties}>
            <span className="quota-fill" aria-hidden="true"><i className="quota-glint" key={data.checkedAt}/></span>
          </div>
          <div className="quota-due">
            <span><Clock3 aria-hidden="true"/>{countdown}</span>
            {at !== null && <time dateTime={new Date(at).toISOString()} title={`${formatResetTime(at)}（本地时间）`}>{shortDate.format(at)}</time>}
          </div>
        </div>;
      }) : <p className="quota-no-windows">当前账户未提供周期额度。</p>}
    </>}
  </section>;
}

function ResetIntervals({ daysSinceLast, averageDays }: Pick<ResetStatus, 'daysSinceLast' | 'averageDays'>) {
  if (daysSinceLast === null && averageDays === null) return null;
  const max = Math.max(daysSinceLast ?? 0, averageDays ?? 0);
  const span = max <= 1 ? 1 : Math.ceil(max / 5) * 5;
  return <div className="reset-intervals">
    <div className="interval-track" title={`刻度范围 0 至 ${span} 天`} aria-hidden="true">
      {daysSinceLast !== null && <i className="interval-elapsed" style={{ transform: `scaleX(${daysSinceLast / span})` }}/>}
      {averageDays !== null && <i className="interval-mean" style={{ left: `${averageDays / span * 100}%` }}/>}
    </div>
    <div className="interval-legend">
      {daysSinceLast !== null && <span className="elapsed-key">距上次 <b>{daysSinceLast}</b> 天</span>}
      {averageDays !== null && <span className="mean-key">平均间隔 <b>{averageDays}</b> 天</span>}
    </div>
  </div>;
}

type Outlook = ReturnType<typeof resetOutlook>;
function Announcement({ outlook, link }: { outlook: Outlook; link: (url: string, text: string) => ReactNode }) {
  const [expanded, setExpanded] = useState(false);
  const post = outlook.post;
  if (!post) return <p>暂无历史公告。</p>;
  const label = `${outlook.quoteLabel} · ${post.source.type === 'observed' ? '站点观测' : '原话'}`;
  return <div className="reset-quote" data-expanded={expanded}>
    <div className="quote-line">
      <Quote aria-hidden="true"/>
      <blockquote id="reset-quote-text" aria-label={label}>{post.text || '暂无原文'}</blockquote>
      <button type="button" className="quote-expand" aria-expanded={expanded} aria-controls="reset-quote-text reset-quote-source"
        aria-label={expanded ? '收起公告原话' : '展开公告原话和来源'} title={expanded ? '收起原话' : '展开原话和来源'}
        onClick={() => setExpanded(!expanded)}><ChevronDown/></button>
    </div>
    <div className="quote-source" id="reset-quote-source" hidden={!expanded}>
      <span>{label}</span>
      {outlook.postedAt && <time dateTime={outlook.postedAt} title="本地时间">{formatResetTime(outlook.postedAt)}</time>}
      {post.source.url && link(post.source.url, post.source.type === 'x_post' ? `@${post.source.author}` : '查看来源')}
    </div>
  </div>;
}

function ResetPanel({ open, close, notify, exited }: PanelProps & { exited: () => void }) {
  const [status, setStatus] = useState(lastStatus);
  const [now, setNow] = useState(Date.now);
  const [request, setRequest] = useState(0);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [quota, setQuota] = useState<QuotaState>(() => ({ kind: isTauri() ? 'loading' : 'desktopOnly' }));
  const panel = useRef<HTMLElement>(null);

  useLayoutEffect(() => { if (open) panel.current?.focus({ preventScroll: true }); }, [open]);
  useEffect(() => {
    if (!open || !isTauri()) return;
    let active = true;
    setQuota(previous => ({ kind: 'loading', data: 'data' in previous ? previous.data : undefined }));
    readMyQuota().then(data => {
      if (active) {
        setQuota({ kind: 'ready', data });
        setNow(Date.now());
      }
    }).catch(reason => { if (active) setQuota({ kind: 'error', message: String(reason) }); });
    return () => { active = false; };
  }, [open, request]);

  useEffect(() => {
    if (!open) return;
    const clock = setInterval(() => setNow(Date.now()), 30_000);
    const poll = setInterval(() => setRequest(n => n + 1), 5 * 60_000);
    return () => { clearInterval(clock); clearInterval(poll); };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    let active = true;
    const controller = new AbortController();
    const timeout = setTimeout(() => controller.abort(), 12_000);
    setLoading(true);
    setError('');
    fetchResetStatus(controller.signal).then(result => {
      if (!active) return;
      lastStatus = result;
      setStatus(result);
      setNow(Date.now());
    }).catch(reason => {
      if (!active) return;
      setError(controller.signal.aborted ? '连接超时，请重试。'
        : reason instanceof TypeError ? '无法连接 Codex Resets，请检查网络后重试。'
        : reason instanceof Error ? reason.message : '读取失败，请重试。');
    }).finally(() => {
      clearTimeout(timeout);
      if (active) setLoading(false);
    });
    return () => { active = false; clearTimeout(timeout); controller.abort(); };
  }, [open, request]);

  function link(url: string, label: string) {
    return <a href={url} target="_blank" rel="noreferrer" onClick={event => {
      if (isTauri()) {
        event.preventDefault();
        void ipc('open_webpage', { url }).catch(reason => notify(String(reason)));
      }
    }}>{label}<ArrowUpRight aria-hidden="true"/></a>;
  }

  const outlook = status && resetOutlook(status, now);
  const refreshing = loading || quota.kind === 'loading';
  const readAt = 'data' in quota ? quota.data?.checkedAt : undefined;
  return <section ref={panel} id="codex-resets" className="reset-panel" role="dialog" tabIndex={-1}
    aria-labelledby="reset-title" inert={!open} data-open={open}
    onAnimationEnd={event => { if (!open && event.target === event.currentTarget && event.animationName === 'reset-dismiss') exited(); }}>
    <header className="reset-header">
      <h2 id="reset-title">Codex 重置</h2>
      <span className="reset-sync" role="status">{refreshing ? '更新中…' : readAt !== undefined &&
        <time dateTime={new Date(readAt).toISOString()} title={`我的额度读取于 ${formatResetTime(readAt)}（本地时间）`}>{shortTime.format(readAt)} 更新</time>}</span>
      <button onClick={() => { if (!refreshing) setRequest(n => n + 1); }} aria-disabled={refreshing} aria-label="刷新额度和重置动态" title="刷新额度和重置动态">
        <RefreshCw className={refreshing ? 'spin' : ''}/>
      </button>
      <button onClick={close} aria-label="关闭重置动态" title="关闭"><X/></button>
    </header>
    <MyQuota state={quota} now={now}/>
    <section className="reset-public" aria-labelledby="public-resets-title">
      <div className="public-heading"><h3 id="public-resets-title">公共重置</h3>
        {outlook && <h4 data-outlook={outlook.kind} title={outlook.title}>{outlook.kind === 'unscheduled' ? '暂无排期' : outlook.title}</h4>}
      </div>
      {error && <p className="reset-error" role="alert">{error}{status && ' 当前显示上次取得的数据。'}</p>}
      {!status && loading && <p role="status">正在读取重置动态…</p>}
      {status && outlook && <>
        {outlook.kind !== 'unscheduled' && outlook.detail && <p>{outlook.detail}</p>}
        <ResetIntervals daysSinceLast={status.daysSinceLast} averageDays={status.averageDays}/>
        <Announcement key={outlook.postedAt} outlook={outlook} link={link}/>
      </>}
      <footer className="reset-source">
        {link(resetsSite, '数据来自 Codex Resets')}
        {status && <time dateTime={status.generatedAt} title={formatResetTime(status.generatedAt)}>站点更新 {shortDate.format(Date.parse(status.generatedAt))}</time>}
      </footer>
    </section>
  </section>;
}

export function CodexResets(props: PanelProps) {
  const [present, setPresent] = useState(props.open);
  useEffect(() => { if (props.open) setPresent(true); }, [props.open]);
  return props.open || present ? <ResetPanel {...props} exited={() => setPresent(false)}/> : null;
}
