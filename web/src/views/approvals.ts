// The page with every change agents ask for: what each one would do, line by line, and the buttons
// that decide. An approval names the state of the notes that was on screen, so the server never
// writes over something newer unless the owner said so.

import { apiGet, apiPost } from '../api';
import { on } from '../bus';
import { $, esc, useStyles } from '../dom';
import { relTs } from '../format';
import { hooks } from '../hooks';
import { t, tn } from '../i18n';
import { Modal } from '../modal';
import { approvalOpen, reviewTab, setApproval, setReviewTab, type ReviewTab } from '../router';
import { renderAskFirst } from './ask-first';
import { avatarHTML } from '../control/agents';
import { loadApprovals, approvals, APPROVALS, waitingBadge, wants, type Change, type Detail, type Approval } from '../control/review';
import { plainText } from '../control/sentence';
import { systemHeader, useControlStyles, whileVisible } from '../control/ui';
import { useFormStyles } from '../ui/forms';
import { icon } from '../ui/icons';
import { pageTabs, wirePageTabs } from '../ui/page-tabs';
import { lineDiff } from '../ui/line-diff';

const CSS = `
#view-approvals{padding-bottom:24px}
.rv-page{display:flex;flex-direction:column;height:100%}
.rv-page.list{height:auto}
.rv-page .sys-head{margin-bottom:16px}
.rv-page .pg-tabs{margin-bottom:0}
.rv-tab{margin:14px 0 16px;font-size:13.5px;line-height:1.5;color:var(--muted)}
.rv{display:grid;grid-template-columns:340px minmax(0,1fr);flex:1;min-width:0;min-height:420px;border:1px solid var(--line);border-radius:16px;background:var(--surface-1);overflow:hidden}
.rv-list{overflow-y:auto;overscroll-behavior:contain;border-inline-end:1px solid var(--line);padding:10px}
.rv-list h2{margin:16px 10px 6px;font-size:12.5px;font-weight:550;color:var(--muted)}
.rv-lh{display:flex;align-items:center;justify-content:space-between;gap:10px;min-height:40px;padding:0 2px 4px 10px;font-size:12.5px;font-weight:550;color:var(--muted)}
.rv-lh .btn{height:32px;padding:0 12px;font-size:12.5px}
.rv-seg{flex:1;display:flex;gap:2px;margin:0 0 6px;padding:3px;border-radius:10px;background:var(--seg-track)}
.rv-seg button{flex:1;height:30px;border-radius:8px;font-size:12.5px;font-weight:550;color:var(--muted)}
.rv-seg button:hover{color:var(--fg)}
.rv-seg button[aria-pressed=true]{background:var(--seg-thumb);color:var(--fg)}
.rv-ends{display:flex;flex-direction:column;border:1px solid var(--line);border-radius:12px}
.rv-ends>div{display:flex;align-items:center;gap:12px;min-height:46px;padding:8px 8px 8px 14px;font-size:13.5px;color:var(--fg)}
.rv-ends>div+div{border-top:1px solid var(--line)}
.rv-ends span{flex:1;min-width:0;overflow-wrap:anywhere}
.rv-ends .btn{flex:none;height:32px;padding:0 12px;font-size:12.5px}
.rv-ask{display:flex;flex-direction:column;gap:12px;font-size:14px;line-height:1.6}
.rv-ask p{margin:0}
.rv-ask ul{margin:0;padding-inline-start:18px;color:var(--text-2,var(--fg))}
.rv-i{all:unset;box-sizing:border-box;display:flex;gap:12px;width:100%;padding:12px 10px;border-radius:10px;cursor:pointer}
.rv-i:hover{background:var(--hover)}
.rv-i[aria-current=true]{background:var(--surface-2)}
.rv-i:focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
.rv-i .tx{display:flex;flex-direction:column;gap:3px;min-width:0;font-size:13.5px;line-height:1.45;color:var(--text-2,var(--fg))}
.rv-i b{font-weight:600;color:var(--fg)}
.rv-i small{font-size:12.5px;color:var(--muted)}
.rv-n{font-style:normal;font-weight:560;color:var(--fg);overflow-wrap:anywhere}
.rv-d{display:flex;flex-direction:column;min-width:0;min-height:0}
.rv-in{flex:1;min-height:0;overflow-y:auto;overscroll-behavior:contain;padding:22px 24px;display:flex;flex-direction:column;gap:18px}
.rv-h{display:flex;gap:14px;align-items:flex-start}
.rv-h h2{margin:0;font-size:16px;font-weight:600;line-height:1.4;color:var(--fg);overflow-wrap:anywhere}
.rv-h p{margin:3px 0 0;font-size:13px;color:var(--muted)}
.rv-why{margin:0;font-size:14px;line-height:1.55;color:var(--fg);overflow-wrap:anywhere}
.rv-why small{display:block;margin-bottom:3px;font-size:12.5px;color:var(--muted)}
.rv-note{display:flex;gap:10px;margin:0;padding:12px 14px;border:1px solid var(--line-strong);border-radius:12px;font-size:13px;line-height:1.5;color:var(--text-2,var(--fg))}
.rv-note .i{flex:none;width:17px;height:17px;margin-top:1px;color:var(--warn,#d97706)}
.rv-note.ok .i{color:var(--ok,#10b981)}
.rv-none .rv-note{margin:0 0 20px;text-align:start}
.rv-c{display:flex;flex-direction:column;gap:8px;min-width:0}
.rv-c>header{display:flex;flex-wrap:wrap;gap:4px 12px;align-items:baseline;font-size:13px;color:var(--muted)}
.rv-c>header b{font-weight:560;color:var(--fg);overflow-wrap:anywhere}
.rv-lines{border:1px solid var(--line);border-radius:12px;overflow:hidden;font:12.5px/1.6 var(--mono)}
.rv-l{display:grid;grid-template-columns:28px minmax(0,1fr);padding:1px 12px 1px 0;white-space:pre-wrap;overflow-wrap:anywhere;color:var(--text-2,var(--fg))}
.rv-l>i{font-style:normal;text-align:center;color:var(--muted);user-select:none}
.rv-l.add{background:color-mix(in srgb,var(--ok,#10b981) 12%,transparent);color:var(--fg)}
.rv-l.del{background:color-mix(in srgb,var(--danger) 10%,transparent);color:var(--fg)}
.rv-l.hunk{color:var(--muted);background:color-mix(in srgb,var(--fg) 3%,transparent)}
.rv-f{display:flex;align-items:center;gap:10px;padding:14px 24px;border-top:1px solid var(--line)}
.rv-f .ui-input{flex:1;min-width:0;height:40px}
.rv-f .btn{height:40px;padding:0 18px}
.rv-none{margin:auto;padding:32px 24px;max-width:44ch;text-align:center;font-size:14px;line-height:1.6;color:var(--muted)}
.rv-none b{display:block;margin-bottom:4px;font-size:15px;font-weight:600;color:var(--fg)}
.rv-back{display:none}
/* Nothing to list: one message across, no empty column beside it. */
.rv[data-empty]{grid-template-columns:minmax(0,1fr)}
.rv[data-empty] .rv-list{display:none}
@media (max-width:900px){
  .rv-page{height:auto}
  .rv{grid-template-columns:minmax(0,1fr);min-height:0;overflow:visible}
  .rv-list{border-inline-end:0;overflow:visible}
  .rv-in{overflow:visible}
  .rv-i[aria-current=true]:not(:hover){background:none}
  .rv-page:has(.rv[data-open="1"]) :is(.sys-head,.pg-tabs,.rv-tab){display:none}
  .rv[data-open="1"] .rv-list,.rv[data-open="0"]:not([data-empty]) .rv-d{display:none}
  .rv[data-empty] .rv-none{padding:56px 24px}
  .rv-back{display:inline-flex;align-items:center;gap:4px;align-self:flex-start;margin:-6px 0 0 -8px;height:40px;padding:0 10px 0 4px;border:0;border-radius:9px;background:none;font:inherit;font-size:14px;font-weight:500;color:var(--text-2,var(--fg))}
  .rv-back .i{width:18px;height:18px}
  .rv-in{padding:18px 16px}
  /* Down to the edge of the screen, over the page's own bottom padding. */
  .rv-f{position:sticky;bottom:-24px;flex-wrap:wrap;padding:12px 16px calc(12px + env(safe-area-inset-bottom));background:var(--surface-1);border-radius:0 0 16px 16px}
  .rv-f .ui-input{flex:1 1 100%;height:44px;font-size:16px}
  .rv-f .btn{flex:1;height:44px}
  .rv-lh .btn,.rv-seg button,.rv-ends .btn{height:40px}
}
`;

function linesHTML(c: Change): string {
  const lines = lineDiff(c.before ?? '', c.after ?? '');
  if (!lines.length) return '';
  const sign = { add: '+', del: '−', ctx: '', hunk: '⋯' };
  return `<div class="rv-lines">${lines.map((l) => `<div class="rv-l ${l.kind}"><i>${sign[l.kind]}</i><span>${esc(l.text) || ' '}</span></div>`).join('')}</div>`;
}

function changeHTML(c: Change): string {
  const what =
    c.before === null ? t('New note') : c.after === null ? t('Goes to the Trash, where you can bring it back') : c.to ? t('Moves to {path}; links to it and its pictures follow', { path: `<b>${esc(c.to)}</b>` }) : '';
  // A note on its way to the Trash keeps its text; nothing in it changes.
  return `<section class="rv-c"><header><b>${esc(c.path)}</b>${what ? `<span>${what}</span>` : ''}</header>${c.after === null ? '' : linesHTML(c)}</section>`;
}

const STATUS: Record<Approval['status'], string> = { waiting: t('Waiting'), approved: t('Approved'), rejected: t('Rejected'), withdrawn: t('Taken back') };

const title = (p: Approval): string => t('{agent} wants to {action}', { agent: `<b>${esc(p.agent_name)}</b>`, action: wants(p) });

/** Where a decided change can be looked at: its text is not kept here, the note is. */
function endsHTML(d: Detail): string {
  const at = d.status === 'approved' && !/^(soft_delete|delete_memory|create_folder)$/.test(d.tool) ? (/^(move|rename)_memory$/.test(d.tool) ? d.paths.slice(1, 2) : d.paths.slice(0, 8)) : [];
  const rows = at.map((p) => `<div><span>${esc(p)}</span><button type="button" class="btn" data-open="${esc(p)}">${t('Open note')}</button></div>`);
  return rows.length ? `<div class="rv-ends">${rows.join('')}</div>` : `<p class="rv-why">${esc(d.paths.join(', '))}</p>`;
}

function itemHTML(p: Approval, current: boolean): string {
  const when = p.decided_at ? `${STATUS[p.status]} · ${relTs(p.decided_at)}` : relTs(p.created_at);
  return `<button type="button" class="rv-i" data-id="${p.id}" aria-current="${current}">${avatarHTML(p.agent_name, 28, '', p.agent_id)}<span class="tx"><span>${title(p)}</span><small>${esc(when)}</small></span></button>`;
}

const BACK = `<button type="button" class="rv-back">${icon('chev-left')}${t('All changes')}</button>`;

/** What each tab is for, under it: what stands above the tabs never changes, so nothing jumps. */
const ABOUT: Record<ReviewTab, string> = {
  changes: t('Let an agent ask first, in the Access tab of its page. You see exactly what would be different, then approve or reject it.'),
  history: t('What you approved and rejected, newest first.'),
  agents: t('What happens when an agent wants to change a note? Choose it for each one.'),
};

const head = (): string =>
  systemHeader('approvals', t('Approvals'), t('What agents want to change in your notes waits here for your yes.')) +
  pageTabs(
    t('Approvals'),
    [
      ['changes', `${t('Waiting')}${waitingBadge()}`],
      ['history', t('History')],
      ['agents', t('Agents')],
    ],
    reviewTab(),
  ) +
  `<p class="rv-tab">${ABOUT[reviewTab()]}</p>`;

/** The notes changed since: what that means for a yes, or ''. */
function sinceHTML(d: Detail): string {
  if (d.merged) return t('The note changed after the agent asked, in another place. Both changes are kept.');
  if (d.overwrites)
    return d.changes?.every((c) => c.after === null)
      ? t('The note changed after the agent asked. If you approve, the newer version goes to the Trash.')
      : t('The note changed after the agent asked, in the same place. If you approve, the newer text there is replaced.');
  return d.changed_since ? t('These notes changed after the agent asked. What you see is compared with the text they have now.') : '';
}

/** Ask before newer text goes: replace it, or reject the change after all. */
function askOver(d: Detail, replace: () => void, reject: () => void): void {
  const act = (run: () => void) => (): void => {
    Modal.close();
    run();
  };
  Modal.open({
    title: t('This note has a newer version'),
    body: `<div class="rv-ask"><p><b>${esc(d.paths[0] || '')}</b></p><p>${sinceHTML(d)}</p></div>`,
    actions: [
      { label: t('Reject'), run: act(reject) },
      { label: t('Approve anyway'), cls: 'danger', run: act(replace) },
    ],
  });
}

/** How the history is narrowed; kept while the app is open. */
let decidedShow: 'all' | 'approved' | 'rejected' = 'all';

/** One column: the list and a change take turns, and Back goes from one to the other. */
const narrow = (): boolean => window.matchMedia('(max-width: 900px)').matches;

/** The list and change on screen: a note that changes somewhere renews them in place, so a
 *  reason being typed, the scroll and the last answer stay. */
let live: { box: HTMLElement; tab: ReviewTab; at: number; refresh: () => void } | null = null;

export function renderApprovals(): void {
  useControlStyles();
  useFormStyles();
  useStyles('review-css', CSS);
  const host = $('#view-approvals');
  const wireTabs = (): void =>
    wirePageTabs(host, (id) => {
      setReviewTab(id as ReviewTab);
      renderApprovals();
    });
  const past = reviewTab() === 'history';
  if (reviewTab() === 'agents') {
    host.innerHTML = `<div class="cc rv-page list">${head()}<div id="rvAgents"></div></div>`;
    wireTabs();
    renderAskFirst(host, host.querySelector<HTMLElement>('#rvAgents')!);
    return;
  }
  if (live && host.contains(live.box) && live.tab === reviewTab() && live.at === approvalOpen()) return live.refresh();
  host.innerHTML = `<div class="cc rv-page">${head()}<div class="rv" data-open="${approvalOpen() ? 1 : 0}"><div class="rv-list"></div><div class="rv-d"><p class="rv-none">${t('Loading…')}</p></div></div></div>`;
  wireTabs();
  const box = host.querySelector<HTMLElement>('.rv')!;
  const list = box.querySelector<HTMLElement>('.rv-list')!;
  const pane = box.querySelector<HTMLElement>('.rv-d')!;
  let now = 0;
  /** The status of the one on screen, to notice when it is decided somewhere else. */
  let status: Approval['status'] | '' = '';
  /** What the change on screen was painted from. */
  let seen = '';
  const print = (d: Detail): string => [d.status, d.state, d.problem].join('\n');
  let deciding = false;
  /** A slow answer for one approval never lands on the next. */
  let asked = 0;
  /** What came of the last decision. It shows in the page: a pop-up would cover the buttons. */
  let said: { ok: boolean; text: string } | null = null;

  const paintList = (): void => {
    const all = shownList();
    const kinds = [
      ['all', t('All')],
      ['approved', t('Approved')],
      ['rejected', t('Rejected')],
    ];
    const head = past
      ? approvals().decided.length
        ? `<div class="rv-seg" role="group" aria-label="${t('Show')}">${kinds.map(([id, name]) => `<button type="button" data-show="${id}" aria-pressed="${id === decidedShow}">${name}</button>`).join('')}</div>`
        : ''
      : all.length > 1
        ? `<div class="rv-lh"><span>${tn(all.length, '{n} change', '{n} changes')}</span><button type="button" class="btn" data-all>${t('Approve all')}</button></div>`
        : '';
    box.toggleAttribute('data-empty', !(past ? approvals().decided : all).length);
    list.innerHTML = head + (all.map((p) => itemHTML(p, p.id === now)).join('') || `<p class="rv-none">${t('Nothing yet')}</p>`);
    list.querySelectorAll<HTMLElement>('[data-show]').forEach(
      (b) =>
        (b.onclick = () => {
          decidedShow = b.dataset.show as typeof decidedShow;
          void show(first(), false);
        }),
    );
    const every = list.querySelector<HTMLButtonElement>('[data-all]');
    if (every) every.onclick = () => void approveAll(every);
    list.querySelectorAll<HTMLElement>('[data-id]').forEach(
      (b) =>
        (b.onclick = () => {
          const id = Number(b.dataset.id);
          setApproval(id, narrow());
          void show(id, true);
        }),
    );
  };

  /** Approve everything that waits, oldest first. What would replace a newer version, or cannot
   *  be done any more, stays for a look of its own. */
  const approveAll = async (button: HTMLButtonElement): Promise<void> => {
    button.disabled = true;
    const load = (p: Approval): Promise<Detail | null> => apiGet<Detail>(`${APPROVALS}/${p.id}`).catch(() => null);
    const plain = (d: Detail | null): d is Detail => !!d && d.status === 'waiting' && !d.problem && !d.overwrites && !!d.state;
    const ok: Approval[] = [];
    const left: Approval[] = [];
    for (const p of [...approvals().waiting]) (plain(await load(p)) ? ok : left).push(p);
    button.disabled = false;
    if (!box.isConnected) return;
    const some = (ps: Approval[]): string => `<ul>${ps.slice(0, 5).map((p) => `<li>${title(p)}</li>`).join('')}${ps.length > 5 ? `<li>${t('and {n} more', { n: ps.length - 5 })}</li>` : ''}</ul>`;
    const stay = left.length
      ? `<p>${tn(left.length, '{n} stays here: its note has a newer version, or it cannot be done any more.', '{n} stay here: their notes have newer versions, or they cannot be done any more.')}</p>${some(left)}`
      : '';
    Modal.open({
      title: ok.length ? tn(ok.length, 'Approve {n} change?', 'Approve {n} changes?') : t('Approve all'),
      body: `<div class="rv-ask">${ok.length ? some(ok) : ''}${stay}</div>`,
      actions: ok.length
        ? [
            { label: t('Cancel'), run: () => Modal.close() },
            {
              label: t('Approve all'),
              cls: 'primary',
              run: async () => {
                deciding = true;
                let done = 0;
                // One after the other: each one is checked against what the last one left.
                for (const p of ok) {
                  const d = await load(p);
                  if (!plain(d)) continue;
                  await apiPost(`${APPROVALS}/${p.id}/approve`, { state: d.state }).then(
                    () => done++,
                    () => null,
                  );
                }
                Modal.close();
                said = { ok: true, text: tn(done, '{n} change approved', '{n} changes approved') };
                await loadApprovals().catch(() => null);
                setApproval(0);
                await show(first(), false);
                deciding = false;
              },
            },
          ]
        : [{ label: t('Close'), run: () => Modal.close() }],
    });
  };

  const saidHTML = (): string => {
    const s = said;
    said = null;
    return s ? `<p class="rv-note${s.ok ? ' ok' : ''}" role="status">${icon(s.ok ? 'check' : 'alert')}<span>${esc(s.text)}</span></p>` : '';
  };

  const show = async (next: number, open: boolean): Promise<void> => {
    now = next;
    if (live?.box === box) live.at = approvalOpen();
    const mine = ++asked;
    box.dataset.open = open ? '1' : '0';
    paintList();
    if (!next) {
      status = '';
      pane.innerHTML = `<div class="rv-none">${saidHTML()}<b>${past ? t('Nothing yet') : t('Nothing waits for you')}</b></div>`;
      return;
    }
    try {
      const d = await apiGet<Detail>(`${APPROVALS}/${next}`);
      if (mine === asked && box.isConnected) paintDetail(d);
    } catch (e) {
      if (mine === asked) pane.innerHTML = `<div class="rv-in">${BACK}<p class="rv-none">${esc((e as Error).message)}</p></div>`;
      wireBack();
    }
  };

  const wireBack = (): void => {
    const back = pane.querySelector<HTMLElement>('.rv-back');
    if (back)
      back.onclick = () => {
        setApproval(0);
        void show(first(), false);
      };
  };

  const paintDetail = (d: Detail): void => {
    status = d.status;
    seen = print(d);
    const waits = d.status === 'waiting';
    const notes = [
      d.problem ? t('This cannot be done any more: {why}', { why: esc(d.problem) }) : '',
      sinceHTML(d),
      d.overwrote ? t('It replaced a newer version of the note.') : '',
    ].filter(Boolean);
    pane.innerHTML = `<div class="rv-in">${BACK}${saidHTML()}
        <div class="rv-h">${avatarHTML(d.agent_name, 36, '', d.agent_id)}<div><h2>${title(d)}</h2><p>${esc(d.decided_at ? `${STATUS[d.status]} · ${relTs(d.decided_at)}` : relTs(d.created_at))}</p></div></div>
        ${d.why ? `<p class="rv-why"><small>${t('What it is for')}</small>${esc(d.why)}</p>` : ''}
        ${d.reason ? `<p class="rv-why"><small>${t('Your reason')}</small>${esc(d.reason)}</p>` : ''}
        ${notes.map((n) => `<p class="rv-note${d.merged ? ' ok' : ''}">${icon(d.merged ? 'check' : 'alert')}<span>${n}</span></p>`).join('')}
        ${(d.changes || []).map(changeHTML).join('')}${waits ? '' : endsHTML(d)}</div>
      ${
        waits
          ? `<div class="rv-f"><input class="ui-input" type="text" maxlength="300" aria-label="${t('Reason, if you reject it')}" placeholder="${t('Reason, if you reject it (the agent reads this)')}">
        <button type="button" class="btn" data-no>${t('Reject')}</button><button type="button" class="btn primary" data-yes${d.problem ? ' disabled' : ''}>${t('Approve')}</button></div>`
          : ''
      }`;
    wireBack();
    pane.querySelectorAll<HTMLElement>('[data-open]').forEach((b) => (b.onclick = () => hooks.openNote(b.dataset.open!)));
    if (!waits) return;
    const buttons = Array.from(pane.querySelectorAll<HTMLButtonElement>('.rv-f .btn'));
    const decide = async (what: 'approve' | 'reject', body: object): Promise<void> => {
      buttons.forEach((b) => (b.disabled = true));
      deciding = true;
      const at = approvals().waiting.findIndex((p) => p.id === d.id);
      try {
        await apiPost(`${APPROVALS}/${d.id}/${what}`, body);
        said = { ok: true, text: what === 'approve' ? t('Approved: {what}', { what: plainText(wants(d)) }) : t('Rejected. Nothing was changed.') };
        // The next one that waits, from where this one stood.
        const { waiting } = await loadApprovals();
        const next = (waiting[at] || waiting[waiting.length - 1])?.id || 0;
        if (narrow()) setApproval(next);
        else setApproval(0);
        await show(next, box.dataset.open === '1');
      } catch (e) {
        // A note that changed meanwhile says so beside the new difference.
        const { data } = e as { data?: { changed?: boolean; overwrites?: boolean } };
        said = data?.changed || data?.overwrites ? null : { ok: false, text: (e as Error).message };
        await loadApprovals().catch(() => null);
        await show(d.id, true);
      } finally {
        deciding = false;
      }
    };
    const why = pane.querySelector<HTMLInputElement>('.rv-f .ui-input')!;
    // Without a reason of the owner's own, the agent hears that it worked from an old version.
    const reject = (): void => void decide('reject', { reason: why.value.trim() || (d.overwrites ? t('The note has a newer version. Read it again first.') : '') });
    pane.querySelector<HTMLButtonElement>('[data-yes]')!.onclick = () =>
      d.overwrites ? askOver(d, () => void decide('approve', { state: d.state, overwrite: true }), reject) : void decide('approve', { state: d.state });
    pane.querySelector<HTMLButtonElement>('[data-no]')!.onclick = reject;
  };

  /** What this tab lists. */
  const shownList = (): Approval[] => (past ? approvals().decided.filter((p) => decidedShow === 'all' || p.status === decidedShow) : approvals().waiting);
  /** Without one in the address: the oldest that waits, or the last one decided. */
  const first = (): number => shownList()[0]?.id ?? 0;

  const refresh = async (): Promise<void> => {
    if (deciding) return;
    const id = now;
    await loadApprovals().catch(() => null);
    const d = id ? await apiGet<Detail>(`${APPROVALS}/${id}`).catch(() => null) : null;
    if (!d || deciding || now !== id || !box.isConnected || print(d) === seen) return;
    const typed = pane.querySelector<HTMLInputElement>('.rv-f .ui-input')?.value || '';
    paintDetail(d);
    const why = pane.querySelector<HTMLInputElement>('.rv-f .ui-input');
    if (why) why.value = typed;
  };
  live = { box, tab: reviewTab(), at: approvalOpen(), refresh: () => void refresh() };

  whileVisible(host, () =>
    on('approvals', () => {
      if (!box.isConnected || deciding) return;
      const { waiting, decided } = approvals();
      const mine = [...waiting, ...decided].find((p) => p.id === now);
      // Something new while nothing was open, or the open one was decided somewhere else.
      if (!now && shownList().length) void show(first(), false);
      else if (mine && status && mine.status !== status) void show(now, box.dataset.open === '1');
      else paintList();
    }),
  );
  deciding = true;
  loadApprovals()
    .then(
      () => {
        // The address of one that is decided by now: it is in the history.
        const id = approvalOpen();
        if (!past && approvals().decided.some((p) => p.id === id)) {
          setReviewTab('history');
          setApproval(id);
          return renderApprovals();
        }
        return show(id || first(), !!id);
      },
      (e) => (pane.innerHTML = `<p class="rv-none">${esc((e as Error).message)}</p>`),
    )
    .finally(() => (deciding = false));
}
