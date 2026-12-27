// What a chat list shows: All, or a choice of kinds (chats, and the ones started from a note, a
// board or a folder). The sidebar's list and the All chats page each keep their own choice.

import { el, useStyles } from '../dom';
import { t } from '../i18n';
import { icon } from '../ui/icons';

export type ChatKind = 'chats' | 'notes' | 'boards' | 'folders';
export type ChatPick = ChatKind | 'archived';

const NAME: Record<ChatPick, string> = { chats: t('Chats'), notes: t('Notes'), boards: t('Boards'), folders: t('Folders'), archived: t('Archived') };
const ICON: Record<ChatPick, string> = { chats: 'chat', notes: 'note', boards: 'kanban', folders: 'folder', archived: 'archive' };
const PICKS = Object.keys(NAME) as ChatPick[];

const CSS = `
.cf{flex:none;display:flex;gap:2px;min-width:0;padding:3px;border-radius:10px;background:var(--seg-track)}
.cf[hidden]{display:none}
.cf-b{display:inline-flex;align-items:center;justify-content:center;gap:6px;min-width:0;height:30px;padding:0 12px;border-radius:8px;font-size:12.5px;font-weight:550;color:var(--muted);transition:background .12s,color .12s}
.cf-b:hover{color:var(--fg)}
.cf-b.on{background:var(--seg-thumb);color:var(--fg)}
.cf-b:focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
.cf-b span{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.cf-b .i{flex:none;width:14px;height:14px;transition:transform .15s}
.cf-b[aria-expanded=true] .i{transform:rotate(180deg)}
.mc .cf{margin:12px 10px 0}
.mc .cf-b{flex:1 1 0}
.ac-bar .cf{margin-inline-start:auto}
.ac-bar .cf-b{height:34px;padding:0 16px;font-size:13px}
.ac-bar .cf-b[data-cf=pick]{max-width:260px}
.cf-scrim{position:fixed;inset:0;z-index:1200}
.cf-pop{position:fixed;z-index:1201;display:flex;flex-direction:column;gap:2px;width:232px;max-width:calc(100vw - 16px);padding:6px;border:1px solid var(--line-strong);border-radius:14px;background:var(--surface-1);box-shadow:0 12px 32px rgba(15,23,42,.16)}
.cf-pop hr{margin:4px 8px;border:0;border-top:1px solid var(--line)}
.cf-o{display:flex;align-items:center;gap:11px;height:40px;padding:0 10px;border-radius:9px;font-size:13.5px;font-weight:500;color:var(--fg);text-align:start}
.cf-o:is(:hover,:focus-visible){background:var(--hover);outline:none}
.cf-o>.i{flex:none;width:17px;height:17px;color:var(--muted)}
.cf-o span{flex:1}
.cf-o small{font-size:12px;color:var(--muted);font-variant-numeric:tabular-nums}
.cf-o i{flex:none;display:grid;place-items:center;width:18px;height:18px;border:1.5px solid var(--line-strong);border-radius:5px;color:transparent}
.cf-o i .i{width:13px;height:13px;stroke-width:2.6}
.cf-o[aria-checked=true] i{border-color:var(--fg);background:var(--fg);color:var(--bg)}
@media (max-width:760px),(pointer:coarse){.mc .cf{margin-inline:14px}.mc .cf-b,.ac-bar .cf-b{height:38px;font-size:13.5px}.cf-o{height:46px}}
`;

/** One list's choice. Empty is All. */
export class ChatFilter {
  private picks = new Set<ChatPick>();
  private n = new Map<ChatPick, number>();

  get archived(): boolean {
    return this.picks.has('archived');
  }

  /** Whether a chat of `kind` belongs in the list. */
  shows(kind: ChatKind, archived: boolean): boolean {
    if (archived !== this.archived) return false;
    return this.picks.size === (this.archived ? 1 : 0) || this.picks.has(kind);
  }

  /** Paint All and Filter into `box`; hidden while there is only one kind to see. */
  paint(box: HTMLElement, chats: { kind: ChatKind; archived: boolean }[], o: { archived?: boolean }, changed: () => void): void {
    useStyles('chat-filter-css', CSS);
    this.n = new Map();
    for (const c of chats) {
      const k = c.archived ? 'archived' : c.kind;
      if (k !== 'archived' || o.archived) this.n.set(k, (this.n.get(k) || 0) + 1);
    }
    // A kind whose last chat went is no choice any more.
    for (const k of this.picks) if (!this.n.has(k)) this.picks.delete(k);
    box.className = 'cf';
    box.hidden = this.n.size < 2;
    const on = PICKS.filter((k) => this.picks.has(k));
    const words = on.map((k) => NAME[k]).join(', ');
    box.innerHTML = `<button type="button" class="cf-b${on.length ? '' : ' on'}" data-cf="all" aria-pressed="${!on.length}"><span>${t('All')}</span></button><button type="button" class="cf-b${
      on.length ? ' on' : ''
    }" data-cf="pick" aria-haspopup="menu" aria-expanded="false"${words ? ` title="${words}" aria-label="${t('Filter')}: ${words}"` : ''}><span>${on.length ? t('{n} selected', { n: on.length }) : t('Filter')}</span>${icon('chev-down')}</button>`;
    box.querySelector<HTMLElement>('[data-cf=all]')!.onclick = () => {
      this.picks.clear();
      changed();
    };
    box.querySelector<HTMLElement>('[data-cf=pick]')!.onclick = () => this.menu(box, changed);
  }

  private menu(box: HTMLElement, changed: () => void): void {
    const scrim = el('div', 'cf-scrim');
    const pop = el('div', 'cf-pop');
    pop.setAttribute('role', 'menu');
    pop.setAttribute('aria-label', t('Filter'));
    pop.innerHTML = PICKS.filter((k) => this.n.has(k))
      .map(
        (k) =>
          `${k === 'archived' ? '<hr>' : ''}<button type="button" class="cf-o" role="menuitemcheckbox" data-k="${k}" aria-checked="${this.picks.has(k)}">${icon(ICON[k])}<span>${NAME[k]}</span><small>${this.n.get(k)}</small><i>${icon('check')}</i></button>`,
      )
      .join('');
    document.body.append(scrim, pop);
    // Painting the list replaces the button: ask for the one there is now.
    const button = (): HTMLElement | null => box.querySelector<HTMLElement>('[data-cf=pick]');
    const place = (): void => {
      const b = button();
      if (!b) return;
      b.setAttribute('aria-expanded', 'true');
      const r = b.getBoundingClientRect();
      pop.style.left = Math.max(8, Math.min(r.right - pop.offsetWidth, window.innerWidth - pop.offsetWidth - 8)) + 'px';
      pop.style.top = Math.min(r.bottom + 8, window.innerHeight - pop.offsetHeight - 8) + 'px';
    };
    const close = (): void => {
      document.removeEventListener('keydown', key, true);
      scrim.remove();
      pop.remove();
      button()?.setAttribute('aria-expanded', 'false');
      button()?.focus();
    };
    const all = Array.from(pop.querySelectorAll<HTMLElement>('.cf-o'));
    const key = (e: KeyboardEvent): void => {
      const step = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0;
      if (e.key === 'Escape' || e.key === 'Tab') close();
      else if (step) all[(all.indexOf(document.activeElement as HTMLElement) + step + all.length) % all.length].focus();
      else return;
      e.preventDefault();
      e.stopPropagation();
    };
    all.forEach((o) => {
      o.onclick = () => {
        const k = o.dataset.k as ChatPick;
        if (!this.picks.delete(k)) this.picks.add(k);
        o.setAttribute('aria-checked', String(this.picks.has(k)));
        changed();
        place();
      };
    });
    scrim.onclick = close;
    document.addEventListener('keydown', key, true);
    place();
    all[0]?.focus({ preventScroll: true });
  }
}
