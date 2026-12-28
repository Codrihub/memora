// The sidebar: a rail of icons, and beside it the panel of the open area (ui/nav-model.ts). Closed,
// the panel shows while its icon is pointed at. On phones both slide in as a drawer, over a bottom
// tab bar. The folder tree belongs to the Vault package; the tree below is only a fallback for when
// its mount fails.

import { avatarHTML } from './control/agents';
import { openUpdateGuide } from './ui/update-modal';
import { requestSettingsSection } from './version';
import { $, $$, el, esc, attr } from './dom';
import { hooks } from './hooks';
import { CARET, ICO_GEO, ICO_MOVE, ICO_PIN, ICO_PIN_OFF, ICO_TRASH } from './icons';
import { PAGE_META, PAGES, onNavigate, setSchedule, setWebhook, webhookOpen } from './router';
import { saveOpenFolders, saveUI, ui } from './storage';
import { nav as vaultNav } from './vault/nav';
import { isPinned, pinnedItems, togglePin, unpin } from './vault/store';
import { colorOfFolder, folderNames, isBoard, noteTitle, onNoteChange, state, type Page } from './state';
import { DEFAULT_RENDER_TREE } from './ui/hook-snapshot';
import { icon } from './ui/icons';
import { repaintDueBadge } from './views/due-watch';
import { fadeScroll } from './ui/scroll-fade';
import type { NoteRef } from './types';
import { t, tn } from './i18n';
import { chatsMenu, goActivity, goAll, goNew, lookMenu, searchChats, showChats } from './assistant/page';
import { openMnemoSettings } from './assistant/chat';
import { setThemePref } from './theme';
import { waitingBadge } from './control/review';
import { countDot } from './ui/counts';
import { onAgents } from './realtime';
import { MENU_LABEL, PANELS, PANEL_OF_ICON, RAIL, TAB_PAGES, navPage, panelOf, type PanelId } from './ui/nav-model';
import { loadWebhooks, onWebhooks, webhookRows } from './views/webhooks';
import { agentsHref, appFor, bumpSeen, data as agents, loadAgents, nameOf, navAgents, onAgentsData, statusOf, usageOf, type KeyRowFull } from './views/agents-data';

const MOBILE = '(max-width: 760px)';

export function isMobile(): boolean {
  return window.matchMedia(MOBILE).matches;
}

const side = (): HTMLElement => $('#sidebar');

/** Closed on a computer or tablet: only the rail is there. */
function railMode(): boolean {
  return $('#app').classList.contains('side-collapsed') && !isMobile();
}

/** `Alt+n` shortcut index for a page (1-based). */
function shortcutOf(page: Page): number {
  return PAGES.indexOf(page) + 1;
}

function openPage(p: Page): void {
  // "Notes" in the nav always opens All notes, never the last folder or note.
  if (p === 'vault') {
    closeDrawer();
    vaultNav.allNotes();
  } else hooks.go(p);
}

// ── the rail ────────────────────────────────────────────────────────────────────────────────────

/** What waits in an area, as a dot on its icon. */
const RAIL_DOT: Partial<Record<Page, string>> = {
  vault: '<span class="rail-dot warn" data-due-badge hidden></span>',
  keys: '<span class="rail-dot" data-waiting hidden></span>',
  needs: countDot('needs'),
  outside: countDot('outside'),
};

function railButton(p: Page): HTMLElement {
  const m = PAGE_META[p];
  const n = shortcutOf(p);
  const b = el('button', 'rail-item', icon(m.icon) + (RAIL_DOT[p] || ''));
  b.type = 'button';
  b.dataset.page = p;
  b.dataset.tip = MENU_LABEL[p] || m.label;
  b.dataset.hint = m.hint;
  if (n <= 9) b.dataset.kbd = 'Alt ' + n;
  b.setAttribute('aria-label', b.dataset.tip);
  // Mnemo's icon carries its unread count (assistant/unread.ts).
  if (p === 'assistant') b.classList.add('side-mnemo');
  if (p === 'brain') wireModes(b);
  return wireIcon(b, PANEL_OF_ICON[p], () => (p === 'settings' && side().dataset.panel === 'mnemo' ? openMnemoSettings() : openPage(p)));
}

const MODES: [Page, string, string, string][] = [
  ['brain', 'cube', '3D', t('3D: your notes as points in a 3D brain')],
  ['graph', 'graph', t('Graph'), t('Graph: a map of the links between notes')],
  ['canvas', 'canvas', t('Canvas'), t('Canvas: your notes as cards on a board')],
];

/** Brain's icon opens the 3D brain; pointed at with a mouse, it also offers its other two views. */
function wireModes(b: HTMLElement): void {
  let timer = 0;
  let box: HTMLElement | null = null;
  const close = (): void => {
    clearTimeout(timer);
    box?.remove();
    box = null;
    b.setAttribute('aria-expanded', 'false');
  };
  const leave = (): void => {
    clearTimeout(timer);
    timer = window.setTimeout(close, 220);
  };
  const open = (): void => {
    clearTimeout(timer);
    if (box) return;
    hideTip();
    box = el('div', 'nav-fly rail-modes');
    box.setAttribute('role', 'menu');
    box.setAttribute('aria-label', PAGE_META.brain.label);
    for (const [page, ico, label, hint] of MODES) {
      const row = el('button', 'nav-fi', `${icon(ico)}<span>${esc(label)}</span>`);
      row.type = 'button';
      row.title = hint;
      row.setAttribute('role', 'menuitem');
      if (state.page === page) row.setAttribute('aria-current', 'page');
      row.onclick = () => {
        close();
        hooks.go(page);
      };
      box.append(row);
    }
    box.onmouseenter = () => clearTimeout(timer);
    box.onmouseleave = leave;
    box.onkeydown = (e) => {
      const rows = Array.from(box!.querySelectorAll<HTMLElement>('.nav-fi'));
      const step = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0;
      if (step) rows[(rows.indexOf(document.activeElement as HTMLElement) + step + rows.length) % rows.length].focus();
      else if (e.key === 'Escape' || e.key === 'ArrowLeft' || e.key === 'ArrowRight' || e.key === 'Tab') {
        close();
        b.focus();
      } else return;
      e.preventDefault();
      e.stopPropagation();
    };
    document.body.append(box);
    const rail = $('.side-rail').getBoundingClientRect();
    if (document.documentElement.dir === 'rtl') box.style.right = window.innerWidth - rail.left + 8 + 'px';
    else box.style.left = rail.right + 8 + 'px';
    box.style.top = Math.max(8, Math.min(b.getBoundingClientRect().top, window.innerHeight - box.offsetHeight - 8)) + 'px';
    b.setAttribute('aria-expanded', 'true');
  };
  b.dataset.modes = '';
  b.setAttribute('aria-haspopup', 'menu');
  b.addEventListener('pointerenter', (e) => {
    if (e.pointerType === 'mouse' && !isMobile()) open();
  });
  b.addEventListener('pointerleave', (e) => {
    if (e.pointerType === 'mouse') leave();
  });
  b.addEventListener('click', close);
  b.addEventListener('keydown', (e) => {
    if ((e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') || isMobile()) return;
    e.preventDefault();
    open();
    box?.querySelector<HTMLElement>('.nav-fi')?.focus();
  });
}

/** Mnemo's own icons, where Memora's are elsewhere. */
function mnemoButton(act: string, ico: string, label: string, run: () => void): HTMLElement {
  const b = el('button', 'rail-item', icon(ico));
  b.type = 'button';
  b.dataset.do = act;
  b.dataset.tip = label;
  b.setAttribute('aria-label', label);
  return wireIcon(b, act === 'all' ? 'mnemo' : undefined, run);
}

/** A click runs `run`; an icon with a panel also shows it: pointed at while the sidebar is closed,
 *  on the first tap, or with the arrow keys. */
function wireIcon(b: HTMLElement, panel: PanelId | undefined, run: () => void): HTMLElement {
  if (panel) b.dataset.panelOf = panel;
  let touch = false;
  b.addEventListener('pointerdown', (e) => (touch = e.pointerType === 'touch'));
  b.onclick = () => {
    if (panel && isMobile() && side().dataset.panel !== panel) return setPanel(panel);
    // Touch has no pointing, so the first tap shows the panel.
    if (panel && railMode() && touch && !(peeking() && side().dataset.panel === panel)) return peek(b, panel);
    hidePeek();
    run();
  };
  if (panel) {
    b.addEventListener('pointerenter', (e) => {
      if (railMode() && e.pointerType === 'mouse') peek(b, panel);
    });
    b.addEventListener('pointerleave', (e) => {
      if (e.pointerType === 'mouse') leavePeek();
    });
    b.addEventListener('keydown', (e) => {
      if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
      e.preventDefault();
      if (railMode()) peek(b, panel);
      else setPanel(panel);
      $$<HTMLElement>('#nav .nav-item, #mnpQ')
        .find((x) => x.offsetParent)
        ?.focus();
    });
  }
  return b;
}

// ── the panels ──────────────────────────────────────────────────────────────────────────────────

function navButton(p: Page): HTMLElement {
  const m = PAGE_META[p];
  const label = p === 'keys' ? t('All agents') : p === 'webhooks' ? t('All webhooks') : MENU_LABEL[p] || m.label;
  const end =
    p === 'boards'
      ? '<span class="ni-due" data-due-badge hidden></span>'
      : p === 'logs'
        ? '<span class="ni-badge" data-live-badge></span>'
        : p === 'approvals'
          ? waitingBadge()
          : '';
  const b = el('button', 'nav-item', `<span class="ni-tile">${icon(m.icon)}</span><span class="ni-label">${esc(label)}</span>${end}`);
  b.type = 'button';
  b.dataset.page = p;
  b.title = m.hint;
  b.setAttribute('aria-label', label);
  b.onclick = () => {
    hidePeek();
    openPage(p);
  };
  return b;
}

function buildNav(): void {
  $('#rail').replaceChildren(...RAIL.map(railButton));
  $('#railMnemo').replaceChildren(
    mnemoButton('new', 'edit', t('New chat'), goNew),
    mnemoButton('search', 'search', t('Search chats'), searchChats),
    mnemoButton('all', 'chat', t('All chats'), goAll),
    mnemoButton('schedules', 'routine', t('Schedules'), () => setSchedule('')),
    mnemoButton('activity', 'activity', t('Activity'), goActivity),
  );
  $('#railFoot').replaceChildren(railButton('settings'));
  $('#nav').replaceChildren(
    ...(Object.keys(PANELS) as PanelId[]).map((id) => {
      const box = el('nav', 'nav');
      box.dataset.in = id;
      box.setAttribute('aria-label', PANELS[id].label);
      box.append(...PANELS[id].pages.map(navButton));
      return box;
    }),
  );
  repaintDueBadge();
}

function setPanel(id: PanelId): void {
  side().dataset.panel = id;
  applySideWidth();
  $('#sideTitle').textContent = PANELS[id].label;
  const add = $('#sideNew');
  add.title = id === 'agents' ? t('New agent') : id === 'webhooks' ? t('New webhook') : id === 'mnemo' ? t('New chat') : t('New');
  add.setAttribute('aria-label', add.title);
  if (id === 'mnemo') showChats();
  if (id === 'agents') {
    paintAgents();
    void loadAgents();
  }
  if (id === 'webhooks') {
    paintHooks();
    void loadWebhooks().catch(() => undefined);
  }
}

/** Bring a panel on screen, opening the sidebar when it is closed. */
export function showPanel(id: PanelId): void {
  if (railMode()) toggleCollapsed(false);
  setPanel(id);
  if (isMobile()) openDrawer();
}

/** The agents in the panel, in one of three orders; its button goes through them. */
const MAX_AGENTS = 24;
type AgentOrder = 'recent' | 'name' | 'app';
const ORDERS: Record<AgentOrder, string> = { recent: t('Last active'), name: t('Name'), app: t('App') };
const LS_ORDER = 'memora.side.agents.v1';

function agentOrder(): AgentOrder {
  try {
    const v = localStorage.getItem(LS_ORDER) || '';
    return v in ORDERS ? (v as AgentOrder) : 'recent';
  } catch {
    return 'recent';
  }
}

function nextOrder(): void {
  const all = Object.keys(ORDERS) as AgentOrder[];
  try {
    localStorage.setItem(LS_ORDER, all[(all.indexOf(agentOrder()) + 1) % all.length]);
  } catch {
    /* storage blocked: the order stays */
  }
  paintAgents();
}

function paintAgents(): void {
  const host = $('#sideAgents');
  if (side().dataset.panel !== 'agents') return;
  const now = Date.now() / 1000;
  const last = (k: KeyRowFull): number => Math.max(usageOf(k)?.last || 0, k.last_used || 0);
  const open = location.pathname.split('/')[2] || '';
  // One agent is open: its row is where you are, not the whole list.
  $$<HTMLElement>('#nav .nav-item[data-page=keys]').forEach((b) => b.classList.toggle('active', state.page === 'keys' && !open));
  const order = agentOrder();
  const byName = (a: KeyRowFull, b: KeyRowFull): number => nameOf(a).localeCompare(nameOf(b), undefined, { numeric: true });
  // Agents whose app is not known come after the others.
  const app = (k: KeyRowFull): string => appFor(k).label || '\uffff';
  const sort = { recent: (a: KeyRowFull, b: KeyRowFull) => last(b) - last(a) || byName(a, b), name: byName, app: (a: KeyRowFull, b: KeyRowFull) => app(a).localeCompare(app(b)) || byName(a, b) }[order];
  const focused = !!document.activeElement?.closest('[data-order]');
  const head = agents.keys.length
    ? `<button type="button" class="side-order" data-order title="${attr(t('Sort by'))}" aria-label="${attr(`${t('Sort by')}: ${ORDERS[order]}`)}">${SORT}<span>${ORDERS[order]}</span></button>`
    : '';
  host.innerHTML = head + [...agents.keys]
    .sort(sort)
    .slice(0, MAX_AGENTS)
    .map((k) => {
      const s = statusOf(k, now);
      const label = appFor(k).label;
      return `<a class="side-ag${s.st === 'off' ? ' off' : ''}" href="${attr(agentsHref(k.id))}" data-agent="${attr(k.id)}" title="${attr(s.label)}"${
        state.page === 'keys' && open === k.id ? ' aria-current="page"' : ''
      }>${avatarHTML(nameOf(k), 32, '', k.id)}<b>${esc(nameOf(k))}${label.toLowerCase() === nameOf(k).toLowerCase() ? '' : `<small>${esc(label || t('App not set'))}</small>`}</b>${s.st === 'active' ? '<i></i>' : ''}</a>`;
    })
    .join('');
  if (focused) host.querySelector<HTMLElement>('[data-order]')?.focus({ preventScroll: true });
}

/** The webhooks in their panel: where each goes, and a dot on those that send. */
function paintHooks(): void {
  if (side().dataset.panel !== 'webhooks') return;
  const [open] = webhookOpen().split('/');
  $$<HTMLElement>('#nav .nav-item[data-page=webhooks]').forEach((b) => b.classList.toggle('active', state.page === 'webhooks' && !open));
  $('#sideHooks').innerHTML = webhookRows()
    .map(
      (w) =>
        `<a class="side-ag${w.on ? '' : ' off'}" href="${attr(w.href)}" data-hook="${attr(w.id)}" title="${attr(w.state)}"${state.page === 'webhooks' && open === w.id ? ' aria-current="page"' : ''}>${w.icon}<b dir="auto">${esc(w.name)}<small>${esc(w.on ? w.goes : w.state)}</small></b>${w.on ? '<i></i>' : ''}</a>`,
    )
    .join('');
}

function wireHooks(): void {
  $('#sideHooks').onclick = (e) => {
    const a = (e.target as HTMLElement).closest<HTMLElement>('[data-hook]');
    if (!a || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    e.preventDefault();
    hidePeek();
    setWebhook(a.dataset.hook!);
  };
  onWebhooks(paintHooks);
}

const SORT =
  '<svg class="i" viewBox="0 0 24 24" fill="none" stroke="currentColor" aria-hidden="true"><path d="M8 5v14M4.5 15.5 8 19l3.5-3.5M16 19V5M12.5 8.5 16 5l3.5 3.5"/></svg>';

function wireAgents(): void {
  $('#sideAgents').onclick = (e) => {
    if ((e.target as HTMLElement).closest('[data-order]')) return nextOrder();
    const a = (e.target as HTMLElement).closest<HTMLElement>('[data-agent]');
    if (!a || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    e.preventDefault();
    hidePeek();
    navAgents(a.dataset.agent!);
  };
  onAgentsData(paintAgents);
  let soon = 0;
  onAgents((_n, seen) => {
    if (side().dataset.panel === 'agents' && bumpSeen(seen) && !soon) soon = window.setTimeout(() => ((soon = 0), paintAgents()), 800);
  });
}

// ── the closed sidebar's panel ──────────────────────────────────────────────────────────────────

let peekTimer = 0;
let peekFrom: HTMLElement | null = null;

const peeking = (): boolean => side().classList.contains('side-peek');

/** Show a panel beside the rail, over the page. */
function peek(from: HTMLElement, id: PanelId): void {
  clearTimeout(peekTimer);
  hideTip();
  if (peekFrom !== from) peekFrom?.setAttribute('aria-expanded', 'false');
  peekFrom = from;
  from.setAttribute('aria-expanded', 'true');
  if (!peeking() || side().dataset.panel !== id) setPanel(id);
  side().classList.add('side-peek');
}

export function hidePeek(): void {
  clearTimeout(peekTimer);
  peekFrom?.setAttribute('aria-expanded', 'false');
  peekFrom = null;
  if (!peeking()) return;
  side().classList.remove('side-peek');
  setPanel(panelOf(state.page) ?? (side().dataset.panel as PanelId));
}

/** The pointer left: close soon, unless it comes back, a name is being typed or the New menu is open. */
function leavePeek(): void {
  clearTimeout(peekTimer);
  peekTimer = window.setTimeout(() => {
    const at = document.activeElement;
    if (document.getElementById('sideMenu') || (at instanceof HTMLInputElement && side().contains(at))) return;
    hidePeek();
  }, 240);
}

function wirePeek(): void {
  const panel = $('#sidePanel');
  panel.addEventListener('pointerenter', () => clearTimeout(peekTimer));
  panel.addEventListener('pointerleave', (e) => {
    if (e.pointerType === 'mouse' && peeking()) leavePeek();
  });
  document.addEventListener('pointerdown', (e) => {
    const at = e.target as HTMLElement;
    if (peeking() && !side().contains(at) && !at.closest?.('#sideMenu,.vx-menu,.modal')) hidePeek();
  });
  document.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || !peeking() || document.getElementById('sideMenu')) return;
    const back = peekFrom;
    hidePeek();
    back?.focus();
  });
}

// ── New ─────────────────────────────────────────────────────────────────────────────────────────

let closeMenu: (() => void) | null = null;

/** The + of a panel: a new chat, a new agent, or a menu of what the Library can hold. */
function openNew(): void {
  const button = $('#sideNew');
  if (closeMenu) return closeMenu();
  if (side().dataset.panel === 'mnemo') return goNew();
  if (side().dataset.panel === 'agents') {
    hidePeek();
    return navAgents('new');
  }
  if (side().dataset.panel === 'webhooks') {
    hidePeek();
    return setWebhook('new');
  }
  const menu = el('div', 'nav-fly');
  menu.id = 'sideMenu';
  menu.setAttribute('role', 'menu');
  menu.setAttribute('aria-label', button.title);
  const rows: [string, string, () => void][] = [
    ['edit', t('New note'), () => hooks.openNewNote()],
    ['kanban', t('New board'), () => hooks.openNewBoard()],
    ['folder-plus', t('New folder'), () => hooks.openNewFolder()],
  ];
  for (const [ico, label, run] of rows) {
    const b = el('button', 'nav-fi', `${icon(ico)}<span>${esc(label)}</span>`);
    b.type = 'button';
    b.setAttribute('role', 'menuitem');
    b.onclick = () => {
      closeMenu?.();
      hidePeek();
      run();
    };
    menu.append(b);
  }
  menu.onkeydown = (e) => {
    const all = Array.from(menu.querySelectorAll<HTMLElement>('.nav-fi'));
    const step = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0;
    if (step) all[(all.indexOf(document.activeElement as HTMLElement) + step + all.length) % all.length].focus();
    else if (e.key === 'Escape' || e.key === 'Tab') {
      closeMenu?.();
      button.focus();
    } else return;
    e.preventDefault();
    e.stopPropagation();
  };
  const outside = (e: Event): void => {
    if (!menu.contains(e.target as Node) && !button.contains(e.target as Node)) closeMenu?.();
  };
  closeMenu = () => {
    closeMenu = null;
    menu.remove();
    button.setAttribute('aria-expanded', 'false');
    document.removeEventListener('pointerdown', outside, true);
    if (peeking() && !side().matches(':hover')) leavePeek();
  };
  document.body.append(menu);
  const r = button.getBoundingClientRect();
  menu.style.top = r.bottom + 6 + 'px';
  menu.style.left = Math.max(8, Math.min(r.left, window.innerWidth - menu.offsetWidth - 8)) + 'px';
  button.setAttribute('aria-expanded', 'true');
  document.addEventListener('pointerdown', outside, true);
  menu.querySelector<HTMLElement>('.nav-fi')?.focus({ preventScroll: true });
}

export function setLiveAgents(n: number): void {
  const txt = n > 99 ? '99+' : String(n);
  $$<HTMLElement>('[data-live-badge]').forEach((b) => {
    b.textContent = txt;
    b.classList.toggle('on', n > 0);
    b.setAttribute('aria-label', tn(n, '{n} agent working', '{n} agents working'));
    b.title = tn(n, '{n} agent working now', '{n} agents working now');
  });
}

/** The open sidebar's width, dragged between SIDE_MIN and SIDE_MAX. The chat list has titles and
 *  messages to read, so it starts out wider and keeps a width of its own. */
const SIDE_MIN = 336;
const SIDE_MAX = 600;
const onChats = (): boolean => side().dataset.panel === 'mnemo';

function sideDefault(): number {
  return onChats() ? Math.round(Math.max(SIDE_MIN, Math.min(460, window.innerWidth * 0.32))) : SIDE_MIN;
}

const sideWidth = (): number => (onChats() ? ui.chatWidth : ui.width) ?? sideDefault();

function applySideWidth(): void {
  const root = document.documentElement;
  const w = sideWidth();
  if (w <= SIDE_MIN || isMobile()) root.style.removeProperty('--sb');
  else root.style.setProperty('--sb', Math.min(SIDE_MAX, w) + 'px');
}

function setSideWidth(w: number | undefined, save: boolean): void {
  const next = w === undefined ? undefined : Math.max(SIDE_MIN, Math.min(SIDE_MAX, Math.round(w)));
  const key = onChats() ? 'chatWidth' : 'width';
  if (next === undefined || next === sideDefault()) delete ui[key];
  else ui[key] = next;
  applySideWidth();
  if (save) saveUI();
  window.dispatchEvent(new Event('resize'));
}

/** Drag, double-click or arrow keys on the sidebar's edge; works only while the sidebar is open. */
function wireSideResize(): void {
  const grip = document.getElementById('sideResize');
  if (!grip) return;
  applySideWidth();
  window.addEventListener('resize', applySideWidth);
  let raf = 0;
  grip.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || isMobile() || $('#app').classList.contains('side-collapsed')) return;
    e.preventDefault();
    const left = $('#sidebar').getBoundingClientRect().left;
    grip.setPointerCapture(e.pointerId);
    $('#app').classList.add('side-resizing');
    const move = (ev: PointerEvent): void => {
      cancelAnimationFrame(raf);
      raf = requestAnimationFrame(() => setSideWidth(ev.clientX - left, false));
    };
    const up = (): void => {
      grip.removeEventListener('pointermove', move);
      $('#app').classList.remove('side-resizing');
      saveUI();
    };
    grip.addEventListener('pointermove', move);
    grip.addEventListener('pointerup', up, { once: true });
    grip.addEventListener('pointercancel', up, { once: true });
  });
  grip.addEventListener('dblclick', () => setSideWidth(undefined, true));
  grip.addEventListener('keydown', (e) => {
    const cur = sideWidth();
    if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
      e.preventDefault();
      setSideWidth(cur + (e.key === 'ArrowRight' ? 16 : -16), true);
    } else if (e.key === 'Home') {
      e.preventDefault();
      setSideWidth(undefined, true);
    }
  });
}

const lightNow = (): boolean => document.documentElement.dataset.theme === 'light';

/** One button closes and opens the sidebar, always in the same place. */
function paintToggle(): void {
  const closed = $('#app').classList.contains('side-collapsed');
  const b = $('#sideCollapse');
  b.dataset.tip = closed ? t('Expand sidebar') : t('Collapse sidebar');
  b.setAttribute('aria-label', b.dataset.tip);
  b.setAttribute('aria-expanded', String(!closed));
}

export function toggleCollapsed(force?: boolean): void {
  const app = $('#app');
  const next = force ?? !app.classList.contains('side-collapsed');
  app.classList.toggle('side-collapsed', next);
  // Expanding the rail shows the tree with every folder closed.
  if (!next) window.dispatchEvent(new Event('memora:collapse-folders'));
  ui.collapsed = next;
  saveUI();
  hideTip();
  hidePeek();
  paintToggle();
  // Canvas-based views follow every frame of the width transition.
  const until = performance.now() + 380;
  const tick = (): void => {
    window.dispatchEvent(new Event('resize'));
    if (performance.now() < until) requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
}

let drawerReturn: HTMLElement | null = null;

export function openDrawer(): void {
  const app = $('#app');
  if (app.classList.contains('side-open')) return;
  drawerReturn = document.activeElement as HTMLElement | null;
  window.dispatchEvent(new Event('memora:collapse-folders'));
  app.classList.add('side-open');
  $('#sidebar').setAttribute('aria-modal', 'true');
  $('#sidebar').setAttribute('role', 'dialog');
  window.setTimeout(() => {
    const active = $$<HTMLElement>('#nav .nav-item.active').find((b) => b.offsetParent);
    (active || document.getElementById('sideClose'))?.focus();
  }, 60);
}

export function closeDrawer(): void {
  const app = $('#app');
  if (!app.classList.contains('side-open')) return;
  app.classList.remove('side-open');
  $('#sidebar').removeAttribute('aria-modal');
  $('#sidebar').removeAttribute('role');
  if (drawerReturn && document.contains(drawerReturn)) drawerReturn.focus();
  drawerReturn = null;
}

function wireDrawerGestures(): void {
  const side = document.getElementById('sidebar');
  if (!side) return;
  let x0 = 0;
  let y0 = 0;
  let dx = 0;
  let tracking = false;
  side.addEventListener(
    'touchstart',
    (e) => {
      if (!isMobile() || e.touches.length !== 1) return;
      x0 = e.touches[0].clientX;
      y0 = e.touches[0].clientY;
      dx = 0;
      tracking = true;
    },
    { passive: true },
  );
  side.addEventListener(
    'touchmove',
    (e) => {
      if (!tracking) return;
      dx = e.touches[0].clientX - x0;
      const dy = e.touches[0].clientY - y0;
      if (Math.abs(dy) > Math.abs(dx)) {
        tracking = false;
        side.style.transform = '';
        return;
      }
      if (dx < 0) side.style.transform = `translateX(${dx}px)`;
    },
    { passive: true },
  );
  side.addEventListener('touchend', () => {
    if (!tracking) return;
    tracking = false;
    side.style.transform = '';
    if (dx < -70) closeDrawer();
  });
}

/** Small and close to square: up to three lines, and no wider than its longest one. */
function fitTip(tip: HTMLElement): void {
  /** The text as it is drawn: where its lines begin and end, and how many there are. */
  const lines = (box: HTMLElement): { wide: number; rows: number } => {
    const walk = document.createTreeWalker(box, NodeFilter.SHOW_TEXT);
    const all: DOMRect[] = [];
    for (let n = walk.nextNode(); n; n = walk.nextNode()) {
      const r = document.createRange();
      r.selectNodeContents(n);
      all.push(...Array.from(r.getClientRects()));
    }
    return {
      wide: all.length ? Math.max(...all.map((r) => r.right)) - Math.min(...all.map((r) => r.left)) : 0,
      rows: new Set(all.map((r) => Math.round(r.top))).size,
    };
  };
  tip.style.width = '';
  const hint = tip.querySelector<HTMLElement>('small');
  for (const max of [220, 260, 300]) {
    tip.style.maxWidth = max + 'px';
    if (!hint || lines(hint).rows <= 3) break;
  }
  const css = getComputedStyle(tip);
  const edge = [css.paddingLeft, css.paddingRight, css.borderLeftWidth, css.borderRightWidth].reduce((n, v) => n + parseFloat(v), 0);
  tip.style.width = Math.ceil(lines(tip).wide + edge) + 1 + 'px';
}

/** Names an icon of the rail (one that shows its panel instead needs no name). */
function showTip(target: HTMLElement): void {
  if (target.id === 'sideTheme') target.dataset.tip = lightNow() ? t('Use dark theme') : t('Use light theme');
  const label = target.dataset.tip || '';
  if (!label || isMobile() || 'modes' in target.dataset || (railMode() && target.dataset.panelOf)) return hideTip();
  const tip = $('#navTip');
  tip.innerHTML =
    esc(label) +
    (target.dataset.kbd ? `<kbd>${esc(target.dataset.kbd)}</kbd>` : '') +
    (target.dataset.hint ? `<small>${esc(target.dataset.hint)}</small>` : '');
  fitTip(tip);
  const r = target.getBoundingClientRect();
  const rail = $('.side-rail').getBoundingClientRect();
  if (document.documentElement.dir === 'rtl') {
    tip.style.left = 'auto';
    tip.style.right = window.innerWidth - rail.left + 10 + 'px';
  } else tip.style.left = rail.right + 10 + 'px';
  const tall = tip.offsetHeight || 30;
  tip.style.top = Math.max(8, Math.min(r.top + (r.height - tall) / 2, window.innerHeight - tall - 8)) + 'px';
  tip.classList.add('on');
}

function hideTip(): void {
  $('#navTip').classList.remove('on');
}

function wireTips(): void {
  const rail = $('.side-rail');
  const pick = (e: Event): HTMLElement | null => (e.target as HTMLElement | null)?.closest?.('[data-tip]') as HTMLElement | null;
  rail.addEventListener('mouseover', (e) => {
    const at = pick(e);
    if (at) showTip(at);
    else hideTip();
  });
  rail.addEventListener('mouseleave', hideTip);
  rail.addEventListener('focusin', (e) => {
    const at = pick(e);
    if (at && at.matches(':focus-visible')) showTip(at);
  });
  rail.addEventListener('focusout', hideTip);
  rail.addEventListener('click', hideTip);
}

interface TabDef {
  id: string;
  label: string;
  icon: string;
  page?: Page;
}

/** The tab that stands for what is open: a board opened from Notes still belongs to Boards. */
function tabOf(page: Page): Page {
  const p = navPage(page);
  return p === 'vault' && state.note && isBoard(state.note) ? 'boards' : p;
}

function paintTabs(bar: HTMLElement): void {
  const on = tabOf(state.page);
  $$<HTMLElement>('.tab-item', bar).forEach((b) => {
    const active = b.dataset.page ? b.dataset.page === on : !TAB_PAGES.includes(on);
    b.classList.toggle('active', active);
    if (active && b.dataset.page) b.setAttribute('aria-current', 'page');
    else b.removeAttribute('aria-current');
  });
}

/** Small counts on a tab: overdue cards on Boards, working agents on More
 *  (Activity lives in More). */
const TAB_BADGE: Record<string, string> = {
  boards: '<span class="ti-badge due" data-due-badge hidden></span>',
  profile: '<span class="ti-badge" data-live-badge></span>',
};

function buildTabbar(openProfile: (anchor: HTMLElement) => void): void {
  const bar = $('#tabbar');
  // "More" opens the account sheet with every other page, grouped as in the sidebar.
  const tabs: TabDef[] = [
    ...TAB_PAGES.map((p) => ({ id: p, label: PAGE_META[p].label, icon: PAGE_META[p].icon, page: p })),
    { id: 'profile', label: t('More'), icon: 'more' },
  ];
  bar.innerHTML = '';
  const dock = el('div', 'tb-dock');
  bar.append(dock);
  for (const t of tabs) {
    const b = el(
      'button',
      'tab-item',
      `<span class="ti-ico">${icon(t.icon)}${TAB_BADGE[t.id] || ''}</span><span>${esc(t.label)}</span>`,
    );
    b.type = 'button';
    b.setAttribute('aria-label', t.label);
    b.title = t.label;
    if (t.page) {
      b.dataset.page = t.page;
      b.onclick = () => {
        if (t.page === 'vault') vaultNav.allNotes();
        else hooks.go(t.page as Page);
      };
    } else {
      b.dataset.tab = t.id;
      b.setAttribute('aria-haspopup', 'menu');
      b.setAttribute('aria-expanded', 'false');
      b.onclick = () => openProfile(b);
    }
    dock.appendChild(b);
  }
  onNavigate(() => paintTabs(bar));
  onNoteChange(() => paintTabs(bar));
  repaintDueBadge();
}

/** Phones: a swipe right from the left edge opens the drawer. */
function wireEdgeSwipe(): void {
  let x0 = -1;
  let y0 = 0;
  document.addEventListener(
    'touchstart',
    (e) => {
      const t = e.touches[0];
      x0 = isMobile() && e.touches.length === 1 && t.clientX < 20 && !document.body.style.overflow ? t.clientX : -1;
      y0 = t.clientY;
    },
    { passive: true },
  );
  document.addEventListener(
    'touchmove',
    (e) => {
      if (x0 < 0) return;
      const t = e.touches[0];
      if (Math.abs(t.clientY - y0) > 40) x0 = -1;
      else if (t.clientX - x0 > 56) {
        x0 = -1;
        openDrawer();
      }
    },
    { passive: true },
  );
}

interface SidebarDeps {
  openSearch: () => void;
  openProfile: (anchor: HTMLElement) => void;
}

export function initSidebar(deps: SidebarDeps): void {
  buildNav();
  buildTabbar(deps.openProfile);
  fadeScroll(document.querySelector<HTMLElement>('.side-scroll'));

  // Tablets start with the rail alone.
  const w = window.innerWidth;
  $('#app').classList.toggle('side-collapsed', ui.collapsed || (w > 760 && w < 1100));

  wireSideResize();
  wirePeek();
  wireAgents();
  wireHooks();
  paintToggle();
  $('#sideCollapse').onclick = () => toggleCollapsed();
  $('#sideToggle').onclick = () => openDrawer();
  wireEdgeSwipe();
  $('#sideClose').onclick = () => closeDrawer();
  $('#sideScrim').onclick = () => closeDrawer();
  const look = $('#sideLook');
  look.innerHTML = icon('palette');
  look.onclick = () => lookMenu(look);
  $('#sideTheme').onclick = () => setThemePref(lightNow() ? 'dark' : 'light');
  $('#sideNew').onclick = () => openNew();
  $('#sideHome').onclick = () => hooks.go('home');
  $('#sideMore').onclick = () => chatsMenu($('#sideMore'));
  $('#sideSearchBtn').onclick = () => {
    hidePeek();
    closeDrawer();
    deps.openSearch();
  };
  // Closed: a click on an empty spot of the rail opens the sidebar.
  $('.side-rail').addEventListener('click', (e) => {
    if (railMode() && !(e.target as HTMLElement).closest('button')) toggleCollapsed(false);
  });
  $('#brandHome').onclick = () => hooks.go('home');
  $('#brandVersion').onclick = () => {
    hidePeek();
    // A newer version waits: straight to how to get it.
    if (!document.getElementById('brandUpd')?.hidden) return openUpdateGuide();
    requestSettingsSection('stVersion');
    hooks.go('settings');
  };
  $('#profileBtn').onclick = () => {
    hideTip();
    hidePeek();
    deps.openProfile($('#profileBtn'));
  };

  // Folder filter for the fallback tree only.
  const filter = document.getElementById('sideSearch') as HTMLInputElement | null;
  if (filter) {
    filter.value = state.filter;
    filter.oninput = () => {
      state.filter = filter.value;
      $('#sideSearchClear').classList.toggle('hidden', !filter.value);
      hooks.refreshTree();
    };
    $('#sideSearchClear').onclick = () => {
      filter.value = '';
      filter.dispatchEvent(new Event('input'));
      filter.focus();
    };
  }

  onNavigate((page) => {
    hideTip();
    // Lets the toast stack make room for a page's own controls.
    document.documentElement.dataset.page = page;
    const panel = panelOf(page);
    if (peeking()) return;
    if (panel && side().dataset.panel !== panel) setPanel(panel);
    else {
      paintAgents();
      paintHooks();
    }
  });

  window.matchMedia(MOBILE).addEventListener?.('change', () => {
    closeDrawer();
    setPanel(panelOf(state.page) ?? 'library');
  });
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && $('#app').classList.contains('side-open')) {
      e.preventDefault();
      closeDrawer();
    }
  });
  wireTips();
  wireDrawerGestures();
}

/** The Vault package's tree then owns `#tree`; the shell's own pinned list and filter are hidden. */
export function mountSidebarTree(mount: (host: HTMLElement) => unknown): boolean {
  const host = document.getElementById('tree');
  if (!host) return false;
  try {
    mount(host);
  } catch (e) {
    console.error('vault tree failed to mount; using the shell tree', e);
    return false;
  }
  $('#sideVault').classList.add('vx');
  return true;
}

let delegating = false;

/** Delegates to the Vault package's renderer when it installed one through `hooks.renderTree`. */
export function renderTree(): void {
  const ext = hooks.renderTree;
  if (!delegating && ext !== renderTree && ext !== DEFAULT_RENDER_TREE) {
    delegating = true;
    try {
      ext();
    } finally {
      delegating = false;
    }
    return;
  }
  fallbackTree();
}

function fallbackTree(): void {
  const host = $('#tree');
  host.innerHTML = '';
  const q = state.filter.trim().toLowerCase();
  const names = folderNames().filter((f) => {
    if (!q) return true;
    if (f.toLowerCase().includes(q)) return true;
    return (state.tree[f] || []).some(
      (n) => n.name.toLowerCase().includes(q) || n.path.toLowerCase().includes(q),
    );
  });
  if (!names.length) {
    host.appendChild(el('div', 'tree-empty', q ? t('No folder or note matches.') : t('No folders yet.')));
    renderPinned();
    return;
  }
  for (const f of names) host.appendChild(folderNode(f, q));
  renderPinned();
}

function folderNode(folder: string, q: string): HTMLElement {
  const notes = (state.tree[folder] || []).filter(
    (n) =>
      !q ||
      folder.toLowerCase().includes(q) ||
      n.name.toLowerCase().includes(q) ||
      n.path.toLowerCase().includes(q),
  );
  const box = el('div', 'folder');
  box.dataset.folder = folder;
  box.style.setProperty('--fc', colorOfFolder(folder));

  const row = el('div', 'folder-row');
  row.tabIndex = 0;
  row.setAttribute('role', 'button');
  row.appendChild(el('span', '', CARET));
  row.appendChild(el('span', 'f-ico'));
  row.appendChild(el('span', 'f-name', esc(folder)));
  row.appendChild(el('span', 'f-count', String((state.tree[folder] || []).length)));

  const acts = el('span', 'f-acts');
  acts.appendChild(pinBtn('folder', folder));
  acts.appendChild(smallBtn(ICO_MOVE, t('Move notes in folder'), () => hooks.openMoveFolder(folder)));
  acts.appendChild(smallBtn(ICO_GEO, t('Set folder color'), () => hooks.openFolderColor(folder)));
  acts.appendChild(smallBtn(ICO_TRASH, t('Delete folder'), () => hooks.confirmDeleteFolder(folder)));
  row.appendChild(acts);
  box.appendChild(row);

  const body = el('div', 'f-body');
  const inner = el('div', 'f-body-inner');
  if (!notes.length) inner.appendChild(el('div', 'tree-empty', t('Empty')));
  for (const n of notes) inner.appendChild(noteNode(n));
  body.appendChild(inner);
  box.appendChild(body);

  const toggle = (): void => toggleFolder(box, folder);
  row.onclick = (e) => {
    if ((e.target as HTMLElement).closest('button')) return;
    toggle();
  };
  row.onkeydown = (e) => {
    if ((e.key === 'Enter' || e.key === ' ') && e.target === row) {
      e.preventDefault();
      toggle();
    }
  };
  const open = state.open.has(folder) || !!q;
  row.setAttribute('aria-expanded', String(open));
  if (open) {
    box.classList.add('open');
    body.style.height = 'auto';
  }
  return box;
}

function toggleFolder(box: HTMLElement, folder: string): void {
  const body = $('.f-body', box);
  const row = $('.folder-row', box);
  const isOpen = box.classList.contains('open');
  row.setAttribute('aria-expanded', String(!isOpen));
  if (isOpen) {
    body.style.height = body.scrollHeight + 'px';
    requestAnimationFrame(() => {
      body.style.height = '0px';
    });
    box.classList.remove('open');
    state.open.delete(folder);
    saveOpenFolders(state.open);
    return;
  }
  state.open.add(folder);
  saveOpenFolders(state.open);
  box.classList.add('open');
  body.style.height = body.scrollHeight + 'px';
  body.addEventListener('transitionend', function done(ev) {
    if (ev.propertyName !== 'height') return;
    body.style.height = 'auto';
    body.removeEventListener('transitionend', done);
  });
}

function noteNode(note: NoteRef): HTMLElement {
  const row = el('div', 'note-row');
  row.dataset.path = note.path;
  row.tabIndex = 0;
  row.setAttribute('role', 'link');
  row.classList.toggle('active', state.note === note.path);
  row.appendChild(el('span', 'n-dot'));
  row.appendChild(el('span', 'n-name', esc(noteTitle(note.path))));

  const acts = el('span', 'n-acts');
  acts.appendChild(pinBtn('note', note.path));
  acts.appendChild(smallBtn(ICO_MOVE, t('Move note'), () => hooks.openMoveNote(note.path)));
  row.appendChild(acts);

  row.onclick = (e) => {
    if ((e.target as HTMLElement).closest('button')) return;
    closeDrawer();
    hooks.openNote(note.path);
  };
  row.onkeydown = (e) => {
    if (e.key === 'Enter' && e.target === row) {
      closeDrawer();
      hooks.openNote(note.path);
    }
  };
  return row;
}

function smallBtn(ico: string, title: string, fn: () => void): HTMLElement {
  const b = el('button', '', ico);
  b.type = 'button';
  b.title = title;
  b.setAttribute('aria-label', title);
  b.onclick = (e) => {
    e.stopPropagation();
    fn();
  };
  return b;
}

function pinBtn(kind: 'note' | 'folder', key: string): HTMLElement {
  const pinned = isPinned(kind, key);
  const b = smallBtn(pinned ? ICO_PIN_OFF : ICO_PIN, pinned ? t('Unpin') : t('Pin'), () => {
    togglePin({ kind, key });
    renderTree();
  });
  if (pinned) b.style.color = 'var(--warn)';
  return b;
}

function renderPinned(): void {
  const host = $('#pinnedList');
  host.innerHTML = '';
  const items = pinnedItems().map((p) => ({ ...p, label: p.kind === 'note' ? noteTitle(p.key) : p.key }));
  $('#pinCount').textContent = String(items.length);
  if (!items.length) {
    host.appendChild(el('div', 'tree-empty', t('Pin notes or folders for quick access.')));
    return;
  }
  for (const it of items) {
    const row = el('div', 'pin-row');
    const open = el('button', 'pin-open');
    open.type = 'button';
    open.innerHTML = `<span class="p-tag">${t(it.kind)}</span><span class="p-name" title="${attr(
      it.key,
    )}">${esc(it.label)}</span>`;
    open.onclick = () => {
      closeDrawer();
      if (it.kind === 'note') {
        hooks.openNote(it.key);
      } else {
        state.open.add(it.key);
        saveOpenFolders(state.open);
        hooks.go('vault');
        renderTree();
      }
    };
    const x = el('button', 'p-x', '&#10005;');
    x.type = 'button';
    x.title = t('Unpin');
    x.setAttribute('aria-label', t('Unpin {name}', { name: it.label }));
    x.onclick = () => {
      unpin(it);
      renderTree();
    };
    row.appendChild(open);
    row.appendChild(x);
    host.appendChild(row);
  }
}
