// Which agents must say where the notes they write come from: read once, changed on an agent's
// page, in Mnemo's settings, or for everyone at once from Needs you on Overview.

import { apiGet, apiPost } from '../api';
import { attr, esc, useStyles } from '../dom';
import { t } from '../i18n';
import { Modal } from '../modal';
import { toast } from '../toast';
import { avatarHTML } from './agents';
import { switchHTML } from './ui';

export interface SourceRules {
  /** The owner has chosen; until then no agent must. */
  chosen: boolean;
  /** For agents added later. */
  others: boolean;
  /** By key id; `mnemo` is Mnemo. */
  agents: Record<string, boolean>;
}

export const MNEMO_ID = 'mnemo';
const PATH = '/api/keys/sources';

let rules: SourceRules | null = null;

export async function loadSourceRules(): Promise<SourceRules> {
  rules = await apiGet<SourceRules>(PATH);
  return rules;
}

export const sourcesRequired = (r: SourceRules, id: string): boolean => r.agents[id] ?? r.others;

/** What the switch means, for a row beside it. */
export const sourcesHelp = (): string =>
  t('On: it must say where a note comes from. A note saved without a source is marked as not verified yet; nothing is refused.');

async function save(change: { agents?: Record<string, boolean>; others?: boolean }): Promise<void> {
  rules = await apiPost<SourceRules>(PATH, change);
}

/** Fill and wire the switch of one agent (`sw` starts disabled). */
export async function wireSourceSwitch(sw: HTMLButtonElement, id: string): Promise<void> {
  const show = (on: boolean): void => sw.setAttribute('aria-checked', String(on));
  try {
    show(sourcesRequired(rules ?? (await loadSourceRules()), id));
    sw.disabled = false;
  } catch {
    return;
  }
  sw.onclick = async () => {
    const on = sw.getAttribute('aria-checked') !== 'true';
    show(on);
    try {
      await save({ agents: { [id]: on } });
      toast(on ? t('Sources are required') : t('Sources are optional'), 'ok');
    } catch (e) {
      show(!on);
      toast(t('Could not save: {error}', { error: (e as Error).message }), 'err');
    }
  };
}

const CSS = `
.sr-list{display:flex;flex-direction:column}
.sr-row{display:flex;align-items:center;gap:12px;min-height:56px;padding:6px 0;border-top:1px solid var(--line)}
.sr-row:first-child{border-top:0}
.sr-row b{flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-size:14px;font-weight:550}
.sr-row.all b{font-weight:650}
.sr-note{margin:0 0 10px;font-size:13px;line-height:1.5;color:var(--muted)}
`;

/** One list of every agent with its switch; saving answers for agents added later too. */
export function openSourceRules(agents: { id: string; name: string }[], saved: () => void): void {
  useStyles('sr-css', CSS);
  const pick = new Map(agents.map((a) => [a.id, !rules?.chosen || sourcesRequired(rules, a.id)]));
  const body = document.createElement('div');
  const row = (id: string, lead: string, name: string, cls = ''): string =>
    `<div class="sr-row${cls}">${lead}<b dir="auto">${esc(name)}</b>${switchHTML('srSw-' + id, false, name, ` data-id="${attr(id)}"`)}</div>`;
  body.innerHTML = `<p class="sr-note">${esc(sourcesHelp())}</p><div class="sr-list">${row('', '', t('All agents'), ' all')}${agents
    .map((a) => row(a.id, avatarHTML(a.name, 32, '', a.id), a.name))
    .join('')}</div>`;
  const switches = [...body.querySelectorAll<HTMLButtonElement>('[role=switch]')];
  const all = (): boolean => [...pick.values()].every(Boolean);
  const paint = (): void => switches.forEach((s) => s.setAttribute('aria-checked', String(s.dataset.id ? !!pick.get(s.dataset.id) : all())));
  switches.forEach((s) => {
    s.onclick = () => {
      const id = s.dataset.id;
      if (id) pick.set(id, !pick.get(id));
      else {
        const on = !all();
        for (const k of pick.keys()) pick.set(k, on);
      }
      paint();
    };
  });
  paint();
  Modal.open({
    title: t('Sources for notes'),
    body,
    actions: [
      { label: t('Cancel'), cls: 'ghost', run: () => Modal.close() },
      {
        label: t('Save'),
        cls: 'primary',
        run: async () => {
          try {
            await save({ agents: Object.fromEntries(pick), others: all() });
            Modal.close();
            toast(t('Saved'), 'ok');
            saved();
          } catch (e) {
            toast(t('Could not save: {error}', { error: (e as Error).message }), 'err');
          }
        },
      },
    ],
  });
}
