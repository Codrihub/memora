// What one model holds and can do. The provider's own answer is the starting point; anything set
// here wins and stays through "Refresh models". Settings belong to this model at this provider:
// the same id elsewhere keeps its own.

import { attr, el, esc, useStyles } from '../dom';
import { t } from '../i18n';
import { Modal } from '../modal';
import { toast } from '../toast';
import * as A from './api';
import { sourceWords } from './context';

type Ability = 'vision' | 'tools' | 'thinking' | 'images';

const ABILITIES: { key: Ability; label: string; hint: string }[] = [
  { key: 'vision', label: t('Reads pictures'), hint: t('No: pictures reach it as text, described by the image model if you set one.') },
  { key: 'tools', label: t('Uses tools'), hint: t('No: it only answers from what you write and attach.') },
  { key: 'thinking', label: t('Thinks before it answers'), hint: t('Yes: the chat offers a thinking level.') },
  { key: 'images', label: t('Makes pictures'), hint: t('Yes: it draws when you ask for a picture and no image model is set.') },
];

const CSS = `
.mset{display:flex;flex-direction:column;gap:18px}
.mset-two{display:grid;grid-template-columns:1fr 1fr;gap:14px}
.mset-two input{width:100%}
.mset-a{display:flex;flex-direction:column}
.mset-a>div{display:flex;align-items:center;gap:14px;padding:12px 0;border-top:1px solid var(--line)}
.mset-a span.tx{flex:1;min-width:0}
.mset-a b{display:block;font-size:13.5px;font-weight:560}
.mset-a small,.mset-note{font-size:12.5px;line-height:1.45;color:var(--muted)}
.mset-note{margin:0}
@media (max-width:560px){.mset-two{grid-template-columns:1fr}.mset-a>div{flex-wrap:wrap}.mset-a span.tx{flex-basis:100%}}
`;

/** Tokens as typed: `128000`, `128k`, `1M` or `1.05m`. `null` for empty, `NaN` for nonsense. */
export function parseTokens(text: string): number | null {
  const s = text.trim().toLowerCase().replace(/[\s_]/g, '');
  if (!s) return null;
  const m = /^(\d+(?:[.,]\d+)?)(k|m)$/.exec(s);
  if (m) return Math.round(Number(m[1].replace(',', '.')) * (m[2] === 'k' ? 1e3 : 1e6));
  // Without a unit, points and commas only group digits.
  return /^\d+([.,]\d{3})*$/.test(s) ? Number(s.replace(/[.,]/g, '')) : NaN;
}

const said = (v: boolean | undefined): string => (v === undefined ? t('Automatic') : v ? t('Automatic: yes') : t('Automatic: no'));

export function openModelSettings(s: A.MnemoState, m: A.Model): void {
  useStyles('mset-css', CSS);
  const own = m.own ?? {};
  const l = m.limits;
  const pick: Partial<Record<Ability, boolean | null>> = {};
  const field = (name: 'context' | 'output', label: string, now: number | undefined, from: A.LimitSource | undefined): string =>
    `<label class="mns-f"><span>${label}</span><input class="ui-input" name="${name}" type="text" inputmode="text" autocomplete="off" value="${own[name] ?? ''}" placeholder="${attr(now ? A.fmtTokens(now) : '')}"><small class="mns-hint">${
      now ? t('Now {n}, {source}', { n: A.fmtTokens(now), source: esc(sourceWords(from)) }) : ''
    }</small></label>`;
  const seg = (a: (typeof ABILITIES)[number]): string => {
    const v = own[a.key];
    // What it would be without the owner's word.
    const auto = v === undefined ? (a.key === 'thinking' ? m.thinks : l?.can[a.key]) : undefined;
    const b = (val: string, label: string, on: boolean): string => `<button type="button" role="radio" data-v="${val}" aria-checked="${on}">${label}</button>`;
    return `<div data-a="${a.key}"><span class="tx"><b>${a.label}</b><small>${a.hint}</small></span><div class="mns-tseg" role="radiogroup" aria-label="${attr(a.label)}">${b('', said(auto), v === undefined)}${b('1', t('Yes'), v === true)}${b('0', t('No'), v === false)}</div></div>`;
  };
  const body = el('form', 'mset');
  body.setAttribute('novalidate', '');
  body.innerHTML = `<div class="mset-two">${field('context', t('Context limit (tokens)'), l?.context, l?.context_from)}${field('output', t('Reply limit (tokens)'), l?.output, l?.output_from)}</div>
    <p class="mset-note">${t('Leave a limit empty to follow the provider. 128k and 1M work too. A lower context limit keeps long chats cheaper: they are folded into a summary earlier.')}</p>
    <div class="mset-a">${ABILITIES.map(seg).join('')}</div>
    <p class="mset-note">${t('These settings are for this model at {provider}. They stay when you refresh the models, and the same model at another provider keeps its own.', { provider: esc(A.providerLabel(s, m.provider_id)) })}</p>`;
  body.querySelectorAll<HTMLElement>('[data-a]').forEach((row) => {
    row.querySelectorAll<HTMLElement>('[data-v]').forEach((b) => {
      b.onclick = () => {
        row.querySelectorAll('[data-v]').forEach((x) => x.setAttribute('aria-checked', String(x === b)));
        pick[row.dataset.a as Ability] = b.dataset.v === '' ? null : b.dataset.v === '1';
      };
    });
  });
  const save = async (): Promise<void> => {
    const limits: Partial<Record<'context' | 'output', number | null>> = {};
    for (const name of ['context', 'output'] as const) {
      const input = body.querySelector<HTMLInputElement>(`[name=${name}]`)!;
      const n = parseTokens(input.value);
      if (Number.isNaN(n)) {
        toast(t('Write a number of tokens, such as 128000 or 128k'), 'err');
        input.focus();
        return;
      }
      if (n !== (own[name] ?? null)) limits[name] = n;
    }
    try {
      await A.setModel({ provider: m.provider_id, model: m.model_id, ...limits, ...pick });
      Modal.close();
      toast(t('Saved'), 'ok');
    } catch (e) {
      toast((e as Error).message, 'err');
    }
  };
  body.onsubmit = (e) => {
    e.preventDefault();
    void save();
  };
  Modal.open({
    title: m.label || m.model_id,
    sub: A.providerLabel(s, m.provider_id),
    body,
    actions: [
      { label: t('Cancel'), cls: 'ghost', run: () => Modal.close() },
      { label: t('Save'), cls: 'primary', run: save },
    ],
  });
}
