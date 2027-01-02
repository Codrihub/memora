// The application shell, rendered by scripts/build-pages.mjs into crates/http/assets/index.html.
// Only what paints before app.js (the splash) is styled here; the shell look lives in web/src/ui/*.

import type * as BrandFontModule from '../brand-font';
import type * as BrandModule from '../brand';

declare const process: {
  argv: string[];
  getBuiltinModule(id: 'node:module'): { createRequire(path: string): (id: string) => unknown };
};

// Imported from a data: URL by build-pages.mjs, so siblings load relative to the build script.
const load = process.getBuiltinModule('node:module').createRequire(process.argv[1] ?? '');
const { BRAND_FONT, BRAND_FONT_CSS } = load('../src/brand-font.ts') as typeof BrandFontModule;
const { markSvg } = load('../src/brand.ts') as typeof BrandModule;

// Runs first in <head> so the page never paints in the wrong theme (web/src/theme.ts owns the key).
const THEME_BOOT = `(function(){var p='system';try{var v=localStorage.getItem('memora.theme');if(v==='light'||v==='dark'||v==='system')p=v}catch(e){}if(p==='system'){try{p=matchMedia('(prefers-color-scheme: light)').matches?'light':'dark'}catch(e){p='dark'}}document.documentElement.dataset.theme=p})();`;

// Splash colours copy the app tokens (ui/tokens.ts), which arrive with app.js; the system face avoids a font swap mid-boot.
const SYS = `system-ui,-apple-system,'Segoe UI',Roboto,sans-serif`;
const CRITICAL_CSS = `
html,body{margin:0;height:100%;background:#070706;color:#ecebe6;overflow:hidden;
  font:14px/1.55 "Geist",ui-sans-serif,system-ui,-apple-system,"Segoe UI",Roboto,sans-serif}
:root[data-theme=light] body{background:#ffffff;color:#0f172a}
.hidden{display:none !important}
#appShell{display:contents}
.splash{--sp-bg:#070706;--sp-fg:#ecebe6;--sp-muted:#92918a;--sp-track:rgba(255,255,245,.1);--sp-bar:#08c6d4;
  position:fixed;inset:0;z-index:100;display:flex;align-items:center;justify-content:center;padding:24px 16px;
  background:var(--sp-bg);color:var(--sp-fg);transition:opacity .18s ease-out;will-change:opacity}
:root[data-theme=light] .splash{--sp-bg:#ffffff;--sp-fg:#0f172a;--sp-muted:#5b6880;--sp-track:rgba(15,23,42,.09)}
.splash.gone{opacity:0;pointer-events:none}
.splash-in{display:flex;flex-direction:column;align-items:center;width:min(300px,100%);margin-top:-4vh;text-align:center}
.splash-mark{width:56px;height:56px;display:block}
.splash-name{margin-top:10px;font:700 34px/1.15 ${BRAND_FONT};letter-spacing:0}
.splash-bar{margin-top:26px;width:140px;max-width:60vw;height:2px;border-radius:2px;background:var(--sp-track);overflow:hidden}
.splash-bar i{display:block;height:100%;background:var(--sp-bar);transform-origin:0 50%;transform:scaleX(var(--p,.08));
  transition:transform .4s cubic-bezier(.22,.61,.36,1)}
.splash-msg{margin:12px 0 0;min-height:20px;font:500 13px/20px ${SYS};color:var(--sp-muted)}
.splash-help{margin-top:14px;display:flex;flex-direction:column;align-items:center;gap:12px}
.splash-help[hidden]{display:none}
.splash-hint{margin:0;font:400 13px/1.45 ${SYS};color:var(--sp-fg)}
.splash[data-state=failed] .splash-bar{visibility:hidden}
.splash[data-state=failed] .splash-msg{color:var(--sp-fg);font-weight:600}
.splash[data-state=failed] .splash-hint{color:var(--sp-muted)}
.splash-reload{height:36px;min-width:96px;padding:0 16px;border:0;border-radius:8px;background:var(--sp-bar);color:#03252a;
  font:600 14px/36px ${SYS};cursor:pointer}
.splash-reload:hover{background:#2dd8e4}
.splash-reload:focus-visible{outline:2px solid var(--sp-bar);outline-offset:3px}
@media (max-width:760px){.splash-reload{height:44px}}
@media (prefers-reduced-motion:reduce){.splash,.splash-bar i{transition:none}}
`;

/** `splashJs` is web/src/boot-splash.ts compiled; it runs right after the splash markup, before app.js downloads. */
export function indexPage(css: string, splashJs: string): string {
  return `<!DOCTYPE html>
<html lang="en" data-theme="dark">
<head>
<meta charset="utf-8">
<meta name="memora-lang" content="">
<meta name="memora-build" content="__MEMORA_BUILD__">
<script>${THEME_BOOT}</script>
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover, interactive-widget=resizes-content">
<meta name="color-scheme" content="dark light">
<title>Memora</title>
<link rel="icon" type="image/svg+xml" href="/favicon.svg">
<link rel="apple-touch-icon" href="/apple-touch-icon.png">
<!-- PWA: installable to home screen or desktop, and remains available offline -->
<link rel="manifest" href="/manifest.webmanifest">
<meta name="theme-color" content="#121211">
<meta name="mobile-web-app-capable" content="yes">
<meta name="apple-mobile-web-app-capable" content="yes">
<meta name="apple-mobile-web-app-status-bar-style" content="black-translucent">
<meta name="apple-mobile-web-app-title" content="Memora">
<meta name="application-name" content="Memora">
<meta name="description" content="Memora, second brain for your AI: a self-hosted memory vault of Markdown notes, wired into a living brain your agents read and write over MCP.">
<meta name="robots" content="noindex,nofollow,noarchive,nosnippet,noimageindex">
<meta name="googlebot" content="noindex,nofollow,noarchive,nosnippet,noimageindex">
<meta name="referrer" content="no-referrer">
<style>
${css}
${BRAND_FONT_CSS}
${CRITICAL_CSS}
</style>
</head>
<body>
<div id="app">
  <div id="splash" class="splash">
    <div class="splash-in">
      ${markSvg('splash-mark')}
      <div class="splash-name" aria-hidden="true">Memora</div>
      <div class="splash-bar" id="splashBar" role="progressbar" aria-label="Loading Memora" aria-valuemin="0" aria-valuemax="100" aria-valuenow="8"><i></i></div>
      <p class="splash-msg" id="splashMsg" role="status" aria-live="polite">Loading Memora…</p>
      <div class="splash-help" id="splashHelp" hidden>
        <p class="splash-hint" id="splashHint"></p>
        <button class="splash-reload" id="splashReload" type="button">Reload</button>
      </div>
    </div>
  </div>
  <script>${splashJs}</script>

  <div id="appShell" class="app-shell">

  <a class="skip-link" href="#views">Skip to content</a>

  <!-- ░░ SIDEBAR (icon rail and the panel of the open area; a drawer on phones) ░░ -->
  <aside id="sidebar" aria-label="Sidebar" data-panel="library">
    <div class="side-rail">
      <button id="brandHome" class="brand" type="button" aria-label="Memora, open Overview" data-tip="Memora">
        <span class="brand-tile">${markSvg('brand-mark')}</span>
      </button>
      <nav id="rail" class="rail-nav" data-in="library agents webhooks" aria-label="Main navigation"></nav>
      <nav id="railMnemo" class="rail-nav" data-in="mnemo" aria-label="Mnemo"></nav>
      <span class="grow"></span>
      <button id="sideHome" class="rail-item" data-in="mnemo" type="button" aria-label="Back to Memora" data-tip="Back to Memora">
        <svg class="i" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"><path d="M19 12H5M11 6l-6 6 6 6"/></svg>
      </button>
      <button id="sideCollapse" class="rail-item" type="button" aria-label="Expand sidebar" aria-controls="sidePanel" aria-expanded="false" data-tip="Expand sidebar" data-kbd="[">
        <svg class="i" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="4.5" width="17" height="15" rx="3"/><path d="M9.5 4.5v15"/></svg>
      </button>
      <button id="sideLook" class="rail-item" data-in="mnemo" type="button" aria-label="Appearance" aria-haspopup="dialog" aria-expanded="false" data-tip="Appearance"></button>
      <button id="sideTheme" class="rail-item" data-in="library agents webhooks" type="button" aria-label="Switch theme" data-tip="Switch theme">
        <svg class="i for-dark" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="4"/><path d="M12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6 7 7M17 17l1.4 1.4M18.4 5.6 17 7M7 17l-1.4 1.4"/></svg>
        <svg class="i for-light" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"><path d="M19.5 14.5A8 8 0 0 1 9.5 4.5a8 8 0 1 0 10 10z"/></svg>
      </button>
      <span id="railFoot"></span>
      <button id="profileBtn" class="profile-btn" type="button" aria-label="Account, settings, help and theme" aria-haspopup="menu" aria-expanded="false" aria-controls="profileMenu" data-tip="Settings, help and theme">
        <span class="user-avatar" data-avatar>?</span>
      </button>
    </div>
    <div id="sidePanel" class="side-panel">
      <header class="side-head">
        <h2 id="sideTitle">Library</h2>
        <button id="sideSearchBtn" class="side-tool" data-in="library agents webhooks" type="button" aria-label="Search notes, pages and actions" title="Search" aria-haspopup="dialog">
          <svg class="i" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="7"/><path d="m20.5 20.5-4.3-4.3"/></svg>
        </button>
        <button id="sideMore" class="side-tool" data-in="mnemo" type="button" aria-label="Select or clean up chats" title="Select or clean up chats">
          <svg class="i" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"><path d="M6 12h.01M12 12h.01M18 12h.01" stroke-width="2.6"/></svg>
        </button>
        <button id="sideNew" class="side-tool" type="button" aria-label="New" title="New">
          <svg class="i" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"><path d="M12 5v14M5 12h14"/></svg>
        </button>
        <button id="sideClose" class="side-tool side-close" type="button" title="Close menu" aria-label="Close menu">
          <svg class="i" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"><path d="M6 6l12 12M18 6 6 18"/></svg>
        </button>
      </header>
      <div id="sideMnemo" class="side-mnemo-in" data-in="mnemo"></div>
      <div class="side-scroll" data-in="library agents webhooks">
        <div id="nav"></div>
        <div id="sideAgents" class="side-agents" data-in="agents"></div>
        <div id="sideHooks" class="side-agents" data-in="webhooks"></div>
        <div class="side-vault" id="sideVault" data-in="library">
          <div class="sec-pins">
            <div class="pin-head"><span>Pinned</span><span id="pinCount" class="sec-count">0</span></div>
            <div id="pinnedList" class="pinned"></div>
          </div>
          <div class="side-search">
            <svg class="i" viewBox="0 0 24 24" fill="none" stroke="currentColor"><path d="M4 6h16M7 12h10M10 18h4"/></svg>
            <input id="sideSearch" type="search" placeholder="Filter folders and notes" aria-label="Filter folders and notes" autocomplete="off" spellcheck="false">
            <button id="sideSearchClear" class="ss-clear hidden" type="button" aria-label="Clear filter">
              <svg class="i" viewBox="0 0 24 24" fill="none" stroke="currentColor"><path d="M6 6l12 12M18 6 6 18"/></svg></button>
          </div>
          <div id="tree" class="tree"></div>
        </div>
      </div>
      <footer class="side-foot">
        <button id="brandVersion" class="brand-ver" type="button" title="Memora by Codrihub Tech" aria-label="Version, open Settings">
          <span class="brand-text">Memora</span><span id="brandVault">second brain</span><span class="brand-upd" id="brandUpd" hidden>Update</span>
        </button>
      </footer>
    </div>
    <div id="sideResize" class="side-resize" role="separator" aria-orientation="vertical" aria-label="Resize sidebar" aria-controls="sidebar" tabindex="0" title="Drag to resize · double-click to reset"></div>
  </aside>
  <div id="sideScrim" aria-hidden="true"></div>

  <!-- ░░ MAIN ░░ -->
  <main id="main">
    <header id="topbar">
      <button id="sideToggle" class="tb-menu" type="button" title="Open menu" aria-label="Open menu" aria-controls="sidebar">
        <svg class="i" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="4.5" width="17" height="15" rx="3"/><path d="M9.5 4.5v15"/></svg>
      </button>
      <div class="tb-title">
        <div id="crumb" class="crumb">Brain</div>
      </div>
      <div class="grow"></div>
      <button id="searchBtn" class="tb-search" type="button" aria-label="Search notes, pages and actions" aria-haspopup="dialog" aria-keyshortcuts="Control+K Meta+K /">
        <svg class="i" viewBox="0 0 24 24" fill="none" stroke="currentColor"><circle cx="11" cy="11" r="7"/><path d="m20.5 20.5-4.3-4.3"/></svg>
        <span class="tb-search-label">Search notes, pages, actions</span>
        <kbd data-kbd-mod>Ctrl K</kbd>
      </button>
      <button id="bellBtn" class="icon-btn tb-bell" type="button" role="switch" aria-checked="true" aria-label="Agent activity pop-ups"></button>
      <button id="rtPill" class="rt" type="button" data-state="connecting" aria-haspopup="dialog" aria-expanded="false" aria-label="Realtime: connecting">
        <span class="rt-dot" aria-hidden="true"><i></i></span>
        <span id="rtText" class="rt-label">Connecting</span>
        <span id="rtAgents" class="rt-agents" aria-hidden="true"><svg class="i" viewBox="0 0 24 24" fill="none" stroke="currentColor"><rect x="4.5" y="7.5" width="15" height="11" rx="3"/><path d="M12 3.5v4M9 12.5h.01M15 12.5h.01"/></svg><b id="rtAgentN">0</b></span>
        <span id="rtIdle" class="rt-idle" aria-hidden="true"><svg class="i" viewBox="0 0 24 24" fill="none" stroke="currentColor"><path d="M20 14.5A8 8 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5z"/></svg><b id="rtIdleN">0</b></span>
      </button>
      <button id="pwaBtn" class="icon-btn tb-opt hidden" type="button" title="Install app" aria-label="Install app">
        <svg class="i" viewBox="0 0 24 24" fill="none" stroke="currentColor"><path d="M12 3.5v12"/><path d="m7 10.5 5 5 5-5"/><path d="M4.5 19.5h15"/></svg>
      </button>
    </header>

    <div id="views" tabindex="-1">
      <section id="view-brain" class="view hidden" data-page="brain" aria-label="Brain"></section>
      <section id="view-canvas" class="view hidden" data-page="canvas" aria-label="Canvas"></section>
      <section id="view-home" class="view hidden" data-page="home" aria-label="Overview"></section>
      <section id="view-vault" class="view hidden" data-page="vault" aria-label="Notes"></section>
      <section id="view-graph" class="view hidden" data-page="graph" aria-label="Graph">
        <canvas id="graph"></canvas>
        <div id="gTip" class="gtip hidden"></div>
        <div id="gLegend" class="glegend"></div>
        <div id="gHud" class="ghud"></div>
        <div class="gcontrols">
          <button id="gZoomIn" title="Zoom in">+</button>
          <button id="gZoomOut" title="Zoom out">-</button>
          <button id="gFit" title="Fit to screen">o</button>
          <button id="gMode" title="Layout mode: folder clusters or freeform">⇄</button>
          <button id="gGrid" class="on" title="Grid background"><svg class="i" viewBox="0 0 24 24" fill="none" stroke="currentColor"><path d="M3 9h18M3 15h18M9 3v18M15 3v18"/></svg></button>
          <button id="gRelayout" title="Relayout">↻</button>
        </div>
      </section>
      <section id="view-tags" class="view hidden" data-page="tags" aria-label="Tags"></section>
      <section id="view-logs" class="view hidden" data-page="logs" aria-label="Activity"></section>
      <section id="view-keys" class="view hidden" data-page="keys" aria-label="Agents and keys"></section>
      <section id="view-tools" class="view hidden" data-page="tools" aria-label="Tools"></section>
      <section id="view-access" class="view hidden" data-page="access" aria-label="Access"></section>
      <section id="view-settings" class="view hidden" data-page="settings" aria-label="Settings"></section>
      <section id="view-docs" class="view hidden" data-page="docs" aria-label="Documentation"></section>
      <section id="view-assistant" class="view hidden" data-no-totop data-page="assistant" aria-label="Mnemo"></section>
      <section id="view-chats" class="view hidden" data-page="chats" aria-label="All chats"></section>
      <section id="view-mnemolog" class="view hidden" data-page="mnemolog" aria-label="Activity"></section>
      <section id="view-schedules" class="view hidden" data-page="schedules" aria-label="Schedules"></section>
      <section id="view-approvals" class="view hidden" data-page="approvals" aria-label="Approvals"></section>
      <section id="view-relay" class="view hidden" data-page="relay" aria-label="Relay"></section>
      <section id="view-webhooks" class="view hidden" data-page="webhooks" aria-label="Webhooks"></section>
      <section id="view-trash" class="view hidden" data-page="trash" aria-label="Trash"></section>
      <section id="view-boards" class="view hidden" data-page="boards" aria-label="Boards"></section>
      <section id="view-pinned" class="view hidden" data-page="pinned" aria-label="Pinned"></section>
      <section id="view-needs" class="view hidden" data-page="needs" aria-label="Needs you"></section>
      <section id="view-outside" class="view hidden" data-page="outside" aria-label="New changes from outside Memora"></section>
    </div>
  </main>

  <!-- ░░ MOBILE TAB BAR ░░ -->
  <nav id="tabbar" class="tabbar" aria-label="Primary"></nav>

  <!-- note preview panel (used by Graph and Tags) -->
  <aside id="peek" class="peek hidden" aria-label="Note preview">
    <div class="peek-head">
      <span id="peekFolder" class="peek-folder"></span>
      <div class="peek-acts">
        <button id="peekRefresh" class="icon-btn" title="Reload" aria-label="Reload"><svg class="i" viewBox="0 0 24 24" fill="none" stroke="currentColor"><path d="M20 11a8 8 0 1 0-2.3 6.3"/><path d="M20 5v6h-6"/></svg></button>
        <button id="peekOpen" class="btn ghost sm">Open</button>
        <button id="peekClose" class="icon-btn" title="Close" aria-label="Close preview"><svg class="i" viewBox="0 0 24 24" fill="none" stroke="currentColor"><path d="M6 6l12 12M18 6 6 18"/></svg></button>
      </div>
    </div>
    <div id="peekBody" class="peek-body note-body"></div>
  </aside>

  <div id="rtPop" class="rt-pop hidden" role="dialog" aria-label="Agents"></div>
  <div class="rt-scrim" aria-hidden="true"></div>
  <div id="pmScrim" class="pm-scrim hidden" aria-hidden="true"></div>
  <div id="profileMenu" class="pmenu hidden" role="menu" aria-label="Account and settings"></div>
  <div id="palette" class="palette hidden"></div>
  <div id="navTip" class="nav-tip" role="tooltip" aria-hidden="true"></div>
  <div id="modalHost" class="modal-host hidden"></div>
  <div id="toasts" class="toasts" role="region" aria-label="Notifications" aria-live="polite"></div>
  </div>
</div>
<script src="/app.js"></script>
</body>
</html>
`;
}
