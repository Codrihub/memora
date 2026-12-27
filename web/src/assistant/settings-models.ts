// Settings, Mnemo, Models: the providers (add, test, refresh, edit, switch on or off, delete) and
// their models (pin, default, limits and abilities, hide, remove).

import { sift } from '../sift';
import { attr, el, esc } from '../dom';
import { openMenu, switchHTML } from '../control/ui';
import { t, tn } from '../i18n';
import { ts } from '../i18n/server';
import { Modal } from '../modal';
import { toast } from '../toast';
import { icon } from '../ui/icons';
import { head } from '../ui/cards';
import { ROWS_CSS } from '../ui/rows';
import { hooks } from '../hooks';
import { requestSettingsSection } from '../version';
import { certificateLine, httpsHost } from '../ui/certificate';
import { createSelect, type Select } from '../ui/select';
import * as A from './api';
import { sourceWords } from './context';
import { openModelSettings } from './model-settings';

const KINDS: A.ProviderKind[] = ['openai', 'anthropic', 'custom'];

const KIND_INFO: Record<A.ProviderKind, { blurb: string; key: string; base: string }> = {
  openai: { blurb: t('GPT models'), key: 'sk-…', base: 'https://api.openai.com/v1' },
  anthropic: { blurb: t('Claude models'), key: 'sk-ant-…', base: 'https://api.anthropic.com/v1' },
  custom: { blurb: 'OpenRouter, Groq, Together, Ollama, LM Studio, vLLM…', key: t('Key, if the server needs one'), base: 'https://openrouter.ai/api/v1' },
};

type View = 'pinned' | 'all' | 'hidden';

/** Models shown before "Show more": a router lists hundreds. */
const PAGE = 12;

let query = '';
/** Unset until the owner picks one: the pinned models when there are any. */
let view: View | null = null;
/** Only this provider's models ('' for all). */
let from = '';
let shown = PAGE;
let fromSel: Select | null = null;
let repaint: () => void = () => {};
/** What came of the last Test or Refresh models per provider: one line under its row, about the
 *  settings it has now. */
const checked = new Map<string, { ok: boolean; text: string }>();
/** Providers whose models are being read. */
const refreshing = new Set<string>();


const fail = (e: unknown): void => toast((e as Error).message, 'err');

function hostOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

function providerRow(s: A.MnemoState, p: A.Provider): string {
  const models = s.models.filter((m) => m.provider_id === p.id).length;
  const last = checked.get(p.id);
  const busy = refreshing.has(p.id);
  const key = p.key_hint ? `••••${esc(p.key_hint)}` : p.kind === 'custom' ? t('No key') : `<i class="mp-warn">${t('No key')}</i>`;
  const facts = [tn(models, '{n} model', '{n} models'), `<span title="${attr(p.base_url)}">${esc(hostOf(p.base_url))}</span>`, key].join(' · ');
  return `<li class="ml-r mp-prov${p.enabled ? '' : ' off'}" data-id="${attr(p.id)}">
    <span class="mns-logo" data-p="${p.kind}">${p.kind === 'openai' ? 'O' : p.kind === 'anthropic' ? 'A' : esc((p.label || '?').charAt(0).toUpperCase())}</span>
    <span class="ml-t"><b>${esc(p.label)}</b><small>${p.enabled ? facts : t('Off: its models are hidden in chats')}</small></span>
    <span class="ml-acts">
      <button type="button" class="btn sm mns-refresh" data-refresh${busy ? ' disabled aria-busy="true"' : ''}>${icon('refresh')}<span>${busy ? t('Refreshing models…') : t('Refresh models')}</span></button>
      <button type="button" class="btn sm" data-test>${t('Test')}</button>
      <button type="button" class="btn sm" data-edit>${t('Edit')}</button>
      <button type="button" class="mn-ibtn" data-del title="${t('Delete')}" aria-label="${t('Delete {name}?', { name: attr(p.label) })}">${icon('trash')}</button></span>
    ${switchHTML('mnsOn-' + p.id, p.enabled, t('Use {name}', { name: p.label }), ' data-enable')}
    ${last ? `<div class="mns-test ${last.ok ? 'ok' : 'err'}" role="status">${icon(last.ok ? 'check' : 'alert')}<span>${esc(last.text)}</span></div>` : ''}
  </li>`;
}

export function providersCard(s: A.MnemoState): string {
  const add = `<button type="button" class="btn primary" id="mnsAddProv">${icon('plus')}<span>${t('Add provider')}</span></button>`;
  return `<section class="mp-sec">${head(t('Providers'), t("Where {mnemo}'s models come from. Add OpenAI, Anthropic or any OpenAI-compatible server, as many as you like, each with your own API key.", { mnemo: A.MNEMO }), add)}
    ${s.providers.length ? `<ul class="ml">${s.providers.map((p) => providerRow(s, p)).join('')}</ul>` : `<p class="mp-none">${t('No provider yet. Add one to start chatting with {mnemo}.', { mnemo: A.MNEMO })}</p>`}</section>`;
}

/** What a model is known to do, in words. */
function abilities(m: A.Model): string {
  const can = m.limits?.can ?? {};
  return [can.vision && t('Reads pictures'), can.tools && t('Uses tools'), can.images && t('Makes pictures')].filter(Boolean).join(' · ');
}

/** One model, one line: its name, what it holds, and its two buttons at the end. */
function modelRow(m: A.Model, def: string): string {
  const isDef = A.modelKey(m) === def;
  const name = attr(m.model_id);
  const l = m.limits;
  const reply = !l || l.output_from === 'guess' || l.output_from === 'default' ? '' : A.fmtTokens(l.output);
  const more = [m.label ? esc(m.model_id) : '', abilities(m)].filter(Boolean).join(' · ');
  return `<li class="ml-r mp-m${m.hidden ? ' off' : ''}" data-p="${attr(m.provider_id)}" data-m="${name}">
    <button type="button" class="mns-star${m.pinned ? ' on' : ''}" data-pin aria-pressed="${m.pinned}" title="${m.pinned ? t('Unpin') : t('Pin')}" aria-label="${m.pinned ? t('Unpin {name}', { name }) : t('Pin {name}', { name })}">${icon('star')}</button>
    <span class="ml-t"><span class="ml-n"><b title="${name}">${esc(m.label || m.model_id)}</b>${isDef ? `<button type="button" class="ml-def" data-def aria-pressed="true">${icon('check')}${t('Default')}</button>` : ''}</span>${more ? `<small>${more}</small>` : ''}</span>
    <span class="ml-c"><small>${t('Context')}</small><b>${l ? A.fmtTokens(l.context) : '-'}</b>${l ? `<em>${esc(sourceWords(l.context_from))}</em>` : ''}</span>
    <span class="ml-c">${reply ? `<small>${t('Reply')}</small><b>${reply}</b>` : ''}</span>
    <span class="ml-acts">
      <button type="button" class="mn-ibtn" data-set title="${t('Limits')}" aria-label="${t('Limits and abilities of {name}', { name })}">${icon('sliders')}</button>
      <button type="button" class="mn-ibtn" data-more aria-haspopup="menu" title="${t('More')}" aria-label="${t('Actions for {name}', { name })}">${icon('more')}</button></span>
  </li>`;
}

/** The names of the columns, over the first list only. */
const modelHead = (): string => `<div class="ml-h" aria-hidden="true"><i></i><span>${t('Model')}</span><span>${t('Context')}</span><span>${t('Reply')}</span><i></i></div>`;

/** The models of each view; a search looks through all that are not hidden. */
function views(s: A.MnemoState): Record<View, A.Model[]> {
  const def = s.prefs.default_model || '';
  const mine = s.models.filter((m) => !from || m.provider_id === from);
  return {
    pinned: mine.filter((m) => !m.hidden && (m.pinned || A.modelKey(m) === def)),
    all: mine.filter((m) => !m.hidden),
    hidden: mine.filter((m) => m.hidden),
  };
}

export function modelsCard(s: A.MnemoState): string {
  if (!s.providers.length) return `<section class="mp-sec">${head(t('Models'), t('Add a provider first; its models appear here.'))}</section>`;
  if (!s.providers.some((p) => p.id === from)) from = '';
  const by = views(s);
  const now: View = query ? (view === 'hidden' ? 'hidden' : 'all') : view ?? (by.pinned.length ? 'pinned' : 'all');
  const q = query.trim().toLowerCase();
  const order = new Map(s.providers.map((p, i) => [p.id, i]));
  const found = sift(by[now], q, (m) => m.model_id + ' ' + m.label)
    .sort((a, b) => order.get(a.provider_id)! - order.get(b.provider_id)! || Number(b.pinned) - Number(a.pinned) || a.model_id.localeCompare(b.model_id));
  const page = found.slice(0, shown);
  // A heading per provider only where the list mixes them.
  const mixed = new Set(found.map((m) => m.provider_id)).size > 1;
  const groups = s.providers
    .map((p) => ({ p, list: page.filter((m) => m.provider_id === p.id) }))
    .filter((g) => g.list.length)
    .map((g, i) => `${mixed ? `<h4 class="mp-g">${esc(g.p.label)}</h4>` : ''}<div class="mp-ms">${i ? '' : modelHead()}<ul class="ml">${g.list.map((m) => modelRow(m, s.prefs.default_model || '')).join('')}</ul></div>`)
    .join('');
  const seg = (v: View, label: string): string => `<button type="button" role="radio" data-view="${v}" aria-checked="${v === now}">${label}<small>${by[v].length}</small></button>`;
  const none = !s.models.length ? t('No models yet. Use Refresh models on a provider, or Add model.') : q || from ? t('No model matches.') : now === 'pinned' ? t('Pin the models you use; they come first in every chat.') : t('Nothing here.');
  const add = `<button type="button" class="btn" id="mnsAddModel">${icon('plus')}<span>${t('Add model')}</span></button>`;
  return `<section class="mp-sec">${head(t('Models'), t('Pin the ones you use: they come first in every chat. The sliders set what a model can hold and do.'), add)}
    <label class="mns-mq">${icon('search')}<input type="search" id="mnsMq" placeholder="${t('Filter models')}" value="${attr(query)}" autocomplete="off"></label>
    <div class="mp-bar"><div class="mns-tseg" role="radiogroup" aria-label="${t('Models')}">${seg('pinned', t('Pinned'))}${seg('all', t('All'))}${by.hidden.length ? seg('hidden', t('Hidden')) : ''}</div>
      ${s.providers.length > 1 ? '<span class="mp-from" data-from></span>' : ''}</div>
    ${groups || `<p class="mp-none">${none}</p>`}
    ${found.length > page.length ? `<button type="button" class="btn mp-more" data-older>${t('Show {n} more', { n: Math.min(PAGE * 2, found.length - page.length) })}</button>` : ''}</section>`;
}

/** Add or edit a provider in a dialog. */
function providerDialog(p?: A.Provider): void {
  let kind: A.ProviderKind = p?.kind ?? 'openai';
  let idTouched = !!p;
  // A new provider starts on the API that suits its type: OpenAI's own models want Responses.
  let styleTouched = !!p;
  const body = el('form', 'mns-form');
  body.setAttribute('novalidate', '');
  body.setAttribute('autocomplete', 'off');
  body.innerHTML = `
    <div class="mns-f"><span>${t('Type')}</span><div class="mns-seg" role="radiogroup" aria-label="${t('Type')}">${KINDS.map(
      (k) => `<label><input type="radio" name="kind" value="${k}"${kind === k ? ' checked' : ''}><span>${esc(A.providerName(k))}</span></label>`,
    ).join('')}</div><small class="mns-hint" data-blurb></small></div>
    <label class="mns-f"><span>${t('Name')}</span><input class="ui-input" name="label" type="text" maxlength="60" value="${attr(p?.label || '')}" placeholder="${t('e.g. OpenAI work, OpenRouter, Local Ollama')}"></label>
    <label class="mns-f"><span>ID</span><input class="ui-input" name="id" type="text" maxlength="32" spellcheck="false" value="${attr(p?.id || '')}"${p ? ' readonly' : ''} placeholder="openai-work">
      <small class="mns-hint">${p ? t('The ID cannot change: chats and models refer to it.') : t('Letters, digits and dashes. Made from the name; edit it if you like.')}</small></label>
    <div class="mns-f" data-style><span>API</span><div class="mns-seg" role="radiogroup" aria-label="API">${(['chat', 'responses'] as const)
      .map(
        (v) =>
          `<label><input type="radio" name="api_style" value="${v}"${(p?.api_style || 'responses') === v ? ' checked' : ''}><span>${v === 'chat' ? 'Chat Completions' : 'Responses'}</span></label>`,
      )
      .join('')}</div></div>
    <label class="mns-f"><span data-base-l>${t('Base URL')}</span><input class="ui-input" name="base_url" type="url" inputmode="url" spellcheck="false" value="${attr(p?.base_url || '')}"></label>
    <label class="mns-f"><span>${t('API key')}</span><input class="ui-input" name="api_key" type="password" spellcheck="false" autocomplete="new-password" placeholder="${attr(
      p?.key_hint ? t('Saved (ends in {hint}). Leave empty to keep it.', { hint: p.key_hint }) : '',
    )}"></label>
    <div class="mns-f" data-cert hidden></div>`;
  const cert = certificateLine(
    body.querySelector<HTMLElement>('[data-cert]')!,
    () => {
      const url = body.querySelector<HTMLInputElement>('[name=base_url]')!.value.trim();
      const host = httpsHost(url);
      return host ? { host, ask: { url } } : null;
    },
    () => {
      Modal.close();
      requestSettingsSection('stCerts');
      hooks.go('settings');
    },
  );
  const q = <T extends HTMLElement>(sel: string): T => body.querySelector<T>(sel)!;
  const label = q<HTMLInputElement>('[name=label]');
  const idIn = q<HTMLInputElement>('[name=id]');
  const base = q<HTMLInputElement>('[name=base_url]');
  const keyIn = q<HTMLInputElement>('[name=api_key]');
  const slug = (v: string): string =>
    v
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-+|-+$/g, '')
      .slice(0, 28);
  base.addEventListener('input', cert.paint);
  const sync = (): void => {
    const info = KIND_INFO[kind];
    q('[data-blurb]').textContent = info.blurb;
    q('[data-style]').hidden = kind === 'anthropic';
    q('[data-base-l]').textContent = kind === 'custom' ? t('Base URL (the server’s /v1 address)') : t('Base URL (optional)');
    base.placeholder = info.base;
    if (!p?.key_hint) keyIn.placeholder = info.key;
    cert.paint();
    if (!p) label.placeholder = kind === 'custom' ? t('e.g. OpenRouter, Local Ollama') : A.providerName(kind);
  };
  body.querySelectorAll<HTMLInputElement>('[name=kind]').forEach((r) => {
    r.onchange = () => {
      kind = r.value as A.ProviderKind;
      if (!styleTouched) q<HTMLInputElement>(`[name=api_style][value=${kind === 'openai' ? 'responses' : 'chat'}]`).checked = true;
      sync();
    };
  });
  body.querySelectorAll<HTMLInputElement>('[name=api_style]').forEach((r) => {
    r.onchange = () => {
      styleTouched = true;
    };
  });
  label.oninput = () => {
    if (!idTouched) idIn.value = slug(label.value);
  };
  idIn.oninput = () => {
    idTouched = true;
    idIn.value = idIn.value.toLowerCase().replace(/[^a-z0-9-]/g, '');
  };
  sync();
  const save = async (): Promise<void> => {
    const name = label.value.trim() || (kind === 'custom' ? '' : A.providerName(kind));
    if (!name) {
      toast(t('Give the provider a name'), 'err');
      label.focus();
      return;
    }
    const url = base.value.trim();
    if (kind === 'custom' && !url) {
      toast(t('An OpenAI-compatible provider needs its base URL'), 'err');
      base.focus();
      return;
    }
    const key = keyIn.value.trim();
    if (!p && !key && kind !== 'custom') {
      toast(t('Paste the API key'), 'err');
      keyIn.focus();
      return;
    }
    const style = body.querySelector<HTMLInputElement>('[name=api_style]:checked')?.value as A.ApiStyle | undefined;
    const b: Parameters<typeof A.saveProvider>[0] = {
      kind,
      label: name,
      api_style: kind === 'anthropic' ? 'messages' : style || 'chat',
      base_url: url,
    };
    const id = idIn.value.trim();
    if (id) b.id = id;
    if (key) b.api_key = key;
    try {
      const st = await A.saveProvider(b);
      Modal.close();
      const saved = st.saved || id;
      toast(t('{name} saved', { name }), 'ok');
      if (!saved) return;
      // The last check was about the old settings. A new address, type or key means the models
      // are read again straight away, no click needed.
      checked.delete(saved);
      const now = st.providers.find((x) => x.id === saved);
      if (!p || key || now?.base_url !== p.base_url || now.kind !== p.kind) void runRefresh(saved, true);
      else repaint();
    } catch (e) {
      fail(e);
    }
  };
  body.onsubmit = (e) => {
    e.preventDefault();
    void save();
  };
  Modal.open({
    title: p ? t('Edit {name}', { name: p.label }) : t('Add provider'),
    sub: A.MNEMO,
    body,
    actions: [
      { label: t('Cancel'), cls: 'ghost', run: () => Modal.close() },
      { label: p ? t('Save') : t('Add provider'), cls: 'primary', run: save },
    ],
  });
  window.setTimeout(() => (p ? keyIn : label).focus(), 40);
}

/** Add a model by its id: pick the provider, type the id; it is added and pinned. */
function modelDialog(s: A.MnemoState): void {
  const body = el('form', 'mns-form');
  body.setAttribute('novalidate', '');
  body.setAttribute('autocomplete', 'off');
  body.innerHTML = `<div class="mns-f"><span>${t('Provider')}</span><span data-prov></span></div>
    <label class="mns-f"><span>${t('Model id')}</span><input class="ui-input" name="model" type="text" placeholder="${t('Model id, e.g. gpt-5.5 or claude-opus-5-5')}" spellcheck="false" maxlength="200"></label>`;
  const prov = createSelect({
    options: s.providers.map((p) => ({ value: p.id, label: p.label, hint: A.providerName(p.kind) })),
    value: s.providers.find((p) => p.enabled)?.id || s.providers[0]?.id,
    label: t('Provider'),
    className: 'mns-add-sel',
    minWidth: 240,
  });
  body.querySelector('[data-prov]')!.replaceWith(prov.el);
  const input = body.querySelector<HTMLInputElement>('[name=model]')!;
  const save = (): void => {
    const model = input.value.trim();
    if (!model) {
      input.focus();
      return;
    }
    A.setModel({ provider: prov.value, model, pinned: true }).then(() => {
      Modal.close();
      toast(t('{name} added and pinned', { name: model }), 'ok');
    }, fail);
  };
  body.onsubmit = (e) => {
    e.preventDefault();
    save();
  };
  Modal.open({
    title: t('Add model'),
    sub: A.MNEMO,
    body,
    actions: [
      { label: t('Cancel'), cls: 'ghost', run: () => Modal.close() },
      { label: t('Add model'), cls: 'primary', run: save },
    ],
  });
  window.setTimeout(() => input.focus(), 40);
}

/** Read provider `id`'s models again: busy under its row, then "{n} models" or the error in
 *  plain words. `auto`: right after it was connected (a toast says how it went too). */
async function runRefresh(id: string, auto: boolean): Promise<void> {
  if (refreshing.has(id)) return;
  refreshing.add(id);
  checked.delete(id);
  repaint();
  const r = await A.refreshModels([id]);
  refreshing.delete(id);
  checked.set(id, { ok: r.ok, text: r.text });
  repaint();
  if (auto) {
    const name = A.providerLabel(A.mnemoState(), id);
    if (r.ok) toast(tn(r.models, '{n} model from {name}', '{n} models from {name}', { name }), 'ok');
    else toast(t('Saved. Could not list the models ({error}); add them by name.', { error: r.text }), 'warn');
  }
}

/** A Test's answer in one line: the connection, and whether the model you use replied. */
function testLine(r: A.ProviderTest): { ok: boolean; text: string } {
  if (!r.ok) return { ok: false, text: (r.error && ts(r.error)) || t('The provider did not answer') };
  const reply = r.reply;
  if (reply && !reply.ok) return { ok: false, text: t('Connected, but {model} did not reply: {error}', { model: reply.model, error: ts(reply.error || '') }) };
  const line = t('Connected in {ms} ms · {n} models available', { ms: r.ms ?? 0, n: r.models ?? 0 });
  return { ok: true, text: reply ? `${line} · ${t('{model} replied', { model: reply.model })}` : line };
}

function askDelete(p: A.Provider): void {
  Modal.confirm(t('Delete {name}?', { name: p.label }), t('Its API key and its models are removed. Chats stay; a chat that used one of its models switches to the default.'), t('Delete'), async () => {
    try {
      await A.deleteProvider(p.id);
      checked.delete(p.id);
      Modal.close();
      toast(t('{name} deleted', { name: p.label }), 'ok');
    } catch (e) {
      fail(e);
    }
  });
}

async function runTest(p: A.Provider): Promise<void> {
  checked.set(p.id, { ok: true, text: t('Testing…') });
  repaint();
  try {
    checked.set(p.id, testLine(await A.testProvider(p.id)));
  } catch (e) {
    checked.set(p.id, { ok: false, text: (e as Error).message });
  }
  repaint();
}

function wireProvider(row: HTMLElement, p: A.Provider): void {
  const sw = row.querySelector<HTMLElement>('[data-enable]')!;
  sw.onclick = () => {
    const on = sw.getAttribute('aria-checked') !== 'true';
    sw.setAttribute('aria-checked', String(on));
    A.saveProvider({ id: p.id, enabled: on }).then(() => toast(on ? t('{name} is on', { name: p.label }) : t('{name} is off; its models are hidden in chats', { name: p.label }), 'ok'), fail);
  };
  row.querySelector<HTMLElement>('[data-refresh]')!.onclick = () => void runRefresh(p.id, false);
  row.querySelector<HTMLElement>('[data-test]')!.onclick = () => void runTest(p);
  row.querySelector<HTMLElement>('[data-edit]')!.onclick = () => providerDialog(p);
  row.querySelector<HTMLElement>('[data-del]')!.onclick = () => askDelete(p);
}

function wireModel(row: HTMLElement, s: A.MnemoState, m: A.Model): void {
  const set = (b: Partial<Parameters<typeof A.setModel>[0]>): void => void A.setModel({ provider: m.provider_id, model: m.model_id, ...b }).catch(fail);
  const isDef = s.prefs.default_model === A.modelKey(m);
  row.querySelector<HTMLElement>('[data-pin]')!.onclick = () => set({ pinned: !m.pinned });
  const setDefault = (): void => void A.savePrefs({ default_model: isDef ? null : A.modelKey(m) }).catch(fail);
  row.querySelector<HTMLElement>('[data-def]')?.addEventListener('click', setDefault);
  row.querySelector<HTMLElement>('[data-set]')!.onclick = () => openModelSettings(s, m);
  row.querySelector<HTMLElement>('[data-more]')!.onclick = (e) =>
    openMenu(
      e.currentTarget as HTMLElement,
      [
        ...(isDef ? [] : [{ label: t('Make default'), icon: icon('check'), run: setDefault }]),
        { label: m.hidden ? t('Show in chats') : t('Hide from chats'), icon: icon(m.hidden ? 'eye' : 'eye-off'), run: () => set({ hidden: !m.hidden }) },
        { sep: true, label: '' },
        { label: t('Remove'), icon: icon('trash'), danger: true, run: () => void A.deleteModel(m.provider_id, m.model_id).catch(fail) },
      ],
      { title: m.label || m.model_id },
    );
}

/** Wire both cards; `again` paints the section from the newest state. */
export function wireModels(box: HTMLElement, s: A.MnemoState, again: () => void): void {
  repaint = again;
  box.querySelector<HTMLElement>('#mnsAddProv')!.onclick = () => providerDialog();
  box.querySelectorAll<HTMLElement>('.mp-prov').forEach((row) => {
    const p = s.providers.find((x) => x.id === row.dataset.id);
    if (p) wireProvider(row, p);
  });
  box.querySelectorAll<HTMLElement>('.mp-m').forEach((row) => {
    const m = s.models.find((x) => x.provider_id === row.dataset.p && x.model_id === row.dataset.m);
    if (m) wireModel(row, s, m);
  });
  const add = box.querySelector<HTMLElement>('#mnsAddModel');
  if (add) add.onclick = () => modelDialog(s);
  const input = box.querySelector<HTMLInputElement>('#mnsMq');
  if (input)
    input.oninput = () => {
      query = input.value;
      shown = PAGE;
      repaint();
    };
  box.querySelectorAll<HTMLElement>('[data-view]').forEach((b) => {
    b.onclick = () => {
      view = b.dataset.view as View;
      shown = PAGE;
      repaint();
    };
  });
  const older = box.querySelector<HTMLElement>('[data-older]');
  if (older)
    older.onclick = () => {
      shown += PAGE * 2;
      repaint();
    };
  const slot = box.querySelector<HTMLElement>('[data-from]');
  fromSel?.close();
  if (slot) {
    fromSel = createSelect({
      options: [{ value: '', label: t('All providers') }, ...s.providers.map((p) => ({ value: p.id, label: p.label }))],
      value: from,
      label: t('Provider'),
      minWidth: 200,
      onChange: (v) => {
        from = v;
        shown = PAGE;
        repaint();
      },
    });
    slot.append(fromSel.el);
  }
}

export const MODELS_CSS = `${ROWS_CSS}
.mp-sec{container:ml/inline-size}
/* Providers and models (ui/rows.ts): a line each, in columns that line up. */
.ml-r.off>:not(.cc-sw,.ml-acts,.mns-test){opacity:.6}
.ml-n{display:flex;flex-wrap:wrap;align-items:center;gap:4px 10px;min-width:0}
.ml-n b{min-width:0}
.ml-def{display:inline-flex;align-items:center;gap:5px;flex:none;height:22px;padding:0 8px;border:1px solid var(--line-strong);border-radius:99px;background:none;font:inherit;font-size:11.5px;font-weight:600;color:var(--text-2,var(--fg));cursor:pointer}
.ml-def:hover{background:var(--hover)}
.ml-def:focus-visible{outline:2px solid var(--accent);outline-offset:1px}
.ml-def .i{width:12px;height:12px;stroke-width:2.4;color:var(--accent)}
.ml .mn-ibtn{width:36px;height:36px}
.ml .mn-ibtn .i{width:17px;height:17px}
.ml .mn-ibtn:hover{background:var(--hover);color:var(--fg)}
.ml [data-del]:hover{color:var(--danger)}
.ml .mns-star{width:36px;height:36px}
.mp-prov{grid-template-columns:auto minmax(0,1fr) auto auto}
.mp-prov .mns-logo{width:40px;height:40px;border-radius:12px;font-size:16px}
.mp-prov .mns-test{grid-column:1/-1;margin:8px 0 2px}
.mp-m,.ml-h{grid-template-columns:36px minmax(0,1fr) 200px 64px 76px}
.mp-m{min-height:64px;padding-block:10px;padding-inline:10px 12px}
.mp-m .ml-acts{gap:4px}
.ml-c{min-width:0;font-variant-numeric:tabular-nums;white-space:nowrap}
.ml-c small{position:absolute;width:1px;height:1px;overflow:hidden;clip-path:inset(50%)}
.ml-c b{font-size:14px;font-weight:560;color:var(--fg)}
.ml-c em{display:block;margin-top:2px;font-style:normal;font-size:12.5px;line-height:1.35;white-space:normal;color:var(--muted)}
/* With a second line under the number, the first lines of all columns still line up. */
.mp-m:has(.ml-c em) :is(.ml-t,.ml-c){align-self:start;line-height:1.35}
.ml-h{display:grid;gap:14px;padding:0 13px 8px 11px;font-size:12.5px;color:var(--muted)}
/* Narrow: what a model holds goes on a line under its name; a provider's buttons under its own. */
@container ml (max-width:680px){
  .ml-h{display:none}
  .mp-m{grid-template-columns:36px auto minmax(0,1fr) auto;gap:4px 14px;padding-block:12px}
  .mp-m .mns-star{grid-row:1/3}
  .mp-m .ml-t{grid-area:1/2/2/4}
  .mp-m .ml-acts{grid-area:1/4/3/5}
  .mp-m .ml-c{grid-row:2}
  .ml-c small{position:static;width:auto;height:auto;clip-path:none;margin-inline-end:6px;font-size:12.5px;color:var(--muted)}
  .ml-c b{font-size:13px}
  .ml-c em{display:none}
  .mp-prov{grid-template-columns:auto minmax(0,1fr) auto;gap:12px 14px;padding:16px}
  .mp-prov .ml-acts{grid-area:2/1/3/4;justify-content:flex-start;flex-wrap:wrap}
  .mp-prov .ml-acts [data-del]{margin-inline-start:auto}
}
@container ml (max-width:420px){
  .mp-prov .ml-acts{gap:6px}
  .mp-prov .ml-acts .btn{padding-inline:10px}
}
@container ml (max-width:340px){.mp-prov .mns-refresh{flex:1 1 100%;justify-content:center}}
.mp-sec .mns-mq{flex:none;max-width:none;height:44px;border-radius:12px;background:var(--surface-1)}
.mp-bar{display:flex;flex-wrap:wrap;align-items:center;justify-content:space-between;gap:12px}
.mp-bar .mns-tseg{align-self:auto}
.mp-bar .mns-tseg button{display:inline-flex;align-items:center;justify-content:center;gap:7px;height:34px;padding:0 14px;font-size:13px}
.mp-bar .mns-tseg small{font-size:12px;font-weight:500;color:var(--muted);font-variant-numeric:tabular-nums}
.mp-from .ui-sel{height:42px;min-width:180px}
.mp-g{margin:10px 0 -6px;font-size:14px;font-weight:600;color:var(--fg)}
.mp-more{align-self:center}
@media (max-width:760px){
  .ml .mn-ibtn,.ml .mns-star{width:40px;height:40px}
  .mp-sec .mns-mq input{font-size:16px}
  .mp-bar .mns-tseg{flex:1 1 100%}
  .mp-bar .mns-tseg button{flex:1;height:38px}
  .mp-from{flex:1 1 100%}
  .mp-from .ui-sel{width:100%;max-width:none;height:44px}
}
@media (max-width:1099px) and (pointer:coarse){.ml .mn-ibtn,.ml .mns-star{width:40px;height:40px}}
`;
