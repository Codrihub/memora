// The Mnemo page (/mnemo): the chat list beside the open chat. The page is built once and
// kept, so a reply keeps streaming while you look at other pages.

import { sift } from '../sift';
import { apiPost } from '../api';
import { $, attr, el, esc, useStyles } from '../dom';
import { relTs } from '../format';
import { Modal } from '../modal';
import { hooks } from '../hooks';
import { onNavigate, setMnemoChat, takeMnemoChat } from '../router';
import { setBarColor, setThemePref, THEME_ICON, THEME_LABEL, themePref, type ThemePref } from '../theme';
import { isBoard, state, type Page } from '../state';
import { notify, toast } from '../toast';
import { icon } from '../ui/icons';
import { lang, t, tn } from '../i18n';
import { openMenu, type MenuItem } from '../vault/ui';
import { VAULT_CSS } from '../vault/styles';
import { plainText } from '../docs/markdown';
import * as A from './api';
import { systemHeader, useControlStyles } from '../control/ui';
import { ChatView, chatWidth, openMnemoSettings, openShown, setChatWidth, type ChatWidth } from './chat';
import { ChatFilter, type ChatKind } from './chat-filter';
import { renderReply } from './md';
import { openUsed, usedIn } from './used';
import { originIcon, originOf, type Origin } from './origin';
import { MNEMO_CSS } from './styles';
import { textSizeHTML, wireTextSize } from './textsize';
import { closePreview } from './art';
import { BACKDROP_CSS, BACKDROPS, mountBackdrop, paintSwatch } from './backdrops';
import { noteSessions, onUnread, unreadOf } from './unread';
import { closeDrawer, hidePeek, openDrawer, showPanel } from '../sidebar';


let root: HTMLElement | null = null;
let chat: ChatView | null = null;
let sessions: A.Session[] = [];
let query = '';
/** Server results for `query` (chats and the messages that matched). */
let found: { query: string; hits: A.SearchHit[] } | null = null;
/** Found chats that show every message that matched, not only the first three. */
const foundAll = new Set<string>();
let searchTimer = 0;

/** Open a chat on the page (from the floating panel's "open full"). */
let pendingOpen: string | null = null;
/** What to bring along when Mnemo opens: a note or folder to attach, text to start with. */
let pendingWith: { scope?: string; text?: string; send?: boolean } | null = null;

/** Open the Mnemo page on chat `id` ('' = a new chat, null = the chat you were in). */
export function openOnPage(id: string | null, extra?: { scope?: string; text?: string; send?: boolean }): void {
  pendingOpen = id;
  pendingWith = extra ?? null;
}

/** Close the page (Ctrl+J from inside it): back where it was opened from. */
export function leaveMnemo(): void {
  leave(false);
}

export async function renderAssistant(): Promise<void> {
  useMnemoStyles();
  const host = $('#view-assistant');
  if (!root) build();
  placeChats();
  if (root!.parentElement !== host) host.replaceChildren(root!);
  // Read before anything redraws the header (which keeps the address in step).
  const fleetAsked = location.hash === FLEET_HASH;
  await refreshList();
  watchRunning();
  paintPrefs();
  const want = pendingOpen;
  const extra = pendingWith;
  const mid = pendingMid;
  pendingOpen = null;
  pendingWith = null;
  pendingMid = 0;
  const fresh = arriving;
  arriving = false;
  // The address names a chat (a reload, a link, Back): open that one.
  const linked = takeMnemoChat();
  if (linked && !want && chat!.session?.id !== linked) {
    await openChat(linked);
    paintHead();
    void A.loadState(true).catch(() => undefined);
    fitViewport();
    return;
  }
  if (linked && chat!.session?.id === linked) return;
  // Coming to Mnemo (menu, button, Ctrl/Cmd+J, Ask Mnemo) always starts a new chat; earlier
  // chats are one tap away in the list. A reply still running keeps its chat on screen.
  if (want) {
    await openChat(want);
    if (mid) chat!.reveal(mid);
  } else if (want === '' || (fresh && !chat!.working)) newChat();
  // /mnemo#fleeting-chat: a shortcut straight to a new fleeting chat.
  openFleetingFromHash(fleetAsked);
  if (extra?.scope) chat!.attachScope(extra.scope);
  if (extra?.text) chat!.prefill(extra.text, !!extra.send);
  paintHead();
  void A.loadState(true).catch(() => undefined);
  if (window.matchMedia('(min-width: 761px)').matches) chat!.focus();
  fitViewport();
}

const FLEET_HASH = '#fleeting-chat';

/** The address says #fleeting-chat: start a new fleeting chat (unless one is open already). */
function openFleetingFromHash(asked = location.hash === FLEET_HASH): void {
  if (!chat || !asked || chat.fleeting) return;
  if (chat.session) newChat();
  chat.setFleeting(true);
  paintHead();
}

/** Keep the address in step: #fleeting-chat while a fleeting chat is open, nothing otherwise. */
function syncFleetHash(): void {
  // Only on Mnemo's own page: the chat lives on (and repaints) after leaving it, and the
  // address of another page must never pick up the mark.
  if (!chat || !root?.isConnected || !location.pathname.startsWith('/mnemo')) return;
  const want = chat.fleeting;
  const has = location.hash === FLEET_HASH;
  if (want === has) return;
  history.replaceState(history.state, '', location.pathname + location.search + (want ? FLEET_HASH : ''));
}

function build(): void {
  // A chat seen here (or news from elsewhere) repaints its row's count.
  onUnread(() => paintList());
  root = el('div', 'mnp');
  root.innerHTML = `
    <main class="mnp-main">
      <header class="mnp-head">
        <button type="button" class="mnp-lists" id="mnpLists" aria-label="${t('Open menu')}" title="${t('Open menu')}" aria-controls="sidebar">${icon('sidebar')}</button>
        <div class="mnp-title"><b id="mnpTitle">${t('New chat')}</b><small id="mnpSub"></small></div>
        <button type="button" class="mn-ibtn mnp-fleet" id="mnpFleet" aria-pressed="false" aria-label="${t('Fleeting chat')}" title="${t('Fleeting chat: not kept, gone when you leave it')}">${icon('incognito')}</button>
        <button type="button" class="mn-ibtn" id="mnpNew2" aria-label="${t('New chat')}" title="${t('New chat')}">${icon('plus')}</button>
        <button type="button" class="mn-ibtn mnp-agbtn" id="mnpAgBtn" aria-label="${t('Agents in this chat')}" title="${t('Agents')}" aria-controls="mnpAgents">${icon(
          'agents',
        )}<span class="mnp-agn" hidden></span></button>
        <button type="button" class="mn-ibtn mnp-artbtn" id="mnpArtBtn" aria-label="${t('Notes, folders and images in this chat')}" title="${t('In this chat')}" aria-controls="mnpArt">${icon(
          'sidebar',
        )}<span class="mnp-artn" hidden></span></button>
        <button type="button" class="mn-ibtn" id="mnpMore" aria-label="${t('Chat actions')}" title="${t('More')}">${icon('more')}</button>
        <span class="mnp-hsep" aria-hidden="true"></span>
        <button type="button" class="mn-ibtn mnp-close" id="mnpClose" aria-label="${t('Close {mnemo}', { mnemo: A.MNEMO })}" title="${t('Close {mnemo} (Esc)', { mnemo: A.MNEMO })}">${icon('close')}</button>
      </header>
      <div class="mnp-chat" id="mnpChat"></div>
    </main>
    <aside class="mnp-art" id="mnpArt" aria-label="${t('In this chat')}">
      <div class="mnp-art-h"><b>${t('In this chat')}</b><button type="button" class="mn-ibtn" id="mnpArtX" aria-label="${t('Close')}" title="${t('Close')}">${icon('close')}</button></div>
      <div class="mnp-art-b" id="mnpArtB"></div>
    </aside>
    <aside class="mnp-agp" id="mnpAgents" aria-label="${t('Agents')}">
      <div class="mnp-art-h"><b>${t('Agents')}</b><small id="mnpAgSub"></small><span class="mnp-grow"></span><button type="button" class="mn-ibtn" id="mnpAgX" aria-label="${t('Close')}" title="${t('Close')}">${icon('close')}</button></div>
      <div class="mnp-agp-b" id="mnpAgB"></div>
    </aside>
    <aside class="mnp-agp mnp-mem" id="mnpMem" aria-label="${t('Chat memory')}">
      <div class="mnp-art-h"><b>${t('Chat memory')}</b><span class="mnp-grow"></span><button type="button" class="mn-ibtn" id="mnpMemX" aria-label="${t('Close')}" title="${t('Close')}">${icon('close')}</button></div>
      <div class="mnp-agp-b mnp-mem-b" id="mnpMemB"></div>
      <div class="mnp-mem-f" id="mnpMemF"></div>
    </aside>
    <div class="mnp-ascrim" id="mnpAScrim"></div>
    <div class="mnp-grip" data-g="right" role="separator" aria-orientation="vertical" aria-label="${t('Resize the side panel')}" tabindex="0" title="${t('Drag to resize · double-click to reset')}"></div>`;
  wireGrips(root);
  buildChats();
  chat = new ChatView({
    scope: () => 'global',
    onChange: (s) => {
      // A fleeting chat is never listed, linked or remembered.
      if (!chat?.fleeting) {
        setMnemoChat(s.id);
        upsert(s);
      }
      paintHead();
    },
    onForget: (id) => {
      sessions = sessions.filter((x) => x.id !== id);
      paintList();
      paintHead();
    },
    onNew: () => {
      setMnemoChat(null);
      paintList();
      paintHead();
    },
    onMessages: () => paintArt(),
    onAgents: () => paintAgents(),
    openAgents: () => setPane('agents', true),
    agentsOpen: () => agentsShown(),
    closeAgents: () => setPane('agents', false),
    openMemory: () => setPane('memory', true),
    onContext: () => paintMemory(),
    // The chat on screen started or finished a reply: its row spins meanwhile.
    onBusy: (on) => {
      const s = chat?.session && sessions.find((x) => x.id === chat!.session!.id);
      if (s) s.running = on;
      paintList();
      if (!on) void refreshList().then(paintList);
      watchRunning();
    },
  });
  const chatBox = root.querySelector<HTMLElement>('#mnpChat')!;
  chatBox.append(chat.el);
  showBackdrop = mountBackdrop(chatBox, true);
  window.addEventListener('hashchange', () => {
    if (root?.isConnected) openFleetingFromHash();
  });
  // One layout on every screen: the header keeps New chat, In this chat, More and Close; the
  // row under it has the model (left) and Fleeting (right, new chats only); Agents sits under
  // the message box with the context meter.
  chat.topRightEl.append(root.querySelector('#mnpFleet')!);
  chat.agentsSlotEl.append(root.querySelector('#mnpAgBtn')!);
  root.querySelector('#mnpAgB')!.append(chat.agents.el);
  paintAgents();
  const q = chats!.querySelector<HTMLInputElement>('#mnpQ')!;
  wireClear(q);
  q.oninput = () => {
    query = q.value.trim().toLowerCase();
    window.clearTimeout(searchTimer);
    foundAll.clear();
    if (query.length < 2) found = null;
    else {
      const want = query;
      // Search what was said, not only the titles (after a short pause in typing).
      searchTimer = window.setTimeout(() => {
        void A.searchChats(want)
          .then((r) => {
            if (query === want) {
              found = { query: want, hits: r.hits };
              paintList();
            }
          })
          .catch(() => undefined);
      }, 220);
    }
    paintList();
  };
  root.querySelector<HTMLElement>('#mnpLists')!.onclick = () => openDrawer();
  root.querySelector<HTMLElement>('#mnpArtBtn')!.onclick = () => setPane('art', !root!.classList.contains('art-open'));
  root.querySelector<HTMLElement>('#mnpArtX')!.onclick = () => setPane('art', false);
  root.querySelector<HTMLElement>('#mnpAScrim')!.onclick = () => {
    setPane('art', false);
    setPane('agents', false);
  };
  root.querySelector<HTMLElement>('#mnpAgBtn')!.onclick = () => setPane('agents', !agentsShown());
  root.querySelector<HTMLElement>('#mnpAgX')!.onclick = () => setPane('agents', false);
  root.querySelector<HTMLElement>('#mnpMemX')!.onclick = () => setPane('memory', false);
  root.querySelector<HTMLElement>('#mnpMem')!.onclick = (e) => {
    const b = (e.target as HTMLElement).closest<HTMLButtonElement>('[data-cx]');
    // Beside the chat the panel may stay; where it covers the chat it makes way for it.
    if (b) void chat!.memoryAction(b, () => window.innerWidth < 1100 && setPane('memory', false));
  };
  root.querySelector<HTMLElement>('#mnpArtB')!.addEventListener('click', (e) => {
    openUsed(e.target as HTMLElement, chat!, () => {
      if (isNarrow() || window.innerWidth < 1100) setPane('art', false);
    });
  });
  const panes = readPanes();
  root.classList.toggle('art-open', panes.art && window.innerWidth >= 1100);
  root.querySelector<HTMLElement>('#mnpNew2')!.onclick = () => newChat();
  // Fleeting: on a new chat it turns the mode on or off; in a fleeting chat it leaves it
  // (deleted) for a new, kept chat.
  root.querySelector<HTMLElement>('#mnpFleet')!.onclick = () => {
    if (chat!.fleeting && chat!.session) {
      newChat();
      toast(t('Fleeting chat left and deleted'), 'ok');
      return;
    }
    if (chat!.session) newChat();
    chat!.setFleeting(!chat!.fleeting);
    paintHead();
    if (!isNarrow()) chat!.focus();
  };
  paintPrefs();
  root.querySelector<HTMLElement>('#mnpClose')!.onclick = () => leave(false);
  document.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || state.page !== 'assistant' || e.defaultPrevented) return;
    // Esc on a board in the chat only leaves the board.
    const on = document.activeElement as HTMLElement | null;
    if (on?.closest?.('.kb')) {
      on.blur();
      return;
    }
    // Esc first closes whatever is open on top (a menu, a picker, a dialog, the chat list).
    if (document.querySelector('.ui-sel-pop,.vx-menu,.side-peek,#app.side-open') || !$('#modalHost').classList.contains('hidden')) return;
    // Esc in the chat search clears it, then leaves the field.
    if (on && chats?.contains(on)) {
      const f = chats.querySelector<HTMLInputElement>('#mnpQ')!;
      if (on === f && f.value) {
        f.value = '';
        f.dispatchEvent(new Event('input'));
      } else on.blur();
      return;
    }
    // The Agents sheet covers the chat on tablets and phones: Esc closes it first.
    if (root!.classList.contains('ag-open') && window.innerWidth < 1100) {
      setPane('agents', false);
      return;
    }
    const box = root!.querySelector<HTMLTextAreaElement>('.mn-comp textarea');
    if (box && document.activeElement === box && box.value.trim()) return;
    leave(false);
  });
  root.querySelector<HTMLElement>('#mnpMore')!.onclick = (e) => headMenu(e.currentTarget as HTMLElement);
  root.querySelector<HTMLElement>('#mnpSub')!.addEventListener('click', (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>('[data-origin-path]');
    if (b) openOrigin(b.dataset.origin || '', b.dataset.originPath || '');
  });
  chats!.querySelector<HTMLElement>('#mnpSelBar')!.onclick = (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>('[data-sel]');
    if (!b) return;
    const act = b.dataset.sel;
    if (act === 'cancel') return select(null);
    if (act === 'all') {
      const ids = visibleIds();
      const every = ids.length > 0 && ids.every((x) => picked!.has(x));
      picked = new Set(every ? [] : ids);
      return paintList();
    }
    if (act === 'delete') askDeleteMany([...(picked || [])]);
  };
  chats!.querySelector<HTMLElement>('#mnpList')!.addEventListener('click', (e) => {
    const t = e.target as HTMLElement;
    const fold = t.closest<HTMLElement>('[data-fold]');
    if (fold) return toggleGroup(fold, 'side');
    const all = t.closest<HTMLElement>('[data-foundall]');
    if (all) {
      foundAll.add(all.dataset.foundall!);
      paintList();
      return;
    }
    const more = t.closest<HTMLElement>('[data-more]');
    const row = t.closest<HTMLElement>('[data-id]');
    if (!row) return;
    const id = row.dataset.id!;
    if (picked) {
      e.stopPropagation();
      if (picked.has(id)) picked.delete(id);
      else picked.add(id);
      paintList();
      return;
    }
    const s = sessions.find((x) => x.id === id);
    if (more) {
      e.stopPropagation();
      if (s) rowMenu(s, more);
      return;
    }
    goChat(id, Number(row.dataset.mid || 0));
  });
}

// ---- the chat list: the sidebar's Mnemo panel ----

/** One list for every screen; `placeChats` moves it to where the screen wants it. */
let chats: HTMLElement | null = null;

/** Empties the search box it sits in; there only while something is typed. */
const CLEAR = `<button type="button" class="mc-qx" aria-label="${t('Clear the search')}" title="${t('Clear the search')}">${icon('close')}</button>`;
function wireClear(q: HTMLInputElement): void {
  q.parentElement!.querySelector<HTMLElement>('.mc-qx')!.onclick = (e) => {
    e.preventDefault();
    q.value = '';
    q.dispatchEvent(new Event('input'));
    q.focus();
  };
}

function buildChats(): void {
  chats = el('div', 'mc');
  chats.innerHTML = `<label class="mc-q">${icon('search')}<input type="search" id="mnpQ" placeholder="${t('Search chats')}" aria-label="${t('Search chats')}" autocomplete="off">${CLEAR}</label>
    <div id="mnpChips" role="group" aria-label="${t('Show')}"></div>
    <div class="mnp-selbar" id="mnpSelBar" hidden></div>
    <nav class="mnp-list" id="mnpList" aria-label="${t('Chat list')}"></nav>
    <footer class="mc-foot"><button type="button" class="mc-t mc-all" data-do="all">${icon('chat')}<span>${t('View all chats')}</span><small id="mnpAllN"></small>${icon('chev')}</button></footer>`;
  chats.addEventListener('click', (e) => {
    if ((e.target as HTMLElement).closest('[data-do=all]')) goAll();
  });
  wireGlance(chats.querySelector<HTMLElement>('#mnpList')!);
}

function placeChats(): void {
  const host = $('#sideMnemo');
  if (chats && chats.parentElement !== host) host.replaceChildren(chats);
}

function useMnemoStyles(): void {
  useStyles('mnemo-css', MNEMO_CSS);
  useStyles('mnemo-page-css', PAGE_CSS);
  useStyles('mnemo-backdrop-css', BACKDROP_CSS);
  useStyles('vx-styles', VAULT_CSS);
}

/** The sidebar shows its Mnemo panel: the chat list goes there, up to date. */
export function showChats(): void {
  useMnemoStyles();
  if (!root) build();
  placeChats();
  paintChatNav();
  void refreshList().then(watchRunning);
}

/** Something in the list was picked: out of the way with it, where it lies over the page. */
function listGone(): void {
  closeDrawer();
  hidePeek();
}

const onPage = (): boolean => state.page === 'assistant';

/** What to show once the page is there, when the list is used from another page. */
let pendingMid = 0;

function goChat(id: string, mid = 0): void {
  listGone();
  if (!onPage()) {
    openOnPage(id);
    pendingMid = mid;
    hooks.go('assistant');
    return;
  }
  void openChat(id).then(() => {
    if (mid) chat!.reveal(mid);
  });
}

export function goNew(): void {
  listGone();
  if (!onPage()) {
    openOnPage('');
    hooks.go('assistant');
    return;
  }
  newChat();
}

export function goAll(): void {
  listGone();
  hooks.go('chats');
}

/** Search what was said: the list comes on screen with its field ready. */
export function searchChats(): void {
  showPanel('mnemo');
  requestAnimationFrame(() => chats?.querySelector<HTMLInputElement>('#mnpQ')?.focus());
}

export function goActivity(): void {
  listGone();
  hooks.go('mnemolog');
}

/** Which of Mnemo's places is on screen: its chats, its activity or the schedules. */
function paintChatNav(): void {
  const now = { schedules: 'schedules', mnemolog: 'activity', assistant: 'all', chats: 'all' }[state.page as string] || '';
  document.querySelectorAll<HTMLElement>('#railMnemo [data-do]').forEach((b) => {
    const on = b.dataset.do === now;
    b.classList.toggle('active', on);
    if (on) b.setAttribute('aria-current', 'page');
    else b.removeAttribute('aria-current');
  });
  const all = chats?.querySelector('.mc-all');
  if (state.page === 'chats') all?.setAttribute('aria-current', 'page');
  else all?.removeAttribute('aria-current');
}
onNavigate(() => {
  if (!chats) return;
  paintList();
  paintChatNav();
});

/** The page Mnemo was opened from, so closing goes back there. */
let from: Page | null = null;
/** Phones: the page follows the part of the screen the keyboard leaves (iOS overlays the
 *  keyboard; Android PWAs sometimes do), so the composer always sits right above it. */
function fitViewport(): void {
  const vv = window.visualViewport;
  const r = document.documentElement;
  if (!vv || state.page !== 'assistant') return;
  r.style.setProperty('--mn-vvh', Math.round(vv.height) + 'px');
  r.style.setProperty('--mn-vvtop', Math.round(vv.offsetTop) + 'px');
  const kb = window.innerHeight - vv.height - vv.offsetTop > 80;
  root?.classList.toggle('kb', kb);
}
window.visualViewport?.addEventListener('resize', fitViewport);
window.visualViewport?.addEventListener('scroll', fitViewport);
onNavigate(() => window.setTimeout(fitViewport, 0));

/** Set when the page was left, so coming back starts a new chat. */
let arriving = true;
onNavigate((page) => {
  if (page !== 'assistant') {
    from = page;
    arriving = true;
    setBarColor('');
  }
});

/** Leave the full-screen chat: back where you came from, or (home) to the Overview. */
function leave(home: boolean): void {
  closeLook();
  listGone();
  if (home || !from) hooks.go('home');
  else if (from === 'vault' && history.length > 1) history.back();
  else hooks.go(from);
}

function newChat(): void {
  setMnemoChat(null);
  chat!.blank();
  paintList();
  paintHead();
  // Phones: no keyboard until the message box is tapped, so the whole new chat stays in view.
  if (!isNarrow()) chat!.focus();
}

const LS_BG = 'memora.mnemo.bg.v1';

/** The scene behind the chat; without a choice, or with one that is gone, the first drawn one. */
function readBg(): string {
  let saved: string | null = null;
  try {
    saved = localStorage.getItem(LS_BG);
  } catch {
    /* storage blocked: the default scene */
  }
  return BACKDROPS.some((b) => b.id === saved) ? saved! : BACKDROPS[1].id;
}

function setBg(id: string): void {
  try {
    localStorage.setItem(LS_BG, id);
  } catch {
    /* lasts until reload */
  }
  paintPrefs();
}

/** Appearance: theme, chat background and text size. A panel above the button on wide
 *  screens, a sheet from the bottom on phones. */
export function lookMenu(at: HTMLElement): void {
  if (closeLook()) return;
  const cur = readBg();
  const sheet = isNarrow();
  const scrim = el('div', 'mnp-lookscrim' + (sheet ? ' dim' : ''));
  const pop = el('div', 'mnp-look' + (sheet ? ' sheet' : ''));
  pop.setAttribute('role', 'dialog');
  pop.setAttribute('aria-label', t('Appearance'));
  pop.innerHTML = `<div class="mnp-look-h"><b>${t('Appearance')}</b><button type="button" class="mn-ibtn" data-look-x aria-label="${t('Close')}" title="${t('Close')}">${icon('close')}</button></div>
    <span class="mnp-look-l">${t('Theme')}</span>
    <div class="mnp-theme" role="radiogroup" aria-label="${t('Theme')}">${(['light', 'dark', 'system'] as ThemePref[])
      .map((th) => `<button type="button" role="radio" data-theme-pick="${th}">${icon(THEME_ICON[th])}<span>${THEME_LABEL[th]}</span></button>`)
      .join('')}</div>
    <span class="mnp-look-l">${t('Chat background')}</span>
    <div class="mnp-bgpop-g">${BACKDROPS.map(
      (b) =>
        `<button type="button" class="mnp-bgopt${b.id === cur ? ' on' : ''}" data-pick-bg="${b.id}" aria-pressed="${b.id === cur}"><i class="mnp-bgsw"><canvas data-scene="${b.id}"></canvas></i><span>${esc(
          b.label,
        )}</span></button>`,
    ).join('')}</div>
    <span class="mnp-look-l">${t('Text size')}</span>
    <div class="mnp-look-fs">${textSizeHTML('look')}</div>
    <span class="mnp-look-l mnp-look-wl">${t('Chat width')}</span>
    <div class="mnp-theme mnp-look-w" role="radiogroup" aria-label="${t('Chat width')}">${(Object.keys(WIDTH_LABEL) as ChatWidth[])
      .map((w) => `<button type="button" role="radio" data-width-pick="${w}"><span>${WIDTH_LABEL[w]}</span></button>`)
      .join('')}</div>`;
  document.body.append(scrim, pop);
  if (!sheet) {
    const r = at.getBoundingClientRect();
    const w = Math.min(280, window.innerWidth - 24);
    pop.style.width = w + 'px';
    const bar = at.closest('.side-rail')?.getBoundingClientRect();
    if (bar) {
      // Beside the rail and level with its icon, as the account menu is.
      if (document.documentElement.dir === 'rtl') pop.style.right = window.innerWidth - bar.left + 8 + 'px';
      else pop.style.left = bar.right + 8 + 'px';
      pop.style.bottom = Math.max(10, Math.min(window.innerHeight - r.bottom, window.innerHeight - pop.offsetHeight - 12)) + 'px';
      pop.style.maxHeight = window.innerHeight - 22 + 'px';
    } else {
      pop.style.left = Math.max(12, Math.min(window.innerWidth - w - 12, r.left)) + 'px';
      if (r.top > 420) {
        pop.style.bottom = window.innerHeight - r.top + 8 + 'px';
        // A short landscape screen: the panel scrolls rather than running off the top.
        pop.style.maxHeight = r.top - 20 + 'px';
      } else pop.style.top = r.bottom + 8 + 'px';
    }
  }
  at.setAttribute('aria-expanded', 'true');
  wireTextSize(pop.querySelector<HTMLElement>('.mnp-look-fs')!);
  pop.querySelectorAll<HTMLElement>('[data-theme-pick]').forEach((b) => {
    b.onclick = () => {
      setThemePref(b.dataset.themePick as ThemePref);
      paintPrefs();
    };
  });
  pop.querySelectorAll<HTMLElement>('[data-pick-bg]').forEach((b) => {
    b.onclick = () => setBg(b.dataset.pickBg!);
  });
  pop.querySelectorAll<HTMLElement>('[data-width-pick]').forEach((b) => {
    b.onclick = () => {
      setChatWidth(b.dataset.widthPick as ChatWidth);
      paintPrefs();
    };
  });
  pop.querySelector<HTMLElement>('[data-look-x]')!.onclick = () => closeLook();
  scrim.onclick = () => closeLook();
  const key = (e: KeyboardEvent): void => {
    if (e.key === 'Escape') {
      e.stopPropagation();
      e.preventDefault();
      closeLook();
    }
  };
  document.addEventListener('keydown', key, true);
  lookOff = () => {
    document.removeEventListener('keydown', key, true);
    at.setAttribute('aria-expanded', 'false');
    pop.classList.remove('on');
    scrim.classList.remove('on');
    window.setTimeout(() => {
      pop.remove();
      scrim.remove();
    }, 200);
    at.focus({ preventScroll: true });
  };
  paintPrefs();
  void pop.offsetHeight;
  requestAnimationFrame(() => {
    pop.classList.add('on');
    scrim.classList.add('on');
  });
}

let lookOff: (() => void) | null = null;
let showBackdrop: ((id: string, night?: boolean) => void) | null = null;

const WIDTH_LABEL: Record<ChatWidth, string> = { compact: t('Compact'), wide: t('Wide'), full: t('Full') };

/** Close the Appearance panel; true when it was open. */
function closeLook(): boolean {
  if (!lookOff) return false;
  const f = lookOff;
  lookOff = null;
  f();
  return true;
}

/** The theme switch and the background tiles show what is on now. */
function paintPrefs(): void {
  if (!root) return;
  const th = themePref();
  document.querySelectorAll<HTMLElement>('.mnp-look [data-theme-pick]').forEach((b) => {
    const on = b.dataset.themePick === th;
    b.classList.toggle('on', on);
    b.setAttribute('aria-checked', String(on));
  });
  const w = chatWidth();
  document.querySelectorAll<HTMLElement>('.mnp-look [data-width-pick]').forEach((b) => {
    const on = b.dataset.widthPick === w;
    b.classList.toggle('on', on);
    b.setAttribute('aria-checked', String(on));
  });
  const bg = readBg();
  root.dataset.bg = bg;
  showBackdrop?.(bg, !!chat?.fleeting);
  document.querySelectorAll<HTMLCanvasElement>('.mnp-look [data-scene]').forEach((c) => paintSwatch(c, c.dataset.scene!));
  const sub = root.querySelector('#mnpLookSub');
  if (sub) sub.textContent = t('{theme} · {bg} background', { theme: THEME_LABEL[th], bg: BACKDROPS.find((b) => b.id === bg)!.label });
  document.querySelectorAll<HTMLElement>('.mnp-look [data-pick-bg]').forEach((x) => {
    const on = x.dataset.pickBg === bg;
    x.classList.toggle('on', on);
    x.setAttribute('aria-pressed', String(on));
  });
}

const LS_PANES = 'memora.mnemo.panes.v1';
const isNarrow = (): boolean => window.matchMedia('(max-width: 760px)').matches;
function readPanes(): { art: boolean } {
  try {
    return { art: false, ...(JSON.parse(localStorage.getItem(LS_PANES) || '{}') as object) };
  } catch {
    return { art: false };
  }
}

/** Open or close the "In this chat" panel (remembered here) or the Agents panel. */
/** The Agents panel is on screen (the chat's memory shares its place). */
const agentsShown = (): boolean => !!root?.classList.contains('ag-open') && root.dataset.side !== 'memory';

/** Fill the memory panel while it is on screen. */
function paintMemory(): void {
  if (!root?.classList.contains('ag-open') || root.dataset.side !== 'memory') return;
  const d = chat!.memoryDetails();
  root.querySelector('#mnpMemB')!.innerHTML = d.html;
  root.querySelector('#mnpMemF')!.innerHTML = d.actions;
}

function setPane(which: 'art' | 'agents' | 'memory', open: boolean): void {
  if (!root) return;
  if (which !== 'art') {
    // Agents and the chat's memory take the place of "In this chat": one panel at a time. They
    // are not remembered (they follow the chat).
    if (open) {
      root.classList.remove('art-open');
      root.dataset.side = which;
      closePreview();
    }
    root.classList.toggle('ag-open', open);
    root.querySelector('#mnpAgBtn')?.setAttribute('aria-expanded', String(agentsShown()));
    paintMemory();
    return;
  }
  root.classList.toggle('art-open', open);
  if (open) {
    root.classList.remove('ag-open');
    paintArt();
  }
  try {
    localStorage.setItem(LS_PANES, JSON.stringify({ ...readPanes(), [which]: open }));
  } catch {
    /* storage blocked: lasts until reload */
  }
}

/** The "In this chat" panel: every note, folder, image and the vault this chat touched. */
function paintArt(): void {
  if (!root || !chat) return;
  const u = usedIn(chat);
  const n = root.querySelector<HTMLElement>('.mnp-artn')!;
  n.hidden = !u.total;
  n.textContent = String(u.total);
  root.querySelector<HTMLElement>('#mnpArtB')!.innerHTML =
    u.html || `<p class="mnp-art-none">${t('Pages {mnemo} writes, and the notes, folders and images this chat attaches, reads, changes or shows you collect here.', { mnemo: A.MNEMO })}</p>`;
}

/** The Agents button: shown once the chat has had sub-agents, with how many run now. */
function paintAgents(): void {
  if (!root || !chat) return;
  const { running, total } = chat.agents.counts();
  const b = root.querySelector<HTMLElement>('#mnpAgBtn')!;
    // Always beside Think and the meter; the panel says when there are none yet.
  b.hidden = false;
  b.classList.toggle('none', !total);
  b.classList.toggle('run', running > 0);
  const n = b.querySelector<HTMLElement>('.mnp-agn')!;
  n.hidden = !running;
  n.textContent = String(running);
  const lbl = running ? t('Agents: {n} working', { n: running }) : t('Agents in this chat');
  b.title = lbl;
  b.setAttribute('aria-label', lbl);
  root.querySelector('#mnpAgSub')!.textContent = total ? (running ? t('{running} working · {total} in this chat', { running, total }) : t('{total} in this chat', { total })) : '';
  // The panel stays open with its empty note when the chat has no sub-agents yet.
}

async function openChat(id: string): Promise<void> {
  setMnemoChat(id);
  // The address names this chat: its title shows at once, not "New chat", while it loads.
  const known = sessions.find((x) => x.id === id);
  if (root && known) {
    root.querySelector('#mnpTitle')!.textContent = known.title;
    root.querySelector('#mnpSub')!.textContent = t('Opening…');
  }
  await chat!.open(id);
  // A chat that is gone (deleted, another server): back to a new one.
  if (chat!.session?.id !== id) setMnemoChat(null);
  paintList();
  paintHead();
}

/** While a reply runs in any chat (one you left, or an @mnemo request), check the list now
 *  and then so its row stops spinning when it is done. */
let runTimer = 0;
function watchRunning(): void {
  if (runTimer || !sessions.some((s) => s.running)) return;
  runTimer = window.setInterval(() => {
    if ((!onPage() && state.page !== 'chats' && !chats?.offsetParent) || document.hidden) return;
    void refreshList().then(() => {
      paintList();
      if (!sessions.some((s) => s.running)) {
        window.clearInterval(runTimer);
        runTimer = 0;
      }
    });
  }, 4000);
}

async function refreshList(): Promise<void> {
  try {
    sessions = (await A.listSessions()).sessions;
    noteSessions(sessions);
  } catch (e) {
    sessions = [];
    const list = chats?.querySelector('#mnpList');
    if (list) list.innerHTML = `<p class="mnp-none">${esc((e as Error).message)}</p>`;
    return;
  }
  paintList();
}

function upsert(s: A.Session): void {
  const i = sessions.findIndex((x) => x.id === s.id);
  if (i >= 0) sessions[i] = { ...sessions[i], ...s };
  else sessions.unshift(s);
  noteSessions(sessions);
  paintList();
}

/** How many chats the side list shows; the rest are in All chats. */
const RECENT = 30;

const listFilter = new ChatFilter();

function kindOf(s: A.Session): ChatKind {
  const o = chatOrigin(s);
  if (o) return ({ note: 'notes', board: 'boards', folder: 'folders' } as const)[o.kind];
  // An @mnemo request whose note is not known any more still is one about a note.
  return s.title.startsWith(A.NOTE_TASK_PREFIX) ? 'notes' : 'chats';
}

/** The side list and All chats each remember their own folded groups (Pinned, Today, a month…). */
type Place = 'side' | 'all';
const LS_SHUT: Record<Place, string> = { side: 'memora.mnemo.groups.shut', all: 'memora.mnemo.all.shut' };
const shutNow: Partial<Record<Place, Set<string>>> = {};
function shutGroups(at: Place): Set<string> {
  const had = shutNow[at];
  if (had) return had;
  let kept: string[] = [];
  try {
    const v = JSON.parse(localStorage.getItem(LS_SHUT[at]) || '[]') as unknown;
    if (Array.isArray(v)) kept = v.map(String);
  } catch {
    /* all open */
  }
  return (shutNow[at] = new Set(kept));
}

/** Fold or unfold the group whose name was pressed, where it was pressed. */
function toggleGroup(name: HTMLElement, at: Place): void {
  const key = name.dataset.fold!;
  const shut = shutGroups(at);
  if (!shut.delete(key)) shut.add(key);
  name.parentElement!.classList.toggle('shut', shut.has(key));
  name.setAttribute('aria-expanded', String(!shut.has(key)));
  try {
    localStorage.setItem(LS_SHUT[at], JSON.stringify([...shut]));
  } catch {
    /* lasts until reload */
  }
}

/** Chats by when they were last used, each group folding under its name; what is found or
 *  searched for never hides in a folded one. */
function groupsHTML(at: Place, list: A.Session[], rows: (items: A.Session[]) => string, searching: boolean): string {
  const groups = new Map<string, { name: string; items: A.Session[] }>();
  for (const s of list) {
    const b = bucket(s);
    if (!groups.has(b.key)) groups.set(b.key, { name: b.name, items: [] });
    groups.get(b.key)!.items.push(s);
  }
  return [...groups]
    .map(([key, g]) => {
      const open = searching || !shutGroups(at).has(key);
      const news = g.items.reduce((n, s) => n + (s.running || s.archived ? 0 : unreadOf(s)), 0);
      return `<section class="mnp-sec${at === 'all' ? ' ac-g' : ''}${open ? '' : ' shut'}" aria-label="${attr(g.name)}"><button type="button" class="mnp-g" data-fold="${attr(key)}" aria-expanded="${open}"${searching ? ' disabled' : ''}><span>${esc(g.name)}</span><small>${g.items.length}</small>${
        news ? `<em class="mnp-g-new" role="img" aria-label="${tn(news, '{n} new message', '{n} new messages')}"></em>` : ''
      }<i class="mnp-g-line" aria-hidden="true"></i>${icon('chev-down', 'i mnp-g-chev')}</button><div class="mnp-fold"><div>${rows(g.items)}</div></div></section>`;
    })
    .join('');
}

/** Where chat `s` was started: a note, a board or a folder; null for a normal chat. */
function chatOrigin(s: A.Session): Origin | null {
  return originOf(s.origin, s.scope, isBoard);
}

/** "From the note Plan", said the same way everywhere. */
function originWords(o: Origin): string {
  return o.kind === 'board' ? t('From the board {name}', { name: o.name }) : o.kind === 'folder' ? t('From the folder {name}', { name: o.name }) : t('From the note {name}', { name: o.name });
}

/** A link to where a chat was started: an outline icon and its name. */
function originChip(o: Origin): string {
  const words = originWords(o);
  return `<button type="button" class="mnp-from" data-origin="${attr(o.kind)}" data-origin-path="${attr(o.path)}" title="${attr(`${words} · ${o.path}`)}" aria-label="${attr(words)}">${icon(
    originIcon(o),
  )}<span>${esc(o.name)}</span></button>`;
}

/** Open where a chat was started (a note or board, or the folder in the vault). */
function openOrigin(kind: string, path: string): void {
  if (!path) return;
  openShown(kind === 'folder' ? 'folder' : 'note', path);
}
function paintChips(): void {
  const box = chats?.querySelector<HTMLElement>('#mnpChips');
  if (!box) return;
  listFilter.paint(box, kinds(), {}, paintList);
}

/** Every chat as the filters count it. */
const kinds = (): { kind: ChatKind; archived: boolean }[] => sessions.map((s) => ({ kind: kindOf(s), archived: !!s.archived }));

/** One chat row (side list and All chats); `sel` is null when not selecting. */
/** What a chat is, at a glance: a chat, one about a note (or asked from it), or about a
 *  folder; a spinner while Mnemo works in it. */
function kindIcon(s: A.Session): string {
  if (s.running) return `<span class="mnp-kind run" title="${t('{mnemo} is working on this', { mnemo: A.MNEMO })}"><i class="mnp-spin"></i></span>`;
  const o = chatOrigin(s);
  // An @mnemo request whose note is not known any more still reads as one about a note.
  const k = o ? o.kind : s.title.startsWith(A.NOTE_TASK_PREFIX) ? 'note' : 'chat';
  const tip = o ? originWords(o) : k === 'note' ? t('About a note') : t('Chat');
  return `<span class="mnp-kind ${k}" title="${attr(tip)}" aria-label="${attr(tip)}">${icon(o ? originIcon(o) : k)}</span>`;
}

/** The last message of a chat as one plain line for the chat lists ('' when there is none). */
function previewHTML(s: A.Session): string {
  if (!s.preview?.text) return '';
  // The server cuts long messages, so a mark can be left without its pair.
  const text = plainText(s.preview.text.replace(/==(?:\{[^{}]*\})?(?=\S)|(?<=\S)==/g, '')).replace(/\*\*|`/g, '').replace(/(^|\s)#{1,6}\s+/g, '$1');
  return `${s.preview.role === 'user' ? `<em>${t('You:')}</em> ` : ''}${esc(text)}`;
}

function rowHTML(s: A.Session, cur: string | undefined, sel: boolean | null): string {
  const news = s.running || s.id === cur ? 0 : s.archived ? 0 : unreadOf(s);
  const picking = sel !== null;
  const title = s.title.startsWith(A.NOTE_TASK_PREFIX) ? s.title.slice(A.NOTE_TASK_PREFIX.length) : s.title;
  return `<div class="mnp-row${s.id === cur && !picking ? ' on' : ''}${s.running ? ' run' : ''}${news ? ' unread' : ''}${sel ? ' sel' : ''}" data-id="${attr(s.id)}" role="${picking ? 'checkbox' : 'button'}" tabindex="0"${
    picking ? ` aria-checked="${sel}"` : ` aria-current="${s.id === cur}"`
  }${CAN_HOVER.matches ? '' : ` title="${attr(rowTip(s, title))}"`}>
      ${picking ? `<span class="mnp-check" aria-hidden="true">${sel ? icon('check') : ''}</span>` : ''}
      <b>${esc(title)}</b>${news ? `<span class="mnp-newn" title="${tn(news, '{n} new message', '{n} new messages')}" aria-label="${tn(news, '{n} new message', '{n} new messages')}">${news > 99 ? '99+' : news}</span>` : ''}${s.running || kindOf(s) !== 'chats' ? kindIcon(s) : ''}<time class="mnp-row-ts" datetime="${new Date(s.updated_at * 1000).toISOString()}">${esc(shortAgo(s.updated_at))}</time>
      ${picking ? '' : `<button type="button" class="mn-ibtn mnp-row-more" data-more aria-label="${t('Chat actions')}">${icon('more')}</button>`}</div>`;
}


const CAN_HOVER = window.matchMedia('(hover: hover) and (min-width: 761px)');
const words = new Map<string, Promise<{ role: string; text: string; at: number }>>();
let glance: HTMLElement | null = null;
let glanceTimer = 0;

function hideGlance(): void {
  window.clearTimeout(glanceTimer);
  glance?.remove();
  glance = null;
}

/** The last thing said in a chat, beside its row while the pointer rests on it. */
function wireGlance(list: HTMLElement): void {
  const show = async (row: HTMLElement): Promise<void> => {
    const s = sessions.find((x) => x.id === row.dataset.id);
    if (!s || picked) return;
    const key = `${s.id} ${s.updated_at} ${s.messages}`;
    if (!words.has(key)) words.set(key, A.lastWords(s.id));
    let w;
    try {
      w = await words.get(key)!;
    } catch {
      words.delete(key);
      return;
    }
    if (!row.isConnected || !row.matches(':hover') || document.querySelector('.vx-menu')) return;
    glance?.remove();
    const card = el('div', 'mnp-gl');
    card.dataset.for = s.id;
    const o = chatOrigin(s);
    const title = s.title.startsWith(A.NOTE_TASK_PREFIX) ? s.title.slice(A.NOTE_TASK_PREFIX.length) : s.title;
    card.innerHTML = `<div class="mnp-gl-h"><b>${esc(title)}</b><small>${tn(s.messages, '{n} message', '{n} messages')}</small></div>
      <div class="mnp-gl-b"><div inert>${o ? `<p class="mnp-gl-o">${esc(originWords(o))}</p>` : ''}${w.text ? `${w.role === 'user' ? `<em>${t('You:')}</em>` : ''}<div class="mn-md">${renderReply(w.text)}</div>` : `<p>${t('No messages yet')}</p>`}</div></div>
      <small class="mnp-gl-t">${esc(new Date((w.at || s.updated_at) * 1000).toLocaleString(lang(), { dateStyle: 'medium', timeStyle: 'short' }))}</small>`;
    card.onmouseenter = () => window.clearTimeout(glanceTimer);
    card.onmouseleave = later;
    document.body.append(card);
    glance = card;
    const r = row.getBoundingClientRect();
    const edge = chats!.getBoundingClientRect();
    const rtl = document.documentElement.dir === 'rtl';
    card.style.left = `${rtl ? Math.max(8, edge.left - card.offsetWidth - 8) : Math.min(window.innerWidth - card.offsetWidth - 8, edge.right + 8)}px`;
    card.style.top = `${Math.max(8, Math.min(r.top - 8, window.innerHeight - card.offsetHeight - 8))}px`;
  };
  const later = (): void => {
    window.clearTimeout(glanceTimer);
    glanceTimer = window.setTimeout(hideGlance, 160);
  };
  list.addEventListener('mouseover', (e) => {
    if (!CAN_HOVER.matches) return;
    const row = (e.target as HTMLElement).closest<HTMLElement>('.mnp-row:not(.mnp-res)');
    if (!row) return later();
    window.clearTimeout(glanceTimer);
    if (glance?.dataset.for === row.dataset.id) return;
    glanceTimer = window.setTimeout(() => void show(row), glance ? 60 : 350);
  });
  list.addEventListener('mouseleave', later);
  for (const ev of ['scroll', 'click', 'wheel']) list.addEventListener(ev, hideGlance, { passive: true });
}

/** A row's tip: its title, and where it was started. */
function rowTip(s: A.Session, title: string): string {
  const o = chatOrigin(s);
  return o ? `${title} · ${originWords(o)}` : title;
}

/** A chat in All chats: what kind it is, then its title, its last message and, unless it is a chat
 *  of its own, where it was started. The model is only in its tip. */
function allRowHTML(s: A.Session, sel: boolean | null): string {
  const news = s.running || s.archived ? 0 : unreadOf(s);
  const picking = sel !== null;
  const o = chatOrigin(s);
  const title = s.title.startsWith(A.NOTE_TASK_PREFIX) ? s.title.slice(A.NOTE_TASK_PREFIX.length) : s.title;
  const model = s.model ? A.modelLabel(A.mnemoState(), s.model) : t('Default model');
  const when = new Date(s.updated_at * 1000);
  const fresh = tn(news, '{n} new message', '{n} new messages');
  return `<div class="mnp-row ac-row${s.running ? ' run' : ''}${news ? ' unread' : ''}${sel ? ' sel' : ''}" data-id="${attr(s.id)}" role="${picking ? 'checkbox' : 'button'}" tabindex="0"${picking ? ` aria-checked="${sel}"` : ''} title="${attr(`${rowTip(s, title)} · ${model}`)}">
      ${picking ? `<span class="mnp-check" aria-hidden="true">${sel ? icon('check') : ''}</span>` : kindIcon(s)}
      <span class="ac-main"><span class="ac-t"><b>${esc(title)}</b>${news ? `<span class="mnp-newn" title="${fresh}" aria-label="${fresh}">${news > 99 ? '99+' : news}</span>` : ''}</span><small>${previewHTML(s) || t('No messages yet')}</small>${o ? originChip(o) : ''}</span>
      <time class="ac-ts" datetime="${when.toISOString()}" title="${attr(when.toLocaleString())}">${esc(shortAgo(s.updated_at))}</time>
      ${picking ? '' : `<button type="button" class="mn-ibtn mnp-row-more" data-more aria-label="${t('Chat actions')}">${icon('more')}</button>`}</div>`;
}

/** How long ago, in a few characters: now, 5m, 3h, 2d, 3w, then the date. */
function shortAgo(ts: number): string {
  const sec = Math.max(0, Date.now() / 1000 - ts);
  if (sec < 60) return t('now');
  if (sec < 3600) return t('{n}m', { n: Math.floor(sec / 60) });
  if (sec < 86_400) return t('{n}h', { n: Math.floor(sec / 3600) });
  if (sec < 7 * 86_400) return t('{n}d', { n: Math.floor(sec / 86_400) });
  if (sec < 30 * 86_400) return t('{n}w', { n: Math.floor(sec / (7 * 86_400)) });
  const d = new Date(ts * 1000);
  const same = d.getFullYear() === new Date().getFullYear();
  return d.toLocaleDateString('en-US', same ? { month: 'short', day: 'numeric' } : { month: 'short', year: 'numeric' });
}

function rowKeys(list: HTMLElement): void {
  list.querySelectorAll<HTMLElement>('.mnp-row').forEach((r) => {
    r.onkeydown = (e) => {
      // A button inside the row (its menu, where it was started) does its own thing.
      if (e.target !== r && (e.target as HTMLElement).closest('button')) return;
      if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        r.click();
      }
    };
  });
}

/** Archive or bring back a chat; archiving offers Undo. */
async function setArchived(s: A.Session, on: boolean): Promise<void> {
  try {
    afterUpdate((await A.updateSession(s.id, { archived: on })).session);
    if (on) notify(t('Chat archived'), 'ok', 6000, { label: t('Undo'), run: () => void setArchived(s, false) });
    else toast(t('Chat back in the list'), 'ok');
  } catch (e) {
    fail(e);
  }
}

// ---- All chats (/mnemo/chats): every chat, archived ones too ----

let allQuery = '';
const allFilter = new ChatFilter();
let allPicked: Set<string> | null = null;
let allBox: HTMLElement | null = null;

export async function renderAllChats(): Promise<void> {
  useControlStyles();
  useMnemoStyles();
  if (!root) build();
  const host = $('#view-chats');
  if (!allBox) {
    allBox = el('div', 'cc ac');
    allBox.innerHTML = `${systemHeader(
      'schedules',
      t('All chats'),
      '<span id="acSub"></span>',
      `<button type="button" class="btn" id="acSel">${t('Select')}</button><button type="button" class="btn primary" id="acNew">${icon('plus')}<span>${t('New chat')}</span></button>`,
    )}
      <div class="ac-bar"><label class="mc-q">${icon('search')}<input type="search" id="acQ" placeholder="${t('Search chats')}" aria-label="${t('Search chats')}" autocomplete="off">${CLEAR}</label><div id="acChips" role="group" aria-label="${t('Show')}"></div></div>
      <div class="mnp-selbar" id="acSelBar" hidden></div>
      <div id="acList"></div>`;
    wireAll(allBox);
  }
  if (allBox.parentElement !== host) host.replaceChildren(allBox);
  paintAll();
  await refreshList();
  watchRunning();
}

function paintAll(): void {
  if (!allBox || state.page !== 'chats') return;
  const list = allBox.querySelector<HTMLElement>('#acList')!;
  const live = sessions.filter((s) => !s.archived);
  allBox.querySelector('#acSub')!.textContent = tn(live.length, '{n} chat', '{n} chats');
  allFilter.paint(allBox.querySelector<HTMLElement>('#acChips')!, kinds(), { archived: true }, paintAll);
  const q = allQuery;
  const shown = sift(
    sessions.filter((s) => allFilter.shows(kindOf(s), !!s.archived)),
    q,
    (s) => s.title + ' ' + A.scopeLabel(s.scope),
  )
    .sort((a, b) => Number(b.pinned) - Number(a.pinned) || b.updated_at - a.updated_at);
  // Pinned first, then by when: Today, Yesterday, Previous 7 days, months.
  list.innerHTML =
    groupsHTML('all', shown, (items) => items.map((s) => allRowHTML(s, allPicked ? allPicked.has(s.id) : null)).join(''), !!q) || `<p class="ac-none">${q ? t('No chat matches.') : t('No chats yet. Ask {mnemo} something to start one.', { mnemo: A.MNEMO })}</p>`;
  rowKeys(list);
  const bar = allBox.querySelector<HTMLElement>('#acSelBar')!;
  bar.hidden = !allPicked;
  allBox.classList.toggle('selecting', !!allPicked);
  allBox.querySelector<HTMLButtonElement>('#acSel')!.disabled = !!allPicked || !sessions.length;
  if (allPicked) {
    const n = allPicked.size;
    bar.innerHTML = `<span class="mnp-seln">${n ? t('{n} selected', { n }) : t('Pick chats')}</span>
      <button type="button" class="mnp-selb" data-asel="archive"${n ? '' : ' disabled'}>${icon('archive')}<span>${t('Archive')}</span></button>
      <button type="button" class="mnp-selb danger" data-asel="delete"${n ? '' : ' disabled'}>${icon('trash')}<span>${t('Delete')}</span></button>
      <button type="button" class="mn-ibtn" data-asel="cancel" aria-label="${t('Stop selecting')}" title="${t('Done')}">${icon('close')}</button>`;
  }
}

function wireAll(box: HTMLElement): void {
  const q = box.querySelector<HTMLInputElement>('#acQ')!;
  wireClear(q);
  q.oninput = () => {
    allQuery = q.value.trim().toLowerCase();
    paintAll();
  };
  box.querySelector<HTMLElement>('#acNew')!.onclick = goNew;
  box.querySelector<HTMLElement>('#acSel')!.onclick = () => {
    allPicked = new Set();
    paintAll();
  };
  box.querySelector<HTMLElement>('#acSelBar')!.onclick = async (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>('[data-asel]');
    if (!b || !allPicked) return;
    const ids = [...allPicked];
    allPicked = null;
    if (b.dataset.asel === 'cancel') return paintAll();
    if (b.dataset.asel === 'delete') {
      paintAll();
      return askDeleteMany(ids);
    }
    try {
      const done = await Promise.all(ids.map((id) => A.updateSession(id, { archived: true })));
      done.forEach((r) => upsert(r.session));
      notify(tn(ids.length, '{n} chat archived', '{n} chats archived'), 'ok', 6000, {
        label: t('Undo'),
        run: () => void Promise.all(ids.map((id) => A.updateSession(id, { archived: false }))).then((rs) => rs.forEach((r) => upsert(r.session)), fail),
      });
    } catch (err) {
      fail(err);
    }
    paintAll();
  };
  box.querySelector<HTMLElement>('#acList')!.addEventListener('click', (e) => {
    const at = e.target as HTMLElement;
    const fold = at.closest<HTMLElement>('[data-fold]');
    if (fold) return toggleGroup(fold, 'all');
    const id = at.closest<HTMLElement>('.ac-row')?.dataset.id;
    if (!id) return;
    if (allPicked) {
      if (!allPicked.delete(id)) allPicked.add(id);
      return paintAll();
    }
    // Where the chat was started: open that note, board or folder.
    const from = at.closest<HTMLElement>('[data-origin-path]');
    if (from) return openOrigin(from.dataset.origin || '', from.dataset.originPath || '');
    const more = at.closest<HTMLElement>('[data-more]');
    const s = sessions.find((x) => x.id === id);
    if (more) {
      if (s) rowMenu(s, more);
      return;
    }
    goChat(id);
  });
}

/** The group a chat falls in: a name to show and a key that stays the same in every language. */
function bucket(s: A.Session): { key: string; name: string } {
  if (s.pinned) return { key: 'pinned', name: t('Pinned') };
  const d = new Date(s.updated_at * 1000);
  const now = new Date();
  const day = (x: Date): number => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const diff = Math.round((day(now) - day(d)) / 86_400_000);
  if (diff < 1) return { key: 'today', name: t('Today') };
  if (diff < 2) return { key: 'yesterday', name: t('Yesterday') };
  if (diff < 7) return { key: 'week', name: t('Previous 7 days') };
  if (diff < 30) return { key: 'month', name: t('Previous 30 days') };
  // Older chats by month: "October", or "October 2025" in an earlier year.
  const month = d.toLocaleString('en-US', { month: 'long' });
  return { key: `${d.getFullYear()}-${d.getMonth() + 1}`, name: d.getFullYear() === now.getFullYear() ? month : `${month} ${d.getFullYear()}` };
}

/** `text` with each word of the query marked. */
function marked(text: string, q: string): string {
  let out = esc(text);
  for (const w of q.split(/\s+/).filter((x) => x.length > 1).slice(0, 6)) {
    const re = new RegExp(esc(w).replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'gi');
    out = out.replace(re, (m) => `<mark>${m}</mark>`);
  }
  return out;
}

/** A chat's title; a chat asked with @mnemo in a note gets a small @ (the note's path as its tip). */
function titleHTML(title: string, q = '', scope = ''): string {
  if (title.startsWith(A.NOTE_TASK_PREFIX)) {
    const tip = scope.startsWith('note:') ? scope.slice(5) : t('Asked with @mnemo in a note');
    return `<span class="mnp-at" title="${attr(tip)}" aria-label="${attr(t('From a note: {tip}', { tip }))}">@</span>${marked(title.slice(A.NOTE_TASK_PREFIX.length), q)}`;
  }
  return marked(title, q);
}

/** A found piece of a message without its Markdown signs. */
const plainHit = (text: string): string => text.replace(/`+|\*\*|==/g, '').replace(/(^|\s)#{1,6}\s+/g, '$1');

/** Search results: each chat once, with the messages that matched (tap one to jump to it). */
function paintFound(list: HTMLElement): boolean {
  if (!found || found.query !== query) return false;
  const chats = new Map<string, A.SearchHit[]>();
  for (const h of found.hits) {
    if (!chats.has(h.chat)) chats.set(h.chat, []);
    if (h.message_id != null) chats.get(h.chat)!.push(h);
  }
  if (!chats.size) {
    list.innerHTML = `<p class="mnp-none">${t('Nothing in your chats says “{query}”.', { query: esc(query) })}</p>`;
    return true;
  }
  const n = found.hits.filter((h) => h.message_id != null).length;
  let html = `<div class="mnp-g">${n ? tn(n, '{n} message in {chats}', '{n} messages in {chats}', { chats: tn(chats.size, '{n} chat', '{n} chats') }) : tn(chats.size, '{n} chat', '{n} chats')}</div>`;
  for (const [id, hits] of chats) {
    const s = sessions.find((x) => x.id === id);
    const h0 = found.hits.find((h) => h.chat === id)!;
    const shown = foundAll.has(id) ? hits : hits.slice(0, 3);
    html += `<section class="mnp-fd"><div class="mnp-row mnp-res" data-id="${attr(id)}" role="button" tabindex="0">
      <span class="mnp-row-t"><b>${titleHTML(s?.title || h0.title, query, s?.scope || h0.scope)}</b><small>${esc(relTs(s?.updated_at || h0.at))}</small></span></div>${shown
        .map(
          (h) =>
            `<button type="button" class="mnp-hit" data-id="${attr(id)}" data-mid="${h.message_id}"><em>${h.role === 'user' ? t('You') : A.MNEMO}</em><span>${marked(plainHit(h.snippet), query)}</span></button>`,
        )
        .join('')}${hits.length > shown.length ? `<button type="button" class="mnp-hit-more" data-foundall="${attr(id)}">${t('+{n} more in this chat', { n: hits.length - shown.length })}</button>` : ''}</section>`;
  }
  list.innerHTML = html;
  return true;
}

function paintList(): void {
  const list = chats?.querySelector<HTMLElement>('#mnpList');
  if (!list) return;
  paintSelBar();
  chats!.querySelector('#mnpAllN')!.textContent = sessions.length ? String(sessions.length) : '';
  if (query.length >= 2 && paintFound(list)) return;
  // Archived chats stay out of the list (search still finds them); the newest few show.
  paintChips();
  const matching = (query ? sift(sessions, query, (s) => s.title + ' ' + A.scopeLabel(s.scope)) : sessions.filter((s) => listFilter.shows(kindOf(s), !!s.archived)))
    .sort((a, b) => Number(b.pinned) - Number(a.pinned) || b.updated_at - a.updated_at);
  // Pinned chats always show, apart; then the newest others.
  const shown = query || picked ? matching : [...matching.filter((x) => x.pinned), ...matching.filter((x) => !x.pinned).slice(0, RECENT)];
  paintAll();
  if (!shown.length) {
    list.innerHTML = `<p class="mnp-none">${query ? t('No chat matches.') : sessions.length ? t('Every chat is archived.') : t('No chats yet. Ask {mnemo} something to start one.', { mnemo: A.MNEMO })}</p>`;
    return;
  }
  const cur = onPage() ? chat?.session?.id : undefined;
  // Pinned chats, then the others by when, each group folding under its name.
  list.innerHTML = groupsHTML('side', shown, (items) => items.map((s) => rowHTML(s, cur, picked ? picked.has(s.id) : null)).join(''), !!query);
  rowKeys(list);
}

function paintHead(): void {
  syncFleetHash();
  if (!root) return;
  const s = chat?.session;
  const fleet = !!chat?.fleeting;
  root.classList.toggle('fleeting', fleet);
  showBackdrop?.(readBg(), fleet);
  setBarColor(fleet && location.pathname.startsWith('/mnemo') ? '#0d0d0f' : '');
  const fb = root.querySelector<HTMLElement>('#mnpFleet')!;
  // Only a new chat can become fleeting (and a fleeting chat shows it, to leave it).
  // Only before the first message: on a new chat it turns fleeting on, in an empty fleeting
  // chat it goes back to a normal one (once a message is sent, New chat leaves it).
  fb.hidden = !!s;
  fb.innerHTML = icon(fleet ? 'chat' : 'incognito');
  fb.setAttribute('aria-label', fleet ? t('Back to a normal chat') : t('Fleeting chat'));
  fb.setAttribute('aria-pressed', String(fleet));
  fb.title = fleet ? t('Back to a normal chat') : t('Fleeting chat: not kept, gone when you leave it');
  if (fleet) {
    root.querySelector('#mnpTitle')!.textContent = t('Fleeting chat');
    root.querySelector('#mnpTitle')!.classList.remove('task');
    root.querySelector('#mnpSub')!.textContent = t('Not kept · gone when you leave it');
    return;
  }
  root.querySelector('#mnpTitle')!.textContent = s?.title || t('New chat');
  root.querySelector('#mnpTitle')!.classList.toggle('task', !!s?.title.startsWith(A.NOTE_TASK_PREFIX));
  // Where the chat was started, as a link to it; then how long it is.
  const o = s ? chatOrigin({ ...s, origin: s.origin ?? sessions.find((x) => x.id === s.id)?.origin }) : null;
  const sub = root.querySelector<HTMLElement>('#mnpSub')!;
  if (!s) sub.textContent = t('A chat about your whole vault');
  else if (o) {
    const words = originWords(o);
    sub.innerHTML = `<button type="button" class="mnp-sub-from" data-origin="${attr(o.kind)}" data-origin-path="${attr(o.path)}" title="${attr(`${words} · ${o.path}`)}" aria-label="${attr(words)}">${icon(originIcon(o))}<span>${esc(o.name)}</span></button><span> · ${esc(
      tn(s.messages, '{n} message', '{n} messages'),
    )}</span>`;
  } else sub.textContent = `${A.scopeLabel(s.scope)} · ${tn(s.messages, '{n} message', '{n} messages')}`;
}

/** The ⋯ in the header: this chat's actions (once it has started), the chat list and settings. */
function headMenu(at: HTMLElement): void {
  const s0 = chat?.session;
  const s = s0 ? (sessions.find((x) => x.id === s0.id) ?? s0) : s0;
  const forChat: MenuItem[] = [
    { label: t('Rename'), icon: icon('edit', 'vx-i'), disabled: !s, run: () => s && rename(s) },
    {
      label: s?.pinned ? t('Unpin') : t('Pin to the top'),
      icon: icon('pin', 'vx-i'),
      disabled: !s,
      run: () => s && void A.updateSession(s.id, { pinned: !s.pinned }).then((r) => afterUpdate(r.session), fail),
    },
    {
      label: s?.archived ? t('Unarchive') : t('Archive'),
      icon: icon('archive', 'vx-i'),
      disabled: !s,
      run: () => s && void setArchived(s, !s.archived),
    },
    ...exportItems(s),
    { label: t('Delete chat'), icon: icon('trash', 'vx-i'), danger: !!s, disabled: !s, run: () => s && askDelete(s) },
    { sep: true, label: '' },
  ];
  // A new chat on a phone: its sheet leaves out the actions that cannot work yet, so it stays short.
  const head: MenuItem[] = s
    ? forChat
    : isNarrow()
      ? []
      : [{ label: t('New chat: these work once you send a message'), icon: icon('info', 'vx-i'), disabled: true }, { sep: true, label: '' }, ...forChat];
  openMenu(
    [
      ...head,
      { label: t('All chats'), icon: icon('chat', 'vx-i'), run: goAll },
      { label: t('Select chats'), icon: icon('check', 'vx-i'), run: () => select(new Set()) },
      { label: t('Clean up chats…'), icon: icon('trash', 'vx-i'), run: () => cleanUp() },
      { label: t('{mnemo} activity', { mnemo: A.MNEMO }), icon: icon('activity', 'vx-i'), run: goActivity },
      { label: t('Appearance'), icon: icon('sun', 'vx-i'), run: () => lookMenu(at) },
      { label: t('{mnemo} settings: models and keys', { mnemo: A.MNEMO }), icon: icon('settings', 'vx-i'), run: () => openMnemoSettings() },
      { label: t('Back to Memora'), icon: icon('overview', 'vx-i'), run: () => leave(true) },
    ],
    at,
  );
}

/** Download a chat as a Markdown file. */
function downloadChat(s: A.Session): void {
  const a = document.createElement('a');
  a.href = A.exportUrl(s.id);
  a.download = '';
  document.body.append(a);
  a.click();
  a.remove();
}

/** Keep a chat in the vault: a Markdown note in the folder "Mnemo chats". */
async function saveChatNote(s: A.Session): Promise<void> {
  try {
    const res = await fetch(A.exportUrl(s.id), { credentials: 'same-origin', cache: 'no-store' });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const content = await res.text();
    const title = s.title.startsWith(A.NOTE_TASK_PREFIX) ? s.title.slice(A.NOTE_TASK_PREFIX.length) : s.title;
    const r = await apiPost<{ path: string }>('/api/create', { title: `Chat - ${title}`.slice(0, 100), folder: 'Mnemo chats', content });
    void hooks.loadCore();
    notify(t('Saved as a note in {folder}', { folder: 'Mnemo chats' }), 'ok', 6000, { label: t('Open'), run: () => hooks.openNote(r.path) });
  } catch (e) {
    fail(e);
  }
}

/** The export entries of a chat's menus. */
function exportItems(s: A.Session | null | undefined): { label: string; icon: string; disabled?: boolean; run: () => void }[] {
  return [
    { label: t('Download as Markdown'), icon: icon('download', 'vx-i'), disabled: !s, run: () => s && downloadChat(s) },
    { label: t('Save as a note'), icon: icon('note', 'vx-i'), disabled: !s, run: () => s && void saveChatNote(s) },
  ];
}

function rowMenu(s: A.Session, at: HTMLElement): void {
  openMenu(
    [
      { label: t('Rename'), icon: icon('edit', 'vx-i'), run: () => rename(s) },
      {
        label: s.pinned ? t('Unpin') : t('Pin to the top'),
        icon: icon('pin', 'vx-i'),
        run: () => void A.updateSession(s.id, { pinned: !s.pinned }).then((r) => afterUpdate(r.session), fail),
      },
      { label: s.archived ? t('Unarchive') : t('Archive'), icon: icon('archive', 'vx-i'), run: () => void setArchived(s, !s.archived) },
      ...exportItems(s),
      {
        label: t('Select'),
        icon: icon('check', 'vx-i'),
        run: () => {
          if (state.page === 'chats') {
            allPicked = new Set([s.id]);
            paintAll();
          } else select(new Set([s.id]));
        },
      },
      { sep: true, label: '' },
      { label: t('Delete chat'), icon: icon('trash', 'vx-i'), danger: true, run: () => askDelete(s) },
    ],
    at,
  );
}

function fail(e: unknown): void {
  toast((e as Error).message, 'err');
}

function afterUpdate(s: A.Session): void {
  upsert(s);
  if (chat?.session?.id === s.id) chat.session = { ...chat.session, ...s };
  paintHead();
}

function rename(s: A.Session): void {
  const body = el('div', 'mnp-ren', `<label class="mnp-ren-l">${t('Name')}<input type="text" maxlength="80" value="${attr(s.title)}"></label>`);
  const input = body.querySelector('input')!;
  const save = async (): Promise<void> => {
    const title = input.value.trim();
    if (!title) return;
    try {
      afterUpdate((await A.updateSession(s.id, { title })).session);
      Modal.close();
    } catch (e) {
      fail(e);
    }
  };
  input.onkeydown = (e) => {
    if (e.key === 'Enter') void save();
  };
  Modal.open({
    title: t('Rename chat'),
    body,
    actions: [
      { label: t('Cancel'), cls: 'ghost', run: () => Modal.close() },
      { label: t('Save'), cls: 'primary', run: save },
    ],
  });
  window.setTimeout(() => input.select(), 30);
}

// ---- many chats at once: pick them in the list, or clean up by age, or all ----

/** The chats picked in the list while selecting; null when not selecting. */
let picked: Set<string> | null = null;

function select(start: Set<string> | null): void {
  picked = start;
  root?.classList.toggle('selecting', !!start);
  chats?.classList.toggle('selecting', !!start);
  if (start) showPanel('mnemo');
  paintList();
}

function visibleIds(): string[] {
  return Array.from(chats?.querySelectorAll<HTMLElement>('#mnpList .mnp-row[data-id]') || []).map((r) => r.dataset.id!);
}

function paintSelBar(): void {
  const bar = chats?.querySelector<HTMLElement>('#mnpSelBar');
  if (!bar) return;
  bar.hidden = !picked;
  if (!picked) return;
  const n = picked.size;
  bar.innerHTML = `<span class="mnp-seln">${n ? t('{n} selected', { n }) : t('Pick chats')}</span>
    <button type="button" class="mnp-selb" data-sel="all">${t('All')}</button>
    <button type="button" class="mnp-selb danger" data-sel="delete"${n ? '' : ' disabled'}>${icon('trash')}<span>${t('Delete')}</span></button>
    <button type="button" class="mn-ibtn" data-sel="cancel" aria-label="${t('Stop selecting')}" title="${t('Done')}">${icon('close')}</button>`;
}

/** The list's ⋯: pick chats, clean up old ones, or delete them all. */
export function chatsMenu(at: HTMLElement): void {
  openMenu(
    [
      { label: t('Select chats'), icon: icon('check', 'vx-i'), run: () => select(new Set()) },
      { label: t('Clean up chats…'), icon: icon('refresh', 'vx-i'), run: () => cleanUp() },
      { sep: true, label: '' },
      { label: t('Delete all chats…'), icon: icon('trash', 'vx-i'), danger: true, disabled: !sessions.length, run: () => cleanUp(true) },
    ],
    at,
  );
}

function afterPrune(r: { deleted: number; skipped: number }): void {
  const cur = chat?.session?.id;
  void refreshList().then(() => {
    if (cur && !sessions.some((x) => x.id === cur)) newChat();
    paintList();
  });
  Modal.close();
  toast(
    `${tn(r.deleted, '{n} chat deleted', '{n} chats deleted')}${r.skipped ? t(', {n} still answering left as they are', { n: r.skipped }) : ''}`,
    r.deleted ? 'ok' : 'info',
  );
}

function askDeleteMany(ids: string[]): void {
  if (!ids.length) return;
  Modal.confirm(
    tn(ids.length, 'Delete {n} chat?', 'Delete {n} chats?'),
    t('They and their messages are removed for good. Your notes are not touched.'),
    t('Delete {n}', { n: ids.length }),
    async () => {
      try {
        afterPrune(await A.pruneSessions({ ids }));
        select(null);
      } catch (e) {
        fail(e);
      }
    },
  );
}

/** Delete chats nobody has touched for a while, or all of them (pinned ones kept unless asked). */
function cleanUp(all = false): void {
  const DAY = 86_400;
  const now = Date.now() / 1000;
  const opts = [
    { v: '7', label: t('Older than 7 days') },
    { v: '30', label: t('Older than 30 days') },
    { v: '90', label: t('Older than 90 days') },
    { v: 'all', label: t('All chats') },
  ];
  const body = el(
    'div',
    'mnp-clean',
    `<div class="mnp-clean-o" role="radiogroup" aria-label="${t('Which chats')}">${opts
      .map(
        (o) =>
          `<label class="mnp-clean-r"><input type="radio" name="mnpClean" value="${o.v}"${(all ? o.v === 'all' : o.v === '30') ? ' checked' : ''}><span>${o.label}</span><em data-n="${o.v}"></em></label>`,
      )
      .join('')}</div>
    <label class="mnp-clean-k"><input type="checkbox" checked data-keep><span>${t('Keep pinned chats')}</span></label>
    <p class="mnp-clean-p">${t('Deleted chats and their messages are gone for good. Your notes are not touched, and a chat that is answering right now is left alone.')}</p>`,
  );
  const count = (v: string, keep: boolean): number =>
    sessions.filter((s) => !(keep && s.pinned) && !s.running && (v === 'all' || s.updated_at < now - Number(v) * DAY)).length;
  const paint = (): void => {
    const keep = body.querySelector<HTMLInputElement>('[data-keep]')!.checked;
    body.querySelectorAll<HTMLElement>('[data-n]').forEach((e) => (e.textContent = String(count(e.dataset.n!, keep))));
    const v = body.querySelector<HTMLInputElement>('input[name=mnpClean]:checked')!.value;
    const n = count(v, keep);
    const go = document.querySelector<HTMLButtonElement>('.mnp-clean-go');
    if (go) {
      go.disabled = !n;
      go.textContent = n ? tn(n, 'Delete {n} chat', 'Delete {n} chats') : t('Nothing to delete');
    }
  };
  body.onchange = paint;
  Modal.open({
    title: all ? t('Delete all chats') : t('Clean up chats'),
    sub: tn(sessions.length, '{n} chat in {mnemo}', '{n} chats in {mnemo}', { mnemo: A.MNEMO }),
    body,
    onOpen: () => paint(),
    actions: [
      { label: t('Cancel'), cls: 'ghost', run: () => Modal.close() },
      {
        label: t('Delete'),
        cls: 'danger mnp-clean-go',
        run: async () => {
          const v = body.querySelector<HTMLInputElement>('input[name=mnpClean]:checked')!.value;
          const keep = body.querySelector<HTMLInputElement>('[data-keep]')!.checked;
          try {
            afterPrune(await A.pruneSessions(v === 'all' ? { all: true, keep_pinned: keep } : { older_than_days: Number(v), keep_pinned: keep }));
          } catch (e) {
            fail(e);
          }
        },
      },
    ],
  });
}

function askDelete(s: A.Session): void {
  Modal.confirm(t('Delete this chat?'), t('“{title}” and its messages are removed. Your notes are not touched.', { title: s.title }), t('Delete chat'), async () => {
    try {
      await A.deleteSession(s.id);
      sessions = sessions.filter((x) => x.id !== s.id);
      if (chat?.session?.id === s.id) newChat();
      else paintList();
      Modal.close();
      toast(t('Chat deleted'), 'ok');
    } catch (e) {
      fail(e);
    }
  });
}

// ---- the resizable side panel (desktop): Agents or In this chat ----

type Grip = 'ag' | 'art';
const GRIP_LS: Record<Grip, string> = { ag: 'mn-w-agents', art: 'mn-w-art' };
const GRIP_VAR: Record<Grip, string> = { ag: '--aw-ag', art: '--aw-art' };
const GRIP_CLS: Record<Grip, string> = { ag: 'aw-ag', art: 'aw-art' };
/** Each pane's narrowest and widest; the chat beside it keeps at least CHAT_ROOM. */
const GRIP_MIN: Record<Grip, number> = { ag: 380, art: 340 };
const GRIP_MAX: Record<Grip, number> = { ag: 760, art: 640 };
const CHAT_ROOM = 440;

function gripRead(g: Grip): number {
  try {
    return Number(localStorage.getItem(GRIP_LS[g])) || 0;
  } catch {
    return 0;
  }
}

function paneWidth(r: HTMLElement): number {
  return [...r.querySelectorAll<HTMLElement>(':scope>:is(.mnp-art,.mnp-agp)')].find((p) => getComputedStyle(p).display !== 'none' && getComputedStyle(p).visibility !== 'hidden')?.getBoundingClientRect().width || 0;
}

/** A width that leaves both the pane and the chat their room. */
function gripFit(r: HTMLElement, g: Grip, w: number): number {
  const page = r.getBoundingClientRect().width;
  const max = Math.max(GRIP_MIN[g], Math.min(GRIP_MAX[g], page - CHAT_ROOM));
  return Math.round(Math.min(max, Math.max(GRIP_MIN[g], w)));
}

function gripSet(r: HTMLElement, g: Grip, w: number | null, save = false): void {
  if (!w) {
    r.style.removeProperty(GRIP_VAR[g]);
    r.classList.remove(GRIP_CLS[g]);
  } else {
    r.style.setProperty(GRIP_VAR[g], `${w}px`);
    r.classList.add(GRIP_CLS[g]);
  }
  if (!save) return;
  try {
    if (w) localStorage.setItem(GRIP_LS[g], String(w));
    else localStorage.removeItem(GRIP_LS[g]);
  } catch {
    /* lasts until reload */
  }
}

/** Drag (or arrow keys on) the edge of the side panel to change its width;
 *  a double-click goes back to the default. Widths are kept per pane on this device. */
function wireGrips(r: HTMLElement): void {
  const which = (): Grip => (r.classList.contains('ag-open') ? 'ag' : 'art');
  const fitAll = (): void => {
    for (const g of ['ag', 'art'] as Grip[]) {
      const w = gripRead(g);
      if (w) gripSet(r, g, gripFit(r, g, w));
    }
  };
  fitAll();
  window.addEventListener('resize', () => {
    if (r.isConnected) fitAll();
  });
  r.querySelectorAll<HTMLElement>('.mnp-grip').forEach((grip) => {
    const rtl = (): boolean => getComputedStyle(r).direction === 'rtl';
    // The side panel grows toward the chat: leftward in a left-to-right page.
    const sign = (): number => (rtl() ? 1 : -1);
    grip.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      const g = which();
      const x0 = e.clientX;
      const w0 = paneWidth(r);
      let w = w0;
      grip.setPointerCapture(e.pointerId);
      r.classList.add('resizing');
      const move = (ev: PointerEvent): void => {
        w = gripFit(r, g, w0 + (ev.clientX - x0) * sign());
        gripSet(r, g, w);
      };
      const up = (): void => {
        grip.removeEventListener('pointermove', move);
        grip.removeEventListener('pointerup', up);
        grip.removeEventListener('pointercancel', up);
        r.classList.remove('resizing');
        if (w !== w0) gripSet(r, g, w, true);
        window.dispatchEvent(new Event('resize'));
      };
      grip.addEventListener('pointermove', move);
      grip.addEventListener('pointerup', up);
      grip.addEventListener('pointercancel', up);
    });
    grip.addEventListener('dblclick', () => {
      gripSet(r, which(), null, true);
      window.dispatchEvent(new Event('resize'));
    });
    grip.addEventListener('keydown', (e) => {
      if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
      e.preventDefault();
      const g = which();
      const d = (e.key === 'ArrowRight' ? 1 : -1) * (e.shiftKey ? 48 : 16) * sign();
      gripSet(r, g, gripFit(r, g, paneWidth(r) + d), true);
    });
  });
}

/** The chat list: a panel of the sidebar, a whole screen on phones. */
const CHATS_CSS = `
.mc{flex:1;display:flex;flex-direction:column;min-width:0;min-height:0}
.mc-q{flex:none;display:flex;align-items:center;gap:11px;height:38px;margin:0 10px;padding:0 12px;border-radius:10px;background:var(--surface-2);color:var(--muted);cursor:text}
.mc-q .i{flex:none;width:18px;height:18px;stroke-width:1.7}
.mc-q input{flex:1;min-width:0;padding:0;border:0;background:none;box-shadow:none;font:inherit;font-size:14px;font-weight:450;color:var(--fg);outline:none}
.mc-q input::placeholder{color:var(--muted);opacity:1}
.mc-q input::-webkit-search-cancel-button{display:none}
.mc-qx{flex:none;display:grid;place-items:center;width:28px;height:28px;margin-inline-end:-6px;padding:0;border:0;border-radius:8px;background:none;color:var(--muted);cursor:pointer}
.mc-qx:hover{background:var(--hover);color:var(--fg)}
.mc-qx:focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
.mc-qx .i{width:15px;height:15px;stroke-width:2}
.mc-q input:placeholder-shown~.mc-qx{display:none}
@media (pointer:coarse){.mc-qx{width:38px;height:38px;margin-inline-end:-10px}}
.mc .mnp-selbar{margin:12px 10px 0;gap:4px;padding:5px 4px 5px 10px}
.mc .mnp-seln{white-space:nowrap}
.mc .mnp-selb{padding:0 8px}
.mc .mnp-list{flex:1;min-height:0;margin-top:10px;padding:0 10px 14px;overflow-y:auto;overscroll-behavior:contain}
/* Pinned, Today, Yesterday: a quiet name that folds its chats, and dots that run out toward the
   edge. Titles are light to read down; only a chat with news is bold. */
.mc .mnp-sec+.mnp-sec{margin-top:10px}
.mnp-g{display:flex;align-items:center;gap:8px;width:100%;min-height:34px;margin:0;padding:0 12px;border:0;border-radius:9px;background:none;font:inherit;font-size:12px;font-weight:470;text-align:start;color:color-mix(in srgb,var(--muted) 90%,transparent)}
.mc .mnp-g{position:sticky;top:0;z-index:2;background:var(--side-bg)}
button.mnp-g{cursor:pointer;transition:color var(--dur-1)}
button.mnp-g:disabled{cursor:default}
button.mnp-g:not(:disabled):hover{color:var(--fg)}
.mnp-g:focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
.mnp-g>span{flex:none;max-width:70%;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.mnp-g small{flex:none;font-size:11.5px;font-weight:500;opacity:.75;font-variant-numeric:tabular-nums}
.mnp-g-line{flex:1;min-width:0;height:4px;margin-inline-start:4px;background:radial-gradient(circle,currentColor 1px,transparent 1.5px) 0 50%/8px 4px repeat-x;opacity:.6;-webkit-mask:linear-gradient(90deg,#000,transparent);mask:linear-gradient(90deg,#000,transparent)}
[dir=rtl] .mnp-g-line{-webkit-mask:linear-gradient(270deg,#000,transparent);mask:linear-gradient(270deg,#000,transparent)}
.mnp-g-chev{flex:none;width:15px;height:15px;stroke-width:2;transition:transform .22s var(--ease-out,ease-out)}
.mnp-g:disabled .mnp-g-chev{display:none}
.shut>.mnp-g .mnp-g-chev{transform:rotate(-90deg)}
[dir=rtl] .shut>.mnp-g .mnp-g-chev{transform:rotate(90deg)}
/* News in a folded group still shows. */
.mnp-g-new{display:none;flex:none;width:7px;height:7px;border-radius:50%;background:var(--accent)}
.shut>.mnp-g .mnp-g-new{display:block}
.mnp-fold{display:grid;grid-template-rows:1fr;transition:grid-template-rows .24s var(--ease-out,ease-out),visibility 0s}
.mnp-fold>div{min-width:0;min-height:0;overflow:hidden}
.shut>.mnp-fold{grid-template-rows:0fr;visibility:hidden;transition:grid-template-rows .24s var(--ease-out,ease-out),visibility 0s linear .24s}
@media (prefers-reduced-motion:reduce){.mnp-fold,.shut>.mnp-fold,.mnp-g-chev{transition:none}}
.mc .mnp-row{gap:8px;min-height:40px;padding:0 12px;border-radius:9px}
.mc .mnp-row>b{flex:1;min-width:0;font-size:14.5px;font-weight:520;color:color-mix(in srgb,var(--fg) 90%,transparent);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.mc .mnp-row+.mnp-row{margin-top:1px}
.mc .mnp-row:hover{background:var(--hover)}
.mc .mnp-row.on{background:var(--side-on)}
.mc .mnp-row.on::before{display:none}
.mc .mnp-row.sel{background:var(--accent-soft)}
.mc .mnp-res .mnp-row-t{gap:3px}
.mc .mnp-row:is(:hover,:focus-visible,.on,.unread)>b{color:var(--fg)}
.mc .mnp-row.on>b{font-weight:580}
.mc .mnp-row.unread>b{font-weight:650}
.mc .mnp-row .mnp-row-ts{display:inline;flex:none;font-size:11.5px;font-weight:450;color:var(--muted);white-space:nowrap}
.mc.selecting .mnp-row-ts{display:none!important}
.mc .mnp-check{margin-inline-end:8px}
/* What a chat is about, small beside its time; a plain chat needs no sign, and every title starts
   on the same line. */
.mc .mnp-kind{width:15px;height:15px;border-radius:0;background:none;color:var(--muted)}
.mc .mnp-kind .i{width:15px;height:15px}
.mc .mnp-kind .mnp-spin{width:12px;height:12px}
/* Something new: a dot here, how many of them on All chats. */
.mc .mnp-newn{display:block!important;width:7px;min-width:7px;height:7px;padding:0;font-size:0}
/* The right edge is one column: the time, and in its place the actions while the row is pointed at. */
.mc .mnp-row .mnp-row-more{position:absolute;inset-inline-end:5px;top:6px;display:grid;width:30px;height:28px;border-radius:8px;color:var(--muted);opacity:0}
.mc .mnp-row .mnp-row-more:hover{background:var(--hover);color:var(--fg)}
@media (hover:hover){.mc:not(.selecting) .mnp-row:is(:hover,:focus-within) .mnp-row-ts{visibility:hidden}}
.mc .mnp-row:is(:hover,:focus-within) .mnp-row-more{opacity:1}
.mc .mnp-row .mnp-row-more .i{width:16px;height:16px}
.mc .mnp-res{min-height:0;padding:10px 12px;border-radius:0}
.mc .mnp-none{padding:16px 12px}
.mc-foot{flex:none;display:grid;gap:2px;padding:8px 10px 0;border-top:1px solid var(--line)}
.mc-all span{flex:1;text-align:start}
.mc-all small{font-size:12px;font-weight:450;color:var(--muted);font-variant-numeric:tabular-nums}
.mc-all .i:last-child{width:14px;height:14px}
.mc-all[aria-current=page]{background:var(--side-on);color:var(--fg)}
.mc-t{display:flex;align-items:center;gap:9px;min-width:0;height:38px;padding:0 10px 0 12px;border-radius:9px;color:var(--text-2);font-size:13.5px;font-weight:500;transition:background var(--dur-1),color var(--dur-1)}
.mc-t span{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.mc-t .i{width:18px;height:18px;color:var(--muted)}
.mc-t:is(:hover,[aria-expanded=true]){background:var(--hover);color:var(--fg)}
.mnp-lists{display:none}
/* All chats: a page like the others, its rows following the room it has. */
.ac{container:ac/inline-size}
.ac-bar{display:flex;align-items:center;gap:12px;flex-wrap:wrap;margin:0 0 8px}
.ac-bar .mc-q{flex:1 1 260px;max-width:420px;height:40px;margin:0}
.ac>.mnp-selbar{margin:12px 0 4px}
.ac-g{margin-top:14px}
.ac .mnp-g{min-height:40px;padding:0 6px;font-size:13.5px}
.ac .mnp-g small{font-size:12.5px}
.ac .ac-row{align-items:flex-start;gap:14px;min-height:0;margin:0;padding:14px 8px 14px 12px;border-radius:12px;color:var(--fg)}
.ac .ac-row+.ac-row::before{content:"";position:absolute;inset:0 12px auto;inset-inline-start:60px;width:auto;height:1px;border-radius:0;background:var(--line)}
.ac .ac-row:hover{background:var(--hover)}
.ac .ac-row:hover::before,.ac .ac-row:hover+.ac-row::before{opacity:0}
.ac .ac-row.sel{background:var(--accent-soft)}
.ac .ac-row:focus-visible{outline-offset:-3px}
.ac-main{flex:1;min-width:0;display:flex;flex-direction:column;gap:4px}
.ac-t{display:flex;align-items:center;gap:9px;min-width:0}
.ac-t b{min-width:0;font-size:15.5px;font-weight:560;line-height:1.35;letter-spacing:-.005em;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.ac-row.unread .ac-t b{font-weight:660}
/* What kind of chat it is: a chat, or one started from a note, a board or a folder. */
.ac-row>.mnp-kind{width:34px;height:34px;margin-top:2px;border-radius:10px}
.ac-row>.mnp-kind .i{width:17px;height:17px}
.ac-row>.mnp-check{margin:3px 8px 0}
.ac-main small{font-size:13.5px;line-height:1.45;color:var(--muted);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.ac-main small em{font-style:normal;color:var(--text-2)}
.ac-row .mnp-newn{display:inline-grid!important;min-width:18px;height:18px;padding:0 5px;font-size:10.5px}
/* Where it was started, under what was last said. */
.ac-row .mnp-from{align-self:flex-start;height:26px;margin:1px 0 -3px -7px;padding:0 7px;border:0;font-size:13px;font-weight:500;color:var(--text-2)}
.ac-row .mnp-from:hover{background:var(--surface-3,var(--hover))}
.ac-ts{flex:none;min-width:52px;line-height:21px;font-size:13px;color:var(--muted);text-align:end;font-variant-numeric:tabular-nums;white-space:nowrap}
.ac-row .mnp-row-more{display:grid;flex:none;width:36px;height:34px;color:var(--muted);opacity:.7}
/* With a pointer the actions take the place of the time, so every time ends on one line. */
@media (hover:hover) and (min-width:761px){
  .ac .ac-row{padding-inline-end:12px}
  .ac-row .mnp-row-more{position:absolute;inset-inline-end:6px;top:8px;opacity:0}
  .ac-row:is(:hover,:focus-within) .mnp-row-more{opacity:1}
  .ac:not(.selecting) .ac-row:is(:hover,:focus-within) .ac-ts{visibility:hidden}
}
.ac-none{margin:24px 0 0;padding:44px 20px;border:1px dashed var(--line-strong);border-radius:16px;text-align:center;font-size:14px;color:var(--muted)}
/* Narrow: the last message in two lines. */
@container ac (max-width:640px){
  .ac-bar .mc-q{flex-basis:100%;max-width:none;height:44px}
  .ac .ac-row{gap:12px;padding:14px 0 14px 6px}
  .ac .ac-row+.ac-row::before{inset-inline:52px 6px}
  .ac-t b{font-size:16px}
  .ac-main small{font-size:14px;white-space:normal;display:-webkit-box;-webkit-line-clamp:2;-webkit-box-orient:vertical}
  .ac-row .mnp-from{height:32px}
  .ac-ts{min-width:0}
  .ac-row .mnp-row-more{margin:-6px 0 0 -10px}
  .ac.selecting .ac-row{padding-inline-end:8px}
}
@media (hover:none),(pointer:coarse){.mc .mnp-row{min-height:46px}.mc:not(.selecting) .mnp-row:not(.mnp-res){padding-inline-end:42px}.mc .mnp-row .mnp-row-more{inset-inline-end:0;top:3px;width:40px;height:40px;opacity:.8}}
/* One row: the chat, and one side pane (In this chat or Agents, in the same cell). */
.mnp>.mnp-main{grid-column:1;grid-row:1}
@media (min-width:1100px){.mnp>:is(.mnp-art,.mnp-agp){grid-column:2;grid-row:1}}
@media (min-width:761px){
  .mnp-head{padding-inline:24px 14px}
  .mnp-head :is(.mnp-close,.mnp-hsep){display:none}
}
/* Phones: the list lies in the sidebar's drawer; larger rows for thumbs. */
@media (max-width:760px){
  .mnp-lists{display:grid;place-items:center;flex:none;width:40px;height:40px;border-radius:12px;color:var(--fg)}
  .mnp-lists .i{width:20px;height:20px}
  .mnp-lists:active{background:var(--hover)}
  .mc-q{height:44px;margin:0 14px;border-radius:12px}
  .mc-q input{font-size:16px}
  .mc .mnp-selbar{margin-inline:14px}
  .mc .mnp-list{margin-top:6px;padding:0 8px 16px}
  .mc .mnp-row{min-height:48px}
  .mc .mnp-row>b{font-size:16px}
  .mc .mnp-g{min-height:42px;font-size:13.5px}
  .mc .mnp-g small{font-size:12.5px}
  .mc-t{height:46px;font-size:15px}
}
`;

const PAGE_CSS = `
/* The chat has a header of its own; on phones it takes the whole screen. */
:root[data-page=assistant] #topbar{display:none}
@media (max-width:760px){
  :root[data-page=assistant] #tabbar{display:none!important}
  :root[data-page=assistant] #view-assistant{position:fixed;inset:0;z-index:40;background:var(--bg);padding:var(--safe-t,0px) 0 var(--safe-b,0px)!important}
}
#view-assistant{padding:0!important;overflow:hidden}

:root.mn-pv-split .mnp{--aw:0px}
:root.mn-pv-split .mnp-art,:root.mn-pv-split .mnp-agp,:root.mn-pv-split .mnp-ascrim{visibility:hidden}

.mnp-hsep{width:1px;height:20px;margin:0 4px;background:var(--line)}
.mnp-close .i{width:18px;height:18px;stroke-width:2}
/* The chat's bar and that of the panel beside it are one line. */
.mnp{--bar:52px;--aw:0px;display:grid;grid-template-columns:minmax(0,1fr) var(--aw);height:100%;min-height:0;position:relative;
  transition:grid-template-columns .25s var(--ease-out,ease-out)}

/* As wide as it reads well; the chat beside it keeps its room first. */
.mnp.art-open{--aw:clamp(340px,calc(100% - 440px),400px)}
.mnp-art{min-width:0;overflow:hidden}

.mnp-artbtn{position:relative}
.mnp-artbtn .i{transform:scaleX(-1)}
.mnp.art-open .mnp-artbtn{color:var(--accent);background:var(--accent-soft)}
.mnp-artn{position:absolute;top:-3px;right:-4px;min-width:16px;height:16px;padding:0 4px;border-radius:99px;font-size:10px;font-weight:700;line-height:16px;text-align:center;
  color:var(--on-accent,#fff);background:var(--accent)}
.mnp-artn[hidden]{display:none}
.mnp-art{display:flex;flex-direction:column;min-height:0;border-left:1px solid var(--line);background:color-mix(in srgb,var(--surface-1,var(--panel)) 60%,transparent)}
.mnp:not(.art-open) .mnp-art{visibility:hidden}
.mnp-art-h{display:flex;align-items:center;justify-content:space-between;gap:8px;flex:none;box-sizing:border-box;height:var(--bar);padding:0 10px 0 16px;border-bottom:1px solid var(--line)}
.mnp-art-h b{font-size:14px;font-weight:640;white-space:nowrap}
.mnp-art-b{flex:1;min-height:0;overflow-y:auto;padding:8px 8px 20px}
.mnp-ascrim{display:none}
@media (max-width:1099px){
  .mnp.art-open{--aw:0px}
  .mnp-art{position:absolute;top:0;right:0;bottom:0;z-index:6;width:min(400px,90vw);background:var(--surface-0,var(--bg));transform:translateX(104%);
    transition:transform .25s var(--ease-out,ease-out);visibility:visible!important}
  /* The shadow only while open: closed, it would show as a band along the right edge. */
  .mnp.art-open .mnp-art{transform:none;box-shadow:0 0 40px rgba(15,23,42,.18)}
  .mnp-ascrim{display:block;position:absolute;inset:0;z-index:5;background:var(--scrim,rgba(15,23,42,.3));opacity:0;pointer-events:none;transition:opacity .2s}
  .mnp.art-open .mnp-ascrim{opacity:1;pointer-events:auto}
}
/* Agents: a side panel in the place of "In this chat" on wide screens, a full-screen sheet on
   tablets and phones. */
.mnp-agbtn{position:relative}
.mnp-agbtn.run{color:var(--accent)}
.mnp.ag-open:not([data-side=memory]) .mnp-agbtn{color:var(--accent);background:var(--accent-soft)}
.mnp-agn{position:absolute;top:-3px;right:-4px;min-width:16px;height:16px;padding:0 4px;border-radius:99px;font-size:10px;font-weight:700;line-height:16px;text-align:center;
  color:var(--on-accent,#fff);background:var(--accent)}
.mnp-agn[hidden]{display:none}
.mnp.ag-open{--aw:clamp(380px,calc(100% - 440px),440px)}

.mnp{grid-template-rows:minmax(0,1fr)}
.mnp-agp{display:flex;flex-direction:column;min-width:0;min-height:0;overflow:hidden;border-left:1px solid var(--line);
  background:color-mix(in srgb,var(--surface-1,var(--panel)) 60%,transparent)}
.mnp:not(.ag-open) .mnp-agp{visibility:hidden}
.mnp[data-side=memory] #mnpAgents,.mnp:not([data-side=memory]) .mnp-mem{display:none}
.mnp-mem-b{display:flex;flex-direction:column;gap:14px;padding:16px 16px 24px;font-size:13px}
.mnp-mem-f{flex:none;padding:8px 10px 10px;border-top:1px solid var(--line)}
.mnp-mem-f:empty{display:none}
.mnp-agp .mnp-art-h{justify-content:flex-start}
.mnp-agp .mnp-art-h small{min-width:0;font-size:12px;color:var(--muted);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.mnp-agp-b{flex:1;min-height:0;overflow-y:auto;overscroll-behavior:contain}
.mnp-agp-b>.mn-agents{padding-bottom:24px}
@media (max-width:1099px){
  .mnp.ag-open{--aw:0px}
  .mnp-agp{position:absolute;inset:0;z-index:8;border-left:0;background:var(--surface-0,var(--bg));visibility:hidden;transform:translateY(100%);
    transition:transform .28s var(--ease-out,ease-out),visibility 0s linear .28s}
  .mnp.ag-open .mnp-agp{visibility:visible;transform:none;transition:transform .28s var(--ease-out,ease-out)}
  .mnp-agp-b>.mn-agents{max-width:760px;margin:0 auto;padding:14px 16px 32px}
}
/* Phones: "In this chat" is a full-screen sheet too, like Agents. */
@media (max-width:760px){
  .mnp-art{width:100%}
  .mnp.art-open .mnp-art{box-shadow:none}
  :is(.mnp-art,.mnp-agp){padding-top:env(safe-area-inset-top,0px);padding-bottom:env(safe-area-inset-bottom,0px)}
  :is(.mnp-art,.mnp-agp) .mnp-art-h{padding:0 8px 0 16px}
  :is(.mnp-art,.mnp-agp) .mnp-art-h .mn-ibtn{width:40px;height:40px}
  :is(.mnp-art,.mnp-agp) .mnp-art-h .mn-ibtn .i{width:19px;height:19px}
  .mnp-agp-b>.mn-agents{padding:12px 12px 28px}
  .mnp-mem-b{padding:16px 16px 28px;font-size:14px}
}
@media (prefers-reduced-motion:reduce){.mnp-agp{transition:none!important}}

.mnp-grow{flex:1}

.mnp-theme{display:flex;gap:2px;padding:3px;border-radius:11px;background:var(--seg-track,color-mix(in srgb,var(--fg) 6%,transparent))}
.mnp-theme button{flex:1 1 0;display:flex;align-items:center;justify-content:center;gap:6px;min-width:0;height:34px;padding:0 6px;border:0;border-radius:8px;background:none;color:var(--muted);
  font:inherit;font-size:13px;cursor:pointer;transition:background .15s,color .15s}
.mnp-theme button .i{width:15px;height:15px;flex:none}
.mnp-theme button:hover{color:var(--fg)}
.mnp-theme button.on{background:var(--seg-thumb,var(--surface-1,#fff));color:var(--fg);font-weight:600;box-shadow:0 1px 2px rgba(15,23,42,.12)}
.mnp-bgsw{display:block;width:100%;height:64px;box-sizing:border-box;border-radius:10px;border:1px solid var(--line);background:var(--bg);overflow:hidden}

/* Appearance: a panel above its button, a bottom sheet on phones. */
.mnp-lookscrim{position:fixed;inset:0;z-index:119;background:transparent;opacity:0;transition:opacity .2s}
.mnp-look{position:fixed;z-index:120;display:flex;flex-direction:column;overflow-y:auto;padding:6px 14px 14px;border-radius:16px;background:var(--panel,var(--surface-1));border:1px solid var(--line-strong);
  box-shadow:0 24px 60px -20px rgba(15,23,42,.35),0 8px 20px -10px rgba(15,23,42,.18);opacity:0;transform:translateY(8px);transition:opacity .18s var(--ease-out,ease-out),transform .18s var(--ease-out,ease-out)}
.mnp-look.on{opacity:1;transform:none}
.mnp-look-h{display:flex;align-items:center;justify-content:space-between;min-height:42px;margin:0 -6px 0 2px}
.mnp-look-h b{font-size:14.5px;font-weight:650}
.mnp-look-l{display:block;margin:16px -14px 0;padding:13px 16px 9px;border-top:1px solid var(--line-strong);font-size:13px;font-weight:650;color:var(--fg)}
.mnp-look-h+.mnp-look-l{margin-top:2px}
.mnp-look.sheet .mnp-look-l{margin-inline:-16px}
/* On a wide screen it is the account menu's twin: the same frame, labels and lines. */
.mnp-look:not(.sheet){padding:6px;border-radius:12px;background:var(--surface-1);box-shadow:none;transform:translateX(-8px)}
[dir=rtl] .mnp-look:not(.sheet){transform:translateX(8px)}
.mnp-look:not(.sheet).on{transform:none}
.mnp-look:not(.sheet) .mnp-look-h{min-height:0;margin:0 0 4px;padding:8px 10px 11px;border-bottom:1px solid var(--line)}
.mnp-look:not(.sheet) .mnp-look-h b{font-size:15px;font-weight:600}
.mnp-look:not(.sheet) [data-look-x]{display:none}
.mnp-look:not(.sheet) .mnp-look-l{margin:8px 0 0;padding:8px 10px 6px;border-top:1px solid var(--line);font-size:12px;font-weight:500;color:var(--muted)}
.mnp-look:not(.sheet) .mnp-look-h+.mnp-look-l{margin:0;padding-top:6px;border-top:0}
.mnp-look:not(.sheet) :is(.mnp-theme,.mnp-look-fs){margin-inline:4px}
.mnp-look:not(.sheet) .mnp-look-w{margin-bottom:4px}
.mnp-look:not(.sheet) .mnp-bgpop-g{gap:4px;padding:0 2px}
.mnp-look:not(.sheet) .mnp-bgsw{height:52px}
.mnp-look-fs .mn-fs{display:flex;width:100%}
/* Phones always use the full width: the choice is not offered there. */
@media (max-width:640px){.mnp-look-wl,.mnp-look-w{display:none}}
.mnp-look-fs .mn-fs button{flex:1 1 0}
.mnp-look.sheet{left:0;right:0;bottom:0;width:auto;max-height:86dvh;overflow:auto;padding:4px 16px calc(16px + env(safe-area-inset-bottom,0px));border-bottom:0;border-radius:20px 20px 0 0;transform:translateY(100%);
  transition:transform .28s var(--ease-out,ease-out)}
.mnp-look.sheet.on{transform:none;opacity:1}
.mnp-look.sheet::before{content:"";display:block;width:36px;height:4px;margin:6px auto 2px;border-radius:99px;background:var(--line-strong)}
.mnp-lookscrim.dim{background:var(--scrim,rgba(15,23,42,.35))}
.mnp-lookscrim.on{opacity:1}
.mnp-look.sheet .mnp-theme button{height:42px;font-size:14px}
.mnp-look.sheet .mn-fs button{height:40px}
@media (prefers-reduced-motion:reduce){.mnp-look,.mnp-look.sheet{transition:none}}
/* An unpainted canvas is 300px wide: the columns must not grow with it, or the panel scrolls sideways. */
.mnp-bgpop-g{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:8px}
.mnp-bgopt{display:flex;flex-direction:column;gap:5px;padding:4px 4px 6px;border:1.5px solid transparent;border-radius:13px;background:none;color:var(--text-2,var(--fg));
  font:inherit;font-size:12px;cursor:pointer;transition:border-color .15s,background .15s}
.mnp-bgopt:hover{background:var(--hover)}
.mnp-bgopt.on{border-color:var(--accent);color:var(--fg);font-weight:600}
.mnp-q{display:flex;align-items:center;gap:8px;margin:0 12px 8px;padding:0 11px;height:38px;border-radius:10px;border:1px solid var(--line-strong);background:var(--field-bg,var(--surface-0,var(--bg)));
  transition:border-color .15s,box-shadow .15s}
.mnp-q:hover{border-color:color-mix(in srgb,var(--fg) 26%,transparent)}
.mnp-q:focus-within{border-color:var(--accent-line,var(--accent));box-shadow:0 0 0 3px var(--accent-soft)}
.mnp-q .i{width:16px;height:16px;flex:none;color:var(--text-2,var(--fg));opacity:.8}
.mnp-q input{flex:1;min-width:0;border:0;outline:0;background:none;box-shadow:none;padding:0;font:inherit;font-size:13.5px;color:var(--fg)}
.mnp-q input::placeholder{color:var(--text-2,var(--fg));opacity:.7}
@media (max-width:760px){.mnp-q input{font-size:16px}}
.mnp-list{flex:1;min-height:0;overflow-y:auto;padding:0 8px 12px}
.mnp-row{position:relative;display:flex;align-items:center;gap:8px;min-height:34px;padding:5px 4px 5px 10px;border-radius:9px;cursor:pointer;color:var(--text-2,var(--fg));transition:background .12s,color .12s}
.mnp-row:hover{color:var(--fg)}
.mnp-row.on{color:var(--fg)}
.mnp-row.on::before{content:"";position:absolute;left:2px;top:9px;bottom:9px;width:3px;border-radius:3px;background:var(--accent)}
.mnp-row-ts{flex:none;font-size:11.5px;color:var(--muted);font-variant-numeric:tabular-nums}
.mnp-row.unread .mnp-row-ts{color:var(--accent);font-weight:600}
@media (hover:hover){.mnp-row:hover .mnp-row-ts,.mnp-row.on .mnp-row-ts{display:none}}
.mnp.selecting .mnp-row-ts{display:none}
.mnp-row:hover{background:var(--hover)}
.mnp-row.on{background:color-mix(in srgb,var(--accent) 11%,transparent)}
.mnp-row:focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
.mnp-row-t{flex:1;min-width:0;display:flex;flex-direction:column;line-height:1.3}
.mnp-row-t b{font-size:13.5px;font-weight:450;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.mnp-row.on .mnp-row-t b{font-weight:600}
.mnp-row.unread .mnp-row-t b{font-weight:650;color:var(--fg)}
.mnp-selbar{display:flex;align-items:center;gap:6px;margin:4px 10px 6px;padding:6px 6px 6px 12px;border-radius:12px;border:1px solid var(--accent-line,var(--line-strong));background:var(--accent-soft,var(--hover))}
.mnp-selbar[hidden]{display:none}
.mnp-seln{flex:1;min-width:0;font-size:12.5px;font-weight:650}
.mnp-selb{display:inline-flex;align-items:center;gap:5px;height:30px;padding:0 10px;border-radius:9px;border:1px solid var(--line);background:var(--surface-1,var(--panel));color:var(--fg);font:inherit;font-size:12.5px;font-weight:600;cursor:pointer}
.mnp-selb .i{width:14px;height:14px}
.mnp-selb.danger{color:var(--danger);border-color:color-mix(in srgb,var(--danger) 35%,transparent)}
.mnp-selb.danger:not(:disabled):hover{background:var(--danger-soft,var(--hover))}
.mnp-selb:disabled{opacity:.45;cursor:default}
.mnp-check{flex:none;display:grid;place-items:center;width:18px;height:18px;border-radius:6px;border:1.5px solid var(--line-strong);color:#fff}
.mnp-check .i{width:12px;height:12px;stroke-width:3}
.mnp-row.sel{background:var(--accent-soft,var(--hover))}
.mnp-row.sel .mnp-check{background:var(--accent);border-color:var(--accent)}
.mnp-clean-o{display:flex;flex-direction:column;gap:6px}
.mnp-clean-r{display:flex;align-items:center;gap:10px;padding:10px 12px;border:1px solid var(--line);border-radius:12px;cursor:pointer}
.mnp-clean-r:has(input:checked){border-color:var(--accent);background:var(--accent-soft,transparent)}
.mnp-clean-r span{flex:1}
.mnp-clean-r em{font-style:normal;font-variant-numeric:tabular-nums;font-size:12.5px;color:var(--muted)}
.mnp-clean-k{display:flex;align-items:center;gap:10px;margin:12px 2px 0;font-size:13.5px;cursor:pointer}
.mnp-clean-p{margin:10px 2px 0;font-size:12.5px;line-height:1.5;color:var(--muted)}
.mnp-newn{flex:none;display:inline-grid;place-items:center;min-width:20px;height:20px;padding:0 6px;border-radius:999px;background:var(--accent);color:var(--accent-fg,#fff);
  font-size:11px;font-weight:700;font-variant-numeric:tabular-nums}
.mnp-row.unread:hover .mnp-newn,.mnp-row.unread:focus-within .mnp-newn{display:none}
.mnp-row-t small{font-size:11.5px;color:var(--muted);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.mnp-row-more{opacity:0}.mnp-row:hover .mnp-row-more,.mnp-row.on .mnp-row-more,.mnp-row-more:focus-visible{opacity:1}
/* The menu takes no room until it is wanted (the time shows there instead). */
@media (hover:hover){.mnp-row-more{display:none}.mnp-row:hover .mnp-row-more,.mnp-row.on .mnp-row-more,.mnp-row:focus-within .mnp-row-more{display:grid}}
/* Touch screens have no hover: the ⋯ is always there (iOS would spend the first tap on a hover). */
@media (hover:none){.mnp-row-more{opacity:.38}.mnp-row.on .mnp-row-more{opacity:.8}}
.mnp-none{margin:0;padding:18px 10px;font-size:13px;color:var(--muted);line-height:1.5}

.mnp-main{display:flex;flex-direction:column;min-width:0;min-height:0}
.mnp-head{display:flex;align-items:center;gap:6px;flex:none;box-sizing:border-box;height:var(--bar);padding:0 14px 0 20px;border-bottom:1px solid var(--line)}
/* Touch screens up to tablets: the header's buttons are a finger wide. */
@media (max-width:1099px) and (pointer:coarse){.mnp-head .mn-ibtn{width:40px;height:40px}}
.mnp-title{flex:1;min-width:0;display:flex;flex-direction:column;line-height:1.25}
.mnp-title b{font-size:14.5px;font-weight:640;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.mnp-title small{font-size:12px;color:var(--muted);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.mnp-chat{flex:1;min-height:0;display:flex;flex-direction:column}
.mnp-chat[hidden]{display:none}
.mnp-spin{display:block;width:15px;height:15px;border-radius:50%;border:2px solid color-mix(in srgb,var(--accent) 25%,transparent);border-top-color:var(--accent);animation:mnpSpin .8s linear infinite}
@keyframes mnpSpin{to{transform:rotate(360deg)}}
@media (prefers-reduced-motion:reduce){.mnp-spin{animation-duration:2.4s}}
.mnp-at{display:inline-block;margin-right:5px;padding:0 4px;border-radius:5px;font:600 11px/16px var(--mono);color:var(--muted);vertical-align:1px;
  background:color-mix(in srgb,var(--fg) 6%,transparent)}

.mnp-list mark{background:color-mix(in srgb,var(--accent) 26%,transparent);color:inherit;border-radius:3px;padding:0 1px}
/* What was last said in a chat, beside its row. */
.mnp-gl{position:fixed;z-index:120;display:flex;flex-direction:column;width:min(360px,calc(100vw - 24px));max-height:min(380px,calc(100vh - 16px));border:1px solid var(--line-strong);border-radius:14px;background:var(--surface-1);box-shadow:0 16px 40px -16px rgba(15,23,42,.35);animation:mnIn .14s var(--ease-out,ease-out) both}
.mnp-gl-h{flex:none;display:flex;align-items:baseline;gap:12px;padding:12px 16px 10px;border-bottom:1px solid var(--line)}
.mnp-gl-h b{flex:1;min-width:0;font-size:14px;font-weight:650;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.mnp-gl-h small,.mnp-gl-t{flex:none;font-size:12px;color:var(--muted)}
.mnp-gl-b{flex:1;min-height:0;overflow-y:auto;overscroll-behavior:contain;padding:12px 16px;font-size:13.5px;line-height:1.55;--mn-fs:13.5px}
.mnp-gl-b p{margin:0 0 .6em}
.mnp-gl-b em{font-style:normal;font-weight:600;color:var(--muted)}
.mnp-gl-o{font-size:12.5px;color:var(--muted)}
.mnp-gl-t{padding:8px 16px 10px;border-top:1px solid var(--line)}
@media (prefers-reduced-motion:reduce){.mnp-gl{animation:none}}

/* Found: one block per chat, its name on top, then a line between the messages that matched. */
.mnp-fd{margin:0 0 12px;border:1px solid var(--line-strong);border-radius:12px;overflow:clip}
.mnp-fd .mnp-res{background:var(--surface-2)}
.mnp-fd .mnp-res b{font-size:14px;font-weight:600;color:var(--fg)}
.mnp-hit,.mnp-hit-more{display:block;width:100%;margin:0;padding:9px 12px;border:0;border-top:1px solid var(--line);border-radius:0;background:none;font:inherit;text-align:start;cursor:pointer}
.mnp-hit:hover,.mnp-hit-more:hover{background:var(--hover)}
:is(.mnp-hit,.mnp-hit-more):focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
.mnp-hit em{display:block;margin-bottom:2px;font-style:normal;font-size:12px;font-weight:600;color:var(--muted)}
.mnp-hit span{display:-webkit-box;-webkit-line-clamp:2;-webkit-box-orient:vertical;overflow:hidden;overflow-wrap:anywhere;font-size:13px;line-height:1.45;color:var(--text-2,var(--fg))}
.mnp-hit-more{font-size:12.5px;font-weight:550;color:var(--fg)}


.mnp-ren-l{display:flex;flex-direction:column;gap:6px;font-size:13px;color:var(--muted)}
.mnp-ren-l input{width:100%;height:42px;padding:0 12px;border:1px solid var(--line-strong);border-radius:10px;background:var(--field-bg,var(--surface-0,var(--bg)));color:var(--fg);
  font:inherit;font-size:14px;box-sizing:border-box;transition:border-color .15s,box-shadow .15s}
.mnp-ren-l input:hover{border-color:color-mix(in srgb,var(--fg) 26%,transparent)}
.mnp-ren-l input:focus{outline:none;border-color:var(--accent-line,var(--accent));box-shadow:0 0 0 3px var(--accent-soft)}
@media (max-width:640px){.mnp-ren-l input{font-size:16px}}

@media (max-width:760px){
  .mnp{grid-template-columns:minmax(0,1fr)}

  :root[data-page=assistant] .mnp{position:fixed;left:0;right:0;top:var(--mn-vvtop,0px);height:var(--mn-vvh,100dvh);z-index:60;
    padding-top:env(safe-area-inset-top,0px);background:var(--bg)}
  /* Only the safe area is kept free, and the scene behind the chat runs on under it. */
  :root[data-page=assistant]{--tabbar:0px;--tb-gap:0px}
  .mnp{--bar:50px;--under:var(--safe-b)}
  .mnp.kb{--under:0px}
  .mnp-chat{padding-bottom:var(--under)}

  .mnp-head{gap:2px;padding:0 8px}
}

/* The last row of the side list: every chat, on its own page. */



.mnp-kind{display:grid;place-items:center;flex:none;width:30px;height:30px;border-radius:9px;color:var(--muted);background:color-mix(in srgb,var(--fg) 5.5%,transparent)}
.mnp-kind .i{width:16px;height:16px;stroke-width:1.9}
/* Started from a note, board or folder: the same quiet tile, its own outline icon. */
.mnp-kind:is(.note,.board,.folder){color:var(--text-2,var(--fg));background:color-mix(in srgb,var(--fg) 7%,transparent)}
.mnp-row.on .mnp-kind.chat{color:var(--accent);background:color-mix(in srgb,var(--accent) 14%,transparent)}
.mnp-kind .mnp-spin{width:14px;height:14px}

.mnp-row-ts{flex:none;white-space:nowrap}


/* Fleeting (the capsule beside the model): its own small surface over the chat. */
.mn-top .mnp-fleet{width:34px;height:34px;border-radius:50%;border:1px solid var(--line-strong);box-shadow:0 8px 20px -12px rgba(15,23,42,.35)}
.mn-top .mnp-fleet{background:var(--surface-1,var(--panel))}
.mn-top .mnp-fleet:hover{background:color-mix(in srgb,var(--fg) 6%,var(--surface-1,var(--panel)))}
@media (pointer:coarse){.mn-top .mnp-fleet{width:38px;height:38px}}
/* Phones, fleeting: a compact header (title, New, More, Close); there is no list to go back to. */
@media (max-width:760px){
  :root[data-page=assistant] .mnp.fleeting{background:#0d0d0f}
  .mnp.fleeting .mnp-head{padding-inline:16px 6px}

}

/* Resizable panes on desktop: a thin handle on the edge of the chat list and of the side
   panel; each keeps a sensible minimum so nothing gets squashed. */
.mnp-grip{display:none;position:absolute;top:0;bottom:0;width:10px;z-index:7;cursor:col-resize;touch-action:none;outline:none}
.mnp-grip::after{content:"";position:absolute;left:50%;top:50%;width:4px;height:44px;translate:-50% -50%;border-radius:99px;background:var(--line-strong);opacity:0;transition:opacity .15s,background .15s,height .15s}
.mnp-grip:hover::after,.mnp-grip:focus-visible::after,.mnp.resizing .mnp-grip::after{opacity:1;height:64px;background:var(--accent)}
.mnp.resizing{transition:none;user-select:none;cursor:col-resize}
.mnp.resizing iframe{pointer-events:none}

@media (min-width:1100px) and (pointer:fine){
  :root:not(.mn-pv-split) .mnp.ag-open.aw-ag{--aw:var(--aw-ag)}
  :root:not(.mn-pv-split) .mnp.art-open:not(.ag-open).aw-art{--aw:var(--aw-art)}
  :root:not(.mn-pv-split) .mnp:is(.ag-open,.art-open)>.mnp-grip[data-g=right]{display:block;inset-inline-end:calc(var(--aw) - 5px)}
}

/* Where a chat was started: an outline icon and the name, a link to it. */
.mnp-from{display:inline-flex;align-items:center;gap:6px;min-width:0;max-width:100%;height:28px;padding:0 10px;border:1px solid var(--line);border-radius:8px;
  background:none;color:var(--text-2,var(--fg));font:inherit;font-size:12.5px;cursor:pointer;transition:background .12s,border-color .12s,color .12s}
.mnp-from .i{width:14px;height:14px;flex:none;color:var(--muted)}
.mnp-from span{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.mnp-from:hover{border-color:var(--line-strong);background:var(--surface-1,var(--panel));color:var(--fg)}
.mnp-from:focus-visible{outline:2px solid var(--accent);outline-offset:1px}

.mnp.selecting .mnp-from{pointer-events:none}
/* The chat header: where the chat was started, as a link. */
.mnp-sub-from{display:inline-flex;align-items:center;gap:4px;max-width:70%;padding:0;border:0;background:none;color:var(--text-2,var(--fg));font:inherit;font-size:12px;cursor:pointer;vertical-align:bottom}
.mnp-sub-from .i{width:13px;height:13px;flex:none;color:var(--muted)}
.mnp-sub-from span{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.mnp-sub-from:hover span{text-decoration:underline;text-underline-offset:2px}
.mnp-sub-from:focus-visible{outline:2px solid var(--accent);outline-offset:2px;border-radius:4px}

/* Narrow: one column; the time beside the title, then the last message, then where it was
   started and the model. */
@container all (max-width:640.98px){

  .mnp-from{height:30px}
}

@media (prefers-reduced-motion:reduce){.mnp-from{transition:none}}
${CHATS_CSS}
`;
