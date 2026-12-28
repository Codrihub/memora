// Settings, Mnemo, in tabs: providers and models (settings-models.ts), which model does what, how
// Mnemo works, what it knows about the owner, the tools it may use, and the tokens it spent.

import { attr, esc, useStyles } from '../dom';
import { MNEMO_ID, sourcesHelp, wireSourceSwitch } from '../control/source-rules';
import { switchHTML } from '../control/ui';
import { relTs } from '../format';
import { hooks } from '../hooks';
import { toast } from '../toast';
import { icon } from '../ui/icons';
import { foldTabs } from '../ui/tab-fold';
import { t, tn } from '../i18n';
import { createSelect, type Select, type SelectOption } from '../ui/select';
import { useFormStyles } from '../ui/forms';
import { CARDS_CSS } from '../ui/cards';
import * as A from './api';
import { permMode, permOptions } from './modes';
import { sendToMnemo } from './launcher';
import { MODELS_CSS, modelsCard, providersCard, wireModels } from './settings-models';
import { markHTML, MNEMO_CSS } from './styles';
import { textSizeHTML, wireTextSize } from './textsize';
import { forgetUsage, usageCard, wireUsage } from './usage';

/** Tools that change notes (the rest only read). */
const WRITE_TOOLS = new Set([
  'create_memory', 'save_memory', 'patch_memory', 'move_memory', 'rename_memory', 'add_tags', 'remove_tags', 'set_tags', 'rename_tag',
  'merge_tag', 'create_folder', 'rename_folder', 'move_folder', 'set_folder_meta', 'restore_memory', 'soft_delete', 'restore_trash',
  'batch_create', 'duplicate_memory', 'merge_memory', 'template_create', 'pin', 'unpin', 'mark_seen',
  'kanban_add_card', 'kanban_move_card', 'kanban_update_card', 'kanban_card', 'kanban_lane', 'kanban_board', 'kanban_embed',
]);

let defaultSel: Select | null = null;
let fbSel: Select | null = null;
let subSel: Select | null = null;
let permSel: Select | null = null;
/** The selects of the jobs card (closed before each repaint). */
let jobSels: Select[] = [];
/** What Mnemo knows about the owner (loaded once per visit). */
let mem: { items: A.OwnerMemory[]; learn: boolean } | null = null;
let memErr = '';
let memEditing = '';
/** The section body; `wireMnemo` fills it. */
export function mnemoSectionHTML(): string {
  return `<div id="sMnemo" class="mns"><div class="st-card"><div class="st-row"><span class="st-note">${t('Loading {mnemo}…', { mnemo: A.MNEMO })}</span></div></div></div>`;
}

export async function wireMnemo(host: HTMLElement): Promise<void> {
  useStyles('mnemo-css', MNEMO_CSS);
  useStyles('cards-css', CARDS_CSS);
  useStyles('mnemo-settings-css', CSS + MODELS_CSS);
  useFormStyles();
  const box = host.querySelector<HTMLElement>('#sMnemo');
  if (!box) return;
  mem = null;
  memErr = '';
  memEditing = '';
  forgetUsage();
  try {
    const s = await A.loadState(true);
    if (!host.contains(box)) return;
    // Opened from a notice's button or from a chat: the tab it is about.
    const part = A.takeSettingsPart();
    if (part) tab = part === 'memory' ? 'about' : 'jobs';
    paint(box, s);
  } catch (e) {
    box.innerHTML = `<div class="st-card"><div class="st-row"><span class="st-note">${t('Could not load {mnemo}: {error}', { mnemo: A.MNEMO, error: esc((e as Error).message) })}</span></div></div>`;
    return;
  }
  void loadMem(box);
  const off = A.onState((s) => {
    if (!document.body.contains(box)) {
      off();
      return;
    }
    paint(box, s);
  });
}

type Tab = 'models' | 'jobs' | 'behaviour' | 'about' | 'tools' | 'usage';

const TABS: { id: Tab; label: string; icon: string }[] = [
  { id: 'models', label: t('Models'), icon: 'cube' },
  { id: 'jobs', label: t('Jobs'), icon: 'routine' },
  { id: 'behaviour', label: t('Behaviour'), icon: 'sliders' },
  { id: 'about', label: t('About you'), icon: 'user' },
  { id: 'tools', label: t('Tools'), icon: 'tools' },
  { id: 'usage', label: t('Token use'), icon: 'activity' },
];

/** Kept while the app is open, so coming back to Settings lands where you were. */
let tab: Tab = 'models';

function tabsHTML(): string {
  return `<div class="mns-tabs" role="tablist" aria-label="${A.MNEMO}">${TABS.map(
    (x) => `<button type="button" role="tab" data-mtab="${x.id}" aria-selected="${x.id === tab}" tabindex="${x.id === tab ? 0 : -1}">${x.label}</button>`,
  ).join('')}</div>`;
}

function panelHTML(s: A.MnemoState): string {
  switch (tab) {
    case 'models':
      return providersCard(s) + modelsCard(s);
    case 'jobs':
      return fallbackCard(s) + subsCard(s) + jobsCard();
    case 'behaviour':
      return behaviourCard(s);
    case 'about':
      return memoryCard(s);
    case 'tools':
      return toolsCard(s);
    case 'usage':
      return usageCard();
  }
}

function wireTabs(box: HTMLElement, s: A.MnemoState): void {
  const bar = box.querySelector<HTMLElement>('.mns-tabs')!;
  const tabs = [...bar.querySelectorAll<HTMLButtonElement>('[data-mtab]')];
  foldTabs(
    bar,
    TABS.map((x) => x.icon),
  );
  const go = (b: HTMLButtonElement): void => {
    tab = b.dataset.mtab as Tab;
    paint(box, A.mnemoState() ?? s);
    const on = box.querySelector<HTMLElement>(`[data-mtab=${tab}]`);
    (on?.offsetParent ? on : box.querySelector<HTMLElement>('.tabf-b'))?.focus({ preventScroll: true });
  };
  tabs.forEach((b, i) => {
    b.onclick = () => go(b);
    b.onkeydown = (e) => {
      const step = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
      if (!step) return;
      e.preventDefault();
      const rtl = getComputedStyle(bar).direction === 'rtl';
      go(tabs[(i + (rtl ? -step : step) + tabs.length) % tabs.length]);
    };
  });
}

function paint(box: HTMLElement, s: A.MnemoState): void {
  const active = document.activeElement as HTMLInputElement | null;
  const focusedId = active?.id;
  const sel = active && 'selectionStart' in active && box.contains(active) ? [active.selectionStart, active.selectionEnd] : null;
  defaultSel?.close();
  jobSels.forEach((x) => x.close());
  jobSels = [];
  box.innerHTML = `${s.ready ? '' : introCard(s)}${tabsHTML()}<div class="mns-tab" role="tabpanel" aria-label="${attr(TABS.find((x) => x.id === tab)!.label)}">${panelHTML(s)}</div>`;
  if (focusedId) {
    const again = box.querySelector<HTMLInputElement>('#' + window.CSS.escape(focusedId));
    again?.focus();
    if (again && sel && sel[0] !== null && typeof again.setSelectionRange === 'function') {
      try {
        again.setSelectionRange(sel[0], sel[1]);
      } catch {
        /* not a text field */
      }
    }
  }
  wireTabs(box, s);
  if (tab === 'models') wireModels(box, s, repaint);
  wire(box, s);
  wireJobs(box, s);
  wireMem(box);
  wireTools(box);
  wireUsage(box, (cost) => {
    const at = box.querySelector<HTMLElement>('#mnsToolCost');
    if (at) at.textContent = t('About {short} tokens per request instead of {all}.', { short: A.fmtTokens(cost.on_demand), all: A.fmtTokens(cost.all) });
  });
}

/** The Tools card: pick Mnemo or sub-agents, tap tools on or off. */
function wireTools(box: HTMLElement): void {
  const card = box.querySelector<HTMLElement>('#mnsTools');
  if (!card) return;
  const demand = card.querySelector<HTMLButtonElement>('#mnsDemand');
  if (demand)
    demand.onclick = () => {
      const on = demand.getAttribute('aria-checked') !== 'true';
      demand.setAttribute('aria-checked', String(on));
      A.savePrefs({ tools_on_demand: on }).then(
        () => toast(t('Saved'), 'ok'),
        (e) => {
          demand.setAttribute('aria-checked', String(!on));
          fail(e);
        },
      );
    };
  card.querySelectorAll<HTMLElement>('[data-tfor]').forEach((b) => {
    b.onclick = () => {
      toolsFor = b.dataset.tfor as 'main' | 'sub';
      const s = A.mnemoState();
      if (s) paint(box, s);
    };
  });
  card.querySelectorAll<HTMLButtonElement>('[data-tool]').forEach((b) => {
    b.onclick = () => {
      const s = A.mnemoState();
      if (!s) return;
      const key = toolsFor === 'main' ? 'tools_off_main' : 'tools_off_sub';
      const off = new Set(s.prefs[key] || []);
      const name = b.dataset.tool!;
      const on = off.has(name);
      if (on) off.delete(name);
      else off.add(name);
      b.setAttribute('aria-pressed', String(on));
      A.savePrefs({ [key]: [...off] }).then(
        () => toast(on ? t('{tool}: on for {who}', { tool: name, who: toolsFor === 'main' ? A.MNEMO : t('sub-agents') }) : t('{tool}: off for {who}', { tool: name, who: toolsFor === 'main' ? A.MNEMO : t('sub-agents') }), 'ok'),
        (e) => {
          b.setAttribute('aria-pressed', String(!on));
          fail(e);
        },
      );
    };
  });
}

// ---- models for each job, and sub-agents ----

const ROLES: { role: keyof A.Roles; label: string; hint: string }[] = [
  { role: 'vision', label: t('Reads images'), hint: t('{mnemo} hands pictures to this model when the chat model cannot see.', { mnemo: A.MNEMO }) },
  { role: 'image', label: t('Makes images'), hint: t('{mnemo} asks this model when you want a picture made.', { mnemo: A.MNEMO }) },
  { role: 'tts', label: t('Reads aloud'), hint: t('Reads replies aloud when you tap Listen, in the voice beside it.') },
  { role: 'stt', label: t('Listens'), hint: t('Turns what you say into text: the mic button in the chat.') },
];

function jobsCard(): string {
  const roles = ROLES.map(
    (r) => `<div class="st-row"><div class="st-l"><b>${r.label}</b><small>${r.hint}</small></div><div class="st-c"><div class="mns-job"><span data-role="${r.role}"></span>${
      r.role === 'tts' ? '<span data-voice></span>' : ''
    }</div></div></div>`,
  ).join('');
  return `<div class="st-card mns-jobs" id="mnsJobs"><div class="st-ch"><h3>${t('Models for each job')}</h3><p>${t('Things the chat model may not do itself. Pick None to leave a job off. Saved at once.')}</p></div>
    ${roles}
  </div>`;
}

/** The word for the chat's own model in the owner's order for sub-agents. */
const PARENT = 'parent';
const subOrder = (s: A.MnemoState): string[] => (s.prefs.sub_order?.length ? s.prefs.sub_order.slice() : [PARENT]);

/** Which models sub-agents run on, one after the other, and whether they ask first. */
function subsCard(s: A.MnemoState): string {
  return `<div class="st-card" id="mnsSubs"><div class="st-ch mns-ch"><div><h3>${t('Sub-agents')}</h3><p>${t(
    'They run on the first model here; the next takes over only when the one before does not answer. When none is left, the sub-agent stops, spends nothing more and waits in Needs you until you pick a model. Saved at once.',
  )}</p></div><span id="mnsSubAdd" class="mns-fb-add"></span></div><div class="mns-fb">${orderRows(s, subOrder(s), 'sub')}</div>
    <div class="st-row sw"><div class="st-l"><b>${t('Ask before sub-agents run')}</b><small>${t('They use tokens of their own, so {mnemo} says who would run and roughly what it costs. Full auto starts up to three without asking.', { mnemo: A.MNEMO })}</small></div><div class="st-c end">${switchHTML(
      'mnsSubAsk',
      s.prefs.confirm_subagents ?? true,
      t('Ask before sub-agents run'),
    )}</div></div></div>`;
}

function modelOptions(s: A.MnemoState, keep: string): SelectOption[] {
  const list = A.usableModels(s);
  const opts = list.map((m) => ({
    value: A.modelKey(m),
    label: m.label || m.model_id,
    hint: A.providerLabel(s, m.provider_id),
    group: m.pinned ? t('Pinned') : A.providerLabel(s, m.provider_id),
  }));
  if (keep && !list.some((m) => A.modelKey(m) === keep)) opts.unshift({ value: keep, label: A.modelLabel(s, keep), hint: t('Not in your models'), group: t('Set before') });
  return opts;
}

function wireJobs(box: HTMLElement, s: A.MnemoState): void {
  const card = box.querySelector<HTMLElement>('#mnsJobs');
  if (!card) return;
  const roles: A.Roles = { ...(s.prefs.roles || {}) };
  card.querySelectorAll<HTMLElement>('[data-role]').forEach((slot) => {
    const role = slot.dataset.role as keyof A.Roles;
    const cur = roles[role] || '';
    const opts = modelOptions(s, cur);
    const sel = createSelect({
      options: [{ value: '', label: t('None'), hint: t('This job stays off') }, ...opts],
      value: cur,
      label: ROLES.find((r) => r.role === role)?.label || role,
      searchable: opts.length > 7,
      minWidth: 260,
      onChange: (v) => {
        const next: A.Roles = { ...(A.mnemoState()?.prefs.roles || roles), [role]: v };
        void A.savePrefs({ roles: next }).catch(fail);
      },
    });
    jobSels.push(sel);
    slot.append(sel.el);
  });
  const vslot = card.querySelector<HTMLElement>('[data-voice]');
  if (vslot) {
    const voice = s.prefs.voice || 'alloy';
    const vs = createSelect({
      options: A.VOICES.map((v) => ({ value: v, label: v.charAt(0).toUpperCase() + v.slice(1) })),
      value: A.VOICES.includes(voice) ? voice : 'alloy',
      label: t('Voice'),
      className: 'mns-voice',
      disabled: !roles.tts,
      minWidth: 160,
      onChange: (v) => void A.savePrefs({ voice: v }).catch(fail),
    });
    jobSels.push(vs);
    vslot.append(vs.el);
  }

  const ask = box.querySelector<HTMLElement>('#mnsSubAsk');
  if (ask)
    ask.onclick = () => {
      const on = ask.getAttribute('aria-checked') !== 'true';
      ask.setAttribute('aria-checked', String(on));
      A.savePrefs({ confirm_subagents: on }).then(
        () => toast(on ? t('{mnemo} asks before sub-agents run', { mnemo: A.MNEMO }) : t('Sub-agents run without asking'), 'ok'),
        (e) => {
          ask.setAttribute('aria-checked', String(!on));
          fail(e);
        },
      );
    };
}

// ---- what Mnemo knows about the owner ----

async function loadMem(box: HTMLElement): Promise<void> {
  try {
    mem = await A.listOwnerMemory();
    memErr = '';
  } catch (e) {
    memErr = (e as Error).message;
  }
  if (!document.body.contains(box)) return;
  paintMem(box);
}

function paintMem(box: HTMLElement): void {
  const s = A.mnemoState();
  const card = box.querySelector<HTMLElement>('#mnsMem');
  if (!s || !card) return;
  card.outerHTML = memoryCard(s);
  wireMem(box);
}

function memItem(m: A.OwnerMemory): string {
  const by = m.by === 'owner' ? t('added by you') : t('learned');
  const body =
    memEditing === m.id
      ? `<input class="ui-input mns-mi-in" id="mnsMemEdit" type="text" maxlength="500" value="${attr(m.text)}" aria-label="${t('Edit')}">`
      : `<span class="mns-mi-t" role="button" tabindex="0" data-medit title="${t('Click to edit')}">${esc(m.text)}</span>`;
  return `<li class="mns-mi" data-mid="${attr(m.id)}"><span class="mns-mi-b">${body}<small><span class="mns-mi-by${m.by === 'owner' ? ' own' : ''}">${by}</span> · <time title="${attr(
    new Date(m.at * 1000).toLocaleString(),
  )}">${esc(relTs(m.at))}</time></small></span><button type="button" class="mn-ibtn" data-mdel title="${t('Delete')}" aria-label="${t('Delete')}">${icon('trash')}</button></li>`;
}

function memoryCard(s: A.MnemoState): string {
  const learn = s.prefs.learn_me ?? mem?.learn ?? true;
  const items = mem?.items || [];
  const list = [...items].sort((a, b) => b.at - a.at);
  const groups = list.length ? `<ul class="mns-ml">${list.map(memItem).join('')}</ul>` : '';
  const listHTML = memErr
    ? `<p class="mns-none">${t('Could not load: {error}', { error: esc(memErr) })}</p>`
    : !mem
      ? `<p class="mns-none">${t('Loading…')}</p>`
      : groups || `<p class="mns-none">${t('{mnemo} knows nothing about you yet.', { mnemo: A.MNEMO })}</p>`;
  return `<div class="st-card" id="mnsMem"><div class="st-ch"><h3>${t('What {mnemo} knows about you', { mnemo: A.MNEMO })}</h3><p>${t("{mnemo}'s own notes on how to talk to you, read in every chat. Click one to change it.", { mnemo: A.MNEMO })}</p></div>
    <div class="st-row sw"><div class="st-l"><b>${t('Let {mnemo} learn about me', { mnemo: A.MNEMO })}</b><small>${t('On: {mnemo} notes what it picks up in chats. Off: only what you add here. Saved at once.', { mnemo: A.MNEMO })}</small></div><div class="st-c end">${switchHTML(
      'mnsLearn',
      learn,
      t('Let {mnemo} learn about me', { mnemo: A.MNEMO }),
    )}</div></div>
    <div class="mns-mem">${listHTML}</div>
    <form class="mns-mem-add" id="mnsMemAdd" autocomplete="off"><textarea class="ui-input" id="mnsMemNew" name="text" rows="2" maxlength="4000" placeholder="${t('Something {mnemo} should know. One per line to add several.', { mnemo: A.MNEMO })}" aria-label="${t('Something {mnemo} should know', { mnemo: A.MNEMO })}"></textarea>
      <div class="mns-mem-bar"><button type="button" class="btn ghost sm" id="mnsDescribe" title="${t('{mnemo} reads your vault in a new chat and keeps what it learns here.', { mnemo: A.MNEMO })}">${icon('sparkle')}<span>${t('Describe me from my notes')}</span></button><span class="mns-grow"></span><button type="submit" class="btn primary sm">${icon(
        'plus',
      )}<span>${t('Add')}</span></button></div>
      <small class="mns-mem-hint">${t('{mnemo} reads your vault in a new chat and keeps what it learns here.', { mnemo: A.MNEMO })}</small></form>
  </div>`;
}

function wireMem(box: HTMLElement): void {
  const card = box.querySelector<HTMLElement>('#mnsMem');
  if (!card) return;
  const sw = card.querySelector<HTMLElement>('#mnsLearn')!;
  sw.onclick = () => {
    const on = sw.getAttribute('aria-checked') !== 'true';
    sw.setAttribute('aria-checked', String(on));
    if (mem) mem.learn = on;
    A.savePrefs({ learn_me: on }).then(
      () => toast(on ? t('{mnemo} may learn about you', { mnemo: A.MNEMO }) : t('{mnemo} keeps only what you add', { mnemo: A.MNEMO }), 'ok'),
      (e) => {
        sw.setAttribute('aria-checked', String(!on));
        fail(e);
      },
    );
  };
  card.querySelector<HTMLButtonElement>('#mnsDescribe')!.onclick = () => sendToMnemo(A.describeMe());
  const form = card.querySelector<HTMLFormElement>('#mnsMemAdd')!;
  const input = form.querySelector<HTMLTextAreaElement>('#mnsMemNew')!;
  // Enter adds; Shift+Enter starts another line (each line is its own note).
  input.onkeydown = (e) => {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      form.requestSubmit();
    }
  };
  form.onsubmit = async (e) => {
    e.preventDefault();
    const lines = input.value
      .split(/\n+/)
      .map((x) => x.trim())
      .filter(Boolean);
    if (!lines.length) return input.focus();
    for (const text of lines) {
      try {
        const r = await A.addOwnerMemory(text);
        if (mem) mem.items.push(r.item);
        else mem = { items: [r.item], learn: true };
      } catch (err) {
        fail(err);
      }
    }
    paintMem(box);
    box.querySelector<HTMLTextAreaElement>('#mnsMemNew')?.focus();
  };
  card.querySelectorAll<HTMLElement>('.mns-mi').forEach((li) => {
    const id = li.dataset.mid!;
    const item = mem?.items.find((m) => m.id === id);
    if (!item) return;
    const tx = li.querySelector<HTMLElement>('[data-medit]');
    if (tx) {
      const start = (): void => {
        memEditing = id;
        paintMem(box);
        const inp = box.querySelector<HTMLInputElement>('#mnsMemEdit');
        inp?.focus();
        inp?.setSelectionRange(inp.value.length, inp.value.length);
      };
      tx.onclick = start;
      tx.onkeydown = (e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          start();
        }
      };
    }
    const inp = li.querySelector<HTMLInputElement>('#mnsMemEdit');
    if (inp) {
      let left = false;
      const finish = async (keep: boolean): Promise<void> => {
        if (left) return;
        left = true;
        const text = inp.value.trim();
        memEditing = '';
        if (keep && text && text !== item.text) {
          try {
            const r = await A.editOwnerMemory(id, { text });
            Object.assign(item, r.item);
          } catch (err) {
            fail(err);
          }
        }
        paintMem(box);
      };
      inp.onkeydown = (e) => {
        if (e.key === 'Enter') {
          e.preventDefault();
          void finish(true);
        } else if (e.key === 'Escape') {
          e.preventDefault();
          e.stopPropagation();
          void finish(false);
        }
      };
      inp.onblur = () => void finish(true);
    }
    li.querySelector<HTMLElement>('[data-mdel]')!.onclick = async () => {
      try {
        await A.deleteOwnerMemory(id);
        if (mem) mem.items = mem.items.filter((m) => m.id !== id);
        if (memEditing === id) memEditing = '';
        paintMem(box);
        toast(t('Forgotten'), 'ok');
      } catch (err) {
        fail(err);
      }
    };
  });
}

function introCard(s: A.MnemoState): string {
  const n = A.usableModels(s).length;
  const state = s.ready
    ? `<span class="mns-pill ok"><i></i>${tn(n, 'Ready · {n} model', 'Ready · {n} models')}</span>`
    : `<span class="mns-pill"><i></i>${t('Not set up yet')}</span>`;
  return `<div class="st-card mns-intro">${markHTML('lg')}<div class="mns-intro-t"><b>${t('{mnemo}, your notes agent', { mnemo: A.MNEMO })}</b>${state}
    <p>${t("Chat with a model you choose; {mnemo} reads, writes, tags, links, moves and tidies notes with Memora's own tools. It cannot browse the web, run commands, delete for good or change the server. Keys are sealed on this server and never sent to the browser.", { mnemo: A.MNEMO })}</p></div></div>`;
}

function behaviourCard(s: A.MnemoState): string {
  const p = s.prefs;
  return `<form class="st-card mns-beh" id="mnsBeh" novalidate autocomplete="off"><div class="st-ch"><h3>${t('How {mnemo} works', { mnemo: A.MNEMO })}</h3><p>${t('Applies to every chat.')}</p></div>
    <div class="st-row"><div class="st-l"><b>${t('Permission')}</b><small>${t('What {mnemo} may do without asking, from Read only to Full auto. Also beside the message box. Saved at once.', { mnemo: A.MNEMO })}</small></div>
      <div class="st-c"><span id="mnsPerm"></span></div></div>
    <div class="st-row full"><div class="st-l"><b>${t('Your instructions')}</b><small>${t('Tell {mnemo} how you like things, in your own words: the language to answer in, how to name notes, folders to leave alone…', { mnemo: A.MNEMO })}</small></div>
      <div class="st-c"><textarea class="ui-input mns-instr" name="system_prompt" rows="3" maxlength="4000" placeholder="${t('e.g. Answer briefly, in plain words. Keep meeting notes in Meetings/YYYY.')}">${esc(p.system_prompt || '')}</textarea><div class="mns-save"><button type="submit" class="btn primary sm">${t('Save')}</button></div></div></div>
    <div class="st-row sw"><div class="st-l"><b>${t('Always give sources')}</b><small>${sourcesHelp()}</small></div><div class="st-c end">${switchHTML('mnsSources', false, t('Always give sources'), ' disabled')}</div></div>
    <div class="st-row sw"><div class="st-l"><b>${t('Floating button')}</b><small>${t('The {mnemo} button on every page (Ctrl+J). Saved at once. You can also hide or show it from More, or hide it by dragging it onto the X.', { mnemo: A.MNEMO })}</small></div><div class="st-c end">${switchHTML('mnsLauncher', hooks.mnemoButton(), t('Floating button'))}</div></div>
    <div class="st-row"><div class="st-l"><b>${t('Text size')}</b><small>${t("The size of the chat's text on this device. Auto is small on phones, so more fits, and medium elsewhere. Saved at once.")}</small></div>
      <div class="st-c">${textSizeHTML('settings')}</div></div>
  </form>`;
}

/** The default model, then the fallback models: their own card, Add in the header. */
function fallbackCard(s: A.MnemoState): string {
  return `<div class="st-card"><div class="st-row"><div class="st-l"><b>${t('Default model')}</b><small>${t('Used by new chats; each chat can switch.')}</small></div><div class="st-c"><span id="mnsDef"></span></div></div></div>
  <div class="st-card" id="mnsFb"><div class="st-ch mns-ch"><div><h3>${t('Fallback models')}</h3><p>${t(
    "When a chat's model fails (the provider is down, busy or out of credit), {mnemo} carries on with these, in this order, up to five. With none left, the chat shows the error and Try again. Saved at once.",
    { mnemo: A.MNEMO },
  )}</p></div><span id="mnsFbAdd" class="mns-fb-add"></span></div><div class="mns-fb">${fallbackRows(s)}</div></div>`;
}

function fallbackRows(s: A.MnemoState): string {
  const list = s.prefs.fallback_models || [];
  return list.length ? orderRows(s, list, 'fb') : `<p class="mns-fb-none">${t('None yet: a failed reply stops with the error.')}</p>`;
}

/** Models in the owner's order, each with its place, earlier, later and remove. */
function orderRows(s: A.MnemoState, list: string[], kind: 'fb' | 'sub'): string {
  return `<ol class="mns-fb-list">${list
    .map((k, i) => {
      const m = s.models.find((x) => A.modelKey(x) === k);
      const own = k === PARENT;
      const name = own ? t("The chat's own model") : m?.label || m?.model_id || k.split('/').slice(1).join('/');
      const sub = own ? t('Whichever model the chat is on') : `${esc(A.providerLabel(s, k.split('/')[0]))}${m ? '' : ` · ${t('not in your models')}`}`;
      return `<li class="mns-fb-i" data-fb="${i}"><span class="mn-q-n">${i + 1}</span><span class="mns-fb-t"><b>${esc(name)}</b><small>${sub}</small></span><button type="button" class="mn-ibtn" data-fbm="up" title="${t('Earlier')}" aria-label="${t('Move up')}"${
        i === 0 ? ' disabled' : ''
      }>${icon('chev-up')}</button><button type="button" class="mn-ibtn" data-fbm="down" title="${t('Later')}" aria-label="${t('Move down')}"${i === list.length - 1 ? ' disabled' : ''}>${icon('chev-down')}</button><button type="button" class="mn-ibtn" data-fbm="del" title="${t('Remove')}" aria-label="${t('Remove')}"${
        kind === 'sub' && list.length === 1 ? ' disabled' : ''
      }>${icon('close')}</button></li>`;
    })
    .join('')}</ol>`;
}

/** Wire the rows of one order and its Add button; `save` gets the new order. */
function wireOrder(card: HTMLElement, slot: HTMLElement, s: A.MnemoState, list: string[], extra: SelectOption[], label: string, save: (next: string[]) => void): Select | null {
  card.querySelectorAll<HTMLButtonElement>('[data-fbm]').forEach((b) => {
    b.onclick = () => {
      const i = Number(b.closest<HTMLElement>('[data-fb]')?.dataset.fb);
      const next = list.slice();
      if (b.dataset.fbm === 'del') next.splice(i, 1);
      else if (b.dataset.fbm === 'up' && i > 0) [next[i - 1], next[i]] = [next[i], next[i - 1]];
      else if (b.dataset.fbm === 'down' && i < next.length - 1) [next[i + 1], next[i]] = [next[i], next[i + 1]];
      save(next);
    };
  });
  const options = [...extra, ...modelOptions(s, '')].filter((o) => !list.includes(o.value));
  if (list.length >= 5 || !options.length) return null;
  const sel = createSelect({
    options,
    value: '',
    label,
    searchable: options.length > 7,
    minWidth: 260,
    align: 'end',
    className: 'mns-fb-btn',
    render: () => `${icon('plus')}<span>${label}</span>`,
    onChange: (v) => v && save([...list, v]),
  });
  slot.append(sel.el);
  return sel;
}

/** Which agent the Tools card is switching tools for. */
let toolsFor: 'main' | 'sub' = 'main';

function toolsCard(s: A.MnemoState): string {
  const read = s.tools.filter((x) => !WRITE_TOOLS.has(x));
  const write = s.tools.filter((x) => WRITE_TOOLS.has(x));
  const own = (s.own_tools || []).filter((x) => !(toolsFor === 'sub' && ['delegate', 'ask_owner', 'update_plan', 'view_image', 'schedule_log', 'answer_message'].includes(x)));
  const off = new Set((toolsFor === 'main' ? s.prefs.tools_off_main : s.prefs.tools_off_sub) || []);
  const chips = (list: string[]): string =>
    list.map((x) => `<button type="button" class="mns-tchip" data-tool="${attr(x)}" aria-pressed="${!off.has(x)}" title="${off.has(x) ? t('Off: tap to switch on') : t('On: tap to switch off')}">${esc(x)}</button>`).join('');
  const seg = (v: 'main' | 'sub', label: string): string =>
    `<button type="button" role="radio" data-tfor="${v}" aria-checked="${toolsFor === v}">${label}</button>`;
  return `<div class="st-card" id="mnsTools"><div class="st-ch"><h3>${t('What {mnemo} can use', { mnemo: A.MNEMO })}</h3><p>${t('Tools run under the name {mnemo} so every action shows in Activity. Tap a tool to switch it off or on, for {mnemo} itself or for its sub-agents. A tool switched off on the Tools page is off for both. Saved at once.', { mnemo: A.MNEMO })}</p></div>
    <div class="st-row sw"><div class="st-l"><b>${t('Open tools when needed')}</b><small>${t('On: {mnemo} sees its most used tools and opens the others when a job needs them. Off: every tool is described in every request.', { mnemo: A.MNEMO })} <span id="mnsToolCost"></span></small></div><div class="st-c end">${switchHTML('mnsDemand', s.prefs.tools_on_demand !== false, t('Open tools when needed'))}</div></div>
    <div class="mns-tools"><div class="mns-tseg" role="radiogroup" aria-label="${t('Switch tools for')}">${seg('main', A.MNEMO)}${seg('sub', t('Sub-agents'))}</div>
    <div><b>${t('Reads ({n})', { n: read.length })}</b><div class="mns-chips">${chips(read)}</div></div>
    <div><b>${t('Changes ({n})', { n: write.length })}</b><div class="mns-chips w">${chips(write)}</div></div>
    ${own.length ? `<div><b>${t("{mnemo}'s own ({n})", { mnemo: A.MNEMO, n: own.length })}</b><div class="mns-chips">${chips(own)}</div></div>` : ''}
    <div class="mns-never">${icon('shield')}<span><b>${t('Never:')}</b> ${t('delete for good, empty the Trash, delete folders, import or export, read keys, change settings, browse the web or run commands.')}</span></div></div></div>`;
}

function fail(e: unknown): void {
  toast((e as Error).message, 'err');
}

/** Paint the section again from the state (when it is on screen). */
function repaint(): void {
  const box = document.querySelector<HTMLElement>('#sMnemo');
  const s = A.mnemoState();
  if (box && s) paint(box, s);
}

function wire(box: HTMLElement, s: A.MnemoState): void {
  // How Mnemo works.
  const beh = box.querySelector<HTMLFormElement>('#mnsBeh');
  const slot = box.querySelector<HTMLElement>('#mnsDef');
  if (slot) {
    const list = A.usableModels(s);
    defaultSel = createSelect({
      options: [
        { value: '', label: t('First pinned model'), hint: t('Or the first visible one') },
        ...list.map((m) => ({
          value: A.modelKey(m),
          label: m.label || m.model_id,
          hint: A.providerLabel(s, m.provider_id),
          group: m.pinned ? t('Pinned') : A.providerLabel(s, m.provider_id),
        })),
      ],
      value: s.prefs.default_model && list.some((m) => A.modelKey(m) === s.prefs.default_model) ? s.prefs.default_model : '',
      label: t('Default model'),
      searchable: list.length > 7,
      minWidth: 260,
      onChange: (v) => void A.savePrefs({ default_model: v || null }).then(() => toast(t('Saved'), 'ok'), fail),
    });
    slot.append(defaultSel.el);
  }
  // Fallback models: add, reorder, remove; each change is saved at once.
  const fbCard = box.querySelector<HTMLElement>('#mnsFb');
  if (fbCard) {
    fbSel?.close();
    fbSel = wireOrder(fbCard, fbCard.querySelector<HTMLElement>('#mnsFbAdd')!, s, s.prefs.fallback_models || [], [], t('Add a fallback model'), (next) => void A.savePrefs({ fallback_models: next.length ? next : null }).catch(fail));
  }
  const subs = box.querySelector<HTMLElement>('#mnsSubs');
  if (subs) {
    subSel?.close();
    subSel = wireOrder(
      subs,
      subs.querySelector<HTMLElement>('#mnsSubAdd')!,
      s,
      subOrder(s),
      [{ value: PARENT, label: t("The chat's own model"), hint: t('Whichever model the chat is on') }],
      t('Add a model'),
      (next) => void A.savePrefs({ sub_order: next.join() === PARENT ? null : next }).catch(fail),
    );
  }
  if (beh) {
    void wireSourceSwitch(beh.querySelector<HTMLButtonElement>('#mnsSources')!, MNEMO_ID);
    const launcher = beh.querySelector<HTMLElement>('#mnsLauncher')!;
    wireTextSize(beh);
    permSel?.close();
    permSel = createSelect({
      options: permOptions(),
      value: permMode(s.prefs.permission).v,
      label: t('Permission'),
      popClass: 'mn-perm-pop',
      minWidth: 320,
      onChange: (v) => void A.savePrefs({ permission: permMode(v).v }).then(() => toast(`${permMode(v).label}: ${permMode(v).hint}`, 'ok'), fail),
    });
    beh.querySelector('#mnsPerm')!.append(permSel.el);
    // Takes effect at once (no Save): off hides it everywhere, on brings it back here too.
    launcher.onclick = async () => {
      const on = launcher.getAttribute('aria-checked') !== 'true';
      launcher.setAttribute('aria-checked', String(on));
      try {
        if (on) hooks.mnemoButton(true);
        else await A.savePrefs({ launcher: false });
        toast(on ? t('The {mnemo} button is back', { mnemo: A.MNEMO }) : t('{mnemo} button hidden. Show it again here or from More.', { mnemo: A.MNEMO }), 'ok');
      } catch (err) {
        launcher.setAttribute('aria-checked', String(!on));
        fail(err);
      }
    };
    beh.onsubmit = async (e) => {
      e.preventDefault();
      const fd = new FormData(beh);
      try {
        await A.savePrefs({ system_prompt: String(fd.get('system_prompt') || '').trim() || null });
        toast(t('{mnemo} settings saved', { mnemo: A.MNEMO }), 'ok');
      } catch (err) {
        fail(err);
      }
    };
  }
}

const CSS = `
.mns,.mns-tab{display:flex;flex-direction:column;gap:16px}
.mns .st-card{margin:0}
.mns-tabs{display:flex;gap:2px;align-self:flex-start;max-width:100%;padding:3px;border-radius:12px;background:var(--seg-track);overflow:hidden}
.mns-tabs button{all:unset;box-sizing:border-box;flex:none;height:36px;padding:0 16px;display:inline-flex;align-items:center;border:1px solid transparent;border-radius:9px;font-size:14px;font-weight:550;color:var(--muted);cursor:pointer;white-space:nowrap}
.mns-tabs button:hover{color:var(--fg)}
.mns-tabs button[aria-selected=true]{color:var(--fg);background:var(--seg-thumb);border-color:var(--line-strong)}
.mns-tabs button:focus-visible{outline:2px solid var(--accent);outline-offset:-2px}
@media (max-width:760px){.mns-tabs{align-self:stretch}.mns-tabs button{height:40px;padding:0 14px}}
.mns-job{display:flex;gap:8px;width:100%;min-width:0}
.mns-job>span{display:flex;min-width:0}
.mns-job>span[data-role]{flex:1}
.mns-job .ui-sel{width:100%;max-width:none;height:44px}
.mns-job>span[data-voice]{flex:0 0 140px}
.mns-mem{display:flex;flex-direction:column;gap:14px;padding:4px 24px 6px}
.mns-mem .mns-none{padding:6px 0}
.mns-ml{display:flex;flex-direction:column;margin:0;padding:0;list-style:none;border:1px solid var(--line);border-radius:12px;overflow:hidden}
.mns-mi{display:flex;align-items:center;gap:8px;min-height:44px;padding:6px 6px 6px 12px;border-top:1px solid var(--line)}
.mns-mi:first-child{border-top:0}
.mns-mi:hover{background:var(--hover)}
.mns-mi-b{flex:1;min-width:0;display:flex;flex-direction:column;gap:2px}
.mns-mi-t{font-size:14px;line-height:1.45;color:var(--fg);overflow-wrap:anywhere;cursor:text;border-radius:6px}
.mns-mi-t:focus-visible{outline:2px solid var(--accent);outline-offset:2px}
.mns-mi-in{height:36px;font-size:13.5px}
.mns-mi-b small{font-size:12.5px;color:var(--muted)}
.mns-mi-by.own{color:var(--accent)}
.mns-mem-add{display:flex;flex-direction:column;align-items:stretch;gap:8px;padding:12px 24px 20px;flex-wrap:wrap}
.mns-mem-add .ui-input{width:100%;min-width:0;min-height:40px;height:auto;padding-top:9px;padding-bottom:9px;resize:vertical;line-height:1.45;font:inherit}
.mns-mem-bar{display:flex;align-items:center;gap:8px;flex-wrap:wrap}
.mns-grow{flex:1}
.mns-mem-hint{color:var(--muted);font-size:12px;line-height:1.45}
.mns-mem-add .btn{flex:none}
@media (max-width:720px){
  .mns-mem{padding:4px 16px 6px}
  .mns-mem-add{padding:12px 16px 16px}
}
@media (max-width:640px){
  .mns-job{flex-direction:column}
  .mns-job>span[data-voice]{flex:none}
  .mns-mem-add .ui-input,.mns-mi-in{font-size:16px}
  .mns-mem-k,.ui-sel.mns-mem-ksel{width:100%}
  .mns-mem-add .btn{width:100%;justify-content:center}
}
.mns-fb{display:flex;flex-direction:column;align-items:flex-start;gap:8px;width:100%}
.mns-fb-none{margin:0;font-size:12.5px;color:var(--muted)}
.mns-fb-add{display:flex;flex:none}
.ui-sel.mns-fb-btn{height:38px;padding:0 14px;gap:8px;font-weight:600;font-size:12.5px}
.ui-sel.mns-fb-btn .i{width:16px;height:16px}
:is(#mnsFb,#mnsSubs) .mns-fb{padding:0 24px 20px}
@media (max-width:640px){:is(#mnsFb,#mnsSubs) .mns-fb{padding:0 16px 16px}.mns-ch{flex-wrap:wrap}}
.mns-fb-list{display:flex;flex-direction:column;gap:6px;width:100%;margin:0;padding:0;list-style:none}
.mns-fb-i{display:flex;align-items:center;gap:8px;min-height:52px;padding:6px 8px 6px 14px;border:1px solid var(--line);border-radius:10px;background:color-mix(in srgb,var(--fg) 2.5%,transparent)}
.mns-fb-t{flex:1;min-width:0;display:flex;flex-direction:column;line-height:1.3}
.mns-fb-t b{font-size:14px;font-weight:560;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.mns-fb-t small{font-size:12.5px;color:var(--muted)}
.mns-fb-i .mn-ibtn:disabled{opacity:.3;cursor:default}
.mns-intro{display:flex;align-items:flex-start;gap:14px;padding:18px 20px}
.mns-intro-t{flex:1;min-width:0;display:flex;flex-direction:column;align-items:flex-start;gap:6px}
.mns-intro-t b{font-size:15px;font-weight:650}
.mns-intro-t p{margin:2px 0 0;font-size:13px;line-height:1.55;color:var(--muted)}
.mns-pill{display:inline-flex;align-items:center;gap:6px;flex:none;height:24px;padding:0 10px;border-radius:999px;font-size:12px;font-weight:550;color:var(--muted);background:color-mix(in srgb,var(--fg) 6%,transparent);white-space:nowrap}
.mns-pill i{width:7px;height:7px;border-radius:50%;background:currentColor}
.mns-pill.ok{color:var(--ok,#059669);background:color-mix(in srgb,var(--ok,#10b981) 12%,transparent)}
.mns-pill.warn{color:var(--warn,#d97706);background:color-mix(in srgb,var(--warn,#d97706) 12%,transparent)}
.mns-ch{display:flex;align-items:flex-start;justify-content:space-between;gap:16px}
.mns-ch .btn{flex:none}
.mns-logo{display:grid;place-items:center;flex:none;width:34px;height:34px;border-radius:10px;font-weight:700;font-size:15px;color:#fff;background:#64748b}
.mns-logo[data-p=openai]{background:#10a37f}.mns-logo[data-p=anthropic]{background:#d97757}.mns-logo[data-p=custom]{background:#6366f1}
.mns-test{display:flex;align-items:flex-start;gap:8px;margin-left:46px;padding:8px 12px;border-radius:10px;font-size:12.5px;line-height:1.45;animation:mnIn .2s var(--ease-out,ease-out) both}
.mns-test .i{width:15px;height:15px;flex:none;margin-top:1px}
.mns-test.ok{background:color-mix(in srgb,var(--ok,#10b981) 10%,transparent)}.mns-test.ok .i{color:var(--ok,#059669)}
.mns-test.err{background:var(--danger-soft,color-mix(in srgb,var(--danger) 10%,transparent))}.mns-test.err .i{color:var(--danger)}
.mns-test span{overflow-wrap:anywhere}
.mns-refresh[aria-busy=true]{cursor:progress;opacity:.8}
.mns-refresh[aria-busy=true] .i{animation:mnsSpin 1s linear infinite}
@keyframes mnsSpin{to{transform:rotate(360deg)}}
@media (prefers-reduced-motion:reduce){.mns-refresh[aria-busy=true] .i{animation:none}}
.mns-form{display:flex;flex-direction:column;gap:14px}
.mns-f{display:flex;flex-direction:column;gap:7px;min-width:0}
.mns-f[hidden]{display:none}
.mns-f>span:first-child{font-size:12.5px;font-weight:620;color:var(--text-2,var(--fg))}
.mns-f .ui-input{height:44px}
.mns-f input[readonly]{opacity:.7}
.mns-hint{font-size:12px;line-height:1.45;color:var(--muted)}
.mns-seg{display:flex;width:100%;gap:2px;padding:3px;border-radius:12px;background:var(--seg-track,color-mix(in srgb,var(--fg) 6%,transparent))}
.mns-seg label{position:relative;flex:1 1 auto;min-width:0}
.mns-seg input{position:absolute;opacity:0;pointer-events:none}
.mns-seg span{display:flex;align-items:center;justify-content:center;height:38px;padding:0 10px;border-radius:9px;font-size:13.5px;color:var(--muted);cursor:pointer;
  white-space:nowrap;overflow:hidden;text-overflow:ellipsis;transition:background .15s,color .15s}
.mns-seg input:checked+span{background:var(--seg-thumb,var(--surface-0));color:var(--fg);font-weight:600;box-shadow:0 1px 2px rgba(15,23,42,.1)}
.ui-input.mns-instr{display:block;height:auto;min-height:84px;padding:11px 12px;line-height:1.5;resize:vertical;font:inherit;font-size:14px}
#mnsDef{display:block}#mnsDef .ui-sel{width:100%;max-width:none;height:44px}
.mns-save{display:flex;justify-content:flex-end;margin-top:10px}
@media (max-width:640px){.mns-f .ui-input,.mns-instr{font-size:16px}.mns-save .btn{width:100%;justify-content:center}}
.mns-seg input:focus-visible+span{outline:2px solid var(--accent);outline-offset:1px}
.mns-mq{display:flex;align-items:center;gap:8px;flex:1;min-width:180px;max-width:360px;height:40px;padding:0 12px;border:1px solid var(--line-strong);border-radius:10px;background:var(--field-bg,var(--surface-0));transition:border-color .15s,box-shadow .15s}
.mns-mq:focus-within{border-color:var(--accent-line,var(--accent));box-shadow:0 0 0 3px var(--accent-soft)}
.mns-mq .i{width:16px;height:16px;color:var(--muted);flex:none}
.mns-mq input{flex:1;min-width:0;border:0;outline:0;background:none;box-shadow:none;padding:0;height:100%;font-size:14px;color:var(--fg)}
.mns-star{display:grid;place-items:center;flex:none;width:30px;height:30px;border:0;border-radius:8px;background:none;color:var(--line-strong);cursor:pointer}
.mns-star .i{width:17px;height:17px;stroke-width:1.7}
.mns-star:hover{color:#f59e0b;background:var(--hover)}
.mns-star.on{color:#f59e0b}.mns-star.on .i{fill:currentColor}
.mns-none{margin:0;padding:20px 24px;font-size:13px;color:var(--muted)}
.ui-sel.mns-add-sel{width:100%;max-width:none}
@media (max-width:640px){.mns-mq{max-width:none}}
.mns-beh textarea{width:100%;min-height:96px;resize:vertical;font:inherit;font-size:13.5px;line-height:1.5}
.mns-tools{display:flex;flex-direction:column;gap:18px;padding:0 24px 22px}
.mns-tools b{font-size:12.5px;font-weight:600;color:var(--text-2,var(--fg))}
.mns-chips{display:flex;flex-wrap:wrap;gap:6px;margin-top:8px}
.st-row+.mns-tools{padding-top:18px;border-top:1px solid var(--line)}
.mns-tseg{display:inline-flex;align-self:flex-start;padding:3px;gap:2px;border:1px solid var(--line);border-radius:10px;background:color-mix(in srgb,var(--fg) 3%,transparent)}
.mns-tseg button{height:30px;padding:0 12px;border:0;border-radius:8px;background:none;font:inherit;font-size:12.5px;font-weight:600;color:var(--muted);cursor:pointer}
.mns-tseg button[aria-checked=true]{background:var(--surface-0,var(--bg));color:var(--fg);box-shadow:0 1px 3px rgba(15,23,42,.12)}
.mns-tchip{font:11.5px/1 var(--mono);padding:6px 9px;border:1px solid transparent;border-radius:7px;background:color-mix(in srgb,var(--fg) 6%,transparent);color:var(--text-2,var(--fg));cursor:pointer;transition:background .15s,opacity .15s}
.mns-chips.w .mns-tchip{background:var(--accent-soft);color:var(--fg)}
.mns-tchip[aria-pressed=false]{background:none;border-color:var(--line);color:var(--muted);text-decoration:line-through;opacity:.75}
.mns-tchip:hover{border-color:var(--line-strong)}
.mns-tchip:focus-visible{outline:2px solid var(--accent);outline-offset:2px}
.mns-chips code{font:11.5px/1 var(--mono);padding:5px 8px;border-radius:7px;background:color-mix(in srgb,var(--fg) 6%,transparent);color:var(--text-2,var(--fg))}
.mns-chips.w code{background:var(--accent-soft);color:var(--fg)}
.mns-never{display:flex;gap:10px;align-items:flex-start;padding:12px 14px;border-radius:12px;font-size:13px;line-height:1.5;color:var(--text-2,var(--fg));background:color-mix(in srgb,var(--fg) 4%,transparent)}
.mns-never .i{width:17px;height:17px;flex:none;color:var(--accent);margin-top:1px}
@media (max-width:760px){
  /* Logo beside the title and status; the description runs the full width under them. */
  .mns-intro{display:grid;grid-template-columns:auto minmax(0,1fr);gap:4px 12px;align-items:center;padding:16px}
  .mns-intro-t{display:contents}
  .mns-intro .mn-mark{grid-row:1 / span 2}
  .mns-intro-t>.mns-pill{justify-self:start}
  .mns-intro-t p{grid-column:1 / -1;margin-top:8px}
  .mns-ch{flex-direction:column}
  /* A short Add button sits in the title row; the description runs under both. */
  .mns-ch:has(>.btn){display:grid;grid-template-columns:minmax(0,1fr) auto;gap:0 12px;align-items:center}
  .mns-ch:has(>.btn)>div{display:contents}
  .mns-ch:has(>.btn)>.btn{grid-area:1 / 2}
  .mns-ch:has(>.btn) p{grid-column:1 / -1}
  .mns-test{margin-left:0}
  .mns-mq{min-width:0}
  .mns-mq input{font-size:16px}
  .mns-src{display:none}
  .mns-star{width:40px;height:40px}
  .mns-tools{padding:0 16px 16px}
  .mns-tseg button{height:40px}
  .mns-tchip{display:inline-flex;align-items:center;min-height:36px}
  .mns-beh textarea{font-size:16px}
  .ui-sel.mns-fb-btn{min-height:40px}
}
/* Touch tablets: the model rows' star and actions are a finger wide too. */
@media (max-width:1099px) and (pointer:coarse){.mns-star{width:40px;height:40px}}
`;
