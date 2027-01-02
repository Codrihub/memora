// View router with real URLs (History API). Renderers register themselves, so this module imports no view.

import { requestSettingsSection } from './version';
import { $, $$ } from './dom';
import { clearPeek } from './peek';
import { allNotes, noteTitle, onNoteChange, state, type Page } from './state';
import { t } from './i18n';
import { navPage, railPage } from './ui/nav-model';
import {
  folderUrl,
  nodeUrl,
  notesUrl,
  parseNodesPath,
  resolveRoute,
  safeNodePath,
  viewOf,
  type NotesView,
  type Route,
  type RouteFinders,
  type RouteMissing,
} from './nodes-url';

type NavGroup = 'content' | 'system';

interface PageMeta {
  label: string;
  /** Longer title for the top bar. */
  title: string;
  /** One-line description (command palette, tooltips). */
  hint: string;
  icon: string;
  group: NavGroup;
  path: string;
}

/** Every page, in the sidebar's order; Alt+1..9 follow it (Overview, Notes, Boards, Tags, Brain…). */
export const PAGE_META: Record<Page, PageMeta> = {
  home: { label: t('Overview'), title: t('Overview'), hint: t('Your notes and agents at a glance'), icon: 'overview', group: 'system', path: '/overview' },
  vault: { label: t('Notes'), title: t('Notes'), hint: t('Browse, read and write your notes'), icon: 'note', group: 'content', path: '/nodes' },
  boards: { label: t('Boards'), title: t('Boards'), hint: t('Kanban boards: cards in lanes, for people and agents'), icon: 'kanban', group: 'content', path: '/boards' },
  tags: { label: t('Tags'), title: t('Tags'), hint: t('Every tag and its notes'), icon: 'tags', group: 'content', path: '/tags' },
  brain: { label: t('Brain'), title: t('Brain'), hint: t('Your memory as a living brain'), icon: 'brain', group: 'content', path: '/brain' },
  graph: { label: t('Graph'), title: t('Graph'), hint: t('Map of every link between notes'), icon: 'graph', group: 'content', path: '/brain?mode=graph' },
  canvas: { label: t('Canvas'), title: t('Canvas'), hint: t('Arrange notes on an open board'), icon: 'canvas', group: 'content', path: '/brain?mode=canvas' },
  logs: { label: t('Activity'), title: t('Activity'), hint: t('What your agents read and changed'), icon: 'activity', group: 'system', path: '/activity' },
  keys: { label: t('Agents'), title: t('Agents & API keys'), hint: t('Connect AI apps and choose what they may do'), icon: 'agents', group: 'system', path: '/agents' },
  tools: { label: t('Tools'), title: t('MCP tools'), hint: t('Turn agent tools on or off'), icon: 'tools', group: 'system', path: '/tools' },
  access: { label: t('Access rules'), title: t('Access rules'), hint: t('Which addresses may reach Memora'), icon: 'shield', group: 'system', path: '/access' },
  webhooks: { label: t('Webhooks'), title: t('Webhooks'), hint: t('Tell your phone or another app when something happens'), icon: 'webhook', group: 'system', path: '/webhooks' },
  settings: { label: t('Settings'), title: t('Settings'), hint: t('Account, appearance and preferences'), icon: 'settings', group: 'system', path: '/settings' },
  docs: { label: t('Documentation'), title: t('Documentation'), hint: t('Guides, agent instructions and reference'), icon: 'book', group: 'system', path: '/docs' },
  assistant: { label: 'Mnemo', title: 'Mnemo', hint: t('Your notes agent: ask, find, write and tidy'), icon: 'mnemo', group: 'content', path: '/mnemo' },
  trash: { label: t('Trash'), title: t('Trash'), hint: t('Deleted notes, ready to restore'), icon: 'trash', group: 'system', path: '/trash' },
  needs: { label: t('Needs you'), title: t('Needs you'), hint: t('Things only you can decide'), icon: 'hand', group: 'system', path: '/overview/needs' },
  outside: { label: t('New changes from outside Memora'), title: t('New changes from outside Memora'), hint: t('Made in the vault folder by hand or by another app, such as a sync tool. Mnemo and agents connected over MCP see this list too.'), icon: 'folder-in', group: 'content', path: '/outside' },
  pinned: { label: t('Pinned'), title: t('Pinned'), hint: t('Every note, board and folder you pinned'), icon: 'pin', group: 'content', path: '/pinned' },
  chats: { label: t('All chats'), title: t('All chats'), hint: t('Every chat with your notes agent'), icon: 'chat', group: 'content', path: '/mnemo/chats' },
  mnemolog: { label: t('{mnemo} activity', { mnemo: 'Mnemo' }), title: t('{mnemo} activity', { mnemo: 'Mnemo' }), hint: t('Everything it did, and who it was for'), icon: 'activity', group: 'system', path: '/mnemo/activity' },
  schedules: { label: t('Schedules'), title: t('Schedules'), hint: t('Mnemo on a schedule'), icon: 'routine', group: 'system', path: '/mnemo/schedules' },
  approvals: { label: t('Approvals'), title: t('Approvals'), hint: t('Changes that wait for your approval'), icon: 'review', group: 'system', path: '/agents/approvals' },
  relay: { label: t('Relay'), title: t('Relay'), hint: t('Requests agents sent each other'), icon: 'agents', group: 'system', path: '/agents/relay' },
};

export const PAGES = Object.keys(PAGE_META) as Page[];

export function isPage(v: unknown): v is Page {
  return typeof v === 'string' && Object.prototype.hasOwnProperty.call(PAGE_META, v);
}

export { folderUrl, nodeUrl, notesUrl, resolveRoute, safeNodePath };
export type { Route, RouteFinders, RouteMissing };

/** Where the Notes page is: the vault package answers (its folder and tab live there). */
let notesWhere: () => { folder: string; view: NotesView } = () => ({ folder: '', view: 'structure' });

export function bindNotesPlace(fn: () => { folder: string; view: NotesView }): void {
  notesWhere = fn;
}

/** The address of a note or folder that was asked for and is not there: the Notes page keeps it in
 *  the address bar while it shows "not found". Always a same-origin /node or /nodes path. */
let notesMissing: string | null = null;

export function setNotesMissing(href: string | null): void {
  notesMissing = href && /^\/nodes?(\/|$)/.test(href) && !href.startsWith('//') ? href : null;
}

const BY_PATH = new Map<string, Page>(PAGES.map((p) => [PAGE_META[p].path, p]));
// Aliases kept for old links and muscle memory.
BY_PATH.set('/vault', 'vault');
BY_PATH.set('/home', 'home');
// The welcome page opens over the Overview (views/welcome.ts).
BY_PATH.set('/welcome', 'home');
BY_PATH.set('/logs', 'logs');
BY_PATH.set('/keys', 'keys');
// Graph and canvas are modes of the brain (/brain?mode=graph); old paths still work.
BY_PATH.set('/graph', 'graph');
BY_PATH.set('/canvas', 'canvas');

const onPhone = (): boolean => typeof window !== 'undefined' && !!window.matchMedia?.('(max-width: 760px)').matches;

function brainMode(loc: Location): Page {
  const q = new URLSearchParams(loc.search);
  const m = q.get('mode');
  const note = q.get('note');
  mapNote = note ? safeNodePath(note) : null;
  return m === 'graph' || m === 'canvas' ? m : 'brain';
}

/** The note selected on the map (Brain, Graph and Canvas share it), kept in the address as
 *  `?note=<path>` so switching between them, a reload or a link keeps it selected. */
let mapNote: string | null = null;

const isMapPage = (p: Page): boolean => p === 'brain' || p === 'graph' || p === 'canvas';

export function mapFocus(): string | null {
  return mapNote;
}

/** Select a note on every map (`null` clears it); updates the address while a map is open. */
export function setMapFocus(path: string | null): void {
  const next = path ? safeNodePath(path) : null;
  if (next === mapNote) return;
  mapNote = next;
  if (!isMapPage(state.page)) return;
  try {
    history.replaceState(history.state, '', urlFor(state.page));
  } catch {
    /* sandboxed frames can refuse history writes */
  }
}

/** The key id of an /activity/<id> address, for the Activity page to open (it clears it). */
let routeAgent: string | null = null;

export function setRouteAgent(id: string): void {
  routeAgent = id;
}

/** Whether the Activity page shows its timeline (/activity/timeline) instead of the summary. */
export let logsTimeline = false;

export function setLogsTimeline(on: boolean): void {
  logsTimeline = on;
}

export function takeRouteAgent(): string | null {
  const id = routeAgent;
  routeAgent = null;
  return id;
}

/** The change that waits in the address (/agents/approvals/<id>); 0 is the list. */
let approval = 0;
/** The page's other tabs: what was decided (/agents/approvals/history), and which agents ask first
 *  (/agents/approvals/agents). */
export type ReviewTab = 'changes' | 'history' | 'agents';
let review: ReviewTab = 'changes';

export function reviewTab(): ReviewTab {
  return review;
}

export function setReviewTab(tab: ReviewTab): void {
  review = tab;
  approval = 0;
  if (state.page === 'approvals') syncUrl();
}

export function approvalOpen(): number {
  return approval;
}

/** Open approval `id` (0: the list). `push` adds a history entry, so Back returns. */
export function setApproval(id: number, push = false): void {
  approval = id;
  const url = urlFor('approvals');
  if (state.page !== 'approvals' || location.pathname === url) return;
  try {
    if (push) history.pushState({ page: 'approvals' }, '', url);
    else history.replaceState({ page: 'approvals' }, '', url);
  } catch {
    /* sandboxed frames can refuse history writes */
  }
}

/** The Mnemo chat in the address (/mnemo/<id>): the open chat, so a reload, a link or Back
 *  shows the same one. `null` is a new chat (/mnemo). */
let mnemoChat: string | null = null;
/** The schedule whose page is open (/mnemo/schedules/<id>); empty on the list. */
let schedule = '';

export function scheduleOpen(): string {
  return schedule;
}

/** Another schedule is open, or none: the address and the page follow. */
export function setSchedule(id: string): void {
  schedule = id;
  go('schedules');
  $('#views').scrollTop = 0;
}

/** What the Webhooks page shows, as in its address after /webhooks/: an id, `<id>/edit` or `new`;
 *  empty on the list. */
let webhook = '';

export function webhookOpen(): string {
  return webhook;
}

export function setWebhook(what: string): void {
  webhook = what;
  go('webhooks');
  $('#views').scrollTop = 0;
}

/** A chat the address asked for that the Mnemo page has not opened yet. */
let mnemoWanted: string | null = null;
/** Mnemo's activity page: its timeline (/mnemo/activity/timeline) instead of the summary. */
let mnemoTimeline = false;

export function mnemoTimelineOn(): boolean {
  return mnemoTimeline;
}

export function setMnemoTimeline(on: boolean): void {
  mnemoTimeline = on;
  if (state.page === 'mnemolog') syncUrl();
}

/** The Mnemo page opened chat `id` (or a new chat): the address follows, without a new
 *  history entry. */
export function setMnemoChat(id: string | null): void {
  mnemoChat = id;
  if (state.page !== 'assistant') return;
  const url = id ? `/mnemo/${id}` : '/mnemo';
  if (location.pathname === url) return;
  try {
    history.replaceState({ page: 'assistant' }, '', url);
  } catch {
    /* sandboxed frames can refuse history writes */
  }
}

/** The chat the address asked for (once). */
export function takeMnemoChat(): string | null {
  const id = mnemoWanted;
  mnemoWanted = null;
  return id;
}

/** The tabs of an agent's own page, at /agents/<id>/<tab> (overview has no segment). */
export const AGENT_TABS = ['overview', 'setup', 'activity', 'timeline', 'access', 'settings'] as const;

/** The address inside the Agents page to show next, used once by the next URL sync. */
let routeKeys: string | null = null;

export function setKeysRoute(path: string | null): void {
  routeKeys = path;
}

// /agents/new, /agents/new/<client>, /agents/<id>, /agents/<id>/<tab>
const KEYS_SUB = new RegExp(`^/(?:new(?:/[a-z0-9-]{1,40})?|[A-Za-z0-9_-]{1,64}(?:/(?:${AGENT_TABS.join('|')}))?)$`);
const CONNECT_HASH = /^#connect(?:=([\w-]{1,40}))?$/;

/** Parse the current location (also accepts the legacy #/page and #graph hashes). */
export function parseLocation(loc: Location = location): Route {
  const path = loc.pathname.replace(/\/+$/, '') || '/';
  // On /docs the hash names a heading, never a page.
  const isDocs = path === '/docs' || path.startsWith('/docs/');
  const legacy = loc.hash.replace(/^#\/?/, '').split(/[/?]/)[0];
  if (legacy && isPage(legacy) && !isDocs) return { page: legacy };
  if (isDocs) return { page: 'docs' };
  // Memora starts with the brain; a phone starts with the Overview, which is far lighter.
  if ((path === '/' || path === '/index.html') && !loc.search && onPhone()) return { page: 'home' };
  if (path === '/' || path === '/index.html' || path === '/brain') return { page: brainMode(loc) };
  // /node/<path> is a note, /nodes/<path> a folder of the Notes page (each segment decoded alone).
  const nodes = parseNodesPath(path);
  if (nodes) {
    if (nodes.kind === 'bad') return { page: 'vault', bad: { of: nodes.of, label: nodes.label } };
    if (nodes.kind === 'node') return { page: 'vault', node: nodes.path };
    return { page: 'vault', folder: nodes.path, view: viewOf(new URLSearchParams(loc.search).get('view')) };
  }
  // /activity/timeline: the Activity page's timeline; /activity its summary.
  if (path === '/activity/timeline' || path === '/activity') {
    logsTimeline = path !== '/activity';
    return { page: 'logs' };
  }
  const ag = /^\/activity\/([A-Za-z0-9_-]{1,64})$/.exec(path);
  if (ag) {
    routeAgent = ag[1];
    return { page: 'logs' };
  }
  const change = /^\/agents\/approvals(?:\/(\d{1,15}|agents|history))?$/.exec(path);
  if (change) {
    review = change[1] === 'agents' || change[1] === 'history' ? change[1] : 'changes';
    approval = review === 'changes' ? Number(change[1] || 0) : 0;
    return { page: 'approvals' };
  }
  // The owner's view of the relay queue, under Agents.
  if (path === '/agents/relay') return { page: 'relay' };
  // They lived under Agents and Settings for a while.
  const wh = /^(?:\/agents|\/settings)?\/webhooks(?:\/(new|wh_[A-Za-z0-9_-]{1,80}(?:\/edit)?))?$/.exec(path);
  if (wh) {
    webhook = wh[1] || '';
    return { page: 'webhooks' };
  }
  // A section of Settings in a link from elsewhere; the page itself keeps it after the #.
  const st = /^\/settings\/([a-z-]{1,40})$/.exec(path);
  if (st) {
    requestSettingsSection('#' + st[1]);
    return { page: 'settings' };
  }
  // The Agents page and the addresses inside it; /keys is the old name.
  const ks = /^\/(?:agents|keys)(\/.*)?$/.exec(path);
  if (ks) {
    const sub = ks[1] || '';
    const hash = sub ? null : CONNECT_HASH.exec(loc.hash);
    // `/agents#connect` and `#connect=<client>` (older links) open the new-agent page.
    if (hash) routeKeys = '/agents/new' + (hash[1] ? '/' + hash[1].toLowerCase() : '');
    else if (sub && KEYS_SUB.test(sub)) routeKeys = '/agents' + sub;
    else if (sub) return { page: 'brain', unknown: true };
    else routeKeys = null;
    return { page: 'keys' };
  }
  if (path === '/mnemo/activity' || path === '/mnemo/activity/timeline') {
    mnemoTimeline = path !== '/mnemo/activity';
    return { page: 'mnemolog' };
  }
  const sc = /^\/mnemo\/schedules(?:\/([A-Za-z0-9_-]{1,80}))?$/.exec(path);
  if (sc) {
    schedule = sc[1] || '';
    return { page: 'schedules' };
  }
  const mc = /^\/mnemo\/(c[0-9a-f]{12})$/.exec(path);
  if (mc) {
    mnemoWanted = mc[1];
    mnemoChat = mc[1];
    return { page: 'assistant' };
  }
  if (path === '/mnemo') {
    mnemoChat = null;
  }
  const page = BY_PATH.get(path);
  return page ? { page } : { page: 'brain', unknown: true };
}

/** The node in the loaded tree for a URL path (exact, or without ".md"). */
export function findNode(path: string): string | null {
  const notes = allNotes();
  const hit =
    notes.find((n) => n.path === path) ||
    notes.find((n) => n.path === path + '.md') ||
    notes.find((n) => n.path.replace(/\.md$/i, '') === path);
  return hit ? hit.path : null;
}


/** Where the next navigation to the docs lands (set by `openDocs`). */
let docsTarget: string | null = null;

function urlFor(page: Page): string {
  if (page === 'docs') {
    const t = docsTarget;
    docsTarget = null;
    if (t) return t;
    // Already on a docs address (deep link, back/forward): keep it as it is.
    const p = location.pathname;
    return p === '/docs' || p.startsWith('/docs/') ? p + location.hash : '/docs';
  }
  // An /activity/<id> address being opened keeps its agent (the page reads it).
  if (page === 'logs' && routeAgent) return '/activity/' + routeAgent;
  if (page === 'logs' && logsTimeline) return '/activity/timeline';
  if (page === 'mnemolog' && mnemoTimeline) return '/mnemo/activity/timeline';
  if (page === 'assistant' && mnemoChat) return `/mnemo/${mnemoChat}`;
  // Already on /mnemo#fleeting-chat: the page reads the mark, and takes it off itself.
  if (page === 'assistant' && location.pathname === '/mnemo') return '/mnemo' + location.hash;
  if (page === 'schedules' && schedule) return `${PAGE_META.schedules.path}/${schedule}`;
  if (page === 'webhooks' && webhook) return `${PAGE_META.webhooks.path}/${webhook}`;
  if (page === 'approvals' && approval) return `${PAGE_META.approvals.path}/${approval}`;
  if (page === 'approvals' && review !== 'changes') return `${PAGE_META.approvals.path}/${review}`;
  if (page === 'keys' && routeKeys) {
    const to = routeKeys;
    routeKeys = null;
    return to;
  }
  if (isMapPage(page) && mapNote) {
    const base = PAGE_META[page].path;
    return base + (base.includes('?') ? '&' : '?') + 'note=' + encodeURIComponent(mapNote);
  }
  if (page === 'vault') {
    if (state.note) return nodeUrl(state.note);
    if (notesMissing) return notesMissing;
    const at = notesWhere();
    return notesUrl(at.folder, at.view);
  }
  return PAGE_META[page].path;
}

let replaceNext = false;

/** Make the next URL update replace the history entry instead of pushing. */
export function replaceHistory(): void {
  replaceNext = true;
}

export function syncUrl(): void {
  const url = urlFor(state.page);
  const replace = replaceNext;
  replaceNext = false;
  if (location.pathname + location.search + location.hash === url) return;
  try {
    if (replace) history.replaceState({ page: state.page }, '', url);
    else history.pushState({ page: state.page }, '', url);
  } catch {
    /* sandboxed frames can refuse history writes */
  }
}

const renderers: Partial<Record<Page, () => void | Promise<void>>> = {};

const listeners: ((page: Page) => void)[] = [];
export function onNavigate(fn: (page: Page) => void): void {
  listeners.push(fn);
}

export function registerView(page: Page, render: () => void | Promise<void>): void {
  renderers[page] = render;
}

export function paintTitle(): void {
  const page = state.page;
  const crumb = $('.crumb');
  const title = page === 'vault' && state.note ? noteTitle(state.note) : PAGE_META[page].title;
  crumb.textContent = title;
  crumb.title = page === 'vault' && state.note ? state.note : '';
  document.title = title + ' · Memora';
}

/** Returns true when it takes over a page change during editing (calling `next` or `stay`). */
type LeaveGuard = (next: () => void, stay: () => void) => boolean;
let leaveGuard: LeaveGuard | null = null;
export function setLeaveGuard(fn: LeaveGuard): void {
  leaveGuard = fn;
}

/** Light up the open page in every menu, and in the sidebar's rail the area it belongs to. */
function markNav(): void {
  const page = navPage(state.page);
  const area = railPage(state.page);
  $$('[data-page]:is(.nav-item,.rail-item,.tab-item,.pm-item)').forEach((b) => {
    const rail = b.classList.contains('rail-item');
    b.classList.toggle('active', b.dataset.page === (rail ? area : page));
    if (b.dataset.page === page) b.setAttribute('aria-current', 'page');
    else b.removeAttribute('aria-current');
  });
}

/** `keepEditing` lets openNote navigate to the vault without discarding the open note. */
export function go(page: Page, keepEditing = false): void {
  if (!isPage(page)) page = 'brain';
  if (!keepEditing && state.editing && leaveGuard) {
    const stay = (): void => {
      replaceHistory();
      syncUrl();
    };
    if (leaveGuard(() => go(page, keepEditing), stay)) return;
  }
  if (!keepEditing) state.editing = false;
  const prev = state.page;
  state.page = page;
  markNav();
  for (const key of PAGES) {
    // A shell older than this app (cached) may lack a newer page's section.
    document.getElementById('view-' + key)?.classList.toggle('hidden', key !== page);
  }
  paintTitle();
  $('#app').classList.remove('side-open');
  if (page !== 'graph' && state.graph.stop) {
    state.graph.stop();
    state.graph.stop = null;
  }
  clearPeek();
  if (page !== 'mnemolog') mnemoTimeline = false;
  if (page !== 'schedules') schedule = '';
  if (page !== 'approvals') {
    approval = 0;
    review = 'changes';
  }
  syncUrl();
  for (const fn of listeners) {
    try {
      fn(page);
    } catch (e) {
      console.error('navigate listener failed', e);
    }
  }
  if (prev !== page) $('#views').scrollTop = 0;
  void renderers[page]?.();
}

/** Open the documentation, optionally at a section (`/docs/<slug>`) and heading. */
export function openDocs(slug = '', hash = ''): void {
  docsTarget = '/docs' + (slug ? '/' + encodeURIComponent(slug) : '') + (hash ? '#' + encodeURIComponent(hash) : '');
  go('docs');
}

export function refreshPage(): void {
  void renderers[state.page]?.();
}

// Opening or closing a note while on the Notes page updates the URL.
onNoteChange((path) => {
  if (path) notesMissing = null;
  if (state.page !== 'vault') return;
  syncUrl();
  paintTitle();
});
