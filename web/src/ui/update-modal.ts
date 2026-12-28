// How to update this Memora: the installed and the newest version, and the commands for the way this
// copy was installed, ready to copy. Updates run on the server, never from the browser.

import { attr, esc, useStyles } from '../dom';
import { apiGet } from '../api';
import { codeHTML, useControlStyles, wireCopy } from '../control/ui';
import { openDocs } from '../router';
import { lang, t } from '../i18n';
import { Modal } from '../modal';
import { state } from '../state';
import type { InstallKind } from '../types';
import { updateInfo, type UpdateInfo } from '../version';
import { icon } from './icons';

const CSS = `
.um{display:flex;flex-direction:column;gap:16px}
.um-v{display:flex;align-items:center;flex-wrap:wrap;gap:8px 12px;padding:14px 16px;border:1px solid var(--line);border-radius:14px;font-size:17px;font-weight:600;font-variant-numeric:tabular-nums}
.um-v .old{color:var(--muted);font-weight:500}
.um-v .i{width:16px;height:16px;color:var(--muted)}
.um-v small{margin-inline-start:auto;font-size:13px;font-weight:500;color:var(--text-2)}
.um-say{margin:0;font-size:14px;line-height:1.5;color:var(--text-2)}
.um .cc-seg{align-self:flex-start;max-width:100%;overflow-x:auto;scrollbar-width:none}
.um-steps{display:flex;flex-direction:column;gap:8px;min-width:0}
.um-steps p{margin:0;font-size:14px;line-height:1.5;color:var(--text-2)}
.um-steps .cc-code-wrap+p{margin-top:8px}
.um-steps .cc-code{padding-inline-end:52px;white-space:pre-wrap;overflow-wrap:anywhere}
.um-end{display:flex;align-items:center;flex-wrap:wrap;gap:8px}
@media (max-width:760px){.um .cc-seg{align-self:stretch}.um .cc-seg button{flex:1 0 auto;padding-inline:10px}.um-end .btn{flex:1 1 0;min-height:40px;justify-content:center}}
`;

const KINDS: { id: InstallKind; label: string }[] = [
  { id: 'npm', label: 'npm' },
  { id: 'docker', label: 'Docker' },
  { id: 'native', label: t('Linux installer') },
  { id: 'source', label: t('From source') },
  { id: 'folder', label: t('Program folder') },
];

function steps(kind: InstallKind): string {
  const p = (words: string): string => `<p>${esc(words)}</p>`;
  const here = p(t('Run this on the computer or server where Memora runs:'));
  const restart = p(t('Then restart Memora:')) + codeHTML('memora-cli restart');
  if (kind === 'npm') return here + codeHTML('npm install -g @codrihub/memora@latest') + restart;
  if (kind === 'docker')
    return (
      p(t('Run this in the folder of your Compose file. The container starts again on the new version:')) +
      codeHTML('docker compose pull && docker compose up -d') +
      p(t('Started with docker run? Pull the new image, then create the container again with the same volumes:')) +
      codeHTML('docker pull ghcr.io/codrihub/memora:latest')
    );
  if (kind === 'native') return here + codeHTML('sudo memora-cli update') + p(t('It gets the new version and restarts Memora by itself.'));
  if (kind === 'source') return here + codeHTML('git pull && cargo build --release') + restart;
  return p(t('A plain program folder cannot update itself. The full guide shows how to move to npm and keep your notes and settings.'));
}

/** Open the guide; `known` saves asking the server again. */
export function openUpdateGuide(known?: UpdateInfo | null): void {
  useControlStyles();
  useStyles('update-guide-css', CSS);
  const draw = (body: HTMLElement, u: UpdateInfo): void => {
    let at: InstallKind = u.install || 'npm';
    // The plain folder and a source build are rare: offered only where they are the way in.
    const kinds = KINDS.filter((k) => k.id === u.install || (k.id !== 'folder' && k.id !== 'source'));
    const fresh = u.available && u.latest;
    body.innerHTML = `<div class="um">
      <div class="um-v"><span class="${fresh ? 'old' : ''}">v${esc(u.current)}</span>${
        fresh ? `${icon('arrow')}<span>v${esc(u.latest)}</span>` : u.state === 'ok' ? `<small>${esc(t('Up to date'))}</small>` : ''
      }</div>
      <p class="um-say" hidden></p>
      <div class="cc-seg" role="group" aria-label="${attr(t('How Memora was installed'))}">${kinds
        .map((k) => `<button type="button" data-kind="${k.id}" aria-pressed="${k.id === at}">${esc(k.label)}</button>`)
        .join('')}</div>
      <div class="um-steps"></div>
      <p class="um-say">${esc(t('Your notes and settings stay. Reload this page when it is done.'))}</p>
      <div class="um-end"><button type="button" class="btn" data-guide>${esc(t('Full guide'))}</button><a class="btn" href="${attr(u.url)}" target="_blank" rel="noopener noreferrer">${esc(
        t('What changed'),
      )}</a></div></div>`;
    const list = body.querySelector<HTMLElement>('.um-steps')!;
    const show = (): void => {
      list.innerHTML = steps(at);
      wireCopy(list);
      body.querySelectorAll<HTMLElement>('[data-kind]').forEach((b) => b.setAttribute('aria-pressed', String(b.dataset.kind === at)));
    };
    show();
    body.querySelectorAll<HTMLElement>('[data-kind]').forEach((b) => {
      b.onclick = () => {
        at = b.dataset.kind as InstallKind;
        show();
      };
    });
    body.querySelector<HTMLElement>('[data-guide]')!.onclick = () => {
      Modal.close();
      openDocs('update');
    };
    if (!fresh) return;
    // What the release says about itself, in the reader's language.
    void apiGet<{ text: string | null }>('/api/update/notice?lang=' + lang())
      .then((said) => {
        const say = body.querySelector<HTMLElement>('.um-say')!;
        say.textContent = said.text || '';
        say.hidden = !said.text;
      })
      .catch(() => undefined);
  };
  Modal.open({
    title: t('Update Memora'),
    body: '',
    onOpen: (b: HTMLElement) => {
      if (known) draw(b, known);
      else void updateInfo(state.health.version || '').then((u) => draw(b, u));
    },
  });
}
