// How an agent gets its tools: all of them with every request, or the most used ones and a way to
// open the rest.

import { apiGet, apiPost } from '../api';
import { t } from '../i18n';
import { toast } from '../toast';

interface ToolLists {
  /** For agents without a choice of their own. */
  others: boolean;
  /** By key id: true = on demand. */
  agents: Record<string, boolean>;
  /** About what each list adds to a request. */
  tokens: Record<string, { all: number; on_demand: number }>;
}

const PATH = '/api/keys/tool-list';

export const thousands = (n: number): string => (n < 1000 ? String(n) : `${(n / 1000).toFixed(n < 10_000 ? 1 : 0).replace(/\.0$/, '')}k`);

export const onDemandHelp = (): string =>
  t('On: it sees the most used tools and opens the others when a job needs them. Off: every tool is described in every request. Apps that load tools on demand themselves, such as Claude Code, work best with this off.');

/** Fill and wire the switch of one agent (`sw` starts disabled); `cost` gets the saving. */
export async function wireToolList(sw: HTMLButtonElement, cost: HTMLElement, id: string): Promise<void> {
  const show = (l: ToolLists): void => {
    sw.setAttribute('aria-checked', String(l.agents[id] ?? l.others));
    const n = l.tokens[id];
    cost.textContent = n ? t('About {short} tokens per request instead of {all}.', { short: thousands(n.on_demand), all: thousands(n.all) }) : '';
  };
  try {
    show(await apiGet<ToolLists>(PATH));
    sw.disabled = false;
  } catch {
    return;
  }
  sw.onclick = async () => {
    const on = sw.getAttribute('aria-checked') !== 'true';
    sw.setAttribute('aria-checked', String(on));
    try {
      show(await apiPost<ToolLists>(PATH, { agents: { [id]: on } }));
      toast(t('Saved. The app sees it the next time it reads its tools.'), 'ok');
    } catch (e) {
      sw.setAttribute('aria-checked', String(!on));
      toast(t('Could not save: {error}', { error: (e as Error).message }), 'err');
    }
  };
}
