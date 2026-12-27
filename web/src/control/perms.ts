// What an agent may do (scopes and callable tools); contract: docs/contracts/tools-permissions.md.

import { t, tn } from '../i18n';
import { apiGet, fetchTools } from '../api';
import { attr, esc, useStyles } from '../dom';
import { categoryDesc, categoryLabel, groupTools, riskChip, TOOL_ROW_CSS, findTools, toolRisk, toolTitle } from '../views/tools';
import { checkboxHTML, radioCardHTML, useFormStyles, wireRadios } from '../ui/forms';
import { dropMix, MIX_NAMES, mixLabel, mixOf, mixPerms, samePerms, toggleMix, type ToolPreset } from './preset-mix';
import type { KeyPermissionsUpdate, KeyScope, ToolAccess, ToolInfo } from '../types';

export interface Permissions {
  scopes: KeyScope[];
  tools: ToolAccess;
  /** Its changes wait for the owner's approval (then it holds no `write` scope). */
  ask_first?: boolean;
}

/** Everything except admin: the default for new keys and keys without scopes. */
const DEFAULT_SCOPES: KeyScope[] = ['mcp', 'read', 'write'];

const I = (d: string): string => `<svg class="cc-i" viewBox="0 0 24 24" aria-hidden="true">${d}</svg>`;

export const SCOPES: { id: KeyScope; label: string; short: string; hint: string; icon: string }[] = [
  {
    id: 'mcp',
    label: t('Connect from AI apps'),
    short: t('AI apps'),
    hint: t("Lets the app use Memora's tools (MCP), limited by the tool list below. Every AI app needs this."),
    icon: I('<path d="M9 3v5M15 3v5M6 8h12v3a6 6 0 0 1-12 0zM12 17v4"/>'),
  },
  {
    id: 'read',
    label: t('Read notes from scripts'),
    short: t('Scripts'),
    hint: t('Plain HTTP API requests that read notes, outside the AI tools.'),
    icon: I('<path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z"/><circle cx="12" cy="12" r="2.8"/>'),
  },
  {
    id: 'write',
    label: t('Change notes'),
    short: t('Changes'),
    hint: t('Create, edit, move and delete notes, with the AI tools and the HTTP API. Without it every change is refused.'),
    icon: I('<path d="M4 20h4L19 9l-4-4L4 16z"/><path d="m13.5 6.5 4 4"/>'),
  },
  {
    id: 'admin',
    label: t('Manage Memora'),
    short: t('Manage'),
    hint: t("Switch tools on or off for everyone and change any agent's key and access, its own included."),
    icon: I('<path d="M12 3 4.5 6v6c0 4.5 3.2 7.6 7.5 9 4.3-1.4 7.5-4.5 7.5-9V6z"/><path d="M12 8v5M12 16h.01"/>'),
  },
];

/** What an agent can really do, from its scopes (the server refuses every change without `write`). */
export type Level = 'read' | 'ask' | 'write' | 'full' | 'none';

const LEVELS: { id: Exclude<Level, 'none'>; label: string; desc: string; scopes: KeyScope[] }[] = [
  { id: 'read', label: t('Can only read'), desc: t('Searches and reads notes. Any change it tries is refused.'), scopes: ['mcp', 'read'] },
  {
    id: 'ask',
    label: t('Asks first'),
    desc: t('Searches and reads notes. What it wants to change waits until you approve or reject it.'),
    scopes: ['mcp', 'read'],
  },
  {
    id: 'write',
    label: t('Can read and change'),
    desc: t('Searches, reads and saves notes. It cannot manage Memora or other agents.'),
    scopes: ['mcp', 'read', 'write'],
  },
  {
    id: 'full',
    label: t('Full control'),
    desc: t('Everything, plus switching tools off for everyone and managing other agents. Only for automation you fully trust.'),
    scopes: ['mcp', 'read', 'write', 'admin'],
  },
];

const LEVEL_LABEL: Record<Level, string> = {
  read: t('Can only read'),
  ask: t('Asks first'),
  write: t('Can read and change'),
  full: t('Full control'),
  none: t('No access'),
};

/** The level permissions amount to (the same rule as the server's `access` field). */
export function levelOf({ scopes, ask_first }: Permissions): Level {
  if (scopes.includes('admin')) return 'full';
  if (scopes.includes('write')) return 'write';
  if (ask_first && scopes.includes('mcp')) return 'ask';
  if (scopes.includes('mcp') || scopes.includes('read')) return 'read';
  return 'none';
}

/** What a level means in a sentence, or its short name. */
export function levelText(id: Level, short = false): string {
  return (!short && LEVELS.find((l) => l.id === id)?.desc) || LEVEL_LABEL[id];
}

let catalog: ToolInfo[] | null = null;

/** The tool catalog, cached for the session; null when the server has none. */
export async function loadCatalog(force = false): Promise<ToolInfo[] | null> {
  if (catalog && !force) return catalog;
  try {
    catalog = await fetchTools();
  } catch {
    catalog = null;
  }
  return catalog;
}

/** The last loaded catalog, without a request. */
export function cachedCatalog(): ToolInfo[] | null {
  return catalog;
}

export function scopesOf(k: { scopes?: string[] }): KeyScope[] {
  if (!k.scopes) return [...DEFAULT_SCOPES];
  return SCOPES.map((s) => s.id).filter((id) => k.scopes!.includes(id));
}

export function toolsOf(k: { tools?: ToolAccess }): ToolAccess {
  return Array.isArray(k.tools) ? k.tools : '*';
}

function readOnlyTools(tools: ToolInfo[]): string[] {
  return tools
    .filter((t) => toolRisk(t) === 'read')
    .map((t) => t.name)
    .sort();
}

/** A ready-made tool list from the server (`GET /api/keys/presets`). */
type KeyPreset = ToolPreset & { scopes: KeyScope[] };

/** The ready-made lists that combine, by server name (`full` is "All tools"). */
const MIX_TEXT: Record<string, { label: () => string; desc: () => string }> = {
  reader: { label: () => t('Reader'), desc: () => t('Reads only') },
  notes: { label: () => t('Notes'), desc: () => t('Reads and edits notes and boards') },
  kanban: { label: () => t('Boards'), desc: () => t('Reads notes, works on board cards') },
};

/** A list's label: "Reader", "Notes", "Boards". */
function mixName(name: string): string {
  return MIX_TEXT[name]?.label() || name;
}

let presetsLoad: Promise<KeyPreset[]> | null = null;
let presetsGot: KeyPreset[] | null = null;

/** The server's combinable lists, fetched once per page; an empty list when they cannot be read. */
export function loadPresets(): Promise<KeyPreset[]> {
  presetsLoad ??= apiGet<{ presets?: KeyPreset[] }>('/api/keys/presets')
    .then((r) => {
      presetsGot = (r.presets || []).filter((p) => MIX_NAMES.includes(p.name) && Array.isArray(p.tools));
      return presetsGot;
    })
    .catch(() => {
      presetsLoad = null;
      return [];
    });
  return presetsLoad;
}

/** The lists once loaded, without a request; null before. */
function cachedPresets(): KeyPreset[] | null {
  return presetsGot;
}

/** The chosen lists together as permissions, or null when none is chosen. */
function mixToPerms(defs: readonly KeyPreset[], chosen: readonly string[]): Permissions | null {
  const m = mixPerms(defs, chosen);
  return m ? { scopes: m.scopes as KeyScope[], tools: m.tools } : null;
}

const MIX_CSS = `
.pm-mixs{border:1px solid var(--line);border-radius:var(--r);overflow:hidden;min-width:0}
.pm-mc{display:flex;align-items:flex-start;gap:12px;width:100%;padding:13px 16px;min-width:0;text-align:left;color:var(--fg);background:transparent;transition:background .15s}
.pm-mc+.pm-mc{border-top:1px solid var(--line)}
.pm-mc:hover{background:var(--hover)}
.pm-mc:focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
.pm-mc .ck{display:grid;place-items:center;flex:none;width:18px;height:18px;margin-top:1px;border-radius:6px;border:1.5px solid var(--line-strong);
  color:var(--on-accent)}
.pm-mc .ck .cc-i{width:12px;height:12px;stroke-width:3;opacity:0}
.pm-mc[aria-pressed=true]{background:var(--accent-soft)}
.pm-mc[aria-pressed=true] .ck{background:var(--accent);border-color:var(--accent)}
.pm-mc[aria-pressed=true] .ck .cc-i{opacity:1}
.pm-mc .tx{flex:1;min-width:0}
.pm-mc b{display:block;font-size:13.5px;font-weight:640}
.pm-mc small{display:block;margin-top:3px;font-size:12.5px;line-height:1.45;color:var(--muted)}
.pm-mc[hidden]{display:none}
@media (prefers-reduced-motion:reduce){.pm-mc{transition:none}}
`;

const TICK = '<svg class="cc-i" viewBox="0 0 24 24" aria-hidden="true"><path d="M5 12.5 10 17l9-10"/></svg>';

/** The Reader / Notes / Boards toggle buttons; `describedBy` names the line that explains them. */
function mixChipsHTML(chosen: readonly string[], labelledBy: string, describedBy: string): string {
  useStyles('pm-mix-css', MIX_CSS);
  return `<div class="pm-mixs" role="group" aria-labelledby="${labelledBy}" aria-describedby="${describedBy}">${MIX_NAMES.map(
    (n) =>
      `<button type="button" class="pm-mc" data-mix="${n}" aria-pressed="${chosen.includes(n)}"><span class="ck" aria-hidden="true">${TICK}</span><span class="tx"><b>${esc(
        MIX_TEXT[n].label(),
      )}</b><small>${esc(MIX_TEXT[n].desc())}</small></span></button>`,
  ).join('')}</div>`;
}

/** Show which lists are on, and hide the ones the server does not offer. */
function paintMixChips(box: HTMLElement, chosen: readonly string[], defs: readonly KeyPreset[] | null): void {
  box.querySelectorAll<HTMLButtonElement>('[data-mix]').forEach((b) => {
    b.setAttribute('aria-pressed', String(chosen.includes(b.dataset.mix!)));
    if (defs) b.hidden = !defs.some((d) => d.name === b.dataset.mix);
  });
}

/** Click toggles a list; right click, Delete or Backspace takes it off. */
function wireMixChips(box: HTMLElement, get: () => string[], set: (next: string[], name: string) => void): void {
  box.querySelectorAll<HTMLButtonElement>('[data-mix]').forEach((b) => {
    const n = b.dataset.mix!;
    b.onclick = () => set(toggleMix(get(), n), n);
    b.oncontextmenu = (e) => {
      e.preventDefault();
      if (get().includes(n)) set(dropMix(get(), n), n);
    };
    b.onkeydown = (e) => {
      if (e.key !== 'Delete' && e.key !== 'Backspace') return;
      e.preventDefault();
      if (get().includes(n)) set(dropMix(get(), n), n);
    };
  });
}

/** The lists `p` amounts to; [] for every tool or a mix no lists give. */
function mixFromPerms(defs: readonly KeyPreset[], p: Permissions, tools?: ToolInfo[] | null): string[] {
  if (p.tools === '*') return [];
  return mixOf(defs, p, tools ? (n) => tools.some((x) => x.name === n) : undefined);
}

/** Permissions as `/api/keys/update` takes them: an agent that asks first has no scopes to send. */
export const permsUpdate = (p: Permissions): Omit<KeyPermissionsUpdate, 'id'> => ({
  tools: p.tools,
  ...(p.ask_first ? { ask_first: true } : { scopes: p.scopes }),
});

/** What a new agent may do until the owner picks something else. */
export const newAgentPerms = (): Permissions => ({ scopes: [...DEFAULT_SCOPES], tools: '*' });

interface PermSummary {
  id: Level;
  level: string;
  /** A short note when the level is narrowed ("Only 12 chosen tools"), else ''. */
  tools: string;
  tone: '' | 'warn' | 'none';
}

export function summarize(p: Permissions, _total?: number | null): PermSummary {
  const id = levelOf(p);
  if (id === 'none') return { id, level: LEVEL_LABEL.none, tools: t('Everything is refused'), tone: 'none' };
  const mcp = p.scopes.includes('mcp');
  let tools = '';
  let tone: PermSummary['tone'] = id === 'full' ? 'warn' : '';
  if (!mcp) tools = t('Not from AI apps');
  else if (Array.isArray(p.tools)) {
    if (!p.tools.length) {
      tools = t('No tools allowed');
      tone = 'none';
    } else if (!(id === 'read' && p.tools.every((n) => toolRisk({ name: n }) === 'read'))) {
      // A read-only agent limited to reading tools is no narrower than its level says.
      tools = tn(p.tools.length, 'Only {n} chosen tool', 'Only {n} chosen tools');
    }
  }
  return { id, level: LEVEL_LABEL[id], tools, tone };
}

export function summaryText(p: Permissions, total?: number | null): string {
  const s = summarize(p, total);
  return s.tools ? `${s.level} · ${s.tools}` : s.level;
}

/** What an agent can do, as one plain sentence. */
export function accessSentence(p: Permissions): string {
  const s = summarize(p);
  const base =
    s.id === 'full'
      ? t('It has full control: it reads and changes notes, and can manage Memora and other agents')
      : s.id === 'write'
        ? t('It can search, read and save your notes')
        : s.id === 'ask'
          ? t('It can search and read your notes; its changes wait for your approval')
        : s.id === 'read'
          ? t('It can search and read your notes, but not change them')
          : t('It cannot do anything yet');
  return s.tools && s.id !== 'none' ? t('{base} ({tools}).', { base, tools: s.tools.toLowerCase() }) : t('{base}.', { base });
}

/** The level card these scopes match, or null for a custom mix (no AI apps, or manage without change). */
function cardLevel(scopes: ReadonlySet<KeyScope>, ask_first: boolean): Exclude<Level, 'none'> | null {
  if (!scopes.has('mcp')) return null;
  if (scopes.has('admin')) return scopes.has('write') ? 'full' : null;
  if (scopes.has('write')) return 'write';
  return ask_first ? 'ask' : 'read';
}

/** A plain sentence for the editor's live summary. */
function sentence(p: Permissions, total: number): string {
  if (!p.scopes.length) return t('Nothing is allowed. Turn something on, or pause the agent instead.');
  const write = p.scopes.includes('write');
  const parts: string[] = [];
  if (p.scopes.includes('mcp')) {
    const which = p.tools === '*' ? t('every tool') : p.tools.length ? t('{n} of {total} tools', { n: p.tools.length, total: total || p.tools.length }) : '';
    parts.push(
      !which
        ? t('connect from an AI app but use no tools')
        : write
          ? t('use {which} from an AI app, including ones that change notes', { which })
          : t('use {which} from an AI app to search and read; every change is refused', { which }),
    );
  }
  if (p.scopes.includes('read') && write) parts.push(t('read and change notes from scripts'));
  else if (p.scopes.includes('read')) parts.push(t('read notes from scripts'));
  else if (write && !p.scopes.includes('mcp')) parts.push(t('change notes from scripts'));
  if (p.scopes.includes('admin')) parts.push(t('manage Memora and other agents'));
  if (!parts.length) return t('It can change notes, but nothing lets it connect.');
  const last = parts.pop()!;
  return t('It can {list}.', { list: parts.length ? t('{list} and {last}', { list: parts.join(', '), last }) : last });
}

const PERMS_CSS = `
.pm{min-width:0}
.pm-sum{display:flex;gap:12px;align-items:flex-start;padding:14px 16px;border-radius:var(--r);margin:0 0 24px;
  background:var(--surface-2)}
.pm-sum .ic{display:grid;place-items:center;width:24px;height:24px;flex:none;color:var(--accent)}
.pm-sum.warn .ic{color:var(--warn)}
.pm-sum.none .ic{color:var(--danger)}
.pm-sum .tx{flex:1;min-width:0}
.pm-sum b{display:block;font-size:15px;font-weight:650}
.pm-sum small{display:block;margin-top:2px;font-size:12.5px;line-height:1.5;color:var(--muted)}
.pm-sec{margin:0 0 24px}
.pm-sec>h3{margin:0 0 4px;font-size:15px;font-weight:650}
.pm-sec>p{margin:0 0 12px;font-size:13px;color:var(--muted);line-height:1.5}
.pm-caps{border:1px solid var(--line);border-radius:var(--r);overflow:hidden}
.pm-cap{display:flex;align-items:center;gap:12px;padding:12px 16px;border-top:1px solid var(--line);min-width:0}
.pm-cap:first-child{border-top:0}
.pm-cap .ic{display:grid;place-items:center;width:32px;height:32px;border-radius:var(--r-sm);flex:none;background:var(--surface-2);color:var(--muted)}
.pm-cap .tx{flex:1;min-width:0}
.pm-cap b{display:block;font-size:14px;font-weight:600}
.pm-cap small{display:block;margin-top:2px;font-size:12.5px;color:var(--muted);line-height:1.45}
.pm-cap.on .ic{color:var(--accent);background:var(--accent-soft)}
.pm-cap.admin.on .ic{color:var(--warn);background:var(--warn-soft)}
.pm-warn{margin:8px 0 0;font-size:12.5px;line-height:1.5;padding:10px 12px;border-radius:var(--r-sm);
  background:var(--warn-soft)}
.pm-dim .pm-mode,.pm-dim .pm-pick,.pm-dim .pm-pre{opacity:.5}
.pm-pre{display:flex;flex-direction:column;gap:8px;margin:0 0 14px}
.pm-pre>span{font-size:15px;font-weight:650}
.pm-lv~.pm-pre{margin:24px 0 0}
.pm-pre>small{font-size:12.5px;line-height:1.5;color:var(--muted)}
.pm-mode{margin:0 0 12px}
.pm-pick{border:1px solid var(--line);border-radius:var(--r);min-width:0}
.pm-ph{position:sticky;top:0;z-index:2;display:flex;flex-direction:column;gap:10px;padding:12px;border-bottom:1px solid var(--line);
  background:var(--surface-1);border-radius:var(--r) var(--r) 0 0}
.pm-q{position:relative}
.pm-q svg{position:absolute;left:12px;top:50%;width:15px;height:15px;margin-top:-7.5px;color:var(--muted);pointer-events:none}
.pm-q .ui-input{padding-left:36px;height:40px}
.pm-bar{display:flex;align-items:center;gap:6px;flex-wrap:wrap}
.pm-cnt{flex:1;min-width:0;font-size:12.5px;color:var(--muted);font-variant-numeric:tabular-nums}
.pm-cnt b{color:var(--fg)}
.pm-chip{height:28px;padding:0 12px;border-radius:99px;font-size:12.5px;font-weight:600;color:var(--text-2);border:1px solid var(--line-strong);
  background:transparent;white-space:nowrap}
.pm-chip:hover{background:var(--hover);color:var(--fg)}
.pm-chip:focus-visible{box-shadow:0 0 0 3px var(--accent-soft);border-color:var(--accent-line);border-radius:99px}
.pm-cat{border-top:1px solid var(--line)}
.pm-cat:first-child{border-top:0}
.pm-cat-h{display:flex;align-items:center;gap:8px;padding:6px 10px 6px 6px;min-height:54px}
.pm-tg{display:flex;align-items:center;gap:10px;flex:1;min-width:0;padding:6px;border-radius:var(--r-xs);text-align:left}
.pm-tg:hover{background:var(--hover)}
.pm-tg .chev{width:16px;height:16px;color:var(--muted);transition:transform .18s var(--ease)}
.pm-tg[aria-expanded=true] .chev{transform:rotate(90deg)}
.pm-tg .t{flex:1;min-width:0}
.pm-tg b{display:block;font-size:14px;font-weight:600}
.pm-tg small{display:block;font-size:12px;color:var(--muted);line-height:1.4;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.pm-n{font-size:12px;font-weight:620;color:var(--muted);font-variant-numeric:tabular-nums;white-space:nowrap}
.pm-n.all{color:var(--accent)}
.pm-mini{height:26px;padding:0 8px;border-radius:var(--r-xs);font-size:12px;font-weight:620;color:var(--muted)}
.pm-mini:hover{background:var(--hover);color:var(--fg)}
.pm-cat-b{padding:0 6px 6px}
.pm-tool{display:flex;align-items:flex-start;gap:12px;padding:10px 10px 10px 14px;border-radius:var(--r-xs);cursor:pointer;min-width:0}
.pm-tool:hover{background:var(--hover)}
.pm-tool .ui-cb{margin-top:1px}
.pm-tool .tx{flex:1;min-width:0}
.pm-tool .nm{display:flex;align-items:baseline;gap:8px;min-width:0;font-size:13px;font-weight:600}
.pm-tool .nm .tl-code{font-weight:400}
.pm-tool .ds{font-size:12px;color:var(--muted);line-height:1.45;margin-top:2px}
.pm-tool .rk{flex:none}
.pm-tool .offall{display:block;margin-top:4px;font-size:12px;font-weight:500;color:var(--warn)}
.pm-tool.gone :is(.ui-cb,.nm,.ds,.rk){opacity:.45}
.pm-empty{margin:0;padding:22px 12px;text-align:center;color:var(--muted);font-size:12.5px}
/* One list in one frame, a line between the rows, like the switches below it. */
.pm :is(.pm-lv,.pm-mode){display:block;border:1px solid var(--line);border-radius:var(--r);overflow:hidden}
.pm :is(.pm-lv,.pm-mode) .ui-rc{border:0;border-radius:0;padding:13px 16px}
.pm :is(.pm-lv,.pm-mode) .ui-rc+.ui-rc{border-top:1px solid var(--line)}
.pm :is(.pm-lv,.pm-mode) .ui-rc:focus-visible{outline:2px solid var(--accent);outline-offset:-2px;box-shadow:none}
.pm-mix{margin:10px 0 0;font-size:12.5px;line-height:1.5;color:var(--muted)}
.pm-sec .pm-warn{margin-top:10px}
.pm-adv{margin:0;border:1px solid var(--line);border-radius:var(--r)}
.pm-adv>summary{display:flex;align-items:center;gap:10px;padding:12px 16px;cursor:pointer;list-style:none;border-radius:var(--r)}
.pm-adv>summary::-webkit-details-marker{display:none}
.pm-adv>summary:hover{background:var(--hover)}
.pm-adv>summary:focus-visible{outline:2px solid var(--accent);outline-offset:2px}
.pm-adv>summary .chev{width:16px;height:16px;color:var(--muted);transition:transform .18s var(--ease)}
.pm-adv[open]>summary .chev{transform:rotate(90deg)}
.pm-adv>summary span{font-size:14px;font-weight:600}
.pm-adv>summary small{display:block;font-size:12.5px;font-weight:500;color:var(--muted)}
.pm-adv-b{padding:16px;border-top:1px solid var(--line)}
.pm-adv-b>.pm-sec:last-child{margin-bottom:0}
@media (prefers-reduced-motion:reduce){.pm-adv>summary .chev{transition:none}}
@media (max-width:760px){
  .pm-q .ui-input{height:44px}
  .pm-tool .nm .tl-code{display:none}
  .pm-tg small{display:none}
  .pm-chip{height:32px}
  .pm-cnt{flex-basis:100%;margin-bottom:2px}
}
`;

const CHEV = '<svg class="cc-i chev" viewBox="0 0 24 24" aria-hidden="true"><path d="m9 6 6 6-6 6"/></svg>';
const SEARCH = '<svg class="cc-i" viewBox="0 0 24 24" aria-hidden="true"><circle cx="11" cy="11" r="6.5"/><path d="m16 16 4.5 4.5"/></svg>';
const SHIELD = '<svg class="cc-i" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3 4.5 6v6c0 4.5 3.2 7.6 7.5 9 4.3-1.4 7.5-4.5 7.5-9V6z"/></svg>';

export interface PermEditor {
  read: () => Permissions;
  /** What is picked in short: "Reader + Boards · Can read and change". */
  label: () => string;
  /** A reason the choice cannot be saved, or ''. */
  problem: () => string;
}

let editorSeq = 0;

/** What an agent may do, the same wherever it is made or managed: the levels, the ready-made lists,
 *  then the switches and the tool list under Advanced. */
export function permsHTML(initial: Permissions, tools: ToolInfo[] | null): string {
  useStyles('perms-css', PERMS_CSS + TOOL_ROW_CSS);
  useFormStyles();
  const u = 'pm' + ++editorSeq;
  const all = initial.tools === '*' || !tools;
  const selected = new Set<string>(Array.isArray(initial.tools) ? initial.tools : (tools || []).map((t) => t.name));
  const caps = SCOPES.map(
    (s) => `<div class="pm-cap${s.id === 'admin' ? ' admin' : ''}" data-cap="${s.id}"><span class="ic">${s.icon}</span>
      <span class="tx"><b id="${u}-s-${s.id}">${esc(s.label)}</b><small id="${u}-sd-${s.id}">${esc(s.hint)}</small></span>
      <button type="button" class="cc-sw${s.id === 'admin' ? ' warn' : ''}" role="switch" data-scope="${s.id}" aria-checked="${initial.scopes.includes(
        s.id,
      )}" aria-labelledby="${u}-s-${s.id}" aria-describedby="${u}-sd-${s.id}"><i></i></button></div>`,
  ).join('');
  const cats = tools
    ? groupTools([...tools])
        .map(
          ([cat, items]) => `<section class="pm-cat" data-cat="${attr(cat)}"><div class="pm-cat-h">
          <button type="button" class="pm-tg" aria-expanded="false" aria-controls="${u}-c-${attr(cat)}">${CHEV}<span class="t"><b>${esc(
            categoryLabel(cat),
          )}</b><small>${esc(categoryDesc(cat))}</small></span></button>
          <span class="pm-n" data-cnt></span>
          <button type="button" class="pm-mini" data-catset="1" aria-label="${attr(t('Allow all {category} tools', { category: categoryLabel(cat) }))}">${t('All')}</button>
          <button type="button" class="pm-mini" data-catset="0" aria-label="${attr(t('Allow no {category} tools', { category: categoryLabel(cat) }))}">${t('None')}</button></div>
          <div class="pm-cat-b" id="${u}-c-${attr(cat)}" hidden>${items
            .map(
              (tl) => `<div class="pm-tool${tl.enabled ? '' : ' gone'}" data-tool="${attr(tl.name)}">${checkboxHTML(
                selected.has(tl.name),
                ` data-t="${attr(tl.name)}" aria-labelledby="${u}-t-${attr(tl.name)}"`,
              )}<span class="tx"><span class="nm"><span id="${u}-t-${attr(tl.name)}">${esc(toolTitle(tl.name))}</span><code class="tl-code">${esc(
                tl.name,
              )}</code></span>${tl.description ? `<span class="ds">${esc(tl.description)}</span>` : ''}${
                tl.enabled ? '' : `<span class="offall">${t('Off for everyone on the Tools page: right now it does not exist for any agent.')}</span>`
              }</span><span class="rk">${riskChip(toolRisk(tl))}</span></div>`,
            )
            .join('')}</div></section>`,
        )
        .join('')
    : '';
  const warn = `<div class="pm-warn" data-admin-warn role="alert" hidden><b>${t('Careful:')}</b> ${t('with this on, the agent can turn tools back on, widen its own permissions and make or delete other agents. Only for automation you fully trust.')}</div>`;
  const lv = cardLevel(new Set(initial.scopes), !!initial.ask_first);
  const lists = tools
    ? `<div class="pm-pre" data-presets hidden><span id="${u}-pre">${t('Ready-made lists')}</span>
        <small id="${u}-pred">${t('Pick one or more: their tools add up, and all three together give All tools.')} ${t(
          'Click again, right-click or press Delete to remove one.',
        )}</small>
        ${mixChipsHTML([], `${u}-pre`, `${u}-pred`)}</div>`
    : '';
  // The ready-made lists sit right under the levels: in Advanced nobody finds them.
  const levels = `<section class="pm-sec"><h3>${t('What it may do')}</h3><p>${t('Pick one. You can change it any time.')}</p>
      <div class="ui-rcs pm-lv" role="radiogroup" aria-label="${t('Access level')}">${LEVELS.map((l) =>
        radioCardHTML(l.id, l.id === lv, esc(l.label), esc(l.desc), l.id === 'write' ? t('Recommended') : ''),
      ).join('')}</div>
      <p class="pm-mix" data-mix hidden>${t('Its permissions are a custom mix. Pick a level to replace them, or fine-tune them under Advanced.')}</p>${warn}${lists}</section>
    <details class="pm-adv"><summary>${CHEV}<span>${t('Advanced')}<small>${t('Switches and the tool list')}</small></span></summary><div class="pm-adv-b">`;
  return `<div class="pm">
    <div class="pm-sum" data-sum role="status" aria-live="polite"><span class="ic">${SHIELD}</span><span class="tx"><b></b><small></small></span></div>${levels}
    <section class="pm-sec"><h3>${t('Switches')}</h3><p>${t('Turn on only what the app needs. You can change this any time.')}</p>
      <div class="pm-caps">${caps}</div>
    </section>
    <section class="pm-sec" data-tools><h3>${t('Which tools it may call')}</h3><p data-mcp-note></p>
      <div class="ui-rcs pm-mode" role="radiogroup" aria-label="${t('Tool access')}">
        ${radioCardHTML('all', all, t('All tools'), t('Every tool that is on for the server, including new ones.'))}
        ${radioCardHTML(
          'some',
          !all,
          t('Only the ones I pick'),
          tools ? t('Tools added later stay blocked for this agent.') : t('The tool list could not be loaded right now.'),
          '',
          !tools,
        )}
      </div>
      <div class="pm-pick" data-pick${all ? ' hidden' : ''}>
        <div class="pm-ph"><label class="pm-q">${SEARCH}<span class="sr-only">${t('Search tools')}</span><input class="ui-input" type="search" data-q placeholder="${t('Search tools')}" autocomplete="off"></label>
          <div class="pm-bar"><span class="pm-cnt" data-count aria-live="polite"></span>
            <button type="button" class="pm-chip" data-quick="read">${t('Read-only tools')}</button>
            <button type="button" class="pm-chip" data-quick="all">${t('All')}</button>
            <button type="button" class="pm-chip" data-quick="none">${t('None')}</button></div></div>
        <div role="group" aria-label="${t('Tools')}">${cats}</div><p class="pm-empty" data-empty hidden>${t('No tool matches.')}</p>
      </div></section></div></details></div>`;
}

export function wirePerms(b: HTMLElement, initial: Permissions, tools: ToolInfo[] | null): PermEditor {
  const q = <T extends HTMLElement = HTMLElement>(sel: string): T => b.querySelector<T>(sel)!;
  const qa = <T extends HTMLElement = HTMLElement>(sel: string): T[] => Array.from(b.querySelectorAll<T>(sel));
  const selected = new Set<string>(Array.isArray(initial.tools) ? initial.tools : (tools || []).map((t) => t.name));
  const scopes = new Set<KeyScope>(initial.scopes);
  let ask_first = !!initial.ask_first;
  let mode: 'all' | 'some' = initial.tools === '*' || !tools ? 'all' : 'some';
  const has = (n: string): boolean => !tools || tools.some((x) => x.name === n);
  const gone = (tools || []).filter((x) => !x.enabled).length;
  let presets: KeyPreset[] = [];
  /** The lists pressed, and what was there before the first one. */
  let chosen: string[] = [];
  let before: Permissions | null = null;
  const namesOf = (cat: string): string[] => (tools || []).filter((t) => (t.category || 'other') === cat).map((t) => t.name);
  const read = (): Permissions => ({
    scopes: SCOPES.map((s) => s.id).filter((s) => scopes.has(s)),
    tools: mode === 'some' ? [...selected].filter((n) => !tools || tools.some((t) => t.name === n)).sort() : '*',
    ...(ask_first && cardLevel(scopes, true) === 'ask' ? { ask_first } : {}),
  });
  const refresh = (): void => {
    const p = read();
    const mcp = p.scopes.includes('mcp');
    qa('[data-scope]').forEach((sw) => {
      const on = scopes.has(sw.dataset.scope as KeyScope);
      sw.setAttribute('aria-checked', String(on));
      sw.closest('.pm-cap')?.classList.toggle('on', on);
    });
    q('[data-admin-warn]').hidden = !scopes.has('admin');
    const lvBox = b.querySelector<HTMLElement>('.pm-lv');
    if (lvBox) {
      const lv = cardLevel(scopes, ask_first);
      lvBox.querySelectorAll<HTMLElement>('.ui-rc').forEach((r) => {
        const on = r.dataset.v === lv;
        r.setAttribute('aria-checked', String(on));
        r.tabIndex = on || (!lv && r.dataset.v === 'write') ? 0 : -1;
      });
      q('[data-mix]').hidden = !!lv;
    }
    qa('.pm-mode .ui-rc').forEach((r) => {
      r.setAttribute('aria-checked', String(r.dataset.v === mode));
      r.tabIndex = r.dataset.v === mode ? 0 : -1;
    });
    q('[data-mcp-note]').textContent = mcp
      ? gone
        ? tn(gone, '{n} tool is off for everyone on the Tools page: no agent sees it, whatever you pick here.', '{n} tools are off for everyone on the Tools page: no agent sees them, whatever you pick here.')
        : t('A tool switched off for the whole server stays blocked, whatever you pick here.')
      : t('MCP is off above, so this only matters once you turn it on.');
    q('[data-tools]').classList.toggle('pm-dim', !mcp);
    q('[data-pick]').hidden = mode === 'all';
    // A list stays pressed only while the switches and the tool list still match it.
    if (chosen.length) {
      const m = mixPerms(presets, chosen);
      if (!m || !samePerms(m, p, has)) {
        chosen = [];
        before = null;
      }
    }
    const presetBox = b.querySelector<HTMLElement>('[data-presets]');
    if (presetBox) paintMixChips(presetBox, chosen, presets.length ? presets : null);
    const total = tools ? tools.length : 0;
    q('[data-count]').innerHTML = t('{n} of {total} picked', { n: `<b>${selected.size}</b>`, total });
    qa('[data-t]').forEach((cb) => cb.setAttribute('aria-checked', String(selected.has(cb.dataset.t!))));
    qa('.pm-cat').forEach((c) => {
      const names = namesOf(c.dataset.cat!);
      const n = names.filter((x) => selected.has(x)).length;
      const cnt = c.querySelector<HTMLElement>('[data-cnt]')!;
      cnt.textContent = `${n}/${names.length}`;
      cnt.classList.toggle('all', n === names.length && n > 0);
    });
    const s = summarize(p, total || null);
    const sum = q('[data-sum]');
    sum.className = 'pm-sum' + (s.tone ? ' ' + s.tone : '');
    sum.querySelector('b')!.textContent = s.tools ? `${s.level} · ${s.tools}` : s.level;
    sum.querySelector('small')!.textContent = lvBox ? accessSentence(p) : sentence(p, total);
  };
  qa('[data-scope]').forEach(
    (sw) =>
      (sw.onclick = () => {
        const id = sw.dataset.scope as KeyScope;
        if (scopes.has(id)) scopes.delete(id);
        else scopes.add(id);
        if (id === 'write' || id === 'admin') ask_first = false;
        refresh();
      }),
  );
  const lvBox = b.querySelector<HTMLElement>('.pm-lv');
  if (lvBox)
    wireRadios(lvBox, (v) => {
      // A level decides change and manage; whether it works from AI apps or scripts stays as it was.
      const keep: KeyScope[] = [...scopes].filter((x) => x === 'mcp' || x === 'read');
      scopes.clear();
      (keep.includes('mcp') ? keep : (['mcp', ...keep] as KeyScope[])).forEach((x) => scopes.add(x));
      ask_first = v === 'ask';
      // A level replaces a ready-made list, tools and all.
      if (chosen.length) {
        mode = 'all';
        chosen = [];
        before = null;
      }
      if (v === 'write' || v === 'full') scopes.add('write');
      if (v === 'full') scopes.add('admin');
      // A tool list that could never change anything would make the level a lie.
      if (v !== 'read' && mode === 'some' && ![...selected].some((n) => toolRisk({ name: n }) !== 'read')) mode = 'all';
      refresh();
    });
  wireRadios(q('.pm-mode'), (v) => {
    mode = v === 'some' ? 'some' : 'all';
    refresh();
  });
  qa('.pm-tool').forEach(
    (row) =>
      (row.onclick = () => {
        const n = row.dataset.tool!;
        if (selected.has(n)) selected.delete(n);
        else selected.add(n);
        refresh();
      }),
  );
  qa('.pm-tg').forEach(
    (t) =>
      (t.onclick = () => {
        const open = t.getAttribute('aria-expanded') !== 'true';
        t.setAttribute('aria-expanded', String(open));
        b.querySelector<HTMLElement>('#' + CSS.escape(t.getAttribute('aria-controls')!))!.hidden = !open;
      }),
  );
  qa('[data-catset]').forEach(
    (btn) =>
      (btn.onclick = () => {
        const on = btn.dataset.catset === '1';
        namesOf(btn.closest<HTMLElement>('.pm-cat')!.dataset.cat!).forEach((n) => (on ? selected.add(n) : selected.delete(n)));
        refresh();
      }),
  );
  // Ready-made lists from the server, combinable: the switches and the tool list follow their union.
  const presetBox = b.querySelector<HTMLElement>('[data-presets]');
  const apply = (p: Permissions): void => {
    scopes.clear();
    p.scopes.forEach((x) => scopes.add(x));
    if (p.tools === '*') mode = 'all';
    else {
      mode = 'some';
      selected.clear();
      p.tools.filter(has).forEach((n) => selected.add(n));
    }
  };
  if (presetBox && tools) {
    const show = (list: KeyPreset[]): void => {
      presets = list;
      presetBox.hidden = !presets.length;
      if (!chosen.length) chosen = mixFromPerms(presets, read(), tools);
      refresh();
    };
    const got = cachedPresets();
    if (got) show(got);
    else void loadPresets().then(show);
    wireMixChips(
      presetBox,
      () => chosen,
      (next) => {
        // The first list remembers what was there, so taking the last one off puts it back.
        if (!chosen.length && next.length) before = read();
        const m = mixToPerms(presets, next);
        if (m) apply(m);
        else if (before) {
          apply(before);
          before = null;
        }
        chosen = next;
        refresh();
      },
    );
  }
  qa('[data-quick]').forEach(
    (btn) =>
      (btn.onclick = () => {
        const k = btn.dataset.quick;
        selected.clear();
        if (k === 'all') (tools || []).forEach((t) => selected.add(t.name));
        if (k === 'read') readOnlyTools(tools || []).forEach((n) => selected.add(n));
        refresh();
      }),
  );
  const search = b.querySelector<HTMLInputElement>('[data-q]');
  if (search) {
    search.oninput = () => {
      const s = search.value.trim().toLowerCase();
      const found = new Set(findTools(tools || [], s).map((t) => t.name));
      let any = false;
      qa('.pm-cat').forEach((cat) => {
        let shown = 0;
        cat.querySelectorAll<HTMLElement>('.pm-tool').forEach((row) => {
          const ok = found.has(row.dataset.tool!);
          row.hidden = !ok;
          if (ok) shown++;
        });
        cat.hidden = !shown;
        if (shown) any = true;
        // While searching every matching group opens; clearing the search folds them again.
        const tg = cat.querySelector<HTMLElement>('.pm-tg')!;
        const open = !!s && shown > 0;
        tg.setAttribute('aria-expanded', String(open));
        cat.querySelector<HTMLElement>('.pm-cat-b')!.hidden = !open;
      });
      q('[data-empty]').hidden = any;
    };
    search.onkeydown = (e) => {
      if (e.key === 'Enter') e.preventDefault();
    };
  }
  refresh();
  return {
    read,
    label: () => (chosen.length ? `${mixLabel(chosen, mixName)} · ` : '') + summaryText(read()),
    problem: () => {
      const p = read();
      if (!p.scopes.length) return t('Turn on at least one thing it may do, or turn the agent off instead.');
      if (Array.isArray(p.tools) && !p.tools.length && p.scopes.includes('mcp')) return t('Pick at least one tool, or choose All tools.');
      return '';
    },
  };
}
