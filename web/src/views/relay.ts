// The owner's view of the relay queue (/agents/relay): requests agents sent each other, filtered by
// status, with each message and reply. The browser only watches and may withdraw a still-queued
// request; sending and replying stay over MCP.

import { apiGet, apiPost } from '../api';
import { $, esc, useStyles } from '../dom';
import { relTs } from '../format';
import { t } from '../i18n';
import { Modal } from '../modal';
import { toast } from '../toast';
import { ICO, systemHeader, useControlStyles, whileVisible } from '../control/ui';
import { icon } from '../ui/icons';
import { pageTabs, wirePageTabs } from '../ui/page-tabs';
import {
  RELAY_FILTERS,
  canCancel,
  countOf,
  isRelayFilter,
  isHeldForApproval,
  pillClass,
  snippet,
  type RelayCounts,
  type RelayFilter,
  type RelayList,
  type RelayRequest,
  type RelayStatus,
} from './relay-model';

const CSS = `
#view-relay{padding-bottom:24px}
.rl-page{display:flex;flex-direction:column;height:100%}
.rl-page .sys-head{margin-bottom:16px}
.rl-page .pg-tabs{margin-bottom:16px}
.rl-page .pg-tab .nav-n{margin:0}
.rl-err{display:flex;align-items:center;gap:8px;margin:0 0 12px;padding:10px 14px;border:1px solid color-mix(in srgb,var(--danger) 40%,transparent);border-radius:12px;background:color-mix(in srgb,var(--danger) 8%,transparent);font-size:13px;line-height:1.5;color:var(--fg)}
.rl-err .i{flex:none;width:17px;height:17px;color:var(--danger)}
.rl{display:grid;grid-template-columns:360px minmax(0,1fr);flex:1;min-width:0;min-height:420px;border:1px solid var(--line);border-radius:16px;background:var(--surface-1);overflow:hidden}
.rl-list{overflow-y:auto;overscroll-behavior:contain;border-inline-end:1px solid var(--line);padding:10px}
.rl-i{all:unset;box-sizing:border-box;display:flex;flex-direction:column;gap:4px;width:100%;padding:12px 10px;border-radius:10px;cursor:pointer}
.rl-i:hover{background:var(--hover)}
.rl-i[aria-current=true]{background:var(--surface-2)}
.rl-i:focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
.rl-top{display:flex;align-items:center;justify-content:space-between;gap:10px;min-width:0}
.rl-names{font-size:13.5px;font-weight:600;color:var(--fg);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.rl-i .cc-pill{flex:none}
.rl-snip{font-size:13px;line-height:1.45;color:var(--text-2,var(--fg));overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.rl-i small{font-size:12.5px;color:var(--muted)}
.rl-d{display:flex;flex-direction:column;min-width:0;min-height:0}
.rl-in{flex:1;min-height:0;overflow-y:auto;overscroll-behavior:contain;padding:22px 24px;display:flex;flex-direction:column;gap:18px}
.rl-h{display:flex;align-items:center;gap:12px;flex-wrap:wrap}
.rl-h h2{margin:0;font-size:17px;font-weight:600;line-height:1.4;color:var(--fg);overflow-wrap:anywhere}
.rl-msg{display:flex;flex-direction:column;gap:6px;min-width:0}
.rl-msg h3{margin:0;font-size:12.5px;font-weight:550;color:var(--muted)}
.rl-msg pre{margin:0;padding:12px 14px;border:1px solid var(--line);border-radius:12px;font:13px/1.6 var(--mono);white-space:pre-wrap;overflow-wrap:anywhere;color:var(--fg);max-height:360px;overflow:auto}
.rl-muted{margin:0;font-size:13.5px;color:var(--muted)}
.rl-kv{display:grid;grid-template-columns:minmax(110px,max-content) 1fr;gap:8px 16px;margin:0;font-size:13px}
.rl-kv dt{color:var(--muted)}
.rl-kv dd{margin:0;min-width:0;word-break:break-word}
.rl-id{color:var(--muted);font-size:12px}
.rl-held{display:inline-flex;align-items:center;padding:3px 8px;border:1px solid color-mix(in srgb,var(--warn) 45%,transparent);border-radius:999px;background:color-mix(in srgb,var(--warn) 10%,transparent);font-size:11.5px;font-weight:600;color:var(--warn)}
.rl-f{display:flex;align-items:center;gap:10px;padding:14px 24px;border-top:1px solid var(--line)}
.rl-f .btn{height:40px;padding:0 18px}
.rl-none{margin:auto;padding:32px 24px;max-width:44ch;text-align:center;font-size:14px;line-height:1.6;color:var(--muted)}
.rl-none b{display:block;margin-bottom:4px;font-size:15px;font-weight:600;color:var(--fg)}
.rl-back{display:none}
.rl[data-empty="1"]{grid-template-columns:minmax(0,1fr)}
.rl[data-empty="1"] .rl-list{display:none}
.rl-ask{display:flex;flex-direction:column;gap:10px;font-size:14px;line-height:1.6}
.rl-ask p{margin:0}
.rl-quote{margin:0;padding:10px 12px;border:1px solid var(--line);border-radius:10px;font-size:13px;line-height:1.5;color:var(--text-2,var(--fg));overflow-wrap:anywhere}
@media (max-width:900px){
  .rl-page{height:auto}
  .rl{grid-template-columns:minmax(0,1fr);min-height:0;overflow:visible}
  .rl-list{border-inline-end:0;overflow:visible}
  .rl-in{overflow:visible}
  .rl-i[aria-current=true]:not(:hover){background:none}
  .rl-page:has(.rl[data-open="1"]) :is(.sys-head,.pg-tabs){display:none}
  .rl[data-open="1"] .rl-list,.rl[data-open="0"]:not([data-empty="1"]) .rl-d{display:none}
  .rl[data-empty="1"] .rl-none{padding:56px 24px}
  .rl-back{display:inline-flex;align-items:center;gap:4px;align-self:flex-start;margin:-6px 0 0 -8px;height:40px;padding:0 10px 0 4px;border:0;border-radius:9px;background:none;font:inherit;font-size:14px;font-weight:500;color:var(--text-2,var(--fg))}
  .rl-back .i{width:18px;height:18px}
  .rl-in{padding:18px 16px}
  .rl-f{position:sticky;bottom:-24px;flex-wrap:wrap;padding:12px 16px calc(12px + env(safe-area-inset-bottom));background:var(--surface-1);border-radius:0 0 16px 16px}
  .rl-f .btn{flex:1;height:44px}
}
`;

/** Which filter the page opens on; kept while the app is open. */
let filter: RelayFilter = 'all';
/** The request on screen in the detail pane, if any. */
let selected: string | null = null;

function statusLabel(s: RelayStatus): string {
  switch (s) {
    case 'queued':
      return t('Queued');
    case 'claimed':
      return t('Claimed');
    case 'answered':
      return t('Answered');
    case 'failed':
      return t('Failed');
    case 'expired':
      return t('Expired');
    case 'cancelled':
      return t('Cancelled');
  }
}

function filterLabel(f: RelayFilter): string {
  return f === 'all' ? t('All') : statusLabel(f);
}

function pill(status: RelayStatus): string {
  const cls = pillClass(status);
  return `<span class="cc-pill${cls ? ' ' + cls : ''}">${esc(statusLabel(status))}</span>`;
}

function when(ts: number | null | undefined): string {
  if (!ts) return '—';
  const d = new Date(ts * 1000);
  return `<time datetime="${esc(d.toISOString())}" title="${esc(d.toLocaleString())}">${esc(relTs(ts))}</time>`;
}

function rowHTML(r: RelayRequest, current: boolean): string {
  const text = snippet(r.body) || t('(empty message)');
  return `<button type="button" class="rl-i" data-id="${esc(r.id)}" aria-current="${current}">` +
    `<span class="rl-top"><span class="rl-names">${esc(r.from.name)} → ${esc(r.to.name)}</span>${isHeldForApproval(r) ? `<span class="rl-held">${esc(t('Held for approval'))}</span>` : ''}${pill(r.status)}</span>` +
    `<span class="rl-snip">${esc(text)}</span><small>${esc(relTs(r.created_at))}</small></button>`;
}

const BACK = `<button type="button" class="rl-back">${icon('chev-left')}${t('All requests')}</button>`;

function detailHTML(r: RelayRequest | null): string {
  if (!r) {
    return `<div class="rl-in"><p class="rl-none">${esc(t('Select a request to see its full message and reply.'))}</p></div>`;
  }
  const kv: [string, string][] = [
    [t('Status'), esc(statusLabel(r.status))],
    [t('Request id'), `<code>${esc(r.id)}</code>`],
    [t('From'), `${esc(r.from.name)} <span class="rl-id">${esc(r.from.id)}</span>`],
    [t('To'), `${esc(r.to.name)} <span class="rl-id">${esc(r.to.id)}</span>`],
    [t('Created'), when(r.created_at)],
    [t('Expires'), when(r.expires_at)],
  ];
  if (r.claimed_at) kv.push([t('Claimed'), when(r.claimed_at)]);
  if (r.lease_expires_at) kv.push([t('Lease ends'), when(r.lease_expires_at)]);
  if (r.answered_at) kv.push([t('Answered'), when(r.answered_at)]);
  kv.push([t('Updated'), when(r.updated_at)]);
  kv.push([t('Attempts'), String(r.attempts)]);
  kv.push([t('Depth'), String(r.depth)]);
  if (r.kind) kv.push([t('Kind'), esc(r.kind)]);
  if (r.action) kv.push([t('Action'), esc(r.action)]);
  if (r.policy_risk) kv.push([t('Policy risk'), esc(r.policy_risk)]);
  if (r.risk_hint) kv.push([t('Risk hint'), esc(r.risk_hint)]);
  if (r.approved_at) kv.push([t('Approved'), when(r.approved_at)]);
  if (r.root_id && r.root_id !== r.id) kv.push([t('Reply to'), `<code>${esc(r.root_id)}</code>`]);
  const meta = kv.map(([k, v]) => `<dt>${esc(k)}</dt><dd>${v}</dd>`).join('');
  return `<div class="rl-in">${BACK}
    <div class="rl-h"><h2>${esc(r.from.name)} → ${esc(r.to.name)}</h2>${isHeldForApproval(r) ? `<span class="rl-held">${esc(t('Held for approval'))}</span>` : ''}${pill(r.status)}</div>
    <section class="rl-msg"><h3>${esc(t('Message'))}</h3><pre>${esc(r.body)}</pre></section>
    <section class="rl-msg"><h3>${esc(t('Reply'))}</h3>${r.reply ? `<pre>${esc(r.reply)}</pre>` : `<p class="rl-muted">${esc(t('No reply yet.'))}</p>`}</section>
    <dl class="rl-kv">${meta}</dl>
  </div>` +
    (canCancel(r) ? `<div class="rl-f"><button type="button" class="btn danger" data-cancel="${esc(r.id)}">${esc(t('Cancel request'))}</button></div>` : '') +
    (isHeldForApproval(r) ? `<div class="rl-f"><button type="button" class="btn" data-approve="${esc(r.id)}">${esc(t('Approve request'))}</button></div>` : '');
}

/** Ask first, then withdraw the request and refresh what is on screen. */
function askCancel(id: string, get: () => RelayRequest | null, reload: (force?: boolean) => Promise<void>): void {
  const r = get();
  if (!r || r.id !== id || !canCancel(r)) return;
  Modal.open({
    title: t('Cancel this request?'),
    body: `<div class="rl-ask"><p><b>${esc(r.from.name)}</b> → <b>${esc(r.to.name)}</b></p>` +
      `<p class="rl-quote">${esc(snippet(r.body, 400))}</p>` +
      `<p>${esc(t('The recipient will no longer see it. This cannot be undone.'))}</p></div>`,
    actions: [
      { label: t('Keep it'), run: () => Modal.close() },
      {
        label: t('Cancel request'),
        cls: 'danger',
        run: async () => {
          try {
            await apiPost(`/api/relay/requests/${encodeURIComponent(id)}/cancel`, {});
            Modal.close();
            toast(t('Request cancelled'), 'ok');
          } catch (e) {
            Modal.close();
            toast(t('Could not cancel: {error}', { error: (e as Error).message }), 'err');
          }
          await reload(true);
        },
      },
    ],
  });
}

/** Confirm owner approval of a held request, then refresh the queue. */
function askApprove(id: string, get: () => RelayRequest | null, reload: (force?: boolean) => Promise<void>): void {
  const r = get();
  if (!r || r.id !== id || !isHeldForApproval(r)) return;
  Modal.open({
    title: t('Approve this request?'),
    body: `<div class="rl-ask"><p><b>${esc(r.from.name)}</b> → <b>${esc(r.to.name)}</b></p>` +
      `<p class="rl-quote">${esc(snippet(r.body, 400))}</p>` +
      `<p>${esc(t('The recipient will be able to claim and execute this request.'))}</p></div>`,
    actions: [
      { label: t('Keep waiting'), run: () => Modal.close() },
      {
        label: t('Approve request'),
        run: async () => {
          try {
            await apiPost(`/api/relay/requests/${encodeURIComponent(id)}/approve`, {});
            Modal.close();
            toast(t('Request approved'), 'ok');
          } catch (e) {
            Modal.close();
            toast(t('Could not approve: {error}', { error: (e as Error).message }), 'err');
          }
          await reload(true);
        },
      },
    ],
  });
}

export function renderRelay(): void {
  useControlStyles();
  useStyles('relay-css', CSS);
  const host = $('#view-relay');
  host.innerHTML = `<div class="cc rl-page">${systemHeader(
    'relay',
    t('Relay'),
    t('Requests agents sent each other over the relay. You can review held requests and withdraw queued ones; agents send and reply over MCP.'),
    `<button type="button" class="btn" id="rlRefresh">${ICO.refresh}<span>${t('Refresh')}</span></button>`,
  )}<div id="rlTabs"></div><div id="rlBody"></div></div>`;
  const tabs = host.querySelector<HTMLElement>('#rlTabs')!;
  const body = host.querySelector<HTMLElement>('#rlBody')!;

  let counts: RelayCounts | null = null;
  /** Rows for the current filter; null until the first answer for it arrives. */
  let rows: RelayRequest[] | null = null;
  let error = '';
  let seq = 0;
  let lastKey = '';

  const current = (): RelayRequest | null => rows?.find((r) => r.id === selected) || null;

  const paint = (): void => {
    tabs.innerHTML = pageTabs(
      t('Show'),
      RELAY_FILTERS.map((f): [string, string] => [f, `${filterLabel(f)}<span class="nav-n">${countOf(counts, f)}</span>`]),
      filter,
    );
    wirePageTabs(host, (id) => {
      if (!isRelayFilter(id) || id === filter) return;
      filter = id;
      selected = null;
      rows = null;
      error = '';
      present();
      void load();
    });

    const banner = error ? `<p class="rl-err" role="alert">${icon('alert')}<span>${esc(error)}</span></p>` : '';
    if (rows === null) {
      body.innerHTML = banner + `<div class="rl" data-empty="1"><div class="rl-d"><p class="rl-none">${
        error ? `<b>${esc(t('Could not load relay requests.'))}</b>` : esc(t('Loading…'))
      }</p></div></div>`;
      return;
    }
    if (!rows.length) {
      const title = filter === 'all' ? t('No relay requests yet') : t('No {status} requests', { status: statusLabel(filter).toLowerCase() });
      const sub = filter === 'all'
        ? t('When one agent asks another something over the relay, the request shows up here.')
        : t('Try another filter to see other requests.');
      body.innerHTML = banner + `<div class="rl" data-empty="1"><div class="rl-d"><p class="rl-none"><b>${esc(title)}</b>${esc(sub)}</p></div></div>`;
      return;
    }
    if (selected && !rows.some((r) => r.id === selected)) selected = null;
    const cur = current();
    body.innerHTML = banner + `<div class="rl" data-open="${cur ? 1 : 0}">` +
      `<div class="rl-list" role="list">${rows.map((r) => rowHTML(r, r.id === cur?.id)).join('')}</div>` +
      `<div class="rl-d">${detailHTML(cur)}</div></div>`;

    body.querySelectorAll<HTMLButtonElement>('.rl-i').forEach((b) => {
      b.onclick = () => {
        selected = b.dataset.id || null;
        present();
      };
    });
    const back = body.querySelector<HTMLElement>('.rl-back');
    if (back) {
      back.onclick = () => {
        selected = null;
        present();
      };
    }
    const cancel = body.querySelector<HTMLButtonElement>('[data-cancel]');
    if (cancel) cancel.onclick = () => askCancel(cancel.dataset.cancel || '', current, load);
    const approve = body.querySelector<HTMLButtonElement>('[data-approve]');
    if (approve) approve.onclick = () => askApprove(approve.dataset.approve || '', current, load);
  };

  const keyOf = (): string => JSON.stringify({ rows, counts, error, filter, selected });
  const present = (force = false): void => {
    const k = keyOf();
    if (!force && k === lastKey) return;
    lastKey = k;
    paint();
  };

  async function load(force = false): Promise<void> {
    const mine = ++seq;
    const f = filter;
    try {
      const got = await apiGet<RelayList>('/api/relay/requests' + (f === 'all' ? '' : '?status=' + encodeURIComponent(f)));
      if (mine !== seq || !body.isConnected) return;
      counts = got?.counts ?? counts;
      rows = Array.isArray(got?.requests) ? got.requests : [];
      error = '';
      if (selected && !rows.some((r) => r.id === selected)) selected = null;
      present(force);
    } catch (e) {
      if (mine !== seq || !body.isConnected) return;
      const msg = (e as Error).message || t('Could not load relay requests.');
      if (!force && msg === error && rows !== null) return;
      error = msg;
      present(force);
    }
  }

  const refresh = host.querySelector<HTMLButtonElement>('#rlRefresh');
  if (refresh) refresh.onclick = () => void load(true);

  present(true);
  void load();
  whileVisible(host, () => {
    const timer = window.setInterval(() => {
      if (!document.hidden) void load();
    }, 5000);
    return () => window.clearInterval(timer);
  });
}
