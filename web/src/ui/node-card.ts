import { t } from '../i18n';
import { apiGet } from '../api';
import { on } from '../bus';
import { attr, esc, useStyles } from '../dom';
import { relTs } from '../format';
import { hooks } from '../hooks';
import type { NoteDoc, WsEvent } from '../types';
import { folderMenu, noteMenu } from '../vault/menus';
import { nav } from '../vault/nav';
import { previewSkeleton } from './skeleton';

export interface CardLink {
  path: string;
  name: string;
  color: string;
  degree?: number;
}

interface CardExtra {
  id: string;
  label: string;
  icon: string;
  on?: boolean;
  run: () => void;
}

interface CardHost {
  root: HTMLElement;
  /** Without it the card has no Focus button. */
  focusNode?(path: string): void;
  focusFolder(folder: string): void;
  onlyFolder?(folder: string): void;
  pick(path: string): void;
  links(path: string): { out: CardLink[]; in: CardLink[] };
  /** Most connected first. */
  folderItems(folder: string): CardLink[];
  tag(tag: string): void;
  extras?(path: string): CardExtra[];
  closed(): void;
  home?(): void;
  /** Media query for the bottom-sheet layout (default: phones). */
  sheetQuery?: string;
  tagLabel?(tag: string): string;
}

const ICON = {
  close: '<svg viewBox="0 0 24 24"><path d="M6 6l12 12M18 6 6 18"/></svg>',
  more: '<svg viewBox="0 0 24 24"><circle cx="5" cy="12" r="1.6"/><circle cx="12" cy="12" r="1.6"/><circle cx="19" cy="12" r="1.6"/></svg>',
  open: '<svg viewBox="0 0 24 24"><path d="M14 4h6v6M20 4l-8 8"/><path d="M19 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2h4"/></svg>',
  target: '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="7"/><circle cx="12" cy="12" r="2.5"/><path d="M12 2v3M12 19v3M2 12h3M19 12h3"/></svg>',
  folder: '<svg viewBox="0 0 24 24"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/></svg>',
  only: '<svg viewBox="0 0 24 24"><path d="M4 5h16l-6 7.5V19l-4 1.5v-8z"/></svg>',
  plus: '<svg viewBox="0 0 24 24"><path d="M12 5v14M5 12h14"/></svg>',
  up: '<svg viewBox="0 0 24 24"><path d="m6 15 6-6 6 6"/></svg>',
  board: '<svg viewBox="0 0 24 24"><rect x="3.5" y="4" width="17" height="16" rx="2.5"/><path d="M9.5 4v16M15 4v10"/></svg>',
  down: '<svg viewBox="0 0 24 24"><path d="m6 9 6 6 6-6"/></svg>',
};

const CSS = `
/* Brings the map chrome tokens itself, for pages without a map. */
.nc{--vc-ctl-line:var(--line-strong);--vc-tint:var(--hover);--vc-line:var(--line)}
:root{--nc-w:392px}
@media (max-width:1100px){:root{--nc-w:340px}}
/* A solid side panel: header, title, the note itself, its connections, and one action bar. */
.nc{position:absolute;z-index:35;right:12px;top:12px;bottom:12px;width:min(var(--nc-w),calc(100% - 24px));display:flex;flex-direction:column;
  background:var(--surface-1,#10141c);color:var(--fg,#e6e9ef);border:1px solid var(--line-strong,#232a38);border-radius:16px;overflow:hidden;
  box-shadow:0 18px 40px -24px rgba(0,0,0,.45);
  transform:translateX(calc(100% + 40px));visibility:hidden;transition:transform .26s cubic-bezier(.2,.8,.2,1),visibility 0s .26s}
:root[data-theme=light] .nc{background:#fff;box-shadow:0 18px 40px -26px rgba(15,23,42,.28)}
.nc.open{transform:none;visibility:visible;transition:transform .26s cubic-bezier(.2,.8,.2,1)}
.nc svg{width:16px;height:16px;fill:none;stroke:currentColor;stroke-width:1.8;stroke-linecap:round;stroke-linejoin:round;flex:none}
.nc-grab{display:none}
.nc-ib.nc-fold-b{display:none}
.nc-head{display:flex;align-items:center;gap:2px;min-height:48px;padding:6px 8px 0 20px;flex:none}
.nc-crumb{display:flex;align-items:center;gap:8px;min-width:0;flex:1;font-size:12.5px;font-weight:550;color:var(--muted,#8b98ad);margin-right:6px}
.nc-crumb i{width:8px;height:8px;border-radius:50%;background:var(--c);flex:none}
.nc-crumb i.sq{border-radius:2px}
.nc-crumb span{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.nc-ib{all:unset;box-sizing:border-box;display:grid;place-items:center;width:34px;height:34px;border-radius:10px;cursor:pointer;color:var(--text-2,#a3afc2);flex:none}
.nc-ib:hover,.nc-ib:focus-visible{background:var(--vc-tint,rgba(148,163,184,.08));color:var(--fg,#e6e9ef)}
.nc-ib:focus-visible{outline:2px solid var(--accent,#5eead4);outline-offset:-2px}
.nc-ib.on{color:var(--accent,#5eead4)}
.nc-hero{padding:2px 20px 16px;flex:none;border-bottom:1px solid var(--line,#232a38)}
.nc-title{margin:0;font-size:20px;line-height:1.28;font-weight:680;letter-spacing:-.015em;overflow-wrap:anywhere}
.nc-meta{display:flex;align-items:center;flex-wrap:wrap;gap:4px 0;margin:8px 0 0;font-size:12.5px;color:var(--muted,#8b98ad);font-variant-numeric:tabular-nums}
.nc-meta:empty{display:none}
.nc-meta>span+span::before{content:"";display:inline-block;width:3px;height:3px;border-radius:50%;background:currentColor;opacity:.6;margin:0 9px;vertical-align:middle}
.nc-tagrow{display:flex;flex-wrap:wrap;gap:6px;margin:12px 0 0}
.nc-tagrow:empty{display:none}
.nc-tag{all:unset;cursor:pointer;height:24px;padding:0 9px;border-radius:999px;font-size:12px;font-weight:600;line-height:24px;color:var(--accent,#5eead4);background:var(--accent-soft,rgba(94,234,212,.11))}
.nc-tag:hover{text-decoration:underline}
.nc-tag:focus-visible{outline:2px solid var(--accent,#5eead4);outline-offset:1px}
.nc-fold{display:grid;grid-template-rows:1fr;flex:1;min-height:0;transition:grid-template-rows .3s cubic-bezier(.2,.8,.2,1)}
.nc-fold-in{min-height:0;overflow:hidden;display:flex;flex-direction:column}
.nc-body{flex:1;min-height:0;overflow:auto;padding:16px 20px 20px;overscroll-behavior:contain;scrollbar-width:thin}
.nc-prev{font-size:14px;line-height:1.65;color:var(--text-2,#c6cfdb);overflow-wrap:anywhere}
.nc-prev>:first-child{margin-top:0}
.nc-prev h1,.nc-prev h2,.nc-prev h3{font-size:15px;line-height:1.35;margin:16px 0 6px;color:var(--fg,#e6e9ef);border:0;padding:0}
.nc-prev p{margin:0 0 10px}
.nc-prev ul,.nc-prev ol{margin:0 0 10px;padding-left:20px}
.nc-prev img{max-width:100%;border-radius:8px}
.nc-prev pre{white-space:pre-wrap;font-size:12.5px}
.nc-more{all:unset;display:inline-flex;align-items:center;gap:6px;margin-top:4px;cursor:pointer;font-size:13px;font-weight:600;color:var(--accent,#5eead4)}
.nc-more:hover,.nc-more:focus-visible{text-decoration:underline}
.nc-sec{margin-top:18px;border-top:1px solid var(--line,#232a38)}
.nc-acc{border-bottom:1px solid var(--line,#232a38)}
.nc-acc>summary{display:flex;align-items:center;gap:8px;min-height:44px;cursor:pointer;list-style:none;font-size:13px;font-weight:620;color:var(--fg,#e6e9ef)}
.nc-acc>summary::-webkit-details-marker{display:none}
.nc-acc>summary em{font-style:normal;font-weight:600;font-size:12px;color:var(--muted,#8b98ad);font-variant-numeric:tabular-nums}
.nc-acc>summary svg{margin-left:auto;color:var(--muted,#8b98ad);transition:transform .2s}
.nc-acc[open]>summary svg{transform:rotate(180deg)}
.nc-acc>summary:focus-visible{outline:2px solid var(--accent,#5eead4);outline-offset:2px;border-radius:6px}
.nc-acc .nc-list{padding:0 0 10px}
.nc-list{display:flex;flex-direction:column;gap:2px}
.nc-row{all:unset;box-sizing:border-box;display:grid;grid-template-columns:10px minmax(0,1fr) auto;align-items:center;gap:10px;min-height:36px;padding:0 10px;margin:0 -10px;border-radius:8px;cursor:pointer;font-size:13px}
.nc-row:hover,.nc-row:focus-visible{background:var(--vc-tint,rgba(148,163,184,.08))}
.nc-row:focus-visible{outline:2px solid var(--accent,#5eead4);outline-offset:-2px}
.nc-row i{width:8px;height:8px;border-radius:50%;background:var(--c)}
.nc-row span{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.nc-row em{font-style:normal;font-size:12px;color:var(--muted,#8b98ad);font-variant-numeric:tabular-nums}
.nc-empty{padding:4px 0 12px;font-size:13px;color:var(--muted,#8b98ad)}
.nc-body>.nc-list{margin-top:-4px}
/* The action bar: the main action and a capsule of icons. */
.nc-bar{display:flex;align-items:center;gap:8px;flex:none;padding:12px 14px calc(12px + env(safe-area-inset-bottom));border-top:1px solid var(--line,#232a38);background:inherit}
.nc-pri{all:unset;box-sizing:border-box;flex:1;min-width:0;display:inline-flex;align-items:center;justify-content:center;gap:8px;height:40px;padding:0 14px;border-radius:12px;cursor:pointer;
  font-size:13.5px;font-weight:650;white-space:nowrap;background:var(--primary,#08c6d4);color:var(--on-primary,#03252a)}
.nc-pri:hover{background:var(--primary-hover,var(--primary,#08c6d4))}
.nc-pri:focus-visible{outline:2px solid var(--accent,#5eead4);outline-offset:2px}
.nc-pri span{overflow:hidden;text-overflow:ellipsis}
.nc-cap{display:flex;align-items:center;gap:2px;padding:3px;border-radius:13px;background:var(--surface-2,#151a24);border:1px solid var(--line,#232a38);flex:none}
.nc-cap .nc-ib{width:34px;height:34px;border-radius:10px}
@media (pointer:coarse){.nc-ib{width:40px;height:40px}.nc-cap .nc-ib{width:38px;height:38px}.nc-pri{height:44px}.nc-row{min-height:44px}.nc-acc>summary{min-height:48px}}
.nc.sheet{left:0;right:0;top:auto;bottom:0;width:auto;max-height:88%;height:auto;border-radius:16px 16px 0 0;border-bottom:0;transform:translateY(105%)}
.nc.sheet.open{transform:translateY(var(--nc-drag,0px))}
.nc.sheet.dragging{transition:none}
.nc.sheet .nc-grab{display:block;flex:none;width:36px;height:4px;border-radius:99px;margin:8px auto 0;background:var(--line-strong,#2b3446);touch-action:none}
.nc.sheet .nc-head{min-height:44px;padding-top:2px;touch-action:none}
.nc.sheet .nc-body{min-height:120px;max-height:calc(88vh - 300px)}
.nc.sheet .nc-fold{flex:none}
.nc.sheet.peek .nc-fold{grid-template-rows:0fr}
.nc.sheet.peek :is(.nc-meta,.nc-tagrow){display:none}
.nc.sheet.peek .nc-hero{padding-bottom:12px}
.nc.sheet .nc-ib.nc-fold-b{display:grid}
.nc.sheet .nc-fold-b svg{transform:rotate(180deg);transition:transform .3s cubic-bezier(.2,.8,.2,1)}
.nc.sheet.peek .nc-fold-b svg{transform:none}
.nc.sheet.peek .nc-title{font-size:17px;cursor:pointer;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.nc.sheet.peek .nc-head{cursor:pointer}
/* The same in brain, graph and canvas: while the card is open beside the map, the top bar centres
   in the space left of it and the right-hand controls (activity tab, zoom dock, minimap) step aside. */
.nc-on:not(.nc-narrow) .vc-bar{left:var(--vc-gap);right:calc(min(var(--nc-w),100% - 24px) + 36px)}
.nc-on:not(.nc-narrow) :is(.vc-dock,.vc>.vc-mini,.vc-drawer-r){opacity:0;pointer-events:none}
.nc-on:not(.nc-narrow) .brain-foot{left:calc((100% - min(var(--nc-w),100% - 24px) - 12px) / 2)}
.nc-on .vc-tab-r{opacity:0;pointer-events:none}
@media (max-width:760px){
  /* Part of the map stays in view above the sheet; the zoom column and the chips step aside. */
  .nc.sheet{max-height:72%}
  .nc.sheet .nc-fold{flex:0 1 auto}
  .nc.sheet .nc-body{min-height:0;max-height:none}
  .nc-cap .nc-ib{width:40px;height:40px}
  .nc-tag{height:32px;padding:0 12px;line-height:32px}
  .nc-more{min-height:40px}
  .nc.sheet.peek .nc-hero{border-bottom:0;padding-bottom:10px}
  .nc-on :is(.vc-dock,.vc-tab){visibility:hidden}
}
/* A sheet over a map that is not a phone: the zoom dock and minimap would peek above it. */
.nc-on.nc-narrow.nc-wide :is(.vc-dock,.vc>.vc-mini,.vc-drawer-r){opacity:0;pointer-events:none}
/* The Mnemo button steps aside while a card is open on the page in view (it sat on the action bar). */
:root:has([id^="view-"]:not(.hidden) .nc.open) .mnf-dock{opacity:0;pointer-events:none}
@media (prefers-reduced-motion:reduce){.nc,.nc.open,.nc-fold,.nc.sheet .nc-fold-b svg,.nc-acc>summary svg{transition:none}}
`;

export class NodeCard {
  readonly el: HTMLElement;
  /** Note path, or folder name with a trailing slash. */
  path: string | null = null;
  private seq = 0;
  /** Whether the Links to / Linked from sections are open (kept while the card is reused). */
  private accOpen = { out: true, in: true };
  private mapTap = -1e9;
  private off = new AbortController();
  private doc: { path: string; preview: string; meta: string; tags: string[] } | null = null;
  private stale = false;
  private drawn = '';
  private loading: string | null = null;
  private sheetMq: MediaQueryList;
  /** True while the card is a bottom sheet: on phones, or when the map itself is narrow. */
  private asSheet = false;

  constructor(private host: CardHost) {
    useStyles('node-card-css', CSS);
    this.el = document.createElement('section');
    this.el.className = 'nc';
    this.sheetMq = window.matchMedia(host.sheetQuery || PHONE);
    // A side card needs room for the map beside it; below NARROW px of map it becomes a sheet.
    const sheet = (): void => {
      const w = host.root.clientWidth;
      const was = this.asSheet;
      this.asSheet = this.sheetMq.matches || (w > 0 && w < NARROW);
      this.el.classList.toggle('sheet', this.asSheet);
      host.root.classList.toggle('nc-narrow', this.asSheet);
      host.root.classList.toggle('nc-wide', this.asSheet && !this.sheetMq.matches);
      if (was && !this.asSheet) {
        this.el.classList.remove('peek');
        this.el.style.removeProperty('--nc-drag');
      }
    };
    sheet();
    this.sheetMq.addEventListener('change', sheet, { signal: this.off.signal });
    const ro = new ResizeObserver(sheet);
    ro.observe(host.root);
    this.off.signal.addEventListener('abort', () => ro.disconnect());
    this.el.setAttribute('role', 'dialog');
    this.el.setAttribute('aria-label', t('Note details'));
    host.root.appendChild(this.el);
    for (const ev of ['pointerdown', 'wheel', 'dblclick', 'contextmenu'] as const)
      this.el.addEventListener(ev, (e) => e.stopPropagation(), { passive: ev === 'wheel' });
    this.el.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        this.close(true);
      }
    });
    this.wireSwipe();
    const unsub = on('mutation', (m) => this.mutated(m));
    this.off.signal.addEventListener('abort', unsub);
    host.root.addEventListener(
      'pointerdown',
      (e) => {
        const t = e.target as HTMLElement;
        if (this.isOpen && !t.closest('.nc,.vc,.mf,.cv-ui')) {
          this.mapTap = performance.now();
          if (this.sheet) this.collapse();
        }
      },
      { capture: true, signal: this.off.signal },
    );
    this.el.addEventListener('click', (e) => {
      if (!this.el.classList.contains('peek')) return;
      const t = e.target as HTMLElement;
      // The Focus click that folded it bubbles here too.
      if (!t.closest('.nc-grab,.nc-head,.nc-title') || t.closest('[data-a=close],[data-a=menu],[data-a=fold],[data-x]')) return;
      this.expand();
    });
  }

  get isOpen(): boolean {
    return this.el.classList.contains('open');
  }

  get sheet(): boolean {
    return this.asSheet;
  }

  /** On phones a map tap only folds the card to its name. */
  close(byUser = false): void {
    if (!this.isOpen) return;
    if (!byUser && this.sheet && performance.now() - this.mapTap < 600) {
      this.collapse();
      return;
    }
    this.seq++;
    this.path = null;
    this.el.classList.remove('open', 'peek');
    this.host.root.classList.remove('nc-on');
    this.el.style.removeProperty('--nc-drag');
    if (byUser) {
      this.host.closed();
      this.host.home?.();
    }
  }

  /** A note picked on a phone's map opens folded, so the map around it stays in view; later picks keep the sheet as it is. */
  private unfold(): void {
    if (!this.host.focusNode || !this.sheetMq.matches) this.expand();
    else if (!this.isOpen) this.el.classList.add('peek');
  }

  collapse(): void {
    if (this.isOpen && this.sheet) this.el.classList.add('peek');
  }

  expand(): void {
    this.el.classList.remove('peek');
  }

  destroy(): void {
    this.seq++;
    this.off.abort();
    this.host.root.classList.remove('nc-on', 'nc-narrow', 'nc-wide');
    this.el.remove();
  }

  showNote(path: string, name: string, folder: string, color: string, tags: string[] = []): void {
    const reopen = this.path === path && this.isOpen;
    const { out, in: inc } = this.host.links(path);
    const extras = this.host.extras?.(path) || [];
    const row = (l: CardLink): unknown[] => [l.path, l.name, l.color, l.degree];
    const drawn = JSON.stringify([path, name, folder, color, tags, out.map(row), inc.map(row), extras.map((x) => [x.id, x.label, !!x.on])]);
    // A map refresh redraws the same node: reuse the loaded preview unless the note changed.
    const cached = reopen && this.doc?.path === path ? this.doc : null;
    if (reopen && !this.stale && drawn === this.drawn && (cached || this.loading === path)) return;
    this.drawn = drawn;
    const seq = ++this.seq;
    this.path = path;
    if (!reopen) this.unfold();
    this.el.setAttribute('aria-label', t('Note {name}', { name }));
    this.el.innerHTML = `<div class="nc-grab" aria-hidden="true"></div>
      <div class="nc-head"><div class="nc-crumb"><i style="--c:${attr(color)}"></i><span title="${attr(path)}">${esc(this.crumb(folder))}</span></div>
        ${extras.map((x) => `<button type="button" class="nc-ib${x.on ? ' on' : ''}" data-x="${attr(x.id)}" title="${attr(x.label)}" aria-label="${attr(x.label)}">${x.icon}</button>`).join('')}
        <button type="button" class="nc-ib nc-fold-b" data-a="fold" title="${t('Fold or open the details')}" aria-label="${t('Fold or open the details')}">${ICON.up}</button>
        <button type="button" class="nc-ib" data-a="close" title="${t('Close (Esc)')}" aria-label="${t('Close')}">${ICON.close}</button></div>
      <div class="nc-hero"><h2 class="nc-title">${esc(name)}</h2>
        <div class="nc-meta" data-meta></div>
        <div class="nc-tags nc-tagrow">${this.tagChips(cached?.tags.length ? cached.tags : tags)}</div></div>
      <div class="nc-fold"><div class="nc-fold-in"><div class="nc-body"></div></div></div>
      <div class="nc-bar">
        <button type="button" class="nc-pri" data-a="open">${ICON.open}<span>${t('Open note')}</span></button>
        <div class="nc-cap">
          ${this.host.focusNode ? `<button type="button" class="nc-ib" data-a="node" title="${t('Center the map on this note')}" aria-label="${t('Focus')}">${ICON.target}</button>` : ''}
          <button type="button" class="nc-ib" data-a="folder" title="${t('Show its whole folder')}" aria-label="${t('Folder')}">${ICON.folder}</button>
          <button type="button" class="nc-ib" data-a="menu" title="${t('More: rename, move, pin, delete')}" aria-label="${t('More actions')}">${ICON.more}</button>
        </div></div>`;
    const body = this.el.querySelector<HTMLElement>('.nc-body')!;
    let preview = cached ? cached.preview : previewSkeleton();
    if (cached) {
      const meta = this.el.querySelector<HTMLElement>('[data-meta]');
      if (meta) meta.innerHTML = cached.meta;
    }
    const acc = (k: 'out' | 'in', title: string, list: CardLink[], empty: string): string =>
      `<details class="nc-acc" data-acc="${k}"${this.accOpen[k] ? ' open' : ''}><summary>${title} <em>${list.length}</em>${ICON.down}</summary>${this.rows(list, empty)}</details>`;
    const paint = (): void => {
      body.innerHTML = `<div class="nc-prev note-body">${preview}</div>
        <div class="nc-sec">${acc('out', t('Links to'), out, t('This note links to nothing yet.'))}${acc('in', t('Linked from'), inc, t('Nothing links here yet.'))}</div>`;
      this.wireRows(body);
      body.querySelectorAll<HTMLDetailsElement>('[data-acc]').forEach((d) => d.addEventListener('toggle', () => (this.accOpen[d.dataset.acc as 'out' | 'in'] = d.open)));
      body.querySelector<HTMLElement>('[data-a=more]')?.addEventListener('click', () => hooks.openNote(path));
    };
    paint();
    this.wireCommon(extras);
    this.on('open', () => hooks.openNote(path));
    this.on('node', () => {
      this.host.focusNode?.(path);
      this.collapse();
    });
    this.on('folder', () => {
      this.host.focusFolder(folder);
      this.collapse();
    });
    this.on('menu', (b) => noteMenu([path], b));
    this.el.classList.add('open');
    this.host.root.classList.add('nc-on');

    if (cached && !this.stale) return;
    this.stale = false;
    if (!cached) this.doc = null;
    this.loading = path;
    void apiGet<NoteDoc>('/api/note?path=' + encodeURIComponent(path))
      .then((d) => {
        if (seq !== this.seq) return;
        this.loading = null;
        const metaText = [d.mtime ? t('Edited {when}', { when: relTs(d.mtime) }) : '', d.size ? `${Math.max(1, Math.round(d.size / 1024))} KB` : '']
          .filter(Boolean)
          .map((x) => `<span>${esc(x)}</span>`)
          .join('');
        const meta = this.el.querySelector<HTMLElement>('[data-meta]');
        if (meta) meta.innerHTML = metaText;
        if (d.tags && d.tags.length) {
          const host = this.el.querySelector<HTMLElement>('.nc-tags')!;
          host.innerHTML = this.tagChips(d.tags);
          this.wireTags(host);
        }
        const text = d.html || (d.content ? `<pre>${esc(d.content)}</pre>` : '');
        const fresh = text ? clipPreview(dropTitle(text, name)) : `<div class="nc-empty">${t('This note is empty.')}</div>`;
        this.doc = { path, preview: fresh, meta: metaText, tags: d.tags || [] };
        if (fresh === preview) return;
        preview = fresh;
        paint();
      })
      .catch((e: Error) => {
        if (seq !== this.seq) return;
        this.loading = null;
        if (cached) return;
        preview = `<div class="nc-empty">${t('Could not load the preview: {error}', { error: esc(e.message) })}</div>`;
        paint();
      });
  }

  private mutated(m: WsEvent): void {
    const mine = this.doc?.path ?? this.loading;
    if (!mine) return;
    const node = m.node as { path?: unknown } | undefined;
    const paths = [m.path, m.to, m.new_path, m.old_path, m.from, node?.path].filter((v): v is string => typeof v === 'string');
    if (!paths.length || paths.includes(mine)) this.stale = true;
  }

  showFolder(folder: string, color: string, count?: number): void {
    ++this.seq;
    const again = this.path === folder + '/';
    this.path = folder + '/';
    const items = this.host.folderItems(folder);
    const n = count ?? items.length;
    const root = !folder || folder === 'Root';
    const name = root ? t('Vault root') : folder.split('/').pop() || folder;
    const parent = root ? '' : folder.split('/').slice(0, -1).join('/');
    if (!again) this.unfold();
    this.el.setAttribute('aria-label', t('Folder {name}', { name }));
    this.el.innerHTML = `<div class="nc-grab" aria-hidden="true"></div>
      <div class="nc-head"><div class="nc-crumb"><i class="sq" style="--c:${attr(color)}"></i><span>${esc(parent ? this.crumb(parent) : t('Vault'))}</span></div>
        <button type="button" class="nc-ib nc-fold-b" data-a="fold" title="${t('Fold or open the details')}" aria-label="${t('Fold or open the details')}">${ICON.up}</button>
        <button type="button" class="nc-ib" data-a="close" title="${t('Close (Esc)')}" aria-label="${t('Close')}">${ICON.close}</button></div>
      <div class="nc-hero"><h2 class="nc-title">${esc(name)}</h2>
        <div class="nc-meta"><span>${t('Folder')}</span><span>${t(n === 1 ? '{n} note' : '{n} notes', { n })}</span></div></div>
      <div class="nc-fold"><div class="nc-fold-in"><div class="nc-body">${this.rows(items, t('No notes directly in this folder.'))}</div></div></div>
      <div class="nc-bar">
        <button type="button" class="nc-pri" data-a="open">${ICON.open}<span>${t('Open folder')}</span></button>
        <div class="nc-cap">
          <button type="button" class="nc-ib" data-a="folder" title="${t('Show the whole folder')}" aria-label="${t('Focus')}">${ICON.target}</button>
          ${
            this.host.onlyFolder
              ? `<button type="button" class="nc-ib" data-a="only" title="${t('Hide every other folder')}" aria-label="${t('Only this')}">${ICON.only}</button>`
              : `<button type="button" class="nc-ib" data-a="new" title="${t('New note in this folder')}" aria-label="${t('New note')}">${ICON.plus}</button><button type="button" class="nc-ib" data-a="newboard" title="${t('New board in this folder')}" aria-label="${t('New board')}">${ICON.board}</button>`
          }
          ${root ? '' : `<button type="button" class="nc-ib" data-a="menu" title="${t('More: rename, move, colour, delete')}" aria-label="${t('More actions')}">${ICON.more}</button>`}
        </div></div>`;
    this.wireRows(this.el.querySelector('.nc-body')!);
    this.wireCommon([]);
    this.on('open', () => {
      hooks.go('vault');
      nav.selectFolder(root ? '' : folder);
    });
    this.on('folder', () => {
      this.host.focusFolder(folder);
      this.collapse();
    });
    this.on('only', () => {
      this.host.onlyFolder?.(folder);
      this.collapse();
    });
    this.on('new', () => nav.newNote(root ? '' : folder));
    this.on('newboard', () => nav.newBoard(root ? '' : folder));
    this.on('menu', (b) => folderMenu(folder, b));
    this.el.classList.add('open');
    this.host.root.classList.add('nc-on');
  }

  private crumb(folder: string): string {
    return !folder || folder === 'Root' ? t('Vault root') : folder.split('/').join(' / ');
  }

  private tagChips(tags: string[]): string {
    return tags.map((tg) => `<button type="button" class="nc-tag" data-tag="${attr(tg)}" title="${attr(this.host.tagLabel ? this.host.tagLabel(tg) : t('Find #{tag} on the map', { tag: tg }))}">#${esc(tg)}</button>`).join('');
  }

  private rows(list: CardLink[], empty: string): string {
    if (!list.length) return `<div class="nc-empty">${esc(empty)}</div>`;
    return `<div class="nc-list">${list
      .slice(0, 80)
      .map(
        (l) =>
          `<button type="button" class="nc-row" data-path="${attr(l.path)}" title="${attr(l.path)}" style="--c:${attr(l.color)}"><i></i><span>${esc(l.name)}</span>${
            l.degree !== undefined ? `<em>${l.degree}</em>` : ''
          }</button>`,
      )
      .join('')}</div>${list.length > 80 ? `<div class="nc-empty">${t('and {n} more', { n: list.length - 80 })}</div>` : ''}`;
  }

  private wireRows(host: HTMLElement): void {
    host.querySelectorAll<HTMLElement>('[data-path]').forEach((b) => (b.onclick = () => this.host.pick(b.dataset.path || '')));
  }

  private wireTags(host: ParentNode): void {
    host.querySelectorAll<HTMLElement>('[data-tag]').forEach((b) => (b.onclick = () => this.host.tag(b.dataset.tag || '')));
  }

  private wireCommon(extras: CardExtra[]): void {
    this.on('close', () => this.close(true));
    this.on('fold', () => (this.el.classList.contains('peek') ? this.expand() : this.collapse()));
    this.wireTags(this.el);
    for (const x of extras) {
      const b = Array.from(this.el.querySelectorAll<HTMLElement>('[data-x]')).find((e) => e.dataset.x === x.id);
      if (b) b.onclick = () => x.run();
    }
  }

  private on(act: string, run: (b: HTMLElement) => void): void {
    const b = this.el.querySelector<HTMLElement>(`[data-a="${act}"]`);
    if (b) b.onclick = () => run(b);
  }

  private wireSwipe(): void {
    let y0 = -1;
    let dy = 0;
    this.el.addEventListener('pointerdown', (e) => {
      const t = e.target as HTMLElement;
      if (!this.sheet) return;
      if (!t.closest('.nc-grab,.nc-head') || t.closest('button')) return;
      y0 = e.clientY;
      dy = 0;
      this.el.classList.add('dragging');
      this.el.setPointerCapture(e.pointerId);
    });
    this.el.addEventListener('pointermove', (e) => {
      if (y0 < 0) return;
      dy = e.clientY - y0;
      this.el.style.setProperty('--nc-drag', Math.max(0, dy) + 'px');
    });
    const end = (): void => {
      if (y0 < 0) return;
      y0 = -1;
      this.el.classList.remove('dragging');
      this.el.style.removeProperty('--nc-drag');
      const peek = this.el.classList.contains('peek');
      if (dy > 60) {
        if (peek) this.close(true);
        else this.collapse();
      } else if (dy < -30 && peek) this.expand();
    };
    this.el.addEventListener('pointerup', end);
    this.el.addEventListener('pointercancel', end);
  }
}

const PHONE = '(max-width:760px)';
/** Map width (px) under which the card opens as a bottom sheet instead of beside the map. */
const NARROW = 780;

const PREVIEW_CHARS = 700;

/** The card shows the title already: a first heading that repeats it is left out of the preview. */
function dropTitle(html: string, name: string): string {
  const box = document.createElement('div');
  box.innerHTML = html;
  const first = box.firstElementChild;
  const norm = (x: string): string => x.trim().toLowerCase().replace(/\s+/g, ' ');
  if (first && /^H[12]$/.test(first.tagName) && norm(first.textContent || '') === norm(name)) {
    first.remove();
    return box.innerHTML;
  }
  return html;
}

function clipPreview(html: string): string {
  const box = document.createElement('div');
  box.innerHTML = html;
  const blocks = Array.from(box.children);
  let chars = 0;
  let keep = 0;
  for (const b of blocks) {
    chars += (b.textContent || '').length;
    keep++;
    if (chars >= PREVIEW_CHARS || keep >= 6) break;
  }
  if (keep >= blocks.length) return html;
  blocks.slice(keep).forEach((b) => b.remove());
  return box.innerHTML + `<button type="button" class="nc-more" data-a="more">${t('Read more')}</button>`;
}
