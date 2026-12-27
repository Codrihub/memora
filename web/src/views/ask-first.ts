// The second tab of Approvals: for each agent, whether what it wants to change is refused,
// waits for the owner or goes through. The same setting as the level on the agent's Access page.

import { avatarHTML } from '../control/agents';
import { apiGet, updateKeyPermissions } from '../api';
import { attr, esc, useStyles } from '../dom';
import { t, tn } from '../i18n';
import { toast } from '../toast';
import type { KeyPermissionsUpdate, LogsResult } from '../types';
import { MNEMO } from '../assistant/api';
import { fromLog } from '../control/feed';
import { levelOf, levelText } from '../control/perms';
import { problemOf } from '../control/sentence';
import { whileVisible } from '../control/ui';
import { toolRisk } from './tools';
import { agentsHref, appFor, data, loadAgents, nameOf, onAgentsData, permsOf, wireAgentLinks, type KeyRowFull } from './agents-data';

type Choice = 'read' | 'ask' | 'write';

const CHOICES: [Choice, string][] = [
  ['read', t('Refused')],
  ['ask', t('Waits for you')],
  ['write', t('Goes through')],
];

const CSS = `
.pr-tip{display:flex;align-items:center;gap:16px;margin:0 0 16px;padding:14px 18px;border:1px solid var(--line);border-radius:14px;font-size:14px;line-height:1.5;color:var(--fg)}
.pr-tip span{flex:1;min-width:0}
.pr-tip .btn{flex:none}
.pr-list{margin:0;padding:0;list-style:none;border:1px solid var(--line);border-radius:16px;background:var(--surface-1);overflow:hidden}
.pr-row{display:flex;align-items:center;gap:14px;min-height:76px;padding:14px 20px}
.pr-row+.pr-row{border-top:1px solid var(--line)}
.pr-row.off .pr-t{opacity:.55}
.pr-t{flex:1;min-width:0;line-height:1.4}
.pr-t b{display:block;font-size:14.5px;font-weight:600;color:var(--fg);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.pr-t small{display:block;font-size:13px;color:var(--muted)}
.pr-t em{font-style:normal;color:var(--warn)}
.pr-seg{flex:none;display:grid;grid-template-columns:repeat(3,minmax(104px,auto));gap:2px;padding:3px;border-radius:11px;background:var(--seg-track)}
.pr-seg button{height:34px;padding:0 14px;border-radius:9px;font-size:13px;font-weight:550;color:var(--muted);white-space:nowrap;transition:background .15s,color .15s}
.pr-seg button:hover{color:var(--fg)}
.pr-seg button[aria-checked=true]{background:var(--seg-thumb);color:var(--fg)}
.pr-seg button:focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
.pr-fix{flex:none;font-size:13.5px;color:var(--muted)}
.pr-fix a{margin-inline-start:10px;color:var(--fg);font-weight:550;text-decoration:underline;text-underline-offset:3px;text-decoration-color:var(--line-strong)}
.pr-note{margin:14px 4px 0;font-size:13px;line-height:1.55;color:var(--muted)}
.pr-none{padding:40px 20px;text-align:center;font-size:14px;color:var(--muted)}
@media (max-width:760px){
  .pr-tip{flex-direction:column;align-items:stretch}
  .pr-row{flex-wrap:wrap;padding:14px 16px}
  .pr-t{flex-basis:calc(100% - 60px)}
  .pr-seg{flex:1 1 100%;grid-template-columns:repeat(3,minmax(0,1fr))}
  .pr-seg button{height:42px;padding:0 4px;overflow:hidden;text-overflow:ellipsis}
}
`;

/** Changes refused in the last 7 days, by agent. */
let refused = new Map<string, number>();

/** Whether the choice fits this agent: it works from AI apps and does not manage Memora. */
const choosable = (k: KeyRowFull): boolean => {
  const p = permsOf(k);
  return p.scopes.includes('mcp') && !p.scopes.includes('admin');
};

function rowHTML(k: KeyRowFull): string {
  const p = permsOf(k);
  const level = levelOf(p);
  const n = refused.get(k.id) || 0;
  const about = [appFor(k).label || t('App not set'), n && level === 'read' ? `<em>${tn(n, '{n} change refused in 7 days', '{n} changes refused in 7 days')}</em>` : ''].filter(Boolean).join(' · ');
  const end = choosable(k)
    ? `<div class="pr-seg" role="radiogroup" aria-label="${attr(nameOf(k))}">${CHOICES.map(
        ([v, label]) => `<button type="button" role="radio" data-set="${v}" aria-checked="${level === v}" title="${attr(levelText(v))}">${label}</button>`,
      ).join('')}</div>`
    : `<span class="pr-fix">${esc(levelText(level, true))}<a href="${attr(agentsHref(k.id + '/access'))}" data-nav="${attr(k.id + '/access')}">${t('Edit')}</a></span>`;
  return `<li class="pr-row${k.enabled === false ? ' off' : ''}" data-id="${attr(k.id)}">${avatarHTML(nameOf(k), 36, '', k.id)}<span class="pr-t"><b>${esc(nameOf(k))}</b><small>${about}</small></span>${end}</li>`;
}

/** What to send for a choice; the rest of what the agent may do stays as it is. */
function update(k: KeyRowFull, v: Choice): KeyPermissionsUpdate {
  const p = permsOf(k);
  // A tool list that could never change anything would make the choice a lie.
  const tools = v !== 'read' && Array.isArray(p.tools) && !p.tools.some((n) => toolRisk({ name: n }) !== 'read') ? { tools: '*' as const } : {};
  if (v === 'ask') return { id: k.id, ask_first: true, ...tools };
  const scopes = p.scopes.filter((s) => s !== 'write');
  return { id: k.id, scopes: v === 'write' ? [...scopes, 'write'] : scopes, ...tools };
}

async function choose(keys: KeyRowFull[], v: Choice): Promise<void> {
  try {
    for (const k of keys) await updateKeyPermissions(update(k, v));
    toast(t('Saved'), 'ok');
  } catch (e) {
    toast((e as Error).message, 'err');
  }
  await loadAgents(true);
}

export function renderAskFirst(view: HTMLElement, host: HTMLElement): void {
  useStyles('ask_first-css', CSS);
  const paint = (): void => {
    if (!host.isConnected) return;
    if (!data.loaded) {
      host.innerHTML = `<p class="pr-none">${t('Loading…')}</p>`;
      return;
    }
    const readers = data.keys.filter((k) => k.enabled !== false && choosable(k) && levelOf(permsOf(k)) === 'read');
    // The ones whose changes were refused come first: they are what this choice is for.
    const rows = [...data.keys].sort((a, b) => Number(choosable(b)) - Number(choosable(a)) || (refused.get(b.id) || 0) - (refused.get(a.id) || 0) || nameOf(a).localeCompare(nameOf(b)));
    host.innerHTML = `${
      readers.length
        ? `<div class="pr-tip"><span>${tn(readers.length, '{n} agent can only read, so what it wants to change is refused.', '{n} agents can only read, so what they want to change is refused.')}</span><button type="button" class="btn primary" data-all>${t('Let them ask first')}</button></div>`
        : ''
    }${rows.length ? `<ul class="pr-list">${rows.map(rowHTML).join('')}</ul>` : `<p class="pr-none">${t('No agents yet')}</p>`}
      <p class="pr-note">${t('{mnemo} asks you in the chat. For a schedule, you choose this on the schedule itself.', { mnemo: MNEMO })}</p>`;
    wireAgentLinks(host);
    host.querySelector<HTMLElement>('[data-all]')?.addEventListener('click', () => void choose(readers, 'ask'));
    host.querySelectorAll<HTMLElement>('.pr-row').forEach((row) => {
      const k = data.keys.find((x) => x.id === row.dataset.id)!;
      const buttons = Array.from(row.querySelectorAll<HTMLButtonElement>('[data-set]'));
      buttons.forEach((b, i) => {
        b.tabIndex = b.getAttribute('aria-checked') === 'true' ? 0 : -1;
        b.onclick = () => {
          if (b.getAttribute('aria-checked') === 'true') return;
          buttons.forEach((x) => x.setAttribute('aria-checked', String(x === b)));
          void choose([k], b.dataset.set as Choice);
        };
        b.onkeydown = (e) => {
          const step = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
          if (!step) return;
          e.preventDefault();
          buttons[(i + step + buttons.length) % buttons.length].focus();
        };
      });
    });
  };
  paint();
  whileVisible(view, () => onAgentsData(paint));
  void loadAgents(true);
  void apiGet<LogsResult>('/api/logs?range=7d&limit=5000')
    .then((r) => {
      refused = new Map();
      for (const x of (r.events || []).map(fromLog)) {
        const id = x.raw.actor_id;
        if (typeof id !== 'string' || problemOf(x) !== 'refused' || toolRisk({ name: x.action }) === 'read') continue;
        refused.set(id, (refused.get(id) || 0) + 1);
      }
      paint();
    })
    .catch(() => undefined);
}
