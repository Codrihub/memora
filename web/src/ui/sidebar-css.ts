/** The sidebar: a rail of icons that never changes, and beside it the panel of the open area.
 *  Closed, only the rail stays; the panel then shows over the page while its icon is pointed at. */
export const SIDEBAR_CSS = `
#sidebar{grid-column:1;grid-row:1;display:flex;min-width:0;min-height:0;position:relative;z-index:30;background:var(--side-bg);border-right:1px solid var(--line)}
.side-rail{flex:none;display:flex;flex-direction:column;align-items:center;gap:6px;width:calc(var(--rail) - 2px);padding:14px 0 calc(14px + var(--safe-b));border-inline-end:1px solid var(--line)}
.brand{display:grid;flex:none;margin-bottom:12px;border-radius:11px}
.rail-nav{display:flex;flex-direction:column;gap:6px}
/* Between Memora and Mnemo the frame stays put; only what is in it changes, softly. */
.side-rail>[data-in],.side-panel>[data-in]{animation:swap-in var(--dur-2) var(--ease-out)}
@keyframes swap-in{from{opacity:0}}
@media (prefers-reduced-motion:reduce){.side-rail>[data-in],.side-panel>[data-in]{animation:none}}
.rail-item{position:relative;flex:none;display:grid;place-items:center;width:42px;height:42px;border-radius:13px;color:var(--muted);transition:background var(--dur-1),color var(--dur-1)}
.rail-item .i{width:21px;height:21px;stroke-width:1.7}
.rail-item:not(.active):is(:hover,[data-page][aria-expanded=true]){background:var(--hover);color:var(--fg)}
.rail-item.active{background:var(--side-on);color:var(--fg)}
/* What waits in an area whose panel is not on screen; the panel itself has the number. */
.rail-dot,.rail-item .mn-unread-n{position:absolute;top:7px;inset-inline-end:7px;min-width:0;width:7px;height:7px;margin:0;padding:0;border-radius:50%;background:var(--accent);font-size:0}
.rail-dot:is(.warn,.wait){background:var(--warn)}
.rail-dot[hidden]{display:none}
#app:not(.side-collapsed) #sidebar[data-panel=library] .rail-dot.warn,#app:not(.side-collapsed) #sidebar[data-panel=agents] .rail-dot:not(.warn,.wait){display:none}
:root[data-theme=light] #sideTheme .for-dark,:root:not([data-theme=light]) #sideTheme .for-light{display:none}
.profile-btn{display:grid;place-items:center;flex:none;width:42px;height:42px;margin-top:2px;border-radius:50%}
.side-rail .user-avatar{width:34px;height:34px;border-radius:50%;background:var(--side-on);color:var(--fg);font-size:13px;font-weight:650}
.profile-btn:is(:hover,[aria-expanded=true]) .user-avatar{box-shadow:0 0 0 2px var(--line-strong)}

.side-panel{flex:1;display:flex;flex-direction:column;min-width:0;min-height:0}
.side-head{flex:none;display:flex;align-items:center;gap:2px;height:62px;padding:0 10px;padding-inline-start:22px}
.side-head h2{flex:1;min-width:0;margin:0;font-size:20px;font-weight:650;letter-spacing:-.015em;color:var(--fg);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.side-tool{display:grid;place-items:center;flex:none;width:34px;height:34px;padding:0;border-radius:9px;color:var(--muted);transition:background var(--dur-1),color var(--dur-1)}
.side-tool:is(:hover,[aria-expanded=true]){background:var(--hover);color:var(--fg)}
.side-tool:active{background:var(--press)}
.side-tool .i{width:19px;height:19px}
.side-close{display:none}
.side-scroll{flex:1 1 auto;min-height:0;overflow-y:auto;overflow-x:hidden;display:flex;flex-direction:column;padding-bottom:12px}
#sidebar[data-panel=library] [data-in]:not([data-in~=library]),#sidebar[data-panel=mnemo] [data-in]:not([data-in~=mnemo]),#sidebar[data-panel=agents] [data-in]:not([data-in~=agents]),#sidebar[data-panel=webhooks] [data-in]:not([data-in~=webhooks]){display:none}
.side-mnemo-in{flex:1;display:flex;min-height:0}
.nav{display:flex;flex-direction:column;gap:2px;padding:0 10px}
.nav-item{display:flex;align-items:center;gap:12px;flex:none;width:100%;height:36px;padding:0 12px;border-radius:9px;color:var(--text-2);font-size:14px;font-weight:500;text-align:start;white-space:nowrap;
  transition:background var(--dur-1),color var(--dur-1)}
.nav-item:hover{background:var(--hover);color:var(--fg)}
.nav-item.active{background:var(--side-on);color:var(--fg);font-weight:600}
.ni-tile{flex:none;display:grid;color:var(--muted)}
.ni-tile .i{width:19px;height:19px;stroke-width:1.7}
.nav-item.active .ni-tile{color:var(--fg)}
.ni-label{flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis}
.ni-due,.nav-n{flex:none;margin-inline-start:auto;font-size:12.5px;font-weight:650;font-variant-numeric:tabular-nums;color:var(--accent)}
.ni-due{color:var(--warn)}
:is(.ni-due,.nav-n)[hidden]{display:none}
.ni-badge{display:none;align-items:center;gap:7px;margin-inline-start:auto;font-size:12.5px;font-weight:600;color:var(--muted);font-variant-numeric:tabular-nums}
.ni-badge.on{display:inline-flex}
.ni-badge::before{content:"";width:7px;height:7px;border-radius:50%;background:var(--ok)}

.side-agents{display:flex;flex-direction:column;gap:2px;margin:14px 10px 0;padding-top:14px;border-top:1px solid var(--line)}
.side-agents:empty{display:none}
.side-order{align-self:flex-start;display:inline-flex;align-items:center;gap:7px;height:30px;margin:0 0 4px 2px;padding:0 10px 0 8px;border-radius:8px;color:var(--muted);font-size:12.5px;font-weight:550;transition:background var(--dur-1),color var(--dur-1)}
.side-order .i{width:15px;height:15px}
.side-order:hover{background:var(--hover);color:var(--fg)}
.side-ag{display:flex;align-items:center;gap:12px;height:48px;padding:0 12px 0 10px;border-radius:9px;color:var(--text-2);font-size:14px;font-weight:450;text-decoration:none}
.side-ag:hover{background:var(--hover);color:var(--fg);text-decoration:none}
.side-ag[aria-current]{background:var(--side-on);color:var(--fg)}
.side-ag b,.side-ag small{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.side-ag b{flex:1;min-width:0;font-weight:500;line-height:1.3;color:var(--fg)}
.side-ag small{display:block;font-size:12px;font-weight:450;color:var(--muted)}
.side-ag i{flex:none;width:7px;height:7px;border-radius:50%;background:var(--ok)}
.side-ag.off{opacity:.5}

.side-foot{flex:none;padding:8px 12px calc(12px + var(--safe-b))}
.brand-ver{display:inline-flex;align-items:baseline;gap:8px;padding:4px 10px;border-radius:8px;font-size:12px;font-weight:500;color:var(--text-3);white-space:nowrap}
.brand-ver:hover{background:var(--hover);color:var(--fg)}
.side-foot .brand-text{font-size:19px;color:var(--muted)}
.brand-ver:hover .brand-text{color:var(--fg)}
.brand-upd{align-self:center;padding:2px 7px;border-radius:999px;font-size:10.5px;font-weight:650;line-height:1.3;color:var(--on-accent);background:var(--accent)}
.brand-upd[hidden]{display:none}

/* The open folder looks like the open page. */
#sidebar .vx-row:is(.sel,.active){background:var(--side-on);box-shadow:none}

/* The New menu. */
.nav-fly{position:fixed;z-index:120;display:flex;flex-direction:column;gap:2px;min-width:196px;padding:6px;border:1px solid var(--line-strong);border-radius:14px;background:var(--surface-1);animation:fly-in var(--dur-1) var(--ease-out)}
@keyframes fly-in{from{opacity:0;transform:translateY(-4px)}}
@keyframes peek-in{from{opacity:0;transform:translateX(-6px)}}
.nav-fi{display:flex;align-items:center;gap:12px;min-height:40px;padding:0 12px;border-radius:9px;font-size:14px;font-weight:500;color:var(--text-2);text-align:start}
.nav-fi:is(:hover,:focus-visible){background:var(--hover);color:var(--fg);outline:none;box-shadow:none}
.nav-fi[aria-current]{background:var(--side-on);color:var(--fg);font-weight:600}
.nav-fi .i{flex:none;width:19px;height:19px}
.rail-modes{min-width:150px;animation-name:peek-in}
/* The gap between the icon and its views counts as the menu. */
.rail-modes::before{content:"";position:absolute;top:0;bottom:0;inset-inline-start:-12px;width:12px}

@media (min-width:761px){
  #app.side-collapsed{grid-template-columns:var(--rail) minmax(0,1fr)}
  #app.side-collapsed .side-rail{border-inline-end:0}
  #app.side-collapsed #sidebar{cursor:pointer}
  #app.side-collapsed .side-panel{position:absolute;top:-1px;bottom:-1px;inset-inline-start:calc(100% + 9px);width:300px;border:1px solid var(--line-strong);border-radius:14px;background:var(--side-bg);cursor:auto;visibility:hidden}
  #app.side-collapsed .side-peek .side-panel{visibility:visible;animation:peek-in var(--dur-2) var(--ease-out)}
  /* The gap between the icon and its panel counts as the panel, so crossing it keeps it open. */
  #app.side-collapsed #sidebar[data-panel=mnemo] .side-panel{width:380px}
  #app.side-collapsed .side-panel::before{content:"";position:absolute;top:0;bottom:0;inset-inline-start:-12px;width:12px}
}
@media (prefers-reduced-motion:reduce){.nav-fly,#app.side-collapsed .side-peek .side-panel{animation:none}}
@media (max-width:760px){
  .side-rail{width:66px;padding-top:12px}
  .rail-item{width:46px;height:46px}
  #sideCollapse{display:none}
  .side-close{display:grid}
  .side-tool{width:42px;height:42px}
  .side-tool .i{width:21px;height:21px}
  .nav-item,.side-ag{height:46px;font-size:15.5px}
  .side-ag{height:54px}
}
`;
