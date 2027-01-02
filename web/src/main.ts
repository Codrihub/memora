// Must stay the first import: snapshots the hooks.ts defaults before any package installs its own.
import { startDueWatch } from './views/due-watch';
import { initUpdateNotice } from './ui/update-notice';
import { DEFAULT_REFRESH_TREE, DEFAULT_RENDER_TREE } from './ui/hook-snapshot';
import './global.css';
import { initMnemoLauncher } from './assistant/launcher';
import { initPromo } from './assistant/promo';
import { translateStatic } from './i18n';
import { initKeepAlive } from './keepalive';
import { renderAssistant, renderAllChats } from './assistant/page';
import { updateInfo } from './version';
import { apiGet } from './api';
import {
  confirmDeleteFolder,
  openFolderColor,
  openMoveFolder,
  openMoveNote,
  openNewFolder,
  openNewNote,
  openNewBoard,
} from './actions';
import { closeProfileMenu, openAccount, openGuide, openProfileMenu, paintAccountChip, signOut } from './account';
import { $, useStyles } from './dom';
import { BRAND_FONT, BRAND_FONT_CSS } from './brand-font';
import { UI_FONT_CSS, UI_MONO_CSS } from './ui-font';
import { loadCore } from './core-data';
import { hooks } from './hooks';
import { PWA } from './pwa';
import { RT, onAgents } from './realtime';
import {
  PAGE_META,
  PAGES,
  findNode,
  go,
  onNavigate,
  openDocs,
  paintTitle,
  parseLocation,
  refreshPage,
  registerView,
  replaceHistory,
  resolveRoute,
  type Route,
} from './router';
import { closeDrawer, initSidebar, isMobile, mountSidebarTree, renderTree, setLiveAgents, toggleCollapsed } from './sidebar';
import { closePalette, openPalette, registerCommands, wireSearch } from './search';
import { state } from './state';
import { clearPeek, openPeek } from './peek';
import { initLightbox } from './ui/lightbox';
import { watchKeyboard } from './ui/keyboard';
import { folderExists, initVault, mountTree, openNote, renderTrash, renderVault, showFolderRoute, showMissing } from './vault/index';
import { renderPinnedPage } from './views/pinned';
import { renderOutside } from './views/outside';
import { countNeeds, renderHome, renderNeeds } from './views/home';
import { renderGraph } from './views/graph';
import { renderTags } from './views/tags';
import { renderBoards } from './views/boards';
import { renderLogs } from './views/logs';
import { connectOnLoad, renderKeys } from './views/keys';
import { renderTools } from './views/tools';
import { renderBrain } from './views/brain';
import { renderCanvas } from './views/canvas';
import { renderAccess } from './views/access';
import { renderSettings } from './views/settings';
import { renderDocs } from './views/docs';
import { applyTheme, cycleTheme, setThemePref } from './theme';
import { fetchSettings, reloadVaultData, vaultSwitch } from './vault';
import { showVaultOnboarding } from './views/onboarding';
import { maybeWelcome, openWelcome } from './views/welcome';
import { maybeWhatsNew } from './ui/whats-new';
import { initPullRefresh } from './ui/pull-refresh';
import { initToTop } from './ui/totop';
import { initBell } from './ui/bell';
import { initMapEnter } from './ui/map-enter';
import { closeNotFound, isNotFoundOpen, showNotFound } from './ui/notfound';
import { hushToasts, initToasts, notify, toast } from './toast';
import { toastPrefs } from './storage';
import { wireApprovals } from './control/review';
import { renderApprovals } from './views/approvals';
import { renderRelay } from './views/relay';
import { renderSchedules } from './views/schedules';
import { renderWebhooks } from './views/webhooks';
import { renderMnemoLog } from './views/mnemo-log';
import { installStyles } from './ui';
import { watchUnread } from './assistant/unread';
import { watchScrollbars } from './assistant/scrollbars';
import type { BootSplash } from './boot-splash';
import type { Page } from './state';
import type { SettingsInfo } from './types';
import { initStorageBanner } from './views/storage';
import { t } from './i18n';

// The shell in index.html is drawn before the language is known: translate it first.
translateStatic();

// Styles first, so nothing paints unstyled once the splash fades.
installStyles();

function isTyping(t: EventTarget | null): boolean {
  const n = t as HTMLElement | null;
  if (!n) return false;
  return n.tagName === 'INPUT' || n.tagName === 'TEXTAREA' || n.tagName === 'SELECT' || n.isContentEditable;
}

async function reloadAll(): Promise<void> {
  await loadCore();
  refreshPage();
  toast(t('Data reloaded'), 'ok', 1600);
}

let booted = false;

function wireShell(): void {
  initToasts();
  initBell();
  wireApprovals((text, open) => {
    if (!toastPrefs.off) notify(text, 'info', 8000, { label: t('Review'), run: open });
  });
  initLightbox();
  watchKeyboard();
  initSidebar({ openSearch: () => openPalette(), openProfile: (a) => openProfileMenu(a) });
  wireSearch();

  initPullRefresh(reloadAll);
  initToTop();
  $('#pwaBtn').onclick = () => void PWA.install();
  $('#pmScrim').onclick = () => closeProfileMenu(false);
  window.matchMedia('(max-width: 760px)').addEventListener('change', () => closeProfileMenu(false));

  $('#peekClose').onclick = () => clearPeek();
  $('#peekOpen').onclick = () => {
    const p = state.peekPath;
    clearPeek();
    if (p) hooks.openNote(p);
  };
  $('#peekRefresh').onclick = () => {
    if (state.peekPath) void openPeek(state.peekPath);
  };

  onAgents((n) => setLiveAgents(n));

  registerCommands([
    { id: 'new-note', title: t('New note'), hint: t('Write a new note'), icon: 'plus', keywords: 'create add write note', run: () => hooks.openNewNote() },
    { id: 'open-brain', title: t('Open brain'), hint: t('Your memory as a living brain'), icon: 'brain', keywords: 'home 3d', kbd: 'Alt 2', run: () => go('brain') },
    { id: 'new-board', title: t('New board'), hint: t('Start a Kanban board of cards in lanes'), icon: 'kanban', keywords: 'create add kanban board task todo cards lanes', run: () => hooks.openNewBoard() },
    { id: 'open-boards', title: t('Open boards'), hint: t('Every Kanban board in your notes'), icon: 'kanban', keywords: 'kanban board tasks todo', run: () => go('boards') },
    { id: 'new-folder', title: t('New folder'), hint: t('Create a folder'), icon: 'folder-plus', keywords: 'create add directory', run: () => hooks.openNewFolder() },
    { id: 'mnemo', title: t('Ask Mnemo'), hint: t('Chat with your notes agent'), icon: 'mnemo', keywords: 'ai agent chat assistant gpt claude llm', kbd: 'Ctrl J', run: () => hooks.askMnemo('global') },
    { id: 'mnemo-fab', title: t('Show or hide the Mnemo button'), hint: t('The floating button in the corner, on this device'), icon: 'eye', keywords: 'ai agent floating launcher bubble', run: () => void hooks.mnemoButton(!hooks.mnemoButton()) },
    { id: 'mnemo-page', title: t('Open Mnemo chats'), hint: t('Every chat with your notes agent'), icon: 'chat', keywords: 'ai agent chat assistant history sessions', run: () => go('assistant') },
    { id: 'activity', title: t('Show live activity'), hint: t('What agents are doing now'), icon: 'activity', keywords: 'logs agents feed', run: () => go('logs') },
    { id: 'new-key', title: t('Connect an agent'), hint: t('Set up an AI app so it can use your notes'), icon: 'key', keywords: 'api key mcp token', run: () => (connectOnLoad(), go('keys')) },
    { id: 'theme', title: t('Switch theme'), hint: t('Dark, light or system'), icon: 'sun', keywords: 'dark light mode appearance', run: () => cycleTheme() },
    { id: 'theme-dark', title: t('Use dark theme'), icon: 'moon', keywords: 'appearance mode', run: () => setThemePref('dark') },
    { id: 'theme-light', title: t('Use light theme'), icon: 'sun', keywords: 'appearance mode', run: () => setThemePref('light') },
    { id: 'sidebar', title: t('Toggle sidebar'), hint: t('Slim icon rail or full sidebar'), icon: 'sidebar', kbd: '[', keywords: 'collapse expand minimize', when: () => !isMobile(), run: () => toggleCollapsed() },
    { id: 'reload', title: t('Reload data'), hint: t('Load your notes again'), icon: 'refresh', keywords: 'refresh sync', run: () => void reloadAll() },
    { id: 'install', title: t('Install app'), hint: t('Add Memora to your device'), icon: 'download', keywords: 'pwa home screen', run: () => void PWA.install() },
    { id: 'guide', title: t('Keyboard shortcuts and guide'), icon: 'help', keywords: 'help keys', run: () => openGuide() },
    { id: 'docs', title: t('Open documentation'), hint: t('Guides, agent instructions and reference'), icon: 'book', keywords: 'docs help manual guide reference api mcp install', run: () => openDocs() },
    { id: 'docs-prompt', title: t('Agent instructions'), hint: t('The recommended prompt for your agents'), icon: 'book', keywords: 'docs prompt system instructions claude chatgpt cursor rules agents.md', run: () => openDocs('agent-instructions') },
    { id: 'docs-tools', title: t('MCP tool reference'), hint: t('Every tool agents can call'), icon: 'book', keywords: 'docs tools catalog mcp reference', run: () => openDocs('tool-reference') },
    { id: 'welcome', title: t('Welcome to Memora'), icon: 'sparkle', keywords: 'about intro tour what is memora', run: () => openWelcome() },
    { id: 'account', title: t('Account'), hint: t('Session and appearance'), icon: 'user', keywords: 'profile session', run: () => void openAccount() },
    { id: 'open-nodes', title: t('Open notes'), hint: t('Browse every note'), icon: 'note', keywords: 'notes vault list', run: () => { state.note = null; go('vault'); } },
    { id: 'needs', title: t('Needs you'), hint: t('Things only you can decide'), icon: 'hand', keywords: 'attention approve decide problems todo', run: () => go('needs') },
    { id: 'outside', title: t('New changes from outside Memora'), hint: t('Notes added, moved or deleted in the vault folder'), icon: 'folder-in', keywords: 'outside sync folder external seen', run: () => go('outside') },
    { id: 'open-trash', title: t('Open Trash'), hint: t('Deleted notes, ready to restore'), icon: 'trash', keywords: 'trash deleted restore bin recycle undo', run: () => hooks.openTrash() },
    { id: 'signout', title: t('Sign out'), icon: 'logout', keywords: 'logout exit', run: () => void signOut() },
  ]);

  window.addEventListener('keydown', (e) => {
    if (e.defaultPrevented || isTyping(e.target)) return;
    if (!$('#modalHost').classList.contains('hidden')) return;
    if (e.altKey && !e.ctrlKey && !e.metaKey) {
      const n = Number(e.code.startsWith('Digit') ? e.code.slice(5) : e.key);
      if (n >= 1 && n <= Math.min(9, PAGES.length)) {
        e.preventDefault();
        closePalette(false);
        go(PAGES[n - 1]);
      }
      return;
    }
    if (e.key === '[' && !e.ctrlKey && !e.metaKey && !isMobile()) {
      e.preventDefault();
      toggleCollapsed();
    }
    if (e.key === '?' && !e.ctrlKey && !e.metaKey) {
      e.preventDefault();
      openGuide();
    }
  });

  window.addEventListener('popstate', () => {
    if (!booted) return;
    closeProfileMenu(false);
    closePalette(false);
    applyRoute(parseLocation());
  });
  onNavigate(() => closeNotFound());
  onNavigate((page) => hushToasts(page === 'assistant'));
  initMapEnter();
}

function applyRoute(r: Route): void {
  closeNotFound();
  const to = resolveRoute(r, location.pathname, { note: findNode, folder: folderExists });
  if (to.kind === 'missing') {
    // A note or folder that is not there: a calm page inside the Notes page, with suggestions.
    if (to.missing.what !== 'page') {
      showMissing(to.missing.what, to.missing.label, location.pathname);
      return;
    }
    // Back only when there is an earlier page of this app to return to.
    const canBack = booted || (!!document.referrer && document.referrer.startsWith(location.origin + '/'));
    showNotFound(to.missing, () => go('home'), canBack && history.length > 1 ? () => history.back() : undefined);
    return;
  }
  if (to.kind === 'folder') {
    showFolderRoute(to.path, to.view);
    return;
  }
  if (to.kind === 'node') {
    replaceHistory();
    state.note = to.path;
    if (state.page !== 'vault') {
      replaceHistory();
      go('vault', true);
    }
    hooks.openNote(to.path);
    return;
  }
  replaceHistory();
  go(to.page);
}

function wireNoteRows(scope: ParentNode): void {
  const rows = Array.from(scope.querySelectorAll<HTMLElement>('[data-path]'));
  for (const row of rows) {
    row.onclick = (e) => {
      const target = e.target as HTMLElement;
      if (target.closest('button,a')) return;
      const path = row.dataset.path;
      if (path) void openNote(path);
    };
    row.onkeydown = (e) => {
      if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        const path = row.dataset.path;
        if (path) void openNote(path);
      }
    };
  }
}

// A shell without the splash controller (an old cached page) just gets the splash removed.
const splash: BootSplash = window.memoraBoot ?? {
  step: () => undefined,
  fail: () => undefined,
  done: () => document.getElementById('splash')?.remove(),
};

function painted(): Promise<void> {
  return new Promise((r) => {
    // A hidden tab runs no frames; the timer keeps boot going there.
    const t = window.setTimeout(r, 50);
    requestAnimationFrame(() => {
      window.clearTimeout(t);
      window.setTimeout(r, 0);
    });
  });
}

async function boot(): Promise<void> {
  applyTheme();
  useStyles('ui-font', UI_FONT_CSS + UI_MONO_CSS);
  useStyles(
    'brand-font',
    BRAND_FONT_CSS +
      `.brand-text{font-family:${BRAND_FONT};font-weight:700;letter-spacing:0}` +
      '.brand-text{font-size:23px;line-height:1}',
  );

  const shell = document.getElementById('appShell');
  // Hidden until the session is known, so an expired cookie never flashes the dashboard.
  if (shell) shell.classList.add('hidden');

  registerView('brain', renderBrain);
  registerView('home', renderHome);
  registerView('vault', renderVault);
  registerView('graph', renderGraph);
  registerView('canvas', renderCanvas);
  registerView('tags', renderTags);
  registerView('logs', renderLogs);
  registerView('keys', renderKeys);
  registerView('tools', renderTools);
  registerView('access', renderAccess);
  registerView('settings', renderSettings);
  registerView('docs', renderDocs);
  registerView('assistant', renderAssistant);
  registerView('schedules', renderSchedules);
  registerView('chats', renderAllChats);
  registerView('mnemolog', renderMnemoLog);
  registerView('approvals', renderApprovals);
  registerView('relay', renderRelay);
  registerView('webhooks', renderWebhooks);
  registerView('trash', renderTrash);
  registerView('boards', renderBoards);
  registerView('pinned', renderPinnedPage);
  registerView('needs', renderNeeds);
  registerView('outside', renderOutside);
  watchUnread();
  watchScrollbars();

  // The tree hooks are only filled when the Vault package has not installed its own.
  hooks.openNote = (p: string) => void openNote(p);
  hooks.go = (page: Page) => go(page);
  hooks.loadCore = loadCore;
  if (hooks.renderTree === DEFAULT_RENDER_TREE) hooks.renderTree = renderTree;
  if (hooks.refreshTree === DEFAULT_REFRESH_TREE) hooks.refreshTree = () => renderTree();
  hooks.refreshPage = () => refreshPage();
  hooks.refreshLogs = () => void renderLogs();
  hooks.openNewNote = openNewNote;
  hooks.openNewBoard = openNewBoard;
  hooks.openNewFolder = openNewFolder;
  hooks.openMoveNote = openMoveNote;
  hooks.openMoveFolder = openMoveFolder;
  hooks.openFolderColor = openFolderColor;
  hooks.confirmDeleteFolder = confirmDeleteFolder;
  hooks.refreshVault = () => wireNoteRows($('#view-vault'));
  hooks.vaultChanged = (vault: string) => {
    if (vaultSwitch.pending || (vault && vault === state.health.vault)) return;
    void reloadVaultData().then(() => {
      if (state.page !== 'settings') go(isMobile() ? 'home' : 'brain');
      toast(t('The vault was switched to {vault}', { vault }), 'warn', 5000);
    });
  };

  initVault();
  mountSidebarTree((host) => mountTree(host, { showNotes: true, showPins: true }));
  for (const k of ['openNewNote', 'openNewBoard', 'openNewFolder'] as const) {
    const inner = hooks[k];
    hooks[k] = () => {
      closePalette(false);
      closeDrawer();
      inner();
    };
  }

  wireShell();

  // The session check and the first page's data go out together.
  const quiet = <T>(p: Promise<T>): Promise<T | null> => p.catch(() => null);
  const pMe = quiet(apiGet<{ user?: string; username?: string }>('/api/auth/me'));
  const pSettings = quiet(fetchSettings());
  const pGraph = quiet(apiGet<{ nodes?: unknown[]; links?: unknown[] }>('/api/graph'));
  const pCore = quiet(loadCore());
  splash.step(t('Signing in…'), 0.3);

  state.me = await pMe;

  if (!state.me) {
    splash.step(t('Opening sign-in…'), 1);
    window.location.replace('/login?r=' + encodeURIComponent(location.pathname + location.search + location.hash));
    return;
  }

  splash.step(t('Loading your notes…'), 0.55);
  const info: SettingsInfo | null = await pSettings;
  if (info && info.vault_configured === false) {
    splash.done();
    await showVaultOnboarding(info, state.me.user || state.me.username || '');
  }

  paintAccountChip(state.me);
  const onboarded = !!info && info.vault_configured === false;
  // The early load saw no vault when one was picked during onboarding.
  const g = onboarded ? await quiet(apiGet<{ nodes?: unknown[]; links?: unknown[] }>('/api/graph')) : await pGraph;
  if (g) {
    state.graph.nodes = (g.nodes || []) as typeof state.graph.nodes;
    state.graph.links = (g.links || []) as typeof state.graph.links;
  }
  await pCore;
  if (onboarded) await loadCore();
  const brandSub = $('#brandVault');
  const pUpdate = state.health.version ? updateInfo(state.health.version) : null;
  // After the first page has what it asked for.
  window.setTimeout(countNeeds, 2500);
  if (state.health.version) brandSub.textContent = 'v' + state.health.version;
  void pUpdate?.then((u) => {
    const badge = document.getElementById('brandUpd');
    if (!badge || !u.available || !u.latest) return;
    badge.hidden = false;
    badge.textContent = t('Update {version}', { version: 'v' + u.latest });
    badge.title = t('v{version} is available', { version: u.latest });
  });

  const first = parseLocation();
  splash.step(first.page === 'brain' ? t('Starting the brain…') : t('Opening {page}…', { page: PAGE_META[first.page].label }), 0.85);
  await painted();
  if (shell) shell.classList.remove('hidden');
  applyRoute(first);
  booted = true;
  if (!isNotFoundOpen()) paintTitle();
  splash.done();
  void maybeWelcome().then(() => maybeWhatsNew());
  // A quiet heads-up about a newer release, at a calm moment (ui/update-notice.ts).
  initUpdateNotice(pUpdate);

  RT.start();
  PWA.init();
  initMnemoLauncher();
  initPromo();
  initKeepAlive();
  initStorageBanner();
  startDueWatch();
}

function start(): void {
  boot().catch((e: unknown) => {
    console.error('Memora could not start', e);
    splash.fail(t('Memora could not start.'), t('Reload to try again.'));
  });
}

if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', start);
} else {
  start();
}
