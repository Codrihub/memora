// Changes agents ask for: the list of them, how each is said in words, and the ways to the page
// where the owner decides (views/approvals.ts).

import { apiGet } from '../api';
import { emit, on } from '../bus';
import { esc, useStyles } from '../dom';
import { hooks } from '../hooks';
import { t, tn } from '../i18n';
import { setApproval, setReviewTab } from '../router';
import { state } from '../state';
import { titleOf } from './sentence';

export interface Approval {
  id: number;
  agent_id: string;
  agent_name: string;
  tool: string;
  paths: string[];
  why: string;
  status: 'waiting' | 'approved' | 'rejected' | 'withdrawn';
  reason: string;
  /** It was approved over a newer text. */
  overwrote: boolean;
  created_at: number;
  decided_at: number | null;
}

export interface Change {
  path: string;
  to: string | null;
  before: string | null;
  after: string | null;
}

export interface Detail extends Approval {
  state?: string;
  changes?: Change[];
  /** The notes are no longer what they were when the agent asked. */
  changed_since?: boolean;
  /** What changed since stands elsewhere in the note: both are kept. */
  merged?: boolean;
  /** Approving it replaces what changed since. */
  overwrites?: boolean;
  /** Why it cannot be done any more. */
  problem?: string;
}

export interface Lists {
  waiting: Approval[];
  decided: Approval[];
}

export const APPROVALS = '/api/approvals';
let lists: Lists = { waiting: [], decided: [] };

/** The approvals that wait, as last loaded. */
export const waitingApprovals = (): Approval[] => lists.waiting;

/** Every approval, as last loaded. */
export const approvals = (): Lists => lists;

/** The page with every approval, at `id` when given. */
export function openReview(id = 0): void {
  setReviewTab('changes');
  setApproval(id);
  hooks.go('approvals');
}

/** The page's list of agents: whose changes wait, go through or are refused. */
export function openAskFirst(): void {
  setReviewTab('agents');
  hooks.go('approvals');
}

/** How many wait, for a menu; `paintWaiting` keeps every one of them current. */
export const waitingBadge = (): string => {
  const n = lists.waiting.length;
  return `<span class="nav-n" data-waiting${n ? '' : ' hidden'}>${n > 99 ? '99+' : n}</span>`;
};

function paintWaiting(n: number): void {
  document.querySelectorAll<HTMLElement>('[data-waiting]').forEach((b) => {
    b.hidden = !n;
    b.textContent = n > 99 ? '99+' : String(n);
    b.title = n ? tn(n, '{n} change waits for your approval', '{n} changes wait for your approval') : '';
  });
}

export async function loadApprovals(): Promise<Lists> {
  lists = await apiGet<Lists>(APPROVALS);
  emit('approvals', lists.waiting.length);
  return lists;
}

const em = (path: string): string => `<em class="rv-n">${esc(titleOf(path))}</em>`;

/** "change <em>Plan</em>": what an approval would do, from its tool and the notes it names. */
export function wants(p: Pick<Approval, 'tool' | 'paths'>): string {
  const [first = '', second = ''] = p.paths;
  switch (p.tool) {
    case 'create_folder':
      return t('create the folder {folder}', { folder: `<em class="rv-n">${esc(first.split('/').slice(0, -1).pop() || first)}</em>` });
    case 'create_memory':
    case 'batch_create':
      return p.paths.length > 1 ? tn(p.paths.length, 'create {n} note', 'create {n} notes') : t('create {note}', { note: em(first) });
    case 'soft_delete':
    case 'delete_memory':
      return t('move {note} to Trash', { note: em(first) });
    case 'move_memory':
      return t('move {note}', { note: em(first) });
    case 'rename_memory':
      return second ? t('rename {note}', { note: em(first) }) : t('change {note}', { note: em(first) });
    default:
      return t('change {note}', { note: em(first) });
  }
}

/** The line on the Agents page while something waits, or ''. */
export function waitingHTML(): string {
  const n = lists.waiting.length;
  if (!n) return '';
  useStyles('review-line-css', '.rv-line{display:flex;align-items:center;gap:14px;margin:0 0 20px;padding:14px 16px;border:1px solid var(--line);border-radius:14px;background:var(--surface-1);font-size:14px;color:var(--fg)}.rv-line span{flex:1;min-width:0}');
  return `<div class="rv-line"><span>${tn(n, '{n} change waits for your approval', '{n} changes wait for your approval')}</span><button type="button" class="btn primary" data-review>${t('Review')}</button></div>`;
}

/** Say that agents ask for something, with the way to it. */
export function wireApprovals(notice: (text: string, open: () => void) => void): void {
  let known = -1;
  on('approvals', paintWaiting);
  on('approvals-live', (n) => {
    void loadApprovals().catch(() => null);
    const newest = known >= 0 && n > known;
    known = n;
    if (newest && state.page !== 'approvals') notice(tn(n, '{n} change waits for your approval', '{n} changes wait for your approval'), () => openReview());
  });
  loadApprovals().then(
    (l) => (known = l.waiting.length),
    () => null,
  );
}
