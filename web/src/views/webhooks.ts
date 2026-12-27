// Webhooks: a list (/webhooks), a page for each and the steps that make or change one.
// A webhook is a key of its own: what it is told, whose doings, where, what a message may say
// and how often one goes out.

import { siftRows } from '../sift';
import { apiGet, apiPost } from '../api';
import { on } from '../bus';
import { avatarHTML } from '../control/agents';
import { appIcon } from '../control/app-icon';
import { copyText, openMenu, systemHeader, useControlStyles } from '../control/ui';
import { $, attr, el, esc, useStyles } from '../dom';
import { relTs } from '../format';
import { t, tn } from '../i18n';
import { ts } from '../i18n/server';
import { Modal } from '../modal';
import { hooks } from '../hooks';
import { openDocs, setWebhook, webhookOpen } from '../router';
import { requestSettingsSection } from '../version';
import { toast } from '../toast';
import { CARDS_CSS, fact, stateHTML } from '../ui/cards';
import { certificateLine, httpsHost, typedYes, yesHTML } from '../ui/certificate';
import { checkboxHTML, useFormStyles } from '../ui/forms';
import { icon } from '../ui/icons';
import { numberPick } from '../ui/number-pick';
import { ROWS_CSS } from '../ui/rows';
import { pickFolderDialog } from '../vault/folder-picker';
import { pickerFolders } from '../vault/store';
import { fitRail, useStepPageStyles } from './agent-new';
import { data, ICO_BACK, loadAgents, nameOf } from './agents-data';
import { askPassword } from './backups';
import { usePartStyles } from './backup-parts';
import { addressHTML, addressOf, appOf, APPS, headersOf, onlyPublic, tidy, wrong, type Group, type HookApp, type Part, type Values } from './webhook-apps';

interface Delivery {
  at: number;
  event: string;
  count: number;
  ok: boolean;
  code: number | null;
  error: string;
  ms: number;
  tries: number;
}

type AgentsWho = 'none' | 'all' | 'only' | 'except';

interface Sources {
  you: boolean;
  outside: boolean;
  agents: AgentsWho;
  ids: string[];
}

type Field = 'title' | 'folder' | 'link' | 'by' | 'text' | 'reason';

interface Webhook {
  id: string;
  name: string;
  about: string;
  /** The app its owner picked for the receiver (webhook-apps.ts). */
  app: string;
  host: string;
  events: string[];
  folders: string[];
  sources: Sources;
  fields: Field[];
  /** Minutes gathered into one message; 0 is at once. */
  every: number;
  secret_at: number;
  /** The secret before it signs along until then. */
  old_until: number | null;
  has_token: boolean;
  /** Names of the owner's own headers; their values are never shown. */
  headers: string[];
  state: 'test' | 'active' | 'paused' | 'revoked' | 'expired';
  /** A trial message arrived since the last change. */
  tested: boolean;
  /** Why Memora paused it. */
  note: string;
  expires_at: number | null;
  created_at: number;
  deliveries: Delivery[];
}

interface List {
  webhooks: Webhook[];
  categories: { id: string; vault: boolean; events: { id: string }[] }[];
  max: number;
  every_max: number;
  local_phrase: string;
  /** Memora's own public address: where the links in a message lead. */
  base: string | null;
}

const PATH = '/api/webhooks';
const DOCS = 'webhooks';
let list: List | null = null;

/** The categories, and every event in them, in the owner's words. */
const CATEGORIES: Record<string, { name: string; icon: string }> = {
  notes: { name: t('Notes'), icon: 'note' },
  folders: { name: t('Folders'), icon: 'folder' },
  boards: { name: t('Boards'), icon: 'kanban' },
  images: { name: t('Images'), icon: 'image' },
  approvals: { name: t('Approvals'), icon: 'review' },
  mnemo: { name: 'Mnemo', icon: 'mnemo' },
  agents: { name: t('Agents'), icon: 'agents' },
  access: { name: t('Sign-in and security'), icon: 'shield' },
  backups: { name: t('Backups'), icon: 'archive' },
  server: { name: t('Server'), icon: 'monitor' },
};

const EVENTS: Record<string, string> = {
  'note.created': t('A new note'),
  'note.edited': t('A note changes'),
  'note.moved': t('A note is moved or renamed'),
  'note.deleted': t('A note is deleted'),
  'folder.created': t('A new folder'),
  'folder.moved': t('A folder is moved or renamed'),
  'folder.deleted': t('A folder is deleted'),
  'card.added': t('A new card'),
  'card.moved': t('A card moves to another lane'),
  'card.done': t('A card is done'),
  'card.edited': t('A card changes'),
  'card.removed': t('A card is removed'),
  'image.added': t('A new image'),
  'image.deleted': t('An image is deleted'),
  'approval.waiting': t('A change waits for you'),
  'approval.approved': t('You approve a change'),
  'approval.rejected': t('You reject a change'),
  'mnemo.replied': t('Its reply is ready'),
  'mnemo.asked': t('It asks you something'),
  'mnemo.failed': t('A reply fails'),
  'schedule.done': t('A schedule finishes'),
  'schedule.failed': t('A schedule fails'),
  'agent.added': t('An agent is added'),
  'agent.connected': t('An app connects by signing in'),
  'agent.changed': t('An agent’s key or access changes'),
  'agent.removed': t('An agent is removed'),
  'agent.refused': t('A call comes with a wrong key'),
  'tool.switched': t('A tool is switched on or off'),
  'signin.ok': t('Someone signs in'),
  'signin.failed': t('A sign-in fails'),
  'signin.blocked': t('Sign-in is blocked after too many tries'),
  'account.changed': t('Your name or password changes'),
  'access.changed': t('An access rule changes'),
  'privacy.changed': t('A privacy rule changes'),
  'webhook.changed': t('A webhook changes'),
  'backup.done': t('A backup is made'),
  'backup.failed': t('A backup fails'),
  'backup.downloaded': t('A backup is downloaded'),
  'backup.deleted': t('A backup is deleted'),
  'backup.restored': t('A backup is restored'),
  'server.started': t('The server starts'),
  'settings.changed': t('A server setting changes'),
  'storage.low': t('Storage is almost full'),
  'update.available': t('A new version of Memora is out'),
};

const FIELDS: Record<Field, { name: string; text: string }> = {
  title: { name: t('Name'), text: t('What the note, card, schedule or agent is called.') },
  folder: { name: t('Folder'), text: t('Where it is, and where it was before a move.') },
  link: { name: t('Link'), text: t('Opens it in Memora, after signing in.') },
  by: { name: t('Who did it'), text: t('The agent, you, or outside Memora.') },
  text: { name: t('Beginning of the note'), text: t('Its first 1,000 characters. They leave your server.') },
  reason: { name: t('Reason'), text: t('Why an agent asks, or what went wrong.') },
};

const STATE: Record<Webhook['state'], { tone: 'ok' | 'warn' | 'off'; text: string }> = {
  test: { tone: 'off', text: t('Not on yet') },
  active: { tone: 'ok', text: t('On') },
  paused: { tone: 'warn', text: t('Paused') },
  revoked: { tone: 'off', text: t('Revoked') },
  expired: { tone: 'warn', text: t('Ended') },
};

const MINUTES = [1, 2, 3, 5, 10, 15, 30, 60];
const fail = (e: unknown): void => toast((e as Error).message, 'err');
const day = (secs: number): string => new Date(secs * 1000).toLocaleDateString(undefined, { dateStyle: 'medium' });
const hrefOf = (id: string): string => `/webhooks${id && '/' + encodeURIComponent(id)}`;

const everyWords = (n: number): string => (n ? tn(n, 'Summary every minute', 'Summary every {n} minutes') : t('At once'));

/** `Notes, Boards (2 of 5)`. */
function toldWords(events: string[]): string {
  return (list?.categories ?? [])
    .map((c) => ({ c, n: c.events.filter((e) => events.includes(e.id)).length }))
    .filter((x) => x.n)
    .map(({ c, n }) => (n === c.events.length ? CATEGORIES[c.id].name : `${CATEGORIES[c.id].name} (${t('{n} of {max}', { n, max: c.events.length })})`.replace(/\([^)]*\)$/, (x) => x.replace(/ /g, '\u00a0'))))
    .join(', ');
}

const agentName = (id: string): string => {
  if (id === 'mnemo') return 'Mnemo';
  const k = data.keys.find((x) => x.id === id);
  return k ? nameOf(k) : t('a removed agent');
};

function whoWords(s: Sources): string {
  const names = s.ids.map(agentName).join(', ');
  const agents = { none: '', all: t('All agents'), only: names, except: t('All agents but {names}', { names }) }[s.agents];
  return [s.you ? t('You') : '', agents, s.outside ? t('Outside Memora') : ''].filter(Boolean).join(', ') || '-';
}

const usesVault = (events: string[]): boolean => !!list?.categories.some((c) => c.vault && c.events.some((e) => events.includes(e.id)));

function lastHTML(w: Webhook): string {
  const d = w.deliveries[0];
  if (!d) return t('Nothing yet');
  return d.ok ? esc(relTs(d.at)) : `<i class="mp-warn">${t('Failed')}</i> ${esc(relTs(d.at))}`;
}

/** What the owner should know or do about one, if anything. */
function sayOf(w: Webhook): string {
  const last = w.deliveries[0];
  if (w.note) return ts(w.note);
  if (w.state === 'test') return w.tested ? t('The test arrived. Turn it on when you are ready.') : t('Send a test first. Once it arrives you can turn it on.');
  return last && !last.ok ? ts(last.error) : '';
}

const PLAIN: Record<string, string> = { any: 'webhook', gotify: 'bell', pushover: 'bell' };
/** The logo of an app; an outline for one without, or for just some address. */
const appHTML = (id: string | undefined, size: number): string => (id && !PLAIN[id] ? appIcon(id, size) : `<span class="hk-i" aria-hidden="true" style="width:${size}px;height:${size}px">${icon(PLAIN[id || 'any'])}</span>`);
const tileHTML = (w: Webhook): string => appHTML(appOf(w.app, w.host)?.id, 40);
/** The app by its name, or nothing when it is just some address. */
const appName = (w: Webhook): string => {
  const a = appOf(w.app, w.host);
  return a && a.id !== 'any' ? a.name : '';
};

// ---------------- the list ----------------

function cardHTML(w: Webhook): string {
  const s = STATE[w.state];
  const say = sayOf(w);
  const cell = (label: string, v: string): string => `<div><dt>${label}</dt><dd>${v}</dd></div>`;
  return `<li class="hk-r${w.state === 'active' ? '' : ' off'}" data-id="${attr(w.id)}">
    <div class="hk-h">${tileHTML(w)}<a href="${attr(hrefOf(w.id))}" data-open><b dir="auto">${esc(w.name)}</b><small dir="auto">${esc(w.about || appName(w) || w.host)}</small></a>${stateHTML(s.tone, s.text)}
      <button type="button" class="cc-ibtn hk-more" data-more aria-haspopup="menu" aria-label="${t('More for {name}', { name: attr(w.name) })}">${icon('more')}</button></div>
    ${say && w.state !== 'revoked' ? `<p class="hk-say${w.state === 'test' ? '' : ' warn'}">${icon(w.state === 'test' ? 'info' : 'alert')}<span>${esc(say)}</span></p>` : ''}
    <dl>${cell(t('Told about'), esc(toldWords(w.events)))}${cell(t('Sent'), everyWords(w.every))}${cell(t('Last message'), lastHTML(w))}</dl></li>`;
}

function listHTML(): string {
  const l = list!;
  if (l.webhooks.length) return `<ul class="hk-l">${l.webhooks.map(cardHTML).join('')}</ul>`;
  return `<div class="ml-none hk-none"><p>${t('No webhook yet. Add one and your phone rings when an agent writes a note, a backup fails or Mnemo asks you something.')}</p>
    <button type="button" class="btn" data-guide>${icon('book')}<span>${t('Read the guide')}</span></button></div>`;
}

// ---------------- one webhook ----------------

function pageHTML(w: Webhook): string {
  const s = STATE[w.state];
  const say = sayOf(w);
  const dead = w.state === 'revoked';
  const main =
    w.state === 'active'
      ? `<button type="button" class="btn" data-act="pause">${t('Pause')}</button>`
      : `<button type="button" class="btn primary" data-act="activate"${(w.state === 'test' && !w.tested) || w.state === 'expired' ? ' disabled' : ''}>${t('Turn on')}</button>`;
  const old = w.old_until ? `<p class="hk-old">${icon('clock')}<span>${t('The key before it still signs along until {when}.', { when: esc(new Date(w.old_until * 1000).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })) })}</span><button type="button" class="btn sm" data-act="drop_old">${t('End it now')}</button></p>` : '';
  const row = (d: Delivery): string =>
    `<li>${icon(d.ok ? 'check' : 'alert')}<span class="mp-t"><b>${d.event === 'test' ? t('Test') : d.event === 'summary' ? t('Summary') : esc(EVENTS[d.event] || d.event)}${d.count > 1 ? ` · ${d.count}` : ''}</b><small>${esc(d.ok ? t('Arrived') : ts(d.error))}${d.tries > 1 ? ` · ${t('{n} tries', { n: d.tries })}` : ''}</small></span><small>${esc(relTs(d.at))}</small></li>`;
  return `<a class="ml-back" href="${hrefOf('')}" data-back>${icon('chev-left')}${t('Webhooks')}</a>
    <header class="hk-top">${tileHTML(w)}<div><h2 dir="auto">${esc(w.name)}</h2><p dir="auto">${esc(w.about || w.host)}</p></div>${stateHTML(s.tone, s.text)}</header>
    ${say && !dead ? `<p class="hk-say${w.state === 'test' ? '' : ' warn'}">${icon(w.state === 'test' ? 'info' : 'alert')}<span>${esc(say)}</span></p>` : ''}
    <section class="hk-box"><div class="mp-facts">${fact(t('Goes to'), esc(appName(w) ? `${appName(w)} · ${w.host}` : w.host))}${fact(t('Sent'), everyWords(w.every))}${fact(t('Last message'), lastHTML(w))}${fact(t('Told about'), esc(toldWords(w.events)))}${
      usesVault(w.events) ? fact(t('Whose changes'), esc(whoWords(w.sources))) : ''
    }${fact(t('Folders'), esc(w.folders.join(', ')) || t('All folders'))}${fact(t('May say'), w.fields.length ? esc((Object.keys(FIELDS) as Field[]).filter((f) => w.fields.includes(f)).map((f) => FIELDS[f].name).join(', ')) : t('Only how many'))}${fact(t('Ends'), w.expires_at ? esc(day(w.expires_at)) : t('Never'))}</div>
      <footer>${dead ? '' : `<button type="button" class="btn" data-edit>${t('Edit')}</button>`}<button type="button" class="btn ghost" data-del>${t('Delete')}</button><span class="hk-gap"></span>${dead ? '' : `<button type="button" class="btn" data-test>${t('Send a test')}</button>${main}`}</footer></section>
    ${
      dead
        ? ''
        : `<h3>${t('Its key')}</h3><section class="hk-box hk-key"><div class="hk-kr">${icon('key')}<code>whsec_••••••••••••</code><small>${t('Made {when}', { when: esc(day(w.secret_at)) })}</small></div>
      <p>${t('Every message is signed with it, so the receiver can tell it is really from your Memora. Many apps do not need it.')}</p>${old}
      <footer><button type="button" class="btn ghost" data-revoke>${t('Revoke')}</button><span class="hk-gap"></span><button type="button" class="btn" data-show>${t('Show key and address')}</button><button type="button" class="btn" data-roll>${t('New key')}</button></footer></section>`
    }
    <h3>${t('History')}</h3>${w.deliveries.length ? `<ul class="hk-log">${w.deliveries.map(row).join('')}</ul>` : `<p class="ml-none">${t('Nothing was sent yet.')}</p>`}`;
}

/** Everything that can be done to one, for its menu and its page. */
const does = {
  async act(host: HTMLElement, w: Webhook, action: string, more: Record<string, unknown> = {}): Promise<void> {
    try {
      const r = await apiPost<{ secret?: string | null }>(`${PATH}/${w.id}`, { action, ...more });
      Modal.close();
      if (r.secret) showSecret(r.secret);
      else toast(action === 'delete' ? t('Deleted') : t('Saved'), 'ok');
      if (action === 'delete') return setWebhook('');
    } catch (e) {
      fail(e);
    }
    await load(host);
  },
  async test(host: HTMLElement, w: Webhook): Promise<void> {
    toast(t('Sending…'), 'info');
    try {
      const r = await apiPost<{ ok: boolean; delivery: Delivery }>(`${PATH}/${w.id}/test`);
      toast(r.ok ? t('The test arrived') : ts(r.delivery.error), r.ok ? 'ok' : 'err');
    } catch (e) {
      fail(e);
    }
    await load(host);
  },
  show(w: Webhook): void {
    askPassword<{ secret: string; url: string }>({
      title: t('Show key and address'),
      text: t('Whoever has them can read or fake the messages of this webhook.'),
      action: t('Show'),
      run: (current) => apiPost(`${PATH}/${w.id}/secret`, { current }),
      fallback: t('The key could not be shown'),
      onDone: (r) => showSecret(r.secret, r.url),
    });
  },
  roll(host: HTMLElement, w: Webhook): void {
    const body = el('div', 'mp-form');
    const opt = (v: number, title: string, text: string): string => `<li class="pick"><label><input type="radio" name="keep" value="${v}"><span><b>${title}</b><small>${text}</small></span></label></li>`;
    body.innerHTML = `<p>${t('What should happen to the key in use now?')}</p><ul class="bp">${opt(0, t('End it at once'), t('Choose this when someone may have seen it.'))}${opt(24, t('Let it sign along for a day'), t('No message is missed while you change it at the receiver.'))}${opt(168, t('Let it sign along for a week'), t('For a receiver you cannot change right away.'))}</ul>`;
    Modal.open({
      title: t('New key'),
      body,
      actions: [
        { label: t('Cancel'), cls: 'ghost', run: () => Modal.close() },
        {
          label: t('Make a new key'),
          cls: 'primary',
          run: () => {
            const v = body.querySelector<HTMLInputElement>('[name=keep]:checked')?.value;
            if (v === undefined) return toast(t('Choose what happens to the old key'), 'warn');
            return does.act(host, w, 'rotate', { keep_hours: Number(v) });
          },
        },
      ],
    });
  },
  revoke(host: HTMLElement, w: Webhook): void {
    Modal.confirm(t('Revoke {name}?', { name: w.name }), t('It stops for good, and its key, address and token stop counting. Its history stays until you delete it.'), t('Revoke'), () => does.act(host, w, 'revoke'));
  },
  del(host: HTMLElement, w: Webhook): void {
    Modal.confirm(t('Delete {name}?', { name: w.name }), t('The webhook and its history are gone at once.'), t('Delete'), () => does.act(host, w, 'delete'));
  },
};

function showSecret(secret: string, url = ''): void {
  const line = (label: string, v: string): string => `<div class="ui-fld"><span class="ui-lbl">${label}</span><div class="hk-code"><code>${esc(v)}</code><button type="button" class="btn sm" data-copy="${attr(v)}">${t('Copy')}</button></div></div>`;
  const body = el('div', 'mp-form');
  body.innerHTML = `<p>${t('Give the key to a receiver that checks signatures (Standard Webhooks). Most chat apps do not need it.')}</p>${line(t('Key'), secret)}${url ? line(t('Address'), url) : ''}`;
  body.onclick = (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>('[data-copy]');
    if (b) void copyText(b.dataset.copy!);
  };
  Modal.open({ title: t('The key of this webhook'), body, actions: [{ label: t('Done'), cls: 'primary', run: () => Modal.close() }] });
}

// ---------------- the form ----------------

/** A picture of the phone, and the JSON itself. */
interface Preview {
  title: string;
  text: string;
  /** The JSON as the app gets it. */
  message: Record<string, unknown>;
}

const radio = (name: string, value: string, on: boolean, title: string, text: string, inside = ''): string =>
  `<li class="pick"><label><input type="radio" name="${name}" value="${value}"${on ? ' checked' : ''}><span><b>${title}</b>${text ? `<small>${text}</small>` : ''}</span></label>${inside}</li>`;
const check = (name: string, value: string, on: boolean, title: string, text: string): string =>
  `<li class="pick"><label><input type="checkbox" name="${name}" value="${value}"${on ? ' checked' : ''}><span><b>${title}</b>${text ? `<small>${text}</small>` : ''}</span></label></li>`;

/** An address on this very machine or in a private network, which a phone elsewhere cannot open. */
function nearby(base: string): boolean {
  const h = new URL(base).hostname;
  return /^(localhost|127\.|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.|\[?::1)/.test(h);
}

function linkNote(): string {
  const base = list!.base;
  if (!base) return t('This server has no public address set, so messages carry no link. Set MEMORA_BASE_URL and restart Memora.');
  if (/^(localhost|127\.|\[?::1)/.test(new URL(base).hostname)) return t('Links lead to {base}, which only opens on the server itself. Set MEMORA_BASE_URL to its public address and restart Memora.', { base: `<code dir="ltr">${esc(base)}</code>` });
  return nearby(base) ? t('Links lead to {base}, which only opens in your own network.', { base: `<code dir="ltr">${esc(base)}</code>` }) : t('Links lead to {base}.', { base: `<code dir="ltr">${esc(base)}</code>` });
}

function formHTML(w: Webhook | undefined): string {
  const l = list!;
  const picked = new Set(w?.events);
  const cats = l.categories
    .map(
      (c) => `<li class="hk-c" data-cat="${c.id}"><div class="hk-ch">${checkboxHTML(false, ` data-all aria-label="${attr(t('Everything in {name}', { name: CATEGORIES[c.id].name }))}"`)}<button type="button" class="hk-cb" aria-expanded="false">${icon(CATEGORIES[c.id].icon)}<b>${CATEGORIES[c.id].name}</b><small data-n></small>${icon('chev-right', 'i hk-chev')}</button></div>
      <ul hidden>${c.events.map((e) => `<li><label><input type="checkbox" name="ev" value="${e.id}"${picked.has(e.id) ? ' checked' : ''}><span>${EVENTS[e.id] || e.id}</span></label></li>`).join('')}</ul></li>`,
    )
    .join('');
  const s = w?.sources;
  const who = (v: AgentsWho, title: string, text: string): string => radio('agents', v, s?.agents === v, title, text);
  const tile = (a: HookApp): string =>
    `<button type="button" class="cn-tile" data-app="${a.id}" data-q="${attr(`${a.name} ${a.hint}`.toLowerCase())}" aria-pressed="false">${appHTML(a.id, 34)}<span class="tx"><b>${esc(a.name)}</b><small>${esc(a.hint)}</small></span></button>`;
  const groups: [Group, string, string][] = [
    ['chat', t('Chat'), t('A message in a chat, group or channel.')],
    ['phone', t('Phone'), t('A notification on your devices.')],
    ['auto', t('Automation'), t('Starts something you built there.')],
    ['other', t('Any app'), t('Everything else that has an address.')],
  ];
  const apps = groups
    .map(([g, title, note]) => `<section class="cn-group" data-group aria-labelledby="hkG-${g}"><h4 id="hkG-${g}">${title} <span>${note}</span></h4><div class="cn-grid">${APPS.filter((a) => a.group === g).map(tile).join('')}</div></section>`)
    .join('');
  const part = (title: string, text: string, body: string): string => `<section class="hk-part-of"><h4>${title}</h4>${text ? `<p>${text}</p>` : ''}${body}</section>`;
  const step = (title: string, text: string, body: string): string => `<div data-step hidden><h3 class="cn-h" tabindex="-1">${title}</h3><p class="cn-sub">${text}</p>${body}</div>`;
  return `<nav class="ap-crumb" aria-label="${t('Breadcrumb')}"><a class="ap-back" href="${attr(hrefOf(w?.id ?? ''))}" data-back>${ICO_BACK}${w ? esc(w.name) : t('Webhooks')}</a><span class="sep" aria-hidden="true">/</span><span class="cur" aria-current="page">${w ? t('Edit') : t('New webhook')}</span></nav>
  <header class="an-head"><h1 tabindex="-1">${w ? t('Edit {name}', { name: esc(w.name) }) : t('New webhook')}</h1><p>${t('One webhook per place: its own address, its own key, and only what you choose to tell it.')}</p></header>
  <div class="an-grid"><form class="ap-card an-main hk-form" novalidate autocomplete="off"><div class="cn-wz"><nav class="cn-prog" aria-label="${t('Progress')}" data-prog></nav><div class="cn-step">
    ${step(
      t('Where should messages go?'),
      t('Pick the app. Memora asks for what it needs, puts the address together and writes the message the way that app reads it.'),
      `<label class="cn-search">${icon('search')}<span class="sr-only">${t('Search apps')}</span><input class="ui-input" type="search" data-find placeholder="${t('Search apps')}" autocomplete="off"></label>${apps}<p class="cn-empty" role="status" data-none hidden>${t('No app matches. {any} works with everything that has an address.', { any: `<b>${t('Any app')}</b>` })}</p>`,
    )}
    ${step(
      t('Name it and fill in where it goes'),
      t('Only the parts that differ for you. The rest of the address is fixed, so nothing can go wrong there.'),
      `<div class="ui-fld"><label for="hkN">${t('Name')}</label><input id="hkN" class="ui-input" type="text" maxlength="60" value="${attr(w?.name || '')}" placeholder="${t('e.g. My phone')}"></div>
      <div class="ui-fld"><label for="hkA">${t('Note to yourself')}</label><input id="hkA" class="ui-input" type="text" maxlength="200" value="${attr(w?.about || '')}" placeholder="${t('e.g. Voice notes that arrive in the Inbox')}"></div>
      <section class="hk-part-of"><h4 data-app-title></h4><p data-app-docs></p>
      ${w ? `<div class="hk-saved" data-saved>${icon('check')}<span class="mp-t"><b>${esc(w.host)}</b><small>${t('The address is saved, encrypted.')}</small></span><button type="button" class="btn sm" data-change>${t('Change')}</button></div>` : ''}
      <div data-pick><div data-parts></div><div class="hk-final" data-final hidden><span class="ui-lbl">${t('The address it goes to')}</span><code dir="ltr" data-address></code></div></div>
      <div data-local></div>
      <div class="hk-cert" data-cert hidden></div>
      <details class="hk-auth" data-auth${w?.has_token || w?.headers.length ? ' open' : ''}><summary>${icon('chev-right', 'i hk-chev')}<b>${t('Token and headers')}</b><small>${t('Only if the receiver asks for them')}</small></summary>
      <div class="ui-fld"><label for="hkT">${t('Access token')}</label><input id="hkT" class="ui-input" type="password" autocomplete="new-password" spellcheck="false" placeholder="${w?.has_token ? t('Saved. Leave empty to keep it.') : ''}">${w?.has_token ? `<label class="hk-drop"><input type="checkbox" name="drop">${t('Remove the saved token')}</label>` : ''}</div>
      <div class="ui-fld"><span class="ui-lbl">${t('Headers of your own')}</span><div data-headers></div><span class="ui-help">${t('A name and a value the receiver checks. Set the same two there. Values are stored encrypted.')}</span><button type="button" class="btn sm hk-addh" data-addh>${icon('plus')}<span>${t('Add header')}</span></button></div></details></section>`,
    )}
    ${step(
      t('What should it tell you about?'),
      t('Tick a whole category, or open it and pick from it.'),
      `<ul class="hk-cats">${cats}</ul>
      ${part(t('Whose doings'), t('For notes, folders, boards and images. Picking agents also narrows what is about one agent.'), `<ul class="bp">${check('you', '1', !!s?.you, t('You'), t('What you change in Memora yourself.'))}${check('outside', '1', !!s?.outside, t('Outside Memora'), t('Files that arrive or change in the notes folder: a sync app, a script, by hand.'))}</ul>`)}
      ${part(t('Agents'), '', `<ul class="bp">${who('all', t('All agents'), t('{mnemo} and new ones included.', { mnemo: 'Mnemo' }))}${who('only', t('Only these'), '')}${who('except', t('All but these'), t('New agents are included.'))}${who('none', t('No agent'), '')}</ul><div class="hk-ags" data-agents hidden></div>`)}
      ${part(t('Folders'), '', `<div class="hk-fold"><span data-folders></span><button type="button" class="btn sm" data-add>${icon('plus')}<span>${t('Add folder')}</span></button></div>`)}`,
    )}
    ${step(
      t('What may a message say, and when?'),
      t('How many is always said. What you do not tick is never sent. Notes hidden from any agent are counted and never named.'),
      `<ul class="bp">${(Object.keys(FIELDS) as Field[]).map((f) => check('field', f, !!w?.fields.includes(f), FIELDS[f].name, f === 'link' ? `${FIELDS[f].text} ${linkNote()}` : FIELDS[f].text)).join('')}</ul>
      ${part(t('When it is sent'), '', `<ul class="bp">${radio('every', '0', w?.every === 0, t('At once'), t('A message for each kind of thing, within seconds.'))}${radio('every', 'n', !!w?.every, t('A summary now and then'), t('What happens in that time is gathered into one message. Nothing happened, nothing sent.'), '<div class="hk-in" data-every hidden></div>')}</ul>`)}
      ${part(t('How it will look'), '', '<div data-look></div>')}
      <details class="hk-auth"><summary>${icon('chev-right', 'i hk-chev')}<b>${t('End date')}</b></summary>
      <div class="ui-fld"><label for="hkE">${t('Ends on')}</label><input id="hkE" class="ui-input" type="date" value="${w?.expires_at ? dateOf(w.expires_at) : ''}"><span class="ui-help">${t('Empty: never')}</span></div></details>`,
    )}</div></div>
    <div class="an-foot page-bar"><button type="button" class="btn ghost" data-prev>${t('Back')}</button><span class="grow"></span><button type="button" class="btn${w ? '' : ' primary'}" data-next>${t('Continue')}</button><button type="submit" class="btn primary">${t('Save')}</button></div></form>
    <aside class="an-side" aria-label="${t('Summary')}"><div class="ap-card an-sum"><h2>${t('Summary')}</h2><dl data-sum></dl></div></aside></div>`;
}

function lookHTML(p: Preview | null): string {
  if (!p) return `<p class="hk-hint">${t('Tick something to see the message.')}</p>`;
  return `<div class="hk-phone"><span class="hk-i">${icon('bell')}</span><div><b>${esc(p.title)}</b><p dir="auto">${esc(p.text)}</p></div></div>
    <details class="hk-json"><summary>${icon('chev-right', 'i hk-chev')}${t('The JSON that is sent')}</summary><pre dir="ltr">${esc(JSON.stringify(p.message, null, 2))}</pre></details>`;
}

interface To {
  app: () => HookApp | undefined;
  /** The address as it stands: undefined while the saved one stays, null while it is not finished. */
  url: () => string | undefined | null;
  pick: (id: string) => void;
  /** The app and the address; nothing when the saved one stays, null when something is missing. */
  read: () => { app: string; url: string; headers: { name: string; value: string }[] } | undefined | null;
}

/** A field for each part of the address of the picked app, and the address they make. */
function wireAddress(form: HTMLElement, was: HookApp | undefined, changed: () => void): To {
  const q = <T extends HTMLElement>(sel: string): T => form.querySelector<T>(sel)!;
  const box = q('[data-pick]');
  const parts = q('[data-parts]');
  const typed = new Map<string, Values>();
  let app: HookApp | undefined;

  const show = (): void => {
    if (!app) return;
    const v = typed.get(app.id)!;
    q('[data-final]').hidden = app.address === '{url}';
    q('[data-address]').innerHTML = addressHTML(app, v);
    for (const p of app.parts) q(`[data-help="${p.key}"]`).innerHTML = p.help(v);
  };
  /** Say what is wrong with a part, or stop saying it. */
  const judge = (p: Part): boolean => {
    const text = wrong(p, typed.get(app!.id)![p.key] || '');
    const note = q(`[data-bad="${p.key}"]`);
    note.hidden = !text;
    note.textContent = text;
    q(`#hkP-${p.key}`).setAttribute('aria-invalid', String(!!text));
    return !text;
  };
  const fields = (): void => {
    const a = app!;
    const v = typed.get(a.id)!;
    parts.innerHTML = a.parts
      .map(
        (p) =>
          `<div class="ui-fld"><label for="hkP-${p.key}">${p.label}</label><div class="hk-part"><input id="hkP-${p.key}" class="ui-input" type="${p.hidden ? 'password' : 'text'}" autocomplete="${p.hidden ? 'new-password' : 'off'}" autocapitalize="off" spellcheck="false" dir="ltr" value="${attr(v[p.key] || '')}" placeholder="${attr(p.like)}" aria-describedby="hkB-${p.key} hkH-${p.key}">${p.make ? `<button type="button" class="btn" data-make="${p.key}">${p.make.label}</button>` : ''}</div><span class="hk-bad" id="hkB-${p.key}" data-bad="${p.key}" hidden></span><span class="ui-help" id="hkH-${p.key}" data-help="${p.key}"></span></div>`,
      )
      .join('');
    for (const p of a.parts) {
      const input = q<HTMLInputElement>(`#hkP-${p.key}`);
      const put = (value: string): void => {
        v[p.key] = tidy(p, value);
        changed();
        show();
        if (!q(`[data-bad="${p.key}"]`).hidden) judge(p);
      };
      input.oninput = () => {
        // A whole address in the field of one part fills in all of them.
        const all = p.key !== 'url' && input.value.includes('/') ? a.read(input.value.trim()) : null;
        if (all) {
          Object.assign(v, all);
          a.parts.forEach((x) => (q<HTMLInputElement>(`#hkP-${x.key}`).value = v[x.key] || ''));
          a.parts.filter((x) => v[x.key]).forEach(judge);
          changed();
          return show();
        }
        put(input.value);
      };
      input.onchange = () => {
        input.value = v[p.key] || '';
        if (input.value) judge(p);
      };
      const make = parts.querySelector<HTMLElement>(`[data-make="${p.key}"]`);
      if (make)
        make.onclick = () => {
          input.value = p.make!.run();
          put(input.value);
          judge(p);
        };
    }
    show();
  };

  const saved = form.querySelector<HTMLElement>('[data-saved]');
  /** The address that is saved stays, until its owner wants another. */
  let keep = !!was;
  const paint = (): void => {
    if (!app) return;
    if (saved) saved.hidden = app.id !== was!.id;
    if (app.id !== was?.id) keep = false;
    box.hidden = keep;
    const change = form.querySelector<HTMLElement>('[data-change]');
    if (change) change.textContent = keep ? t('Change') : t('Keep it');
    q('[data-app-title]').innerHTML = `${appHTML(app.id, 28)}<span>${esc(app.id === 'any' ? t('Its address') : app.name)}</span>`;
    const docs = q('[data-app-docs]');
    docs.hidden = !app.docs;
    docs.innerHTML = app.docs ? `<a href="${attr(app.docs)}" target="_blank" rel="noopener noreferrer">${t('Its documentation')}${icon('arrow')}</a>` : '';
    changed();
    fields();
  };
  const change = form.querySelector<HTMLElement>('[data-change]');
  if (change)
    change.onclick = () => {
      keep = !keep;
      paint();
      if (!keep) parts.querySelector<HTMLElement>('input')?.focus();
    };

  return {
    app: () => app,
    url: () => (app && keep ? undefined : app ? addressOf(app, typed.get(app.id)!) : null),
    pick: (id) => {
      app = APPS.find((a) => a.id === id)!;
      if (id === was?.id) keep = true;
      if (!typed.has(id)) typed.set(id, Object.fromEntries(app.parts.filter((p) => p.usual).map((p) => [p.key, p.usual!])));
      const auth = q<HTMLDetailsElement>('[data-auth]');
      auth.open = app.asks || !!auth.querySelector('.hk-hd,[name=drop]') || !!auth.querySelector<HTMLInputElement>('#hkT')!.value;
      paint();
    },
    read: () => {
      if (!app) return null;
      if (keep) return undefined;
      const v = typed.get(app.id)!;
      const fine = app.parts.map(judge).every(Boolean);
      const url = addressOf(app, v);
      return fine && url ? { app: app.id, url, headers: headersOf(app, v) } : null;
    },
  };
}

function wireForm(host: HTMLElement, w: Webhook | undefined): void {
  const form = host.querySelector<HTMLFormElement>('form')!;
  const q = <T extends HTMLElement>(sel: string): T => form.querySelector<T>(sel)!;
  const ticked = (name: string): string[] => Array.from(form.querySelectorAll<HTMLInputElement>(`[name=${name}]:checked`), (x) => x.value);
  const val = (id: string): string => q<HTMLInputElement>('#' + id).value.trim();
  const local = q('[data-local]');
  const to = wireAddress(form, w && (appOf(w.app, w.host) ?? APPS.find((a) => a.id === 'any')), () => {
    local.innerHTML = '';
    window.setTimeout(() => {
      paintSum();
      cert.paint();
    });
  });
  const cert = certificateLine(
    q('[data-cert]'),
    () => {
      if (!to.app() || onlyPublic(to.app()!)) return null;
      const url = to.url();
      if (url === undefined && w) return { host: w.host, ask: { webhook: w.id } };
      const host = url ? httpsHost(url) : null;
      return host ? { host, ask: { url: url! } } : null;
    },
    () => {
      requestSettingsSection('stCerts');
      hooks.go('settings');
    },
  );

  // Categories: a box for all of it, half ticked when only some are.
  form.querySelectorAll<HTMLElement>('[data-cat]').forEach((cat) => {
    const all = cat.querySelector<HTMLElement>('[data-all]')!;
    const open = cat.querySelector<HTMLElement>('.hk-cb')!;
    const boxes = Array.from(cat.querySelectorAll<HTMLInputElement>('[name=ev]'));
    const paint = (): void => {
      const n = boxes.filter((b) => b.checked).length;
      all.setAttribute('aria-checked', n === boxes.length ? 'true' : n ? 'mixed' : 'false');
      cat.querySelector('[data-n]')!.textContent = n && n < boxes.length ? t('{n} of {max}', { n, max: boxes.length }) : n ? t('All') : '';
    };
    all.onclick = () => {
      const to = all.getAttribute('aria-checked') !== 'true';
      boxes.forEach((b) => (b.checked = to));
      paint();
      look();
    };
    open.onclick = () => {
      const on = open.getAttribute('aria-expanded') !== 'true';
      open.setAttribute('aria-expanded', String(on));
      cat.querySelector<HTMLElement>('ul')!.hidden = !on;
    };
    cat.addEventListener('change', paint);
    paint();
    if (all.getAttribute('aria-checked') === 'mixed') open.click();
  });

  // Agents to pick from, once the choice needs them.
  const ids = new Set(w?.sources.ids);
  const ags = q('[data-agents]');
  const agents = [{ id: 'mnemo', name: 'Mnemo' }, ...data.keys.map((k) => ({ id: k.id, name: nameOf(k) }))];
  ags.innerHTML = `<ul class="bp">${agents.map((a) => `<li class="pick"><label><input type="checkbox" name="ag" value="${attr(a.id)}"${ids.has(a.id) ? ' checked' : ''}>${avatarHTML(a.name, 28, '', a.id)}<span><b>${esc(a.name)}</b></span></label></li>`).join('')}</ul>`;
  const showAgents = (): void => {
    ags.hidden = !['only', 'except'].includes(ticked('agents')[0]);
  };
  showAgents();

  let folders = [...(w?.folders ?? [])];
  const paintFolders = (): void => {
    q('[data-folders]').innerHTML = folders.length
      ? folders.map((f) => `<span class="hk-f">${icon('folder')}<b dir="auto">${esc(f)}</b><button type="button" data-rm="${attr(f)}" aria-label="${attr(t('Remove {name}', { name: f }))}">${icon('close')}</button></span>`).join('')
      : `<small>${t('All folders')}</small>`;
    form.querySelectorAll<HTMLElement>('[data-rm]').forEach((b) => {
      b.onclick = () => {
        folders = folders.filter((f) => f !== b.dataset.rm);
        paintFolders();
      };
    });
  };
  paintFolders();
  q('[data-add]').onclick = () =>
    pickFolderDialog({
      title: t('Add folder'),
      folders: pickerFolders(),
      verb: t('Add folder'),
      disabled: (p) => (p === '' ? t('Leave the list empty for all folders') : folders.includes(p) ? t('Already in the list') : false),
      run: (p) => {
        folders.push(p);
        paintFolders();
      },
    });

  // Headers of the owner's own: a saved value stays out of sight and is kept when left empty.
  const heads = q('[data-headers]');
  const addHeader = (name = '', saved = false): void => {
    const row = el('div', 'hk-hd');
    row.innerHTML = `<input class="ui-input" data-hn type="text" maxlength="64" spellcheck="false" dir="ltr" aria-label="${attr(t('Name'))}" placeholder="${attr(t('Name, e.g. X-Api-Key'))}" value="${attr(name)}"><input class="ui-input" data-hv type="password" autocomplete="new-password" spellcheck="false" dir="ltr" aria-label="${attr(t('Value'))}" placeholder="${attr(saved ? t('Saved') : t('Value'))}"><button type="button" class="cc-ibtn" aria-label="${attr(t('Remove'))}">${icon('close')}</button>`;
    row.querySelector('button')!.onclick = () => row.remove();
    heads.append(row);
    if (!saved) row.querySelector('input')!.focus();
  };
  for (const h of w?.headers ?? []) addHeader(h, true);
  q('[data-addh]').onclick = () => addHeader();

  const minutes = numberPick({
    label: t('How many minutes'),
    value: w?.every || 5,
    usual: MINUTES,
    show: (n) => tn(n, '{n} minute', '{n} minutes'),
    parse: (v) => (/^\d{1,4}$/.test(v.trim()) && Number(v) > 0 && Number(v) <= list!.every_max ? Number(v) : null),
  });
  q('[data-every]').append(minutes.el);
  const showEvery = (): void => {
    q('[data-every]').hidden = ticked('every')[0] !== 'n';
  };
  showEvery();

  // The message as it would be, made by the server from the same code that sends.
  const side = host.querySelector<HTMLElement>('[data-look]')!;
  let asked = 0;
  let timer = 0;
  const look = (): void => {
    window.clearTimeout(timer);
    timer = window.setTimeout(() => {
      const events = ticked('ev');
      const n = ++asked;
      const open = !!side.querySelector<HTMLDetailsElement>('.hk-json')?.open;
      const paint = (p: Preview | null): void => {
        if (n !== asked) return;
        side.innerHTML = lookHTML(p);
        const j = side.querySelector<HTMLDetailsElement>('.hk-json');
        if (j) j.open = open;
      };
      if (!events.length) return paint(null);
      void apiPost<Preview>(`${PATH}/preview`, { app: to.app()?.id ?? '', events, fields: ticked('field'), every: ticked('every')[0] === 'n' ? 1 : 0 }).then(paint, () => undefined);
    }, 120);
  };
  form.addEventListener('change', () => {
    showAgents();
    showEvery();
    look();
    paintSum();
  });

  // The steps, as when an agent is made.
  const steps = Array.from(form.querySelectorAll<HTMLElement>('[data-step]'));
  const labels = [t('App'), t('Name and address'), t('Events'), t('Message')];
  const scroller = $('#view-webhooks');
  let at = w ? 1 : 0;
  let seen = w ? steps.length - 1 : 0;
  const paintSteps = (): void => {
    steps.forEach((x, i) => (x.hidden = i !== at));
    q('[data-prog]').innerHTML = `<p class="cn-prog-m" aria-hidden="true">${t('Step {n} of {total}', { n: at + 1, total: steps.length })} · <b>${labels[at]}</b></p><ol>${labels
      .map((l, i) => {
        const done = i !== at && i <= seen && (i < at || !!w);
        const named = { n: i + 1, total: steps.length, name: l };
        return `<li class="${i === at ? 'on' : done ? 'done' : ''}"><button type="button" data-go="${i}"${i > seen ? ' disabled' : ''}${i === at ? ' aria-current="step"' : ''} aria-label="${attr(done ? t('Step {n} of {total}: {name}, done', named) : t('Step {n} of {total}: {name}', named))}"><span class="n" aria-hidden="true">${done ? icon('check', 'cc-i') : i + 1}</span><span class="l" aria-hidden="true">${l}</span></button></li>`;
      })
      .join('')}</ol>`;
    form.querySelectorAll<HTMLElement>('[data-go]').forEach((b) => (b.onclick = () => go(Number(b.dataset.go))));
    const last = at === steps.length - 1;
    q('[data-prev]').style.visibility = at ? '' : 'hidden';
    q('[data-next]').hidden = last;
    q('[type=submit]').hidden = !w && !last;
    paintSum();
  };
  const show = (i: number): void => {
    at = i;
    seen = Math.max(seen, i);
    paintSteps();
    scroller.scrollTop = 0;
    steps[i].querySelector<HTMLElement>('.cn-h')!.focus({ preventScroll: true });
  };
  /** Another step, once those before it have what they need. */
  const go = (i: number): void => {
    for (let n = at; n < i; n++) if (!fine(n)) return;
    show(i);
  };
  q('[data-prev]').onclick = () => show(at - 1);
  q('[data-next]').onclick = () => go(at + 1);

  const sum = host.querySelector<HTMLElement>('[data-sum]')!;
  function paintSum(): void {
    const a = to.app();
    const item = (lead: string, k: string, v: string): string => `<div class="it">${lead}<span class="tx"><dt>${k}</dt><dd class="${v ? '' : 'none'}">${v || t('Not chosen yet')}</dd></span></div>`;
    const ph = (name: string): string => `<span class="ph">${icon(name, 'cc-i')}</span>`;
    const src = [ticked('you').length ? t('You') : '', { all: t('All agents'), only: t('Only these'), except: t('All but these'), none: '' }[ticked('agents')[0] as AgentsWho] ?? '', ticked('outside').length ? t('Outside Memora') : ''].filter(Boolean).join(', ');
    const how = ticked('every')[0];
    const n = minutes.read();
    sum.innerHTML =
      item(a ? appHTML(a.id, 32) : ph('webhook'), t('App'), a ? esc(a.name) : '') +
      item(ph('edit'), t('Name'), esc(val('hkN'))) +
      item(ph('bell'), t('Told about'), esc(toldWords(ticked('ev')))) +
      item(ph('agents'), t('Whose doings'), src) +
      item(ph('clock'), t('Sent'), how === '0' ? everyWords(0) : how && n ? everyWords(n) : '');
  }

  // The app comes first; picking one goes on, as its address is all that is asked next.
  const tiles = Array.from(form.querySelectorAll<HTMLElement>('.cn-tile'));
  const names = new Set(list!.webhooks.map((x) => x.name));
  let given = '';
  const choose = (id: string): void => {
    to.pick(id);
    tiles.forEach((b) => b.setAttribute('aria-pressed', String(b.dataset.app === id)));
    // A name to start from, until its owner types one.
    const name = q<HTMLInputElement>('#hkN');
    if (!w && (!name.value.trim() || name.value === given)) {
      const base = id === 'any' ? '' : to.app()!.name;
      let n = 1;
      while (base && names.has(n > 1 ? `${base} ${n}` : base)) n++;
      given = n > 1 ? `${base} ${n}` : base;
      name.value = given;
    }
    look();
  };
  tiles.forEach((b) => {
    b.onclick = () => {
      choose(b.dataset.app!);
      show(1);
    };
  });
  const find = q<HTMLInputElement>('[data-find]');
  find.oninput = () => {
    siftRows(tiles, find.value, (b) => b.dataset.q!);
    form.querySelectorAll<HTMLElement>('[data-group]').forEach((g) => (g.hidden = !g.querySelector('.cn-tile:not([hidden])')));
    q('[data-none]').hidden = tiles.some((b) => !b.hidden);
  };
  // Enter in a field goes on; it saves only where Save is.
  form.addEventListener('keydown', (e) => {
    const x = e.target as HTMLElement;
    if (e.key !== 'Enter' || !(x instanceof HTMLInputElement) || at === steps.length - 1) return;
    e.preventDefault();
    if (x === find) {
      const left = tiles.filter((b) => !b.hidden);
      if (left.length === 1) left[0].click();
    } else go(at + 1);
  });
  q('#hkN').oninput = paintSum;

  const miss = (text: string, at: string): void => {
    if (text) toast(text, 'warn');
    const x = form.querySelector<HTMLElement>(at);
    x?.scrollIntoView({ block: 'center', behavior: 'smooth' });
    x?.focus({ preventScroll: true });
  };
  const who = (): Sources => ({ you: !!ticked('you').length, outside: !!ticked('outside').length, agents: (ticked('agents')[0] as AgentsWho | undefined) ?? 'none', ids: ticked('ag') });
  /** Whether a step has all it needs; if not, it says what is missing. */
  function fine(i: number): boolean {
    const no = (text: string, sel: string): boolean => {
      if (at !== i) show(i);
      miss(text, sel);
      return false;
    };
    if (i === 0 && !to.app()) return no(t('Choose the app'), '.cn-tile');
    if (i === 1) {
      if (!val('hkN')) return no(t('Give it a name'), '#hkN');
      if (to.read() === null) return no('', '[data-parts] [aria-invalid=true]'); // each part says what is wrong
    }
    if (i === 2) {
      const events = ticked('ev');
      const s = who();
      if (!events.length) return no(t('Choose what it is told about'), '[data-all]');
      if (usesVault(events) && !s.you && !s.outside && s.agents === 'none') return no(t('Choose whose doings it is told'), '[name=you]');
      if ((s.agents === 'only' || s.agents === 'except') && !s.ids.length) return no(t('Choose the agents'), '[name=ag]');
    }
    if (i === 3) {
      const how = ticked('every')[0];
      if (!how) return no(t('Choose when it is sent'), '[name=every]');
      if (how !== '0' && minutes.read() === null) return no(t('Enter a number of minutes'), '[name=every]');
    }
    return true;
  }
  if (w) choose((appOf(w.app, w.host) ?? APPS.find((a) => a.id === 'any')!).id);
  paintSteps();
  look();

  form.onsubmit = async (e) => {
    e.preventDefault();
    if (!steps.every((_, i) => fine(i))) return;
    const goes = to.read();
    const events = ticked('ev');
    const sources = who();
    const every = ticked('every')[0] === '0' ? 0 : minutes.read();
    const yes = typedYes(local);
    if (yes === null) return;
    const ends = val('hkE');
    const b: Record<string, unknown> = {
      name: val('hkN'),
      about: val('hkA'),
      events,
      sources,
      folders,
      fields: ticked('field'),
      every,
      headers: Array.from(heads.children, (x) => ({ name: x.querySelector<HTMLInputElement>('[data-hn]')!.value.trim(), value: x.querySelector<HTMLInputElement>('[data-hv]')!.value || undefined })).filter((h) => h.name || h.value),
      expires_at: ends ? Math.floor(new Date(`${ends}T23:59:59`).getTime() / 1000) : null,
    };
    if (goes) {
      // A header the app itself needs takes the place of one with the same name.
      const mine = b.headers as { name: string; value?: string }[];
      const theirs = goes.headers.map((h) => h.name.toLowerCase());
      Object.assign(b, { app: goes.app, url: goes.url, headers: [...mine.filter((h) => !theirs.includes(h.name.toLowerCase())), ...goes.headers] });
    }
    if (w) b.id = w.id;
    if (yes) b.confirm = yes;
    const token = val('hkT');
    if (token || form.querySelector<HTMLInputElement>('[name=drop]')?.checked) b.token = token;
    const save = q<HTMLButtonElement>('[type=submit]');
    save.disabled = true;
    try {
      const r = await apiPost<{ webhook: Webhook; secret: string | null }>(PATH, b);
      toast(t('Saved'), 'ok');
      keep(await apiGet<List>(PATH));
      setWebhook(r.webhook.id);
    } catch (err) {
      const d = (err as { data?: { needs?: string; phrase?: string } }).data;
      if (d?.needs === 'local' && d.phrase) {
        show(1);
        local.innerHTML = yesHTML(t('This address is inside your own network. Memora will send requests to it from the server, so make sure it is the machine you mean. You do this at your own risk.'), d.phrase);
        local.scrollIntoView({ block: 'center' });
        local.querySelector<HTMLInputElement>('input')!.focus({ preventScroll: true });
      } else fail(err);
    } finally {
      save.disabled = false;
    }
  };
}

/** `2026-12-31` for a date field, in this device's zone. */
function dateOf(secs: number): string {
  const d = new Date(secs * 1000);
  return new Date(d.getTime() - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 10);
}

// ---------------- the page ----------------

/** A plain click stays in the app; the other ones open a tab as on any link. */
function link(a: HTMLElement | null, to: string): void {
  if (a)
    a.onclick = (e) => {
      if (e.metaKey || e.ctrlKey || e.shiftKey) return;
      e.preventDefault();
      setWebhook(to);
    };
}

const guide = (): void => openDocs(DOCS);

function paint(host: HTMLElement): void {
  if (!list) return;
  const [id, sub] = webhookOpen().split('/');
  const w = list.webhooks.find((x) => x.id === id);
  const form = id === 'new' || (!!w && sub === 'edit' && w.state !== 'revoked');
  // Making or changing one takes the whole page, in steps, as for an agent.
  const steps = $('#hkForm');
  steps.hidden = !form;
  $('#hkAll').hidden = form;
  steps.innerHTML = form ? formHTML(w) : '';
  if (form) {
    link(steps.querySelector('[data-back]'), w?.id ?? '');
    wireForm(steps, w);
    fitRail(steps);
    return;
  }
  $('#hkAll').querySelector<HTMLElement>('.sys-head')!.hidden = !!w;
  host.classList.toggle('ml-page', !!w);
  if (w) {
    host.innerHTML = pageHTML(w);
    link(host.querySelector('[data-back]'), '');
    const click = (sel: string, run: (b: HTMLElement) => void): void => host.querySelectorAll<HTMLElement>(sel).forEach((b) => (b.onclick = () => run(b)));
    click('[data-act]', (b) => void does.act(host, w, b.dataset.act!));
    click('[data-test]', () => void does.test(host, w));
    click('[data-edit]', () => setWebhook(`${w.id}/edit`));
    click('[data-del]', () => does.del(host, w));
    click('[data-show]', () => does.show(w));
    click('[data-roll]', () => does.roll(host, w));
    click('[data-revoke]', () => does.revoke(host, w));
    return;
  }
  host.innerHTML = listHTML();
  const add = $('#hkNew') as HTMLButtonElement;
  add.disabled = list.webhooks.length >= list.max;
  add.onclick = () => setWebhook('new');
  $('#hkGuide').onclick = guide;
  const g = host.querySelector<HTMLElement>('[data-guide]');
  if (g) g.onclick = guide;
  host.querySelectorAll<HTMLElement>('[data-id]').forEach((card) => {
    const x = list!.webhooks.find((y) => y.id === card.dataset.id)!;
    link(card.querySelector('[data-open]'), x.id);
    const more = card.querySelector<HTMLElement>('[data-more]')!;
    more.onclick = () => {
      const dead = x.state === 'revoked';
      openMenu(
        more,
        [
          ...(dead
            ? []
            : [
                { label: t('Send a test'), icon: icon('bell'), run: () => does.test(host, x) },
                ...(x.state === 'active' ? [{ label: t('Pause'), icon: icon('stop'), run: () => does.act(host, x, 'pause') }] : x.state === 'paused' || x.tested ? [{ label: t('Turn on'), icon: icon('bolt'), run: () => does.act(host, x, 'activate') }] : []),
                { label: t('Edit'), icon: icon('edit'), run: () => setWebhook(`${x.id}/edit`) },
                { label: t('New key'), icon: icon('refresh'), run: () => does.roll(host, x) },
                { label: t('Revoke'), icon: icon('close'), run: () => does.revoke(host, x) },
                { sep: true, label: '' },
              ]),
          { label: t('Delete'), icon: icon('trash'), danger: true, run: () => does.del(host, x) },
        ],
        { title: x.name },
      );
    };
  });
}

async function load(host: HTMLElement): Promise<void> {
  try {
    keep(await apiGet<List>(PATH));
    if (host.isConnected) paint(host);
  } catch (e) {
    host.innerHTML = `<p class="ml-none">${esc((e as Error).message)}</p>`;
  }
}

const CSS = `
.hk{container-type:inline-size}
.hk .ml-back{display:inline-flex;align-items:center;gap:6px;height:32px;margin:0 0 10px -6px;padding:0 10px 0 6px;border-radius:8px;font-size:13.5px;font-weight:500;color:var(--muted);text-decoration:none}
.hk .ml-back:hover{color:var(--fg);background:var(--hover)}
.hk .ml-back .i{width:16px;height:16px}
.hk-l{display:grid;gap:12px;margin:0;padding:0;list-style:none}
.hk-r{position:relative;border:1px solid var(--line);border-radius:14px;background:var(--surface-1);transition:border-color var(--dur-1)}
.hk-r:hover{border-color:var(--line-strong)}
.hk-r:has(a:focus-visible){outline:2px solid var(--accent);outline-offset:2px}
.hk-h{display:flex;align-items:center;gap:14px;padding:16px 14px 16px 20px}
.hk-h a{flex:1;min-width:0;text-decoration:none;color:var(--fg)}
.hk-h a::after{content:"";position:absolute;inset:0;border-radius:14px}
.hk-h a:focus-visible{outline:none}
.hk-h b{display:block;font-size:15.5px;font-weight:600;line-height:1.35;overflow-wrap:anywhere}
.hk-h small{display:block;margin-top:2px;font-size:13px;line-height:1.45;color:var(--muted);overflow-wrap:anywhere}
.hk-more{position:relative;z-index:1;flex:none;width:36px;height:36px}
.hk-i{flex:none;display:grid;place-items:center;width:40px;height:40px;border-radius:11px;background:var(--surface-2);color:var(--text-2,var(--fg))}
.hk-i .i{width:19px;height:19px}
.hk-r dl{display:grid;grid-template-columns:minmax(0,2fr) minmax(0,1fr) minmax(0,1fr);gap:12px 24px;margin:0;padding:13px 20px;border-top:1px solid var(--line)}
.hk-r dt{font-size:12.5px;line-height:1.4;color:var(--muted)}
.hk-r dd{margin:2px 0 0;font-size:13.5px;font-weight:550;line-height:1.4;color:var(--fg);overflow-wrap:anywhere}
.hk-r.off :is(.hk-i,dl){opacity:.65}
.hk-say{display:flex;gap:10px;margin:0 20px 14px;font-size:13px;line-height:1.5;color:var(--text-2,var(--fg))}
.hk-say .i{flex:none;width:17px;height:17px;margin-top:1px;color:var(--muted)}
.hk-say.warn .i{color:var(--warn,#d97706)}
.hk-none{display:flex;flex-direction:column;align-items:center;gap:16px}
.hk-none p{margin:0;max-width:56ch;line-height:1.6}
.hk-top{display:flex;align-items:center;gap:16px;margin:0 0 20px}
.hk-top>div{flex:1;min-width:0}
.hk-top h2{margin:0;font-size:26px;font-weight:650;letter-spacing:-.02em;line-height:1.25;color:var(--fg);overflow-wrap:anywhere}
.hk-top p{margin:5px 0 0;font-size:14px;line-height:1.5;color:var(--muted)}
.hk-top+.hk-say{margin-inline:0}
.hk-box{padding:20px;border:1px solid var(--line);border-radius:14px;background:var(--surface-1)}
.hk-box .mp-facts{grid-template-columns:repeat(3,minmax(0,1fr));gap:20px 24px}
.hk-box .mp-facts b{white-space:normal;overflow-wrap:anywhere}
.hk-box footer{display:flex;flex-wrap:wrap;gap:8px;margin-top:20px;padding-top:16px;border-top:1px solid var(--line)}
.hk-gap{flex:1}
.hk>h3{margin:32px 0 12px;font-size:17px;font-weight:600;letter-spacing:-.01em;color:var(--fg)}
.hk-kr{display:flex;align-items:center;gap:12px;flex-wrap:wrap}
.hk-kr .i{width:18px;height:18px;color:var(--muted)}
.hk-kr code{font:500 13.5px/1.4 var(--mono);color:var(--fg)}
.hk-kr small{margin-inline-start:auto;font-size:12.5px;color:var(--muted)}
.hk-key p{margin:12px 0 0;font-size:13px;line-height:1.55;color:var(--muted)}
.hk-key .hk-old{display:flex;align-items:center;gap:10px;padding:10px 12px;border-radius:12px;background:var(--surface-2);color:var(--text-2,var(--fg))}
.hk-old .i{flex:none;width:17px;height:17px;color:var(--muted)}
.hk-old span{flex:1;min-width:0}
.hk-log{margin:0;padding:0;list-style:none;border:1px solid var(--line);border-radius:14px;background:var(--surface-1)}
.hk-log li{display:flex;align-items:center;gap:12px;padding:12px 18px;border-top:1px solid var(--line)}
.hk-log li:first-child{border-top:0}
.hk-log .i{flex:none;width:16px;height:16px;color:var(--muted)}
.hk-log b{font-size:14px}
.hk-log small{font-size:12.5px;color:var(--muted)}
.hk-code{display:flex;align-items:center;gap:8px;padding:8px 8px 8px 14px;border-radius:12px;background:var(--surface-2)}
.hk-code code{flex:1;min-width:0;font:13px/1.5 var(--mono);color:var(--fg);overflow-wrap:anywhere;user-select:all}
.hk-code .btn{flex:none}
.hk-box h4{margin:18px 0 8px;font-size:13px;font-weight:600;color:var(--text-2,var(--fg))}
.hk-box>.ui-fld:last-child{margin-bottom:0}
.hk-part{display:flex;gap:8px}
.hk-part .ui-input{flex:1;min-width:0}
.hk-part .btn{flex:none}
.hk-part [aria-invalid=true]{border-color:var(--danger)}
.hk-bad{font-size:12.5px;line-height:1.45;color:var(--danger)}
.hk-bad[hidden],[data-pick][hidden]{display:none}
.hk-form .ui-help a{color:var(--fg);font-weight:550}
.hk-form [data-step][hidden],.hk-form .cn-tile[hidden],#hkForm[hidden],#hkAll[hidden]{display:none}
.hk-form .cn-tile .hk-i{border:1px solid var(--line-strong);border-radius:9px;background:var(--surface-1)}
.hk-form .cn-tile .tx{display:block}
.hk-form .cn-tile small{white-space:normal}
.hk-part-of{margin:26px 0 0}
.hk-part-of h4{display:flex;align-items:center;gap:10px;margin:0 0 12px;font-size:15px;font-weight:600;color:var(--fg)}
.hk-part-of h4:has(+p){margin-bottom:4px}
.hk-part-of>p{margin:0 0 14px;font-size:13px;line-height:1.55;color:var(--muted)}
.hk-part-of>p[hidden]{display:none}
.hk-part-of>p a{display:inline-flex;align-items:center;gap:5px;color:var(--text-2);text-underline-offset:3px}
.hk-part-of>p a .i{width:14px;height:14px}
[dir=rtl] .hk-part-of>p a .i{transform:scaleX(-1)}
.hk-form .cn-step{padding-bottom:26px!important}
#view-webhooks:has(#hkForm:not([hidden])){padding:24px 24px 64px}
@media (max-width:760px){#view-webhooks:has(#hkForm:not([hidden])){padding:16px 16px 0}}
.an-sum dd{white-space:normal!important;overflow-wrap:anywhere}
.hk-final{display:grid;gap:7px;margin:0 0 16px;padding:13px 14px;border-radius:12px;background:var(--surface-2)}
.hk-final[hidden]{display:none}
.hk-final .ui-lbl{font-size:12.5px;font-weight:600;color:var(--text-2)}
.hk-final code{font:13px/1.65 var(--mono);color:var(--muted);overflow-wrap:anywhere}
.hk-final mark{background:none;color:var(--fg);font-weight:600}
.hk-final mark.gap{padding:1px 7px;border:1px dashed var(--line-strong);border-radius:6px;font:500 12px/1.4 var(--font,inherit);color:var(--muted)}
.hk-final mark.bad{color:var(--danger)}
.hk-saved{display:flex;align-items:center;gap:14px;margin:0 0 16px}
.hk-saved .mp-t{flex:1;min-width:0}
.hk-cert{margin:0 0 18px}
.hk-cert[hidden]{display:none}
.hk-auth{margin-top:4px;padding-top:14px;border-top:1px solid var(--line)}
.hk-auth summary small{margin-inline-start:auto;font-size:12.5px;color:var(--muted)}
.hk-auth[open] summary{margin-bottom:14px}
@media (max-width:560px){.hk-auth summary small{display:none}}
.hk-auth>.ui-fld:last-child{margin-bottom:0}
.hk-hd{display:grid;grid-template-columns:minmax(0,2fr) minmax(0,3fr) 40px;gap:8px;margin:0 0 8px;align-items:center}
.hk-hd .cc-ibtn{width:40px;height:40px}
.hk-addh{align-self:flex-start}
.hk-drop{display:flex;align-items:center;gap:8px;font-weight:400!important;font-size:13px!important}
.hk-cats{margin:0;padding:0;list-style:none;border:1px solid var(--line);border-radius:12px;overflow:hidden}
.hk-c+.hk-c{border-top:1px solid var(--line)}
.hk-ch{display:flex;align-items:center;padding-inline-start:14px}
.hk-cb{flex:1;display:flex;align-items:center;gap:12px;min-width:0;padding:13px 14px;border:0;background:none;font:inherit;text-align:start;color:var(--fg);cursor:pointer}
.hk-cb:focus-visible{outline:2px solid var(--accent);outline-offset:-3px}
.hk-ch:hover{background:var(--hover)}
.hk-cb b{font-size:14px;font-weight:560}
.hk-cb small{margin-inline-start:auto;font-size:12.5px;color:var(--muted);font-variant-numeric:tabular-nums}
.hk-cb .i{flex:none;width:17px;height:17px;color:var(--muted)}
.hk-chev{flex:none;width:15px;height:15px;color:var(--muted);transition:transform .18s ease}
[dir=rtl] .hk-chev{transform:scaleX(-1)}
[aria-expanded=true]>.hk-chev,details[open]>summary>.hk-chev{transform:rotate(90deg)}
.hk-c>ul{margin:0;padding:2px 0 10px;list-style:none;border-top:1px solid var(--line)}
.hk-c>ul[hidden]{display:none}
.hk-c>ul label{display:flex;align-items:center;gap:12px;padding:9px 14px 9px 46px;font-size:13.5px;line-height:1.45;color:var(--fg);cursor:pointer}
.hk-c>ul label:hover{background:var(--hover)}
.hk-c>ul input{flex:none;width:17px;height:17px;margin:0;accent-color:var(--accent)}
.hk-ags{margin-top:10px}
.hk-ags .bp>li>label{grid-template-columns:20px 28px minmax(0,1fr);align-items:center}
.hk-fold{display:flex;align-items:center;flex-wrap:wrap;gap:8px}
.hk-fold>span{display:contents}
.hk-fold small{font-size:13.5px;color:var(--muted);margin-inline-end:auto}
.hk-f{display:inline-flex;align-items:center;gap:8px;min-height:34px;padding:0 6px 0 11px;border:1px solid var(--line-strong);border-radius:10px;font-size:13px}
.hk-f .i{width:15px;height:15px;color:var(--muted)}
.hk-f b{font-weight:550;overflow-wrap:anywhere}
.hk-f button{display:grid;place-items:center;width:26px;height:26px;border:0;border-radius:7px;background:none;cursor:pointer}
.hk-f button:hover{background:var(--hover)}
.hk-in{padding:0 14px 14px 46px}
.hk-in[hidden]{display:none}
.hk-box code{font:12.5px/1.4 var(--mono);overflow-wrap:anywhere}
.hk-auth summary,.hk-json summary{display:flex;align-items:center;gap:8px;list-style:none;cursor:pointer;font-size:14px;color:var(--fg)}
.hk-auth summary::-webkit-details-marker,.hk-json summary::-webkit-details-marker{display:none}
.hk-phone{display:flex;gap:12px;padding:16px;border:1px solid var(--line);border-radius:16px;background:var(--surface-1)}
.hk-phone>div{min-width:0}
.hk-phone b{font-size:13.5px;font-weight:600;color:var(--fg)}
.hk-phone p{margin:3px 0 0;font-size:13.5px;line-height:1.5;color:var(--text-2,var(--fg));white-space:pre-wrap;overflow-wrap:anywhere}
.hk-hint{margin:0;padding:22px 16px;border:1px dashed var(--line-strong);border-radius:14px;font-size:13px;text-align:center;color:var(--muted)}
.hk-json{margin-top:12px}
.hk-json summary{font-size:13px;color:var(--muted)}
.hk-json pre{max-height:420px;margin:10px 0 0;padding:14px;overflow:auto;border-radius:12px;background:var(--surface-2);font:12px/1.55 var(--mono);color:var(--text-2,var(--fg))}
@container (max-width:620px){
  .hk-h{gap:12px;padding:14px 10px 14px 16px}
  /* A name and what it says, one under the other, all in the same two columns. */
  .hk-r dl{grid-template-columns:minmax(0,1fr);gap:9px;padding:14px 16px}
  :is(.hk-r dl>div,.hk-box .mp-facts>span){display:grid;grid-template-columns:112px minmax(0,1fr);gap:12px;align-items:baseline}
  .hk-r dd{margin:0}
  .hk-say{margin-inline:16px}
  .hk-box{padding:18px 16px}
  .hk-box .mp-facts{grid-template-columns:minmax(0,1fr);gap:0;margin:-8px 0 0}
  .hk-box .mp-facts>span{padding:11px 0}
  .hk-box .mp-facts>span+span{border-top:1px solid var(--line)}
  .hk-box .mp-facts small{font-size:13px}
  /* Buttons in halves: what is done often first, then what is done once. */
  .hk-box footer{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));margin-top:8px}
  .hk-key footer{margin-top:16px}
  .hk-box footer .hk-gap{display:none}
  .hk-box footer .btn{order:1;width:100%;height:44px;padding:0 10px;justify-content:center}
  .hk-box footer .btn.ghost{order:2;border:1px solid var(--line-strong)!important}
  .hk-box footer :is([data-test],[data-act],[data-show]){order:0}
  .hk-box footer .btn.primary{border-color:transparent}
  .hk-box footer :is([data-show],[data-del]:only-of-type){grid-column:1/-1}
  .hk-top h2{font-size:22px}
  .hk-top{gap:14px}
  .hk-key .hk-old{flex-wrap:wrap}
}
@media (prefers-reduced-motion:reduce){.hk-chev{transition:none}}
`;

function useWebhookStyles(): void {
  useControlStyles();
  useFormStyles();
  usePartStyles();
  useStyles('cards-css', CARDS_CSS);
  useStyles('rows-css', ROWS_CSS);
  useStepPageStyles();
  useStyles('webhooks-css', CSS);
}

export async function renderWebhooks(): Promise<void> {
  useWebhookStyles();
  const view = $('#view-webhooks');
  view.innerHTML = `<div class="cc" id="hkAll">${systemHeader(
    'webhooks',
    t('Webhooks'),
    t('Memora tells your phone or another app that something happened. Each webhook has a key of its own, and you decide what it is told and what it may say.'),
    `<button type="button" class="btn" id="hkGuide">${icon('book')}<span>${t('Guide')}</span></button><button type="button" class="btn primary" id="hkNew" disabled>${icon('plus')}<span>${t('New webhook')}</span></button>`,
  )}<div id="hkBody" class="hk"><p class="ml-none">${t('Loading…')}</p></div></div><div class="cc an" id="hkForm" hidden></div>`;
  const host = $('#hkBody');
  await (data.loaded ? null : loadAgents().catch(() => undefined));
  if (!host.isConnected) return;
  if (list) paint(host);
  else await load(host);
  if (list && !webhookOpen()) void load(host);
}

// ---------------- for the sidebar ----------------

const watchers: (() => void)[] = [];
let listening = false;

/** `list` is new: the page and the sidebar show it. */
function keep(l: List): void {
  list = l;
  watchers.forEach((fn) => fn());
}

export async function loadWebhooks(): Promise<void> {
  keep(await apiGet<List>(PATH));
}

export function onWebhooks(fn: () => void): void {
  watchers.push(fn);
  if (listening) return;
  listening = true;
  on('automation', (what) => {
    if (what !== 'webhooks') return;
    const host = document.querySelector<HTMLElement>('#hkBody');
    // Steps being filled in are never drawn again under the owner's hands.
    if (host?.offsetParent) void load(host);
    else if (list) void loadWebhooks().catch(() => undefined);
  });
}

/** One row for each webhook in the sidebar. */
export const webhookRows = (): { id: string; name: string; goes: string; state: string; on: boolean; icon: string; href: string }[] => {
  useWebhookStyles();
  return (list?.webhooks ?? []).map((w) => ({ id: w.id, name: w.name, goes: appName(w) || w.host, state: STATE[w.state].text, on: w.state === 'active', icon: appHTML(appOf(w.app, w.host)?.id, 32), href: hrefOf(w.id) }));
};
