// The icon of an app an agent is used with: its logo, or a plug for one without.

import { useStyles } from '../dom';
import { appLogo } from './app-logos';

const PLUG = '<path d="M9 3v4.5M15 3v4.5M6.5 7.5h11v3.5a5.5 5.5 0 0 1-11 0Z"/><path d="M12 16.5V21"/>';

/** Each app wears its own logo; "Other app" (any custom harness) gets a plug. */
export const APP_LOOK: Record<string, { logo?: string; c?: string }> = {
  'claude-ai': { logo: 'claude' },
  chatgpt: { logo: 'openai' },
  'claude-code': { logo: 'claudecode' },
  cursor: { logo: 'cursor' },
  vscode: { logo: 'copilot' },
  codex: { logo: 'codex' },
  gemini: { logo: 'geminicli' },
  windsurf: { logo: 'windsurf' },
  'claude-desktop': { logo: 'claude' },
  lechat: { logo: 'mistral' },
  cline: { logo: 'cline' },
  kilocode: { logo: 'kilocode' },
  opencode: { logo: 'opencode' },
  amp: { logo: 'amp' },
  goose: { logo: 'goose' },
  kiro: { logo: 'kiro' },
  antigravity: { logo: 'antigravity' },
  junie: { logo: 'junie' },
  qwen: { logo: 'qwen' },
  kimi: { logo: 'kimi' },
  trae: { logo: 'trae' },
  openhands: { logo: 'openhands' },
  lmstudio: { logo: 'lmstudio' },
  cherrystudio: { logo: 'cherrystudio' },
  hermes: { logo: 'hermes' },
  openclaw: { logo: 'openclaw' },
  n8n: { logo: 'n8n' },
  // Where webhooks go.
  telegram: { logo: 'telegram' },
  ntfy: { logo: 'ntfy' },
  discord: { logo: 'discord' },
  slack: { logo: 'slack' },
  homeassistant: { logo: 'homeassistant' },
  make: { logo: 'make' },
  zapier: { logo: 'zapier' },
  whatsapp: { logo: 'whatsapp' },
  teams: { logo: 'microsoftteams' },
  googlechat: { logo: 'googlechat' },
  mattermost: { logo: 'mattermost' },
  rocketchat: { logo: 'rocketdotchat' },
  ifttt: { logo: 'ifttt' },
  http: { c: 'var(--text-2)' },
};

const APP_CSS = `
.cn-app{display:inline-grid;place-items:center;flex:none;width:var(--s,32px);height:var(--s,32px);border-radius:calc(var(--s,32px) * .28);
  font-size:calc(var(--s,32px) * .36);font-weight:760;letter-spacing:.01em;color:var(--ac,var(--text-2));
  background:color-mix(in srgb,var(--ac,var(--text-2)) 12%,var(--surface-1));border:1px solid color-mix(in srgb,var(--ac,var(--text-2)) 26%,transparent)}
.cn-app svg{width:58%;height:58%;fill:none;stroke:currentColor;stroke-width:1.8;stroke-linecap:round;stroke-linejoin:round}
.cn-app.logo,.cn-app.plug{color:var(--fg);background:var(--surface-1);border-color:var(--line-strong)}
.cn-app.plug{color:var(--text-2)}
:root[data-theme=light] :is(.cn-app.logo,.cn-app.plug){background:#fff}
.cn-app.logo svg{width:62%;height:62%;stroke:none;fill:currentColor}
.cn-app.none{color:var(--text-3);border:1px dashed var(--line-strong);background:transparent}
`;


/** A rounded-square icon for an app, by id. */
export function appIcon(id: string | null | undefined, size: number): string {
  useStyles('cn-app-css', APP_CSS);
  const l = id ? APP_LOOK[id] : undefined;
  const logo = l?.logo ? appLogo(l.logo) : undefined;
  if (logo) return `<span class="cn-app logo" aria-hidden="true" style="--s:${size}px"><svg viewBox="0 0 24 24">${logo.svg}</svg></span>`;
  return l
    ? `<span class="cn-app plug" aria-hidden="true" style="--s:${size}px"><svg viewBox="0 0 24 24">${PLUG}</svg></span>`
    : `<span class="cn-app none" aria-hidden="true" style="--s:${size}px">?</span>`;
}
