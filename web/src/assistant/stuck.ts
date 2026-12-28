// A sub-agent whose model did not answer: it has stopped and spends nothing until the owner says
// which model it goes on with, here from its card in the chat or from Needs you.

import { esc } from '../dom';
import { toast } from '../toast';
import { t } from '../i18n';
import { ts } from '../i18n/server';
import { Modal } from '../modal';
import { createSelect } from '../ui/select';
import * as A from './api';

/** The dialog that settles it; `done` hears what still waits, in every chat. */
export function settleStuck(s: Pick<A.Stuck, 'chat' | 'agent' | 'task' | 'model' | 'reason'>, done: (left: A.Stuck[]) => void): void {
  const st = A.mnemoState();
  if (!st) return void A.loadState().then(() => settleStuck(s, done), () => undefined);
  const body = document.createElement('div');
  body.className = 'mn-stuck';
  body.innerHTML = `<p>${t('{model} did not answer ({reason}), so {agent} stopped. What it did so far is kept.', {
    model: `<b>${esc(A.modelLabel(st, s.model))}</b>`,
    reason: esc(ts(s.reason)),
    agent: `<b>${esc(s.agent)}</b>`,
  })}</p>${s.task ? `<p class="mn-stuck-t">${esc(s.task)}</p>` : ''}<label>${t('Go on with')}<span data-model></span></label>`;
  const list = A.usableModels(st);
  const others = list.filter((m) => A.modelKey(m) !== s.model);
  const sel = createSelect({
    options: [...others, ...list.filter((m) => A.modelKey(m) === s.model)].map((m) => ({
      value: A.modelKey(m),
      label: m.label || m.model_id,
      hint: A.modelKey(m) === s.model ? t('Did not answer') : A.providerLabel(st, m.provider_id),
      group: m.pinned ? t('Pinned') : A.providerLabel(st, m.provider_id),
    })),
    value: '',
    placeholder: t('Pick a model'),
    label: t('Model for {agent}', { agent: s.agent }),
    searchable: list.length > 7,
    minWidth: 260,
  });
  body.querySelector('[data-model]')!.replaceWith(sel.el);
  const settle = async (model?: string): Promise<void> => {
    try {
      const r = await A.settleSub(s.chat, s.agent, model);
      Modal.close();
      if (model) toast(t('{agent} goes on with {model}', { agent: s.agent, model: A.modelLabel(st, model) }), 'ok');
      done(r.stuck);
    } catch (e) {
      toast((e as Error).message, 'err');
    }
  };
  Modal.open({
    title: t('{agent} needs a model', { agent: esc(s.agent) }),
    body,
    actions: [
      { label: t('Leave it failed'), cls: 'ghost', run: () => settle() },
      { label: t('Go on'), cls: 'primary', run: () => (sel.value ? settle(sel.value) : sel.open()) },
    ],
  });
}
