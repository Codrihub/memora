// The owner's skills, to pick from while a /name is typed anywhere in a message box: the chat's, or
// the prompt of a schedule.

import { sift } from '../sift';
import { attr, el, esc } from '../dom';
import { t } from '../i18n';
import { icon } from '../ui/icons';
import * as A from './api';

let cache: { at: number; list: A.Skill[] } | null = null;

export async function skillsList(): Promise<A.Skill[]> {
  if (cache && Date.now() - cache.at < 30_000) return cache.list;
  try {
    cache = { at: Date.now(), list: (await A.listSkills()).skills };
  } catch {
    cache = { at: Date.now(), list: cache?.list || [] };
  }
  return cache.list;
}

const SHOWN = 8;

export class SkillMenu {
  private box: HTMLElement | null = null;
  private list: A.Skill[] = [];
  private at = 0;

  /** The menu goes into `host`; `picked` runs once a name is in the text. */
  constructor(
    private input: HTMLTextAreaElement,
    private host: HTMLElement,
    private picked: () => void = () => undefined,
  ) {
    input.addEventListener('blur', () => window.setTimeout(() => this.close(), 150));
  }

  /** The /name being typed at the cursor, and where it begins. */
  private word(): { from: number; name: string } | null {
    const to = this.input.selectionStart;
    if (to !== this.input.selectionEnd) return null;
    const m = /(?:^|\s)\/([\p{L}\p{N}_.-]*)$/u.exec(this.input.value.slice(0, to));
    return m && { from: to - m[1].length - 1, name: m[1].toLowerCase() };
  }

  /** After each change of the text: show what fits, or nothing. */
  async look(): Promise<void> {
    if (!this.word()) return this.close();
    const all = await skillsList();
    const w = this.word();
    if (!w) return this.close();
    const rank = (k: A.Skill): number => Number(!k.name.toLowerCase().startsWith(w.name));
    this.list = sift(all, w.name, (k) => k.name)
      .sort((a, b) => rank(a) - rank(b))
      .slice(0, SHOWN);
    // In the middle of a text a slash is often just a slash: say nothing when no skill fits.
    if (!this.list.length && w.from > 0 && w.name) return this.close();
    this.at = Math.min(this.at, Math.max(0, this.list.length - 1));
    if (!this.box) {
      this.box = el('div', 'mn-slash');
      this.box.setAttribute('role', 'listbox');
      this.box.setAttribute('aria-label', t('Skills'));
      this.box.addEventListener('mousedown', (e) => e.preventDefault());
      this.box.addEventListener('click', (e) => {
        const b = (e.target as HTMLElement).closest<HTMLElement>('[data-slash]');
        if (b) this.pick(b.dataset.slash!);
      });
      // The pointer and the arrow keys move one and the same mark.
      this.box.addEventListener('mousemove', (e) => {
        const b = (e.target as HTMLElement).closest<HTMLElement>('.mn-slash-i');
        const i = b ? [...this.box!.querySelectorAll('.mn-slash-i')].indexOf(b) : -1;
        if (i >= 0 && i !== this.at) this.mark(i);
      });
      this.host.append(this.box);
    }
    const row = (k: A.Skill, i: number): string =>
      `<button type="button" role="option" class="mn-slash-i${i === this.at ? ' on' : ''}" data-slash="${attr(k.name)}" aria-selected="${i === this.at}"><b>/${esc(k.name)}</b><small>${esc(k.description || k.path)}</small></button>`;
    const none = all.length ? t('No skill by that name.') : t('No skills yet. Ask {mnemo}, for example: “make a skill that tidies my meeting notes”.', { mnemo: A.MNEMO });
    this.box.innerHTML = `<div class="mn-slash-h">${icon('bolt')}<span>${t('Skills')}</span><small>${t('kept in the Skills folder')}</small></div>${this.list.map(row).join('') || `<p class="mn-slash-none">${none}</p>`}`;
  }

  close(): void {
    this.box?.remove();
    this.box = null;
    this.at = 0;
  }

  private mark(at: number): void {
    this.at = at;
    this.box?.querySelectorAll<HTMLElement>('.mn-slash-i').forEach((b, i) => {
      b.classList.toggle('on', i === at);
      b.setAttribute('aria-selected', String(i === at));
    });
  }

  private pick(name: string): void {
    const w = this.word();
    if (!w) return this.close();
    const v = this.input.value;
    const rest = v.slice(this.input.selectionStart).replace(/^ /, '');
    this.input.value = `${v.slice(0, w.from)}/${name} ${rest}`;
    const at = w.from + name.length + 2;
    this.close();
    this.input.focus();
    this.input.setSelectionRange(at, at);
    this.picked();
  }

  /** Keys while the menu is open; true when the key was used here. */
  key(e: KeyboardEvent): boolean {
    if (!this.box) return false;
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      this.close();
      return true;
    }
    const n = this.list.length;
    if (!n || e.isComposing) return false;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      this.mark((this.at + (e.key === 'ArrowDown' ? 1 : n - 1)) % n);
      this.box.querySelector('.mn-slash-i.on')?.scrollIntoView({ block: 'nearest' });
      return true;
    }
    if ((e.key === 'Enter' && !e.shiftKey) || e.key === 'Tab') {
      e.preventDefault();
      this.pick(this.list[this.at].name);
      return true;
    }
    return false;
  }
}
