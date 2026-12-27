// The page with Mnemo's schedules: saved prompts it runs by itself, each run in a chat of its own.

import { workingHTML } from '../assistant/mascot';
import { apiGet, apiPost } from '../api';
import { on } from '../bus';
import { $, attr, el, esc, useStyles } from '../dom';
import { relTs } from '../format';
import { t, tn } from '../i18n';
import { ts } from '../i18n/server';
import { Modal } from '../modal';
import { toast } from '../toast';
import { scheduleOpen, setSchedule } from '../router';
import { CARDS_CSS, fact } from '../ui/cards';
import { pageTabs, wirePageTabs } from '../ui/page-tabs';
import { ROWS_CSS } from '../ui/rows';
import { switchHTML, systemHeader, useControlStyles, whileVisible } from '../control/ui';
import { hooks } from '../hooks';
import { requestSettingsSection } from '../version';
import { useFormStyles } from '../ui/forms';
import { icon } from '../ui/icons';
import { numberPick } from '../ui/number-pick';
import { createSelect, type SelectOption } from '../ui/select';
import { cadenceWords, myZone, runTime, whenHTML, wireWhen, type Cadence } from '../ui/when';
import * as A from '../assistant/api';
import { parseTokens } from '../assistant/model-settings';
import { SkillMenu } from '../assistant/skill-menu';
import { MNEMO_CSS } from '../assistant/styles';
import { showHistory } from './schedule-history';
import { seekRun, showLog, showNow } from './schedule-log';

type Access = 'read' | 'ask' | 'write';

interface Run {
  id: number;
  session_id: string;
  at: number;
  status: 'running' | 'done' | 'failed' | 'stopped';
  error: string;
  tokens: number;
}

interface Schedule {
  id: string;
  name: string;
  prompt: string;
  model: string;
  access: Access;
  cadence: Cadence;
  max_tokens: number;
  enabled: boolean;
  /** Why Memora switched it off. */
  note: string;
  next_run: number | null;
  runs: Run[];
  running: boolean;
}

interface List {
  schedules: Schedule[];
  /** What `Default model` stands for: the owner's default, else the first pinned one. */
  default_model: string | null;
  max: number;
  tokens: { min: number; max: number; default: number };
  /** How many runs (and their chats) are kept. */
  keeps: number;
}

const PATH = '/api/assistant/schedules';
/** Token limits on offer, beside the model's own and any other number. */
const LIMITS = [50_000, 100_000, 200_000, 500_000, 1_000_000];
let list: List | null = null;
/** The run asked to stop: it ends once the model it waits for lets go. */
let stopping = 0;

const ACCESS: Record<Access, { label: string; hint: string }> = {
  read: { label: t('Can only read'), hint: t('Looks up and sums up notes, boards and tags, and answers in its chat. Nothing changes.') },
  ask: { label: t('Asks first'), hint: t('What it wants to change in notes, boards, tags or folders waits for your approval.') },
  write: { label: t('Can read and change'), hint: t('Changes notes, boards, tags and folders without asking. Something it reads could mislead it, so keep this for jobs you trust.') },
};

const fail = (e: unknown): void => toast((e as Error).message, 'err');


function lastHTML(r: Run | undefined): string {
  if (!r) return t('None yet');
  if (r.status === 'running') return `<span class="sc-run">${workingHTML()}${t('Running now')}</span>`;
  const when = esc(relTs(r.at));
  return r.status === 'done' ? when : `<i class="mp-warn">${r.status === 'failed' ? t('Failed') : t('Stopped')}</i> ${when}`;
}

const dash = (v: string): string => v || '-';
const nextHTML = (s: Schedule): string => (s.next_run ? esc(runTime(s.next_run)) : t('Not planned'));
const sayOf = (s: Schedule): string => (s.note ? ts(s.note) : s.runs[0]?.status === 'failed' ? ts(s.runs[0].error) : '');
const switchOf = (s: Schedule): string => switchHTML('mnsSch-' + s.id, s.enabled, t('Run {name} on its schedule', { name: s.name }), ' data-on');
/** The address of the History tab, where a schedule's id would be. */
const HISTORY = 'history';
/** The tab a schedule was opened from, for the way back. */
let cameFrom = '';

const pathOf = (id: string): string => `/mnemo/schedules/${encodeURIComponent(id)}`;

/** One schedule of the list: what it is and when it runs, then the facts in columns that line up
 *  from one to the next. All of it opens the schedule. */
function rowHTML(s: Schedule): string {
  const cell = (label: string, v: string): string => `<div><dt>${label}</dt><dd>${v}</dd></div>`;
  const say = sayOf(s);
  return `<li class="sc-r${s.enabled ? '' : ' off'}" data-id="${attr(s.id)}">
    <div class="sc-rh"><a href="${attr(pathOf(s.id))}" data-open><b dir="auto">${esc(s.name)}</b><small>${esc(cadenceWords(s.cadence))}</small></a>${switchOf(s)}</div>
    ${say ? `<p class="sc-say">${icon('alert')}<span>${esc(say)}</span></p>` : ''}
    <div class="sc-rf"><dl>${cell(t('Next'), nextHTML(s))}${cell(t('Last'), lastHTML(s.runs[0]))}${cell(t('Access'), ACCESS[s.access].label)}</dl><button type="button" class="btn sm sc-see" data-results${s.runs.length ? '' : ' disabled'}>${t('See results')}</button></div></li>`;
}

/** What a model holds, in tokens: the limit of a schedule that goes with its model. */
function holds(st: A.MnemoState, model: string): string {
  const m = st.models.find((x) => A.modelKey(x) === (model || list?.default_model));
  return m?.limits ? A.fmtTokens(m.limits.context) : '';
}

function limitHTML(s: Schedule, st: A.MnemoState): string {
  if (s.max_tokens) return t('{n} tokens', { n: A.fmtTokens(s.max_tokens) });
  const n = holds(st, s.model);
  return n ? `${t('{n} tokens', { n })}<em>${t('Same as the model')}</em>` : t('Same as the model');
}

function modelHTML(s: Schedule, st: A.MnemoState): string {
  if (s.model) return esc(A.modelLabel(st, s.model));
  const def = list?.default_model;
  return def ? `${esc(A.modelLabel(st, def))}<em>${t('Default model')}</em>` : `<i class="mp-warn">${t('Choose a model')}</i>`;
}

/** Everything about one schedule: what it does, how it goes and what came of it. */
function pageHTML(s: Schedule, st: A.MnemoState): string {
  const last = s.runs[0];
  const ended = s.runs.find((r) => r.status !== 'running');
  const say = sayOf(s);
  return `<a class="ml-back" href="/mnemo/schedules" data-back>${icon('chev-left')}${t('Schedules')}</a>
    <header class="sc-h"><div><h1 dir="auto">${esc(s.name)}</h1><p>${esc(cadenceWords(s.cadence))}</p></div>${switchOf(s)}</header>
    ${say ? `<p class="sc-say">${icon('alert')}<span>${esc(say)}</span></p>` : ''}
    <div class="sc-box"><div class="mp-facts sc-f">${fact(t('Next'), nextHTML(s))}${fact(t('Last'), lastHTML(last))}${fact(t('Used last time'), dash(ended?.tokens ? t('{n} tokens', { n: A.fmtTokens(ended.tokens) }) : ''))}${fact(t('Access'), ACCESS[s.access].label)}${fact(t('Model'), modelHTML(s, st))}${fact(t('Token limit'), limitHTML(s, st))}</div>
      <footer><button type="button" class="btn" data-edit>${t('Edit')}</button><button type="button" class="btn ghost" data-del>${t('Delete')}</button></footer></div>
    <h2>${t('What it should do')}</h2><div class="sc-ask"><p dir="auto">${esc(s.prompt)}</p>${
      s.running
        ? `<button type="button" class="btn" data-stop${stopping === last?.id ? ' disabled' : ''}>${icon('stop')}<span>${stopping === last?.id ? t('Stopping…') : t('Stop')}</span></button>`
        : `<button type="button" class="btn primary" data-run>${icon('send')}<span>${t('Run now')}</span></button>`
    }</div>
    <div data-now></div>
    <div data-log></div>`;
}

function paint(host: HTMLElement, st: A.MnemoState): void {
  if (!list) return;
  const one = list.schedules.find((s) => s.id === scheduleOpen());
  $('#view-schedules').querySelector<HTMLElement>('.sys-head')!.hidden = !!one;
  host.classList.toggle('ml-page', !!one);
  const add = $('#scNew') as HTMLButtonElement;
  add.disabled = !st.ready || list.schedules.length >= list.max;
  add.onclick = () => dialog(host, st);
  const save = async (run: () => Promise<unknown>): Promise<void> => {
    try {
      await run();
    } catch (e) {
      fail(e);
    }
    await load(host, st);
  };
  /** A plain click stays in the app; the other ones open a tab as on any link. */
  const link = (a: HTMLElement | null, id: string): void => {
    if (a)
      a.onclick = (e) => {
        if (e.metaKey || e.ctrlKey || e.shiftKey) return;
        e.preventDefault();
        setSchedule(id);
      };
  };
  const wire = (box: HTMLElement, s: Schedule): void => {
    box.querySelector<HTMLElement>('[data-on]')!.onclick = () => void save(() => apiPost(PATH, { id: s.id, enabled: !s.enabled }));
  };
  if (one) {
    host.innerHTML = pageHTML(one, st);
    wire(host, one);
    const past = one.runs.filter((r) => r.status !== 'running');
    const now = one.runs.find((r) => r.status === 'running');
    if (now) showNow(host.querySelector<HTMLElement>('[data-now]')!, now, one.max_tokens);
    if (past.length || !now) showLog(host.querySelector<HTMLElement>('[data-log]')!, one.id, past.map((r) => r.at), keepsText(list), one.max_tokens);
    link(host.querySelector('[data-back]'), cameFrom);
    const go = host.querySelector<HTMLButtonElement>('[data-run],[data-stop]')!;
    go.onclick = () => {
      go.disabled = true;
      // The run going on is a reply like any other: it stops the same way.
      void save(async () => {
        if (!one.running || !now) return apiPost(`${PATH}/${one.id}/run`);
        await A.stopChat(now.session_id);
        stopping = now.id;
      });
    };
    host.querySelector<HTMLElement>('[data-edit]')!.onclick = () => dialog(host, st, one);
    host.querySelector<HTMLElement>('[data-del]')!.onclick = () =>
      Modal.confirm(t('Delete {name}?', { name: one.name }), t('It stops running, and what it did goes with it.'), t('Delete'), async () => {
        Modal.close();
        await save(async () => {
          await apiPost(`${PATH}/${one.id}/delete`);
          setSchedule('');
        });
      });
    return;
  }
  const past = scheduleOpen() === HISTORY;
  cameFrom = past ? HISTORY : '';
  const tabs = pageTabs(
    t('Schedules'),
    [
      ['list', t('Schedules')],
      [HISTORY, t('History')],
    ],
    past ? HISTORY : 'list',
  );
  if (past) {
    host.innerHTML = `${tabs}<div></div>`;
    showHistory(host.lastElementChild as HTMLElement, list.schedules, keepsText(list), pathOf, (id, run) => {
      seekRun(id, run);
      setSchedule(id);
    });
    wirePageTabs(host, () => setSchedule(''));
    return;
  }
  host.innerHTML = `${tabs}${st.ready ? '' : `<p class="ml-none sc-off">${t('No provider yet. Add one to start chatting with {mnemo}.', { mnemo: A.MNEMO })}<button type="button" class="btn" data-setup>${t('Add provider')}</button></p>`}${
    list.schedules.length ? `<ul class="sc-l">${list.schedules.map(rowHTML).join('')}</ul>` : st.ready ? `<p class="ml-none">${t('No schedule yet. Try a summary of what changed last week, every Monday morning.')}</p>` : ''
  }`;
  const setup = host.querySelector<HTMLElement>('[data-setup]');
  if (setup)
    setup.onclick = () => {
      requestSettingsSection('stMnemo');
      hooks.go('settings');
    };
  wirePageTabs(host, () => setSchedule(HISTORY));
  host.querySelectorAll<HTMLElement>('[data-id]').forEach((row) => {
    const s = list!.schedules.find((x) => x.id === row.dataset.id)!;
    wire(row, s);
    link(row.querySelector('[data-open]'), s.id);
    row.querySelector<HTMLElement>('[data-results]')!.onclick = () => {
      seekRun(s.id);
      setSchedule(s.id);
    };
  });
}

const keepsText = (l: List | null): string =>
  tn(l?.keeps || 30, 'The last {n} run is kept.', 'The last {n} runs are kept.');

function modelOptions(st: A.MnemoState, keep: string): SelectOption[] {
  const all = A.usableModels(st).map((m) => ({ value: A.modelKey(m), label: m.label || m.model_id, hint: A.providerLabel(st, m.provider_id) }));
  if (keep && !all.some((o) => o.value === keep)) all.unshift({ value: keep, label: A.modelLabel(st, keep), hint: t('Not in your models') });
  // Without a default or pinned model there is nothing for it to stand for: the owner picks one.
  const def = list?.default_model;
  return def ? [{ value: '', label: t('Default model'), hint: A.modelLabel(st, def) }, ...all] : all;
}

function dialog(host: HTMLElement, st: A.MnemoState, s?: Schedule): void {
  const body = el('form', 'mp-form');
  body.setAttribute('novalidate', '');
  body.setAttribute('autocomplete', 'off');
  body.innerHTML = `<div class="ui-fld"><label for="scN">${t('Name')}</label><input id="scN" class="ui-input" type="text" maxlength="60" value="${attr(s?.name || '')}" placeholder="${t('e.g. Weekly summary')}"></div>
    <div class="ui-fld"><label for="scP">${t('What it should do')}</label><div class="sc-pt"><textarea id="scP" class="ui-input" maxlength="8000" placeholder="${t('e.g. Sum up last week, move finished cards to Done, and tag the new notes.')}">${esc(s?.prompt || '')}</textarea></div><span class="ui-help">${t('Nobody answers while it runs, so say everything it needs. Type / to use a skill.')}</span></div>
    <div class="ui-fld"><span class="ui-lbl">${t('When')}</span>${whenHTML(s?.cadence || { every: 'week', days: [1], at: 420, tz: myZone() })}</div>
    <div class="ui-fld"><span class="ui-lbl">${t('What it may do')}</span><div class="wh-seg sc-acc" role="radiogroup" aria-label="${t('What it may do')}">${(Object.keys(ACCESS) as Access[]).map((v) => `<button type="button" role="radio" data-acc="${v}">${ACCESS[v].label}</button>`).join('')}</div><span class="ui-help" data-access-hint></span></div>
    <div class="mp-two"><div class="ui-fld"><span class="ui-lbl">${t('Model')}</span><span data-model></span></div>
      <div class="ui-fld"><span class="ui-lbl">${t('Token limit')}</span><span data-limit></span></div><span class="ui-help sc-lim">${t('A run stops once it has used this many tokens, such as 200k.')}</span></div>`;
  const hint = body.querySelector<HTMLElement>('[data-access-hint]')!;
  let access: Access = s?.access || 'read';
  const choices = Array.from(body.querySelectorAll<HTMLElement>('[data-acc]'));
  const choose = (v: Access): void => {
    access = v;
    choices.forEach((c) => c.setAttribute('aria-checked', String(c.dataset.acc === v)));
    hint.textContent = ACCESS[v].hint;
  };
  choices.forEach((c) => (c.onclick = () => choose(c.dataset.acc as Access)));
  choose(access);
  const options = modelOptions(st, s?.model || '');
  const model = createSelect({ options, value: s?.model || '', label: t('Model'), placeholder: t('Choose a model'), tall: 520, searchable: options.length > 8, minWidth: 240, onChange: () => limit.refresh() });
  body.querySelector('[data-model]')!.replaceWith(model.el);
  // The number of the model follows the model chosen beside it.
  const limit = numberPick({
    label: t('Token limit'),
    value: s ? s.max_tokens : list?.tokens.default || 200_000,
    usual: LIMITS,
    show: A.fmtTokens,
    parse: parseTokens,
    first: () => [{ value: '0', label: t('Same as the model'), hint: holds(st, model.value) }],
  });
  body.querySelector('[data-limit]')!.replaceWith(limit.el);
  const when = wireWhen(body);
  const prompt = body.querySelector<HTMLTextAreaElement>('#scP')!;
  const skills = new SkillMenu(prompt, prompt.parentElement!);
  prompt.addEventListener('input', () => void skills.look());
  prompt.addEventListener('click', () => void skills.look());
  prompt.addEventListener('keydown', (e) => skills.key(e));
  const save = async (): Promise<void> => {
    const cadence = when.read();
    if (!cadence) return;
    if (!options.some((o) => o.value === model.value)) {
      toast(t('Choose a model'), 'warn');
      return;
    }
    const max = limit.read();
    if (max === null || Number.isNaN(max)) {
      toast(t('Type a number of tokens, such as 200k'), 'warn');
      return;
    }
    try {
      list = await apiPost<List>(PATH, {
        ...(s ? { id: s.id } : {}),
        name: body.querySelector<HTMLInputElement>('#scN')!.value.trim(),
        prompt: body.querySelector<HTMLTextAreaElement>('#scP')!.value.trim(),
        access,
        model: model.value,
        cadence,
        max_tokens: max,
      });
      Modal.close();
      toast(t('Saved'), 'ok');
      paint(host, st);
    } catch (e) {
      fail(e);
    }
  };
  body.onsubmit = (e) => {
    e.preventDefault();
    void save();
  };
  Modal.open({
    title: s ? t('Edit {name}', { name: s.name }) : t('Add schedule'),
    sub: A.MNEMO,
    body,
    actions: [
      { label: t('Cancel'), cls: 'ghost', run: () => Modal.close() },
      { label: t('Save'), cls: 'primary', run: save },
    ],
  });
}

async function load(host: HTMLElement, st: A.MnemoState): Promise<void> {
  try {
    list = await apiGet<List>(PATH);
    if (host.isConnected) paint(host, st);
  } catch (e) {
    host.innerHTML = `<p class="ml-none">${esc((e as Error).message)}</p>`;
  }
}

export async function renderSchedules(): Promise<void> {
  useControlStyles();
  useFormStyles();
  useStyles('mnemo-css', MNEMO_CSS);
  useStyles('cards-css', CARDS_CSS);
  useStyles('rows-css', ROWS_CSS);
  useStyles('schedules-css', CSS);
  const view = $('#view-schedules');
  view.innerHTML = `<div class="cc">${systemHeader(
    'schedules',
    t('Schedules'),
    t('Give {mnemo} a job once and it does it by itself, every day, week or month. What it did is kept in the schedule, apart from your chats. It uses tokens every time, whether you look or not.', { mnemo: A.MNEMO }),
    `<button type="button" class="btn primary" id="scNew" disabled>${icon('plus')}<span>${t('Add schedule')}</span></button>`,
  )}<div id="scBody"><p class="ml-none">${t('Loading…')}</p></div></div>`;
  const host = $('#scBody');
  try {
    const st = await A.loadState();
    if (!host.isConnected) return;
    if (list) paint(host, st);
    await load(host, st);
    whileVisible(view, () =>
      on('automation', (what) => {
        if (host.isConnected && what === 'schedules') void load(host, st);
      }),
    );
  } catch (e) {
    host.innerHTML = `<p class="ml-none">${esc((e as Error).message)}</p>`;
  }
}

const CSS = `
.mp-two .sc-lim{grid-column:1/-1;margin-top:-11px;font-size:12px;line-height:1.45;color:var(--muted)}
.mp-form textarea#scP{min-height:76px}
.sc-pt{position:relative;display:grid}
.sc-pt .mn-slash{inset:calc(100% + 6px) 0 auto;max-width:none;max-height:260px}
.mp-form:has(#scP){gap:16px}
#scBody{container-type:inline-size}
.sc-run{display:inline-flex;align-items:center;gap:7px}
.sc-off{display:flex;flex-direction:column;align-items:center;gap:14px;margin-bottom:16px}
#scBody>h2,#scBody>section>h2{margin:32px 0 12px;font-size:17px;font-weight:600;letter-spacing:-.01em;color:var(--fg)}
.sc-l{display:grid;gap:12px;margin:0;padding:0;list-style:none}
.sc-r{position:relative;border:1px solid var(--line);border-radius:14px;background:var(--surface-1);transition:border-color var(--dur-1)}
.sc-r:hover{border-color:var(--line-strong)}
.sc-r:has(a:focus-visible){outline:2px solid var(--accent);outline-offset:2px}
.sc-rh{display:flex;align-items:center;gap:20px;padding:16px 20px}
.sc-rh a{flex:1;min-width:0;text-decoration:none;color:var(--fg)}
.sc-rh a::after{content:"";position:absolute;inset:0;border-radius:14px}
.sc-rh a:focus-visible{outline:none}
.sc-rh b{display:block;font-size:16px;font-weight:600;line-height:1.35;overflow-wrap:anywhere}
.sc-rh small{display:block;margin-top:2px;font-size:13.5px;line-height:1.45;color:var(--muted)}
.sc-r :is(.cc-sw,.sc-see){position:relative;z-index:1;flex:none}
.sc-r .sc-say{margin:-2px 20px 14px;font-size:13px}
.sc-rf{display:flex;align-items:center;gap:24px;padding:13px 20px;border-top:1px solid var(--line)}
.sc-rf dl{flex:1;display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:12px 24px;min-width:0;margin:0}
.sc-rf dt{font-size:12.5px;line-height:1.4;color:var(--muted)}
.sc-rf dd{margin:2px 0 0;font-size:13.5px;font-weight:550;line-height:1.4;font-variant-numeric:tabular-nums;color:var(--fg)}
.sc-r.off :is(.sc-rh a,.sc-rf dl){opacity:.6}
.sc-see{white-space:nowrap}
@media (pointer:coarse){.sc-see{height:40px}}
.sc-h{display:flex;align-items:center;gap:20px;margin:0 0 20px}
.sc-h>div{flex:1;min-width:0}
.sc-h h1{margin:0;font-size:26px;font-weight:650;letter-spacing:-.02em;line-height:1.25;color:var(--fg);overflow-wrap:anywhere}
.sc-h p{margin:5px 0 0;font-size:14px;color:var(--muted)}
.sc-say{display:flex;gap:10px;margin:0 0 16px;font-size:13.5px;line-height:1.5;color:var(--text-2,var(--fg))}
.sc-say .i{flex:none;width:18px;height:18px;margin-top:1px;color:var(--warn,#d97706)}
.sc-box{margin:0;padding:20px;border:1px solid var(--line);border-radius:14px;background:var(--surface-1)}
.sc-box footer{display:flex;flex-wrap:wrap;gap:8px;margin-top:20px;padding-top:16px;border-top:1px solid var(--line)}
.sc-box footer [data-del]{margin-inline-start:auto}
.mp-facts.sc-f{grid-template-columns:repeat(3,minmax(0,1fr));gap:20px 24px}
.sc-f b{white-space:normal;overflow-wrap:anywhere;text-wrap:balance}
.sc-f em{display:block;margin:2px 0 0}
/* The prompt reads as a message to Mnemo, with its send button; the answer runs right under it. */
.sc-ask{display:flex;flex-direction:column;gap:14px;padding:16px 14px 14px 20px;border:1px solid var(--line-strong);border-radius:20px;background:var(--surface-1)}
.sc-ask p{margin:0;padding-inline-end:6px;font-size:14.5px;line-height:1.6;color:var(--fg);white-space:pre-wrap;overflow-wrap:anywhere}
.sc-ask .btn{align-self:flex-end}
.sc-ask .btn .i{width:16px;height:16px}
.sc-keep{margin:12px 4px 0;font-size:13px;color:var(--muted)}
.wh-seg.sc-acc{display:flex}
.wh-seg.sc-acc button{flex:1 1 auto;height:auto;min-height:34px;padding:5px 8px}
@container (max-width:620px){
  .sc-rh{gap:14px;padding:15px 16px}
  .sc-rf{flex-direction:column;align-items:stretch;gap:14px;padding:14px 16px 16px}
  .sc-rf dl{flex:none;grid-template-columns:minmax(0,1fr);gap:9px}
  .sc-rf dl>div{display:flex;align-items:baseline;justify-content:space-between;gap:16px}
  .sc-rf dt{flex:none;font-size:13.5px}
  .sc-rf dd{margin:0;text-align:end}
  .sc-r .sc-say{margin-inline:16px}
  .sc-see{justify-content:center}
}
@media (max-width:760px){.sc-h h1{font-size:23px}.mp-facts.sc-f{grid-template-columns:repeat(2,minmax(0,1fr))}.sc-box{padding:18px 16px}.wh-seg.sc-acc{flex-direction:column}.wh-seg.sc-acc button{min-height:42px;padding-inline:12px;text-align:start}}
`;
