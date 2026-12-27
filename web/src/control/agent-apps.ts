// Which app each agent (API key) is used with; stored server-side so it follows the owner to every browser.

import { api, apiGet } from '../api';
import { setAgentApps } from './agents';
import { appFromName } from './connect-model';

const LAYOUT = '/api/ui/layout/agent-apps';

let apps: Record<string, string> = {};
let loading: Promise<void> | null = null;

/** Load the stored choices once per page load (again with `force`). */
export function loadAgentApps(force = false): Promise<void> {
  if (loading && !force) return loading;
  loading = apiGet<{ data?: { apps?: unknown } | null }>(LAYOUT)
    .then((r) => {
      const m = r?.data?.apps;
      apps = {};
      if (m && typeof m === 'object')
        for (const [k, v] of Object.entries(m as Record<string, unknown>)) if (typeof v === 'string') apps[k] = v;
      setAgentApps(apps);
    })
    .catch(() => {
      apps = {};
    });
  return loading;
}

/** Remember (or with '' forget) the app an agent is used with. */
export async function setAgentApp(keyId: string, clientId: string): Promise<void> {
  if (!keyId || (apps[keyId] || '') === clientId) return;
  if (clientId) apps[keyId] = clientId;
  else delete apps[keyId];
  setAgentApps({ [keyId]: clientId });
  try {
    await api(LAYOUT, { method: 'PUT', body: { data: { apps } } });
  } catch {
    /* kept for this page load; the next connect saves it again */
  }
}

/** The app an agent is used with: the recorded choice, else a guess; '' when unknown. */
export function appOf(key: { id: string; name?: string }, oauthClient?: string): { id: string; guessed: boolean } {
  const chosen = apps[key.id];
  if (chosen) return { id: chosen, guessed: false };
  return { id: appFromName(oauthClient, key.name), guessed: true };
}
