// A Copy button on every code block of a text. It stays at the top of the block while the text
// scrolls, so a long block can be copied from anywhere in it.

import { copyText } from '../control/ui';
import { useStyles } from '../dom';
import { t } from '../i18n';
import { icon } from './icons';

const CSS = `
.code-box{display:grid;grid-template-columns:minmax(0,1fr);margin:1.2em 0}
.code-box>*{grid-area:1/1}
.vx-prose .code-box>pre{min-width:0;margin:0}
.code-copy{position:sticky;top:8px;z-index:1;display:grid;place-items:center;align-self:start;justify-self:end;width:32px;height:32px;margin:7px;padding:0;border:1px solid var(--line-strong);border-radius:9px;background:var(--surface-1);color:var(--muted);cursor:pointer;transition:color .12s}
.code-copy:hover{color:var(--fg)}
.code-copy:focus-visible{outline:2px solid var(--accent);outline-offset:1px}
.code-copy.done{color:var(--ok)}
.code-copy .i{width:15px;height:15px}
@media (pointer:coarse){.code-copy{width:38px;height:38px}}
@media print{.code-copy{display:none}}
`;

export function codeCopy(root: HTMLElement): void {
  useStyles('code-copy-css', CSS);
  root.querySelectorAll<HTMLElement>('pre').forEach((pre) => {
    if (!pre.textContent?.trim() || pre.closest('.code-box')) return;
    const box = document.createElement('div');
    box.className = 'code-box';
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'code-copy';
    b.title = t('Copy code');
    b.setAttribute('aria-label', t('Copy code'));
    b.innerHTML = icon('copy');
    b.onclick = (e) => {
      e.stopPropagation();
      void copyText(pre.textContent || '');
      b.classList.add('done');
      b.innerHTML = icon('check');
      window.setTimeout(() => {
        b.classList.remove('done');
        b.innerHTML = icon('copy');
      }, 1600);
    };
    pre.replaceWith(box);
    box.append(pre, b);
  });
}
