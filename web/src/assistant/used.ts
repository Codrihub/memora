// What a chat (or a run of a schedule) touched: the pages Mnemo wrote in it, and the notes, folders
// and images it was given, read, changed or showed, each once.

import { attr, esc, useStyles } from '../dom';
import { t } from '../i18n';
import { icon } from '../ui/icons';
import { openPreview } from './art';
import { openShown, type Artifact, type ChatView } from './chat';

const GROUPS: { role: Artifact['role']; label: string }[] = [
  { role: 'changed', label: t('Changed') },
  { role: 'shown', label: t('Shown to you') },
  { role: 'attached', label: t('You attached') },
  { role: 'read', label: t('Read') },
];

/** The pages (HTML and SVG files) written in it: the latest version of each. */
function pagesOf(chat: ChatView): { card: HTMLElement; versions: number }[] {
  const last = new Map<string, { card: HTMLElement; versions: number }>();
  // The whole chat, the older part waiting outside the page included.
  for (const c of chat.findAll('.mn-file')) {
    const k = `${c.dataset.art}\u0000${c.dataset.title}`;
    last.set(k, { card: c, versions: (last.get(k)?.versions || 0) + 1 });
  }
  return [...last.values()].reverse();
}

function itemHTML(i: Artifact): string {
  const dir = i.kind === 'note' || i.kind === 'image' ? (i.path.includes('/') ? i.path.slice(0, i.path.lastIndexOf('/')) : t('Top level')) : i.kind === 'upload' ? t('Image you attached') : i.kind === 'vault' ? t('Every note') : t('Folder');
  const lead =
    i.kind === 'image' || i.kind === 'upload'
      ? `<span class="mnp-art-img"><img alt="" loading="lazy" src="${attr(i.kind === 'upload' ? `/api/assistant/uploads/${i.path}` : `/api/vault/file?path=${encodeURIComponent(i.path)}`)}" onerror="this.remove()"></span>`
      : `<span class="mnp-art-ic k-${i.kind}">${icon(i.kind === 'note' ? (i.role === 'changed' ? 'edit' : 'note') : i.kind === 'folder' ? 'folder' : 'vault')}</span>`;
  return `<button type="button" class="mnp-art-i" data-card="${attr(i.kind)}" data-path="${attr(i.path)}" title="${attr(i.path || i.title)}">${lead}<span class="mnp-art-t"><b>${esc(i.title || t('Untitled'))}</b><small>${esc(dir)}</small></span></button>`;
}

/** The list for a side panel (empty when it touched nothing) and how many things are in it. */
export function usedIn(chat: ChatView, items: Artifact[] = chat.artifacts()): { total: number; html: string } {
  useStyles('used-css', USED_CSS);
  const pages = pagesOf(chat);
  const total = items.length + pages.length;
  if (!total) return { total, html: '' };
  const group = (label: string, n: number, rows: string): string => (n ? `<section><h4>${esc(label)}<span>${n}</span></h4>${rows}</section>` : '');
  const page = (p: (typeof pages)[number], i: number): string => {
    const name = p.card.dataset.title || t('Page');
    return `<button type="button" class="mnp-art-i" data-page-art="${i}" title="${attr(name)}"><span class="mnp-art-ic k-page">${icon('code')}</span><span class="mnp-art-t"><b>${esc(name)}</b><small>${
      p.card.dataset.art === 'svg' ? t('SVG image') : t('HTML page')
    }${p.versions > 1 ? ` · ${t('{n} versions', { n: p.versions })}` : ''}</small></span></button>`;
  };
  const html =
    group(t('Pages'), pages.length, pages.map(page).join('')) +
    GROUPS.map((g) => {
      const of = items.filter((i) => i.role === g.role);
      return group(g.label, of.length, of.map(itemHTML).join(''));
    }).join('');
  return { total, html: `<div class="used">${html}</div>` };
}

/** Open what was pressed in that list; `leave` clears the way first. */
export function openUsed(at: HTMLElement, chat: ChatView, leave: () => void): void {
  const page = at.closest<HTMLElement>('[data-page-art]');
  const card = at.closest<HTMLElement>('[data-card]');
  const p = page && pagesOf(chat)[Number(page.dataset.pageArt)];
  if (!p && !card) return;
  leave();
  if (p) openPreview(p.card);
  else openShown(card!.dataset.card || '', card!.dataset.path || '');
}

const USED_CSS = `
.used section{margin-bottom:10px}
.used h4{display:flex;align-items:center;gap:6px;margin:8px 8px 4px;font-size:11.5px;font-weight:650;color:var(--muted);text-transform:none}
.used h4 span{font-weight:500;opacity:.8}
.mnp-art-i{display:flex;align-items:center;gap:10px;width:100%;padding:7px 8px;border:0;border-radius:10px;background:none;color:var(--fg);font:inherit;text-align:left;cursor:pointer}
.mnp-art-i:hover,.mnp-art-i:focus-visible{background:var(--hover);outline:none}
.mnp-art-ic{display:grid;place-items:center;flex:none;width:30px;height:30px;border-radius:8px;color:var(--accent);background:var(--accent-soft)}
.mnp-art-ic .i{width:15px;height:15px}
.mnp-art-ic.k-folder{color:#d97706;background:color-mix(in srgb,#d97706 12%,transparent)}
.mnp-art-ic.k-vault{color:#6366f1;background:color-mix(in srgb,#6366f1 12%,transparent)}
.mnp-art-img{flex:none;width:30px;height:30px;border-radius:8px;overflow:hidden;background:color-mix(in srgb,var(--fg) 6%,transparent)}
.mnp-art-img img{display:block;width:100%;height:100%;object-fit:cover}
.mnp-art-t{flex:1;min-width:0;display:flex;flex-direction:column;line-height:1.3}
.mnp-art-t b{font-size:13px;font-weight:560;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.mnp-art-t small{font-size:11.5px;color:var(--muted);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.mnp-art-none{margin:12px 10px;font-size:12.5px;line-height:1.5;color:var(--muted)}
.mnp-art-ic.k-page{background:linear-gradient(135deg,#14b8a6,#4f46e5);color:#fff}
@media (max-width:760px){.mnp-art-i{min-height:48px}}
`;
