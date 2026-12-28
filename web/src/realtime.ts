// Realtime channel over /ws: reconnects with backoff, fans server events out on the bus,
// tracks active agents and paints the top bar indicator and its popover.

import { $ } from './dom';
import { emit, type AgentActivity } from './bus';
import { loadCore } from './core-data';
import { loadOutside } from './vault/outside';
import { hooks } from './hooks';
import { state } from './state';
import { trunc } from './format';
import { groupAlive, notify, toast } from './toast';
import { agentNotice, type ActCall } from './ui/notice-text';
import { loadAgentApps } from './control/agent-apps';
import { avatarHTML } from './control/agents';
import { activityToastAllowed } from './storage';
import { renderRtPop, resetRtPop, type PopAgent } from './ui/rt-pop';
import { flyHome, flyIn } from './ui/agent-flight';
import type { KeyRow, KeysResult, WsEvent } from './types';
import { apiGet } from './api';
import { AGENT_COLORS_EVENT, setAgentColors } from './control/agents';
import { noteCallEnd } from './control/feed';
import { t, tn } from './i18n';

const MUTATIONS = new Set(['node_created', 'node_updated', 'node_deleted', 'node_renamed']);
/** Tools with a notice of their own instead of the activity event's: pins toast once the list
 *  reloads, approvals say how many wait. */
const OWN_NOTICE = new Set(['pin', 'unpin', 'ask_approval']);
/** An agent counts as active while a call is open or for this long after one. */
const ACTIVE_MS = 5_000;
const RECENT_MS = 30 * 60_000;

type ConnState = 'on' | 'connecting' | 'off';

export interface AgentInfo {
  actor: string;
  /** API key id when known (tells same-named agents apart). */
  id?: string;
  kind: 'agent' | 'user';
  lastAt: number;
  lastLabel: string;
  lastAction: string;
  /** Calls started and not yet ended. */
  open: number;
  lastPaths?: string[];
  lastOk?: boolean;
  lastError?: string;
  lastRefused?: boolean;
  calls: number;
}

const agents = new Map<string, AgentInfo>();
const agentListeners: ((active: number, list: AgentInfo[]) => void)[] = [];

export function onAgents(fn: (active: number, list: AgentInfo[]) => void): () => void {
  agentListeners.push(fn);
  fn(activeAgents().length, agentList());
  return () => {
    const i = agentListeners.indexOf(fn);
    if (i >= 0) agentListeners.splice(i, 1);
  };
}

function isActive(a: AgentInfo, now = Date.now()): boolean {
  // A start without an end is trusted for a few minutes at most.
  return (a.open > 0 && now - a.lastAt < 2 * 60_000) || now - a.lastAt < ACTIVE_MS;
}

export function activeAgents(): AgentInfo[] {
  const now = Date.now();
  return agentList().filter((a) => a.kind === 'agent' && isActive(a, now));
}

export function agentList(): AgentInfo[] {
  const now = Date.now();
  return Array.from(agents.values())
    .filter((a) => now - a.lastAt < RECENT_MS)
    .sort((a, b) => b.lastAt - a.lastAt);
}

function strArray(v: unknown): string[] {
  return Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : [];
}

function myName(): string {
  return ((state.me && (state.me.user || state.me.username)) || '').trim();
}

let wasActive = new Map<string, AgentInfo>();

let keyList: { id: string; name: string; lastUsed: number }[] | null = null;
let keysAt = 0;

export async function loadKeys(): Promise<void> {
  keysAt = Date.now();
  try {
    const d = await apiGet<KeysResult | KeyRow[]>('/api/keys');
    const rows = Array.isArray(d) ? d : d.keys || [];
    keyList = rows
      .filter((k) => k.enabled !== false)
      .map((k) => ({ id: k.id, name: k.name || k.id, lastUsed: (k.last_used || 0) * 1000 }));
    setAgentColors(rows);
    void loadAgentApps();
    RT.paint();
  } catch {
    /* keep the last list; idle falls back to recently seen agents */
  }
}

function keyOf(aid: string, actor: string): string {
  if (aid) return aid;
  return keyList?.find((k) => k.name === actor)?.id || '';
}

function idleCount(active: AgentInfo[]): number {
  const busy = new Set(active.map((a) => a.id || a.actor));
  if (keyList) return keyList.filter((k) => !busy.has(k.id) && !busy.has(k.name)).length;
  return agentList().filter((a) => a.kind === 'agent' && !busy.has(a.id || a.actor)).length;
}

function replay(el: Element, cls: string): void {
  el.classList.remove(cls);
  void (el as HTMLElement).offsetWidth;
  el.classList.add(cls);
}

const STATE_LABEL: Record<ConnState, string> = { on: t('Live'), connecting: t('Connecting'), off: t('Offline') };

/** Calls behind each agent's live notice, so it can say "edited 3 notes". */
const bursts = new Map<string, ActCall[]>();

export const RT = {
  ws: null as WebSocket | null,
  tries: 0,
  timer: 0 as unknown as number,
  state: 'connecting' as ConnState,
  clients: 0,
  lastActive: -1,
  stopped: false,

  setState(kind: ConnState): void {
    const changed = kind !== this.state;
    this.state = kind;
    this.paint();
    if (changed) emit('connection', kind);
  },

  paint(): void {
    const pill = $('#rtPill');
    const act = activeAgents();
    const n = act.length;
    const now = new Map(act.map((a) => [a.id || a.actor, a]));
    for (const [k, a] of now) if (!wasActive.has(k)) flyIn({ actor: a.actor, id: a.id, paths: a.lastPaths || [] });
    for (const [k, a] of wasActive) if (!now.has(k)) flyHome({ actor: a.actor, id: a.id, paths: a.lastPaths || [] });
    wasActive = now;
    const idle = idleCount(act);
    if (!this.stopped && Date.now() - keysAt > 60_000) void loadKeys();
    pill.dataset.state = this.state;
    $('#rtText').textContent = STATE_LABEL[this.state];
    const count = $('#rtAgentN');
    const box = $('#rtAgents');
    const idleBox = $('#rtIdle');
    if (this.lastActive >= 0 && n > this.lastActive) {
      box.classList.remove('drop');
      idleBox.classList.remove('sleep');
      replay(idleBox, 'wake');
      window.setTimeout(() => replay(box, 'bump'), 260);
    } else if (this.lastActive >= 0 && n < this.lastActive) {
      box.classList.remove('bump');
      idleBox.classList.remove('wake');
      replay(box, 'drop');
      window.setTimeout(() => replay(idleBox, 'sleep'), 200);
    }
    count.textContent = String(n);
    $('#rtIdleN').textContent = String(idle);
    box.classList.toggle('on', n > 0);
    idleBox.classList.toggle('none', idle === 0);
    pill.setAttribute(
      'aria-label',
      tn(n, 'Realtime {state}, {n} agent active, {idle} idle. Show details', 'Realtime {state}, {n} agents active, {idle} idle. Show details', {
        state: STATE_LABEL[this.state].toLowerCase(),
        idle,
      }),
    );
    pill.title =
      this.state === 'on'
        ? t('Live updates on · {n} active · {idle} idle', { n, idle })
        : this.state === 'off'
          ? t('Live updates offline, retrying')
          : t('Connecting to live updates');
    if (n !== this.lastActive) {
      this.lastActive = n;
      const list = agentList();
      for (const fn of agentListeners) fn(n, list);
    }
    if (!$('#rtPop').classList.contains('hidden')) this.renderPop();
  },

  url(): string {
    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
    return proto + '//' + location.host + '/ws';
  },

  start(): void {
    this.wirePop();
    window.setInterval(() => this.paint(), 1000);
    if (!('WebSocket' in window)) {
      this.setState('off');
      return;
    }
    window.addEventListener('online', () => {
      this.tries = 0;
      this.kick();
    });
    window.addEventListener('offline', () => this.setState('off'));
    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'visible' && this.state === 'off') {
        this.tries = 0;
        this.kick();
      }
    });
    this.setState('connecting');
    this.kick();
  },

  stop(): void {
    this.stopped = true;
    clearTimeout(this.timer);
    const sock = this.ws;
    this.ws = null;
    if (sock) {
      sock.onopen = sock.onmessage = sock.onclose = sock.onerror = null;
      try {
        sock.close();
      } catch {
        /* already closed */
      }
    }
    this.setState('off');
  },

  kick(): void {
    clearTimeout(this.timer);
    if (this.stopped) return;
    if (this.ws && (this.ws.readyState === 0 || this.ws.readyState === 1)) return;
    let sock: WebSocket;
    try {
      sock = new WebSocket(this.url());
    } catch {
      this.retry();
      return;
    }
    this.ws = sock;
    this.setState('connecting');
    sock.onopen = () => {
      this.tries = 0;
      this.setState('on');
    };
    sock.onmessage = (ev: MessageEvent<string>) => {
      if (this.ws !== sock) return;
      let d: WsEvent | null = null;
      try {
        d = JSON.parse(ev.data) as WsEvent;
      } catch {
        return;
      }
      this.handle(d);
    };
    sock.onclose = () => {
      if (this.ws !== sock) return;
      this.setState('off');
      this.retry();
    };
    sock.onerror = () => {
      try {
        sock.close();
      } catch {
        /* already closed */
      }
    };
  },

  retry(): void {
    clearTimeout(this.timer);
    if (this.stopped) return;
    this.tries++;
    const wait = Math.min(30000, 1000 * Math.pow(1.6, Math.min(this.tries, 6)));
    this.timer = setTimeout(() => this.kick(), wait);
    if (this.tries > 1) this.setState('off');
  },

  handle(d: WsEvent): void {
    const t = d && d.type;
    if (!t) return;
    if (t === 'hello' || t === 'presence') {
      if (typeof d.clients === 'number') {
        this.clients = d.clients;
        emit('presence', d.clients);
      }
      if (t === 'hello') this.setState('on');
      else this.paint();
      return;
    }
    if (d.replay) return;
    if (MUTATIONS.has(t)) {
      emit('mutation', d);
      if (!state.editing) {
        void loadCore().then(() => {
          hooks.refreshPage();
        });
      }
      return;
    }
    if (t === 'ai_activity') {
      this.activity(d);
      return;
    }
    if (t === 'vault_changed') {
      hooks.vaultChanged(String(d.vault || ''));
      return;
    }
    if (t === 'key_color') {
      void loadKeys();
      return;
    }
    if (t === 'folder_changed') {
      if (!state.editing) void loadCore().then(() => hooks.refreshPage());
      return;
    }
    if (t === 'outside_changed') {
      void loadOutside();
      return;
    }
    if (t === 'approvals') {
      emit('approvals-live', Number(d.waiting) || 0);
      return;
    }
    if (t === 'webhooks' || t === 'schedules' || t === 'auto_backup') {
      emit('automation', t);
      return;
    }
    if (t === 'privacy_changed') {
      window.dispatchEvent(new Event('memora:privacy'));
      return;
    }
    if (t === 'pins_changed') {
      const actor = typeof d.actor === 'string' ? d.actor : '';
      emit(
        'pins',
        actor
          ? {
              actor,
              actorId: typeof d.actor_id === 'string' ? d.actor_id : '',
              kind: d.actor_kind === 'user' ? 'user' : 'agent',
            }
          : null,
      );
      return;
    }
    if (t === 'folder_meta') {
      // A colour, or the order somebody put a folder in: the open list follows too.
      if (!state.editing) void loadCore().then(() => (state.page === 'vault' ? hooks.refreshPage() : hooks.refreshTree()));
      return;
    }
    if (t === 'actor_alias') {
      if (!state.editing) void loadCore().then(() => hooks.refreshTree());
    }
  },

  activity(d: WsEvent): void {
    const actor = String(d.actor || 'agent');
    const phase = d.phase === 'end' ? 'end' : 'start';
    const ev: AgentActivity = {
      actor,
      action: String(d.action || ''),
      label: String(d.label || d.action || 'activity'),
      phase,
      paths: strArray(d.paths),
      at: Date.now(),
    };
    if (typeof d.actor_id === 'string') ev.actorId = d.actor_id;
    if (typeof d.call_id === 'string' && d.call_id) ev.callId = d.call_id;
    if (typeof d.actor_kind === 'string') ev.kind = d.actor_kind;
    if (typeof d.ok === 'boolean') ev.ok = d.ok;
    if (typeof d.ms === 'number') ev.ms = d.ms;
    if (typeof d.sort === 'string') ev.sort = d.sort;
    if (typeof d.order === 'string') ev.order = d.order;

    const kind: 'agent' | 'user' =
      d.actor_kind === 'user' || (d.actor_kind == null && actor === myName() && !!actor) ? 'user' : 'agent';
    const aid = typeof d.actor_id === 'string' && d.actor_id ? d.actor_id : '';
    const slot = aid || actor;
    const a: AgentInfo = agents.get(slot) || {
      id: aid || undefined,
      actor,
      kind,
      lastAt: 0,
      lastLabel: '',
      lastAction: '',
      open: 0,
      calls: 0,
    };
    a.kind = kind;
    a.lastAt = ev.at;
    if (phase === 'start') {
      a.open++;
      a.calls++;
      a.lastLabel = ev.label;
      a.lastAction = ev.action;
      a.lastPaths = ev.paths;
      a.lastOk = ev.ok;
      a.lastRefused = d.refused === true;
      a.lastError = typeof d.error === 'string' ? d.error : '';
    } else {
      a.open = Math.max(0, a.open - 1);
      if (ev.action === a.lastAction) {
        a.lastOk = ev.ok;
        a.lastRefused = d.refused === true;
        a.lastError = typeof d.error === 'string' ? d.error : '';
      }
      // A log reloaded later stores only the start; this marks the call finished.
      if (ev.callId) noteCallEnd(ev.callId, ev.ok, ev.ms);
    }
    agents.set(slot, a);

    emit('activity', ev);
    this.paint();

    if (phase === 'start') {
      if (state.page === 'logs') hooks.refreshLogs?.();
      else if (
        state.page !== 'brain' &&
        !state.editing &&
        kind === 'agent' &&
        !OWN_NOTICE.has(ev.action) &&
        // The owner just approved this one: no news to them, and it would cover the next one's buttons.
        !String(d.for || '').endsWith('· approved') &&
        activityToastAllowed(keyOf(aid, actor))
      ) {
        const group = 'agent:' + slot;
        const calls = (groupAlive(group) && bursts.get(group)) || [];
        calls.push({ action: ev.action, label: ev.label });
        bursts.set(group, calls);
        notify(agentNotice(actor, calls), 'info', 3600, undefined, { group, iconHtml: avatarHTML(actor, 24, '', aid || undefined) });
      }
    } else if (
      ev.ok === false &&
      state.page !== 'brain' &&
      state.page !== 'logs' &&
      !state.editing &&
      activityToastAllowed(kind === 'agent' ? keyOf(aid, actor) : '')
    ) {
      toast(t('{actor} · {label} failed', { actor, label: trunc(ev.label, 60) }), 'warn', 3200);
    }
  },

  wirePop(): void {
    window.addEventListener(AGENT_COLORS_EVENT, () => {
      this.paint();
      if (state.page === 'logs' || state.page === 'home' || state.page === 'keys') hooks.refreshPage();
    });
    const pill = $('#rtPill');
    const pop = $('#rtPop');
    pill.onclick = (e) => {
      e.stopPropagation();
      if (pop.classList.contains('hidden')) this.openPop();
      else this.closePop();
    };
    document.addEventListener('click', (e) => {
      if (pop.classList.contains('hidden')) return;
      const t = e.target as Node;
      if (!pop.contains(t) && !pill.contains(t)) this.closePop();
    });
    document.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && !pop.classList.contains('hidden')) {
        e.preventDefault();
        this.closePop(true);
      }
    });
  },

  openPop(): void {
    // Clear of the top bar's line, and as far from the page's edge as from that line.
    const bar = $('#topbar').getBoundingClientRect();
    const pop = $('#rtPop');
    pop.style.top = Math.round(bar.bottom + 8) + 'px';
    pop.style.right = Math.round(window.innerWidth - bar.right + 8) + 'px';
    this.renderPop();
    pop.classList.remove('hidden');
    $('#rtPill').setAttribute('aria-expanded', 'true');
  },

  closePop(refocus = false): void {
    $('#rtPop').classList.add('hidden');
    resetRtPop();
    $('#rtPill').setAttribute('aria-expanded', 'false');
    if (refocus) $('#rtPill').focus?.();
  },

  renderPop(): void {
    const now = Date.now();
    const seen = agentList().filter((a) => a.kind === 'agent');
    const bySlot = new Map(seen.map((a) => [a.id || a.actor, a]));
    const known = new Set((keyList || []).flatMap((k) => [k.id, k.name]));
    const rows = [
      ...(keyList || []).map((k) => ({ id: k.id, name: k.name, keyed: true, lastUsed: k.lastUsed })),
      ...seen
        .filter((a) => !known.has(a.id || '') && !(keyList && !a.id && known.has(a.actor)))
        .map((a) => ({ id: a.id || '', name: a.actor, keyed: !keyList, lastUsed: 0 })),
    ];
    const agents: PopAgent[] = rows.map((r) => {
      const a = bySlot.get(r.id) || bySlot.get(r.name);
      return {
        name: r.name,
        id: r.id || undefined,
        active: !!a && isActive(a, now),
        keyed: r.keyed,
        lastAt: a?.lastAt || 0,
        lastUsed: r.lastUsed,
        lastAction: a?.lastAction || '',
        lastLabel: a?.lastLabel || '',
        lastPaths: a?.lastPaths || [],
        lastOk: a?.lastOk,
        lastRefused: a?.lastRefused,
        lastError: a?.lastError || '',
      };
    });
    agents.sort(
      (x, y) =>
        Number(y.active) - Number(x.active) ||
        Math.max(y.lastAt, y.lastUsed || 0) - Math.max(x.lastAt, x.lastUsed || 0) ||
        x.name.localeCompare(y.name),
    );
    renderRtPop($('#rtPop'), {
      state: this.state,
      agents,
      close: () => this.closePop(),
      retry: () => {
        this.tries = 0;
        this.kick();
      },
      rerender: () => this.renderPop(),
    });
  },
};
