// "Connect an app" wizard: for a new agent (/agents/new) or an existing agent's Setup tab.
// On-screen setup text shows dots for the key; Copy puts the real key in.

import { t, tn } from '../i18n';
import { apiGet, apiPost } from '../api';
import { on } from '../bus';
import { PROMPT_STYLES, savedPromptStyle, savePromptStyle, type PromptStyleId } from '../docs/agent-prompt';
import { attr, esc, useStyles } from '../dom';
import { Modal } from '../modal';
import { onAgents } from '../realtime';
import { state } from '../state';
import { quietToasts } from '../storage';
import { toast } from '../toast';
import { agentKey, avatarHTML } from './agents';
import { closeSheet, codeHTML, copyText, ICO, wireCopy } from './ui';
import {
  accessSentence,
  cachedCatalog,
  cachedPresets,
  loadPresets,
  mixChipsHTML,
  mixFromPerms,
  mixName,
  mixToPerms,
  paintMixChips,
  permsHTML,
  presetPerms,
  scopesOf,
  summaryText,
  toolsOf,
  wireMixChips,
  wirePerms,
  type PermEditor,
  type Permissions,
} from './perms';
import { isAllMix, mixLabel } from './preset-mix';
import {
  createdBy,
  firstPrompts,
  howLabel,
  isLocalAddress,
  KEY_DOTS,
  maskKey,
  oneClickLink,
  setupText,
  testCommand,
  titleOfPath,
  TROUBLE_AFTER,
  type CreatedNote,
  type Method,
} from './connect-model';
import { radioCardHTML, useFormStyles, wireRadios } from '../ui/forms';
import { appLogo } from './app-logos';
import type { KeyRow, KeysResult, LogsResult } from '../types';

const KEY_PLACEHOLDER = '<YOUR_MEMORA_KEY>';

/** Where an app's tile sits in the app step. */
export type AppGroup = 'signin' | 'code' | 'chat' | 'auto' | 'other';

export interface ClientSnippet {
  id: string;
  label: string;
  /** What kind of app it is, a few words. */
  kind: string;
  /** The tile's plain label: "One click" or "Copy setup". */
  how: string;
  method: Method;
  group: AppGroup;
  /** Numbered steps (trusted HTML); `{action}` marks where the step's button goes, `{key}` the key's box. */
  steps: string[];
  /** The setup text, with the key filled in when given. */
  code: string;
  /** The file the setup goes in, when there is one. */
  file?: string;
  /** More for the technical details (trusted HTML). */
  tech?: string;
  /** Where the standing instructions go for this app (trusted HTML). */
  rules: string;
  /** The short instructions fit this app better than the full ones. */
  short?: boolean;
  /** OAuth sign-in only: no key is pasted anywhere. */
  oauth?: boolean;
  /** Set up in the app's own screens: the address and the key are pasted, no setup text. */
  fields?: boolean;
  /** It connects from the internet, so a local address cannot work. */
  cloud?: boolean;
  /** More words the search box finds it by. */
  aka?: string;
}

/** An agent the key step can use. */
export interface ConnectKey {
  id: string;
  name: string;
  /** The secret is stored sealed and can be shown again. */
  revealable?: boolean;
  /** Connected by an app signing in over OAuth. */
  oauth?: boolean;
  /** Its permissions, when known (shown after it is made). */
  perms?: Permissions;
  /** It made calls before, so the live check waits for the next one. */
  used?: boolean;
}

/** The server's public origin: MEMORA_BASE_URL when set, else this page's origin. */
function publicOrigin(): string {
  return (state.health.base_url || location.origin).replace(/\/$/, '');
}

/** The MCP endpoint agents connect to. */
export function mcpUrl(): string {
  return publicOrigin() + '/mcp';
}

/** Inline code in a step (paths, keys, commands). */
const cd = (s: string): string => `<code>${esc(s)}</code>`;

export function snippets(secret?: string | null): ClientSnippet[] {
  const url = mcpUrl();
  const key = secret || KEY_PLACEHOLDER;
  const claudeRules = t('The instructions of a Claude <b>project</b>, or your personal preferences in Claude <b>Settings</b>.');
  const paste = t('Name it <b>Memora</b> and paste your Memora address as the server URL. {action}');
  const copySetup = t('Copy the setup. {action}');
  const copyCmd = t('Copy this command. {action}');
  const promptRules = t("The app's system prompt or project instructions.");
  const app = (a: Omit<ClientSnippet, 'how' | 'code'>): ClientSnippet => ({ ...a, how: howLabel(a.method), code: setupText(a.id, url, key) });
  // Shared step and note shapes for the apps that take a file or a command.
  const open = (file: string, project?: string): string =>
    project ? t('Open {file}, or {project} in a project. Create it when it is missing.', { file: cd(file), project: cd(project) }) : t('Open {file}. Create it when it is missing.', { file: cd(file) });
  const saved = (name: string): string => t('Paste it into the file and save. Then start {app}, or restart it.', { app: esc(name) });
  const ran = (name: string): string => t('Paste it in a terminal and press <kbd>Enter</kbd>. Then start {app}, or restart it.', { app: esc(name) });
  const only = (block: string): string => t('Already set up other servers there? Add only the {entry} entry inside {block}.', { entry: cd('memora'), block: cd(block) });
  const sse = (name: string, setting: string): string => t('Keep {setting}: without it {app} uses the older SSE transport.', { setting: cd(setting), app: esc(name) });
  const noOauth = (name: string): string => t('{setting} stops {app} from trying to sign in, since the key already goes in the header.', { setting: cd('"oauth": false'), app: esc(name) });
  const inFile = (file: string, block: string, field: string): string =>
    t('Prefer a file? Add it to {file} under {block}, with {key} for the address and the same header.', { file: cd(file), block: cd(block), key: cd(field) });
  const orRun = (cmd: string): string => t('Prefer the terminal? Run {cmd}.', { cmd: cd(cmd) });
  const fieldName = (name: string, field: string): string => t('{app} takes the address as {key}, not {url}.', { app: esc(name), key: cd(field), url: cd('url') });
  const oneClick = (name: string): string => t('Click the button to add Memora to {app}. {action}', { app: esc(name) });
  const confirm = (name: string): string => t('{app} opens and asks you to confirm Memora. Confirm it.', { app: esc(name) });
  const cloudNote = (name: string): string => t('{app} in the cloud connects from the internet, so Memora needs an internet address with https for it.', { app: esc(name) });
  const rules = (file: string, global?: string): string =>
    global ? t('{file} in the project, or {global} for every project.', { file: cd(file), global: cd(global) }) : t('{file} in the project.', { file: cd(file) });
  const ph = { addr: url, key: '<key>' };
  return [
    app({
      id: 'claude-ai',
      label: 'Claude',
      kind: t('Web & desktop app'),
      method: 'signin',
      group: 'signin',
      oauth: true,
      cloud: true,
      aka: 'anthropic',
      steps: [
        t('In Claude (web or desktop), open <b>Settings → Connectors</b> and choose <b>Add custom connector</b>.'),
        paste,
        t('Click <b>Add</b>, then <b>Connect</b>. A Memora page opens: sign in if asked and press <b>Allow</b>.'),
      ],
      tech: t('Claude signs in over OAuth, so no key is pasted: it gets its own key when you press Allow. Without sign-in, connect it as <b>Other app</b> and send the header <code>Authorization: Bearer &lt;key&gt;</code>.'),
      rules: claudeRules,
    }),
    app({
      id: 'chatgpt',
      label: 'ChatGPT',
      kind: t('Web app'),
      method: 'signin',
      group: 'signin',
      oauth: true,
      cloud: true,
      short: true,
      aka: 'openai',
      steps: [
        t('In ChatGPT, open <b>Settings → Apps &amp; Connectors → Advanced settings</b> and turn on <b>Developer mode</b>. Then choose <b>Create</b>.'),
        paste,
        t('For authentication choose <b>OAuth</b>, leave the client ID and secret empty, and click <b>Create</b>. A Memora page opens: press <b>Allow</b>.'),
      ],
      tech: t('ChatGPT only signs in over OAuth; it cannot send a key header.'),
      rules: t('Your <b>custom instructions</b> (Settings → Personalization), or the instructions of a ChatGPT <b>project</b>.'),
    }),
    app({
      id: 'lechat',
      label: 'Le Chat',
      kind: t('Web app'),
      method: 'signin',
      group: 'signin',
      oauth: true,
      cloud: true,
      short: true,
      aka: 'mistral vibe',
      steps: [
        t('In Le Chat, open <b>Connectors</b>, choose <b>+ Add Connector</b> and the <b>Custom MCP Connector</b> tab. Only an admin of the workspace can add one.'),
        paste,
        t('Click <b>Connect</b>. A Memora page opens: sign in if asked and press <b>Allow</b>.'),
      ],
      tech: t('Le Chat connects from Mistral’s servers, so Memora needs an internet address with https and a valid certificate. If it asks for a token instead of opening a Memora page, connect it as <b>Other app</b> to get a key.'),
      rules: promptRules,
    }),
    app({
      id: 'claude-code',
      label: 'Claude Code',
      kind: t('Runs in your terminal'),
      method: 'command',
      group: 'code',
      steps: [
        copyCmd,
        t('Paste it in a terminal and press <kbd>Enter</kbd>. Then start Claude Code, or restart it: Memora loads by itself.'),
      ],
      tech: t('The command adds Memora for every project (<code>--scope user</code>); leave that out to add it to the current project only. Check it with <code>claude mcp list</code>.'),
      rules: t('<code>CLAUDE.md</code> in the project, or <code>~/.claude/CLAUDE.md</code> for every project.'),
    }),
    app({
      id: 'codex',
      label: 'Codex CLI',
      kind: t('Runs in your terminal'),
      method: 'command',
      group: 'code',
      aka: 'openai',
      file: '~/.codex/config.toml',
      steps: [copyCmd, t('Paste it in a terminal and press <kbd>Enter</kbd>, then start Codex in that same terminal.')],
      tech: t('Codex reads the key from <code>MEMORA_KEY</code>. Add the <code>export</code> line to your shell profile (like <code>~/.bashrc</code>) so new terminals have it too. Check it with <code>codex mcp list</code>.'),
      rules: t('<code>AGENTS.md</code> in the project, or <code>~/.codex/AGENTS.md</code> for every project.'),
    }),
    app({
      id: 'gemini',
      label: 'Gemini CLI',
      kind: t('Runs in your terminal'),
      method: 'command',
      group: 'code',
      aka: 'google',
      steps: [
        copyCmd,
        t('Paste it in a terminal and press <kbd>Enter</kbd>. Then start Gemini CLI, or restart it, and type <code>/mcp</code> to see Memora.'),
      ],
      tech: t('Older Gemini CLI without <code>gemini mcp add</code>: add the server to <code>~/.gemini/settings.json</code> under <code>mcpServers</code>, with <code>httpUrl</code> and the same header.'),
      rules: t('<code>GEMINI.md</code> in the project, or <code>~/.gemini/GEMINI.md</code> for every project.'),
    }),
    app({
      id: 'cursor',
      label: 'Cursor',
      kind: t('Code editor'),
      method: 'deeplink',
      group: 'code',
      file: '~/.cursor/mcp.json',
      steps: [
        t('Click the button to add Memora to Cursor. {action}'),
        t('Cursor opens and asks to install Memora. Click <b>Install</b>; it then shows in <b>Cursor Settings → MCP</b>.'),
      ],
      tech: t('Button does nothing? Choose <b>Copy setup instead</b> and paste it into <code>~/.cursor/mcp.json</code> (create the file when missing).'),
      rules: t('A project rule in <code>.cursor/rules</code>.'),
    }),
    app({
      id: 'vscode',
      label: 'VS Code / Copilot',
      kind: t('Code editor'),
      method: 'deeplink',
      group: 'code',
      aka: 'github visual studio',
      file: '.vscode/mcp.json',
      steps: [
        t('Click the button to add Memora to VS Code. {action}'),
        t('VS Code opens and asks to add Memora. Click <b>Install</b>, then use Copilot Chat in agent mode.'),
      ],
      tech: t('Button does nothing? Choose <b>Copy setup instead</b>, run <b>MCP: Open User Configuration</b> from the Command Palette and paste it there. VS Code uses <code>servers</code>, not <code>mcpServers</code>.'),
      rules: t('<code>.github/copilot-instructions.md</code> in the repository.'),
    }),
    app({
      id: 'windsurf',
      label: 'Windsurf',
      kind: t('Code editor'),
      method: 'copy',
      group: 'code',
      aka: 'codeium cascade',
      file: '~/.codeium/windsurf/mcp_config.json',
      steps: [
        t('In Windsurf, open <b>Settings → Cascade → MCP servers</b> and choose <b>View raw config</b>.'),
        copySetup,
        t('Paste it into the file and save, then press <b>Refresh</b>. Memora shows up in the list.'),
      ],
      tech: t('Other servers in the file already? Add only the <code>memora</code> entry inside <code>mcpServers</code>.'),
      rules: t("Windsurf's <b>rules</b>: a global rule, or a workspace rule for one project."),
    }),
    app({
      id: 'cline',
      label: 'Cline',
      kind: t('Code editor extension'),
      method: 'copy',
      group: 'code',
      file: 'cline_mcp_settings.json',
      steps: [t('In Cline, click the <b>MCP Servers</b> icon, open <b>Configure</b> and choose <b>Configure MCP Servers</b>.'), copySetup, saved('Cline')],
      tech: [
        only('mcpServers'),
        sse('Cline', '"type": "streamableHttp"'),
        orRun(`cline mcp add memora ${ph.addr} --transport http --header "Authorization: Bearer ${ph.key}" --yes`),
      ].join(' '),
      rules: rules('.clinerules/', '~/Documents/Cline/Rules'),
    }),
    app({
      id: 'kilocode',
      label: 'Kilo Code',
      kind: t('Code editor extension'),
      method: 'copy',
      group: 'code',
      file: '~/.config/kilo/kilo.jsonc',
      steps: [open('~/.config/kilo/kilo.jsonc', 'kilo.jsonc'), copySetup, saved('Kilo Code')],
      tech: [only('mcp'), noOauth('Kilo Code')].join(' '),
      rules: rules('AGENTS.md'),
    }),
    app({
      id: 'opencode',
      label: 'opencode',
      kind: t('Runs in your terminal'),
      method: 'copy',
      group: 'code',
      file: '~/.config/opencode/opencode.json',
      steps: [open('~/.config/opencode/opencode.json', 'opencode.json'), copySetup, saved('opencode')],
      tech: [only('mcp.servers'), noOauth('opencode'), t('Older versions of {app} take the entry directly under {block}.', { app: 'opencode', block: cd('mcp') })].join(' '),
      rules: rules('AGENTS.md', '~/.config/opencode/AGENTS.md'),
    }),
    app({
      id: 'amp',
      label: 'Amp',
      kind: t('Runs in your terminal'),
      method: 'copy',
      group: 'code',
      aka: 'ampcode',
      file: '~/.config/amp/settings.json',
      steps: [open('~/.config/amp/settings.json'), copySetup, saved('Amp')],
      tech: [only('amp.mcpServers'), t('On Windows the file is {file}.', { file: cd('%USERPROFILE%\\.config\\amp\\settings.json') })].join(' '),
      rules: rules('AGENTS.md', '~/.config/amp/AGENTS.md'),
    }),
    app({
      id: 'goose',
      label: 'Goose',
      kind: t('Desktop app & terminal'),
      method: 'copy',
      group: 'code',
      file: '~/.config/goose/config.yaml',
      steps: [open('~/.config/goose/config.yaml'), copySetup, saved('Goose')],
      tech: [only('extensions'), fieldName('Goose', 'uri'), t('In Goose Desktop: <b>Extensions → Add custom extension</b>, with the address and the same header.')].join(' '),
      rules: rules('AGENTS.md', '~/.config/goose/.goosehints'),
    }),
    app({
      id: 'kiro',
      label: 'Kiro',
      kind: t('Code editor'),
      method: 'copy',
      group: 'code',
      file: '~/.kiro/settings/mcp.json',
      steps: [open('~/.kiro/settings/mcp.json', '.kiro/settings/mcp.json'), copySetup, saved('Kiro')],
      tech: only('mcpServers'),
      rules: rules('.kiro/steering/', '~/.kiro/steering/'),
    }),
    app({
      id: 'antigravity',
      label: 'Antigravity',
      kind: t('Code editor'),
      method: 'copy',
      group: 'code',
      aka: 'google',
      file: '~/.gemini/config/mcp_config.json',
      steps: [
        t('In Antigravity, open the agent panel menu <b>…</b> and choose <b>MCP Servers → Manage MCP Servers → View raw config</b>.'),
        copySetup,
        saved('Antigravity'),
      ],
      tech: [only('mcpServers'), orRun(`agy mcp add --type http -H "Authorization: Bearer ${ph.key}" memora ${ph.addr}`)].join(' '),
      rules: rules('AGENTS.md', '~/.gemini/AGENTS.md'),
    }),
    app({
      id: 'junie',
      label: 'Junie',
      kind: t('Runs in your terminal'),
      method: 'copy',
      group: 'code',
      aka: 'jetbrains',
      file: '~/.junie/mcp/mcp.json',
      steps: [open('~/.junie/mcp/mcp.json', '.junie/mcp/mcp.json'), copySetup, saved('Junie')],
      tech: only('mcpServers'),
      rules: rules('.junie/AGENTS.md', '~/.junie/AGENTS.md'),
    }),
    app({
      id: 'qwen',
      label: 'Qwen Code',
      kind: t('Runs in your terminal'),
      method: 'command',
      group: 'code',
      aka: 'alibaba',
      file: '~/.qwen/settings.json',
      steps: [copyCmd, ran('Qwen Code')],
      tech: [inFile('~/.qwen/settings.json', 'mcpServers', 'httpUrl'), t('Qwen Code skips MCP servers in folders it does not trust.')].join(' '),
      rules: rules('QWEN.md', '~/.qwen/QWEN.md'),
    }),
    app({
      id: 'kimi',
      label: 'Kimi Code CLI',
      kind: t('Runs in your terminal'),
      method: 'command',
      group: 'code',
      aka: 'moonshot',
      file: '~/.kimi/mcp.json',
      steps: [copyCmd, t('Paste it in a terminal and press <kbd>Enter</kbd>. Check it with {check}.', { check: cd('kimi mcp test memora') })],
      tech: inFile('~/.kimi/mcp.json', 'mcpServers', 'url'),
      rules: rules('AGENTS.md'),
    }),
    app({
      id: 'trae',
      label: 'Trae',
      kind: t('Code editor'),
      method: 'deeplink',
      group: 'code',
      steps: [oneClick('Trae'), confirm('Trae')],
      tech: t('Button does nothing? Choose <b>Copy setup instead</b>, then in Trae open <b>Settings → MCP → Add → Create Manually</b>, paste it and click <b>Confirm</b>.'),
      rules: rules('.trae/rules/'),
    }),
    app({
      id: 'openhands',
      label: 'OpenHands',
      kind: t('Web app'),
      method: 'copy',
      group: 'code',
      fields: true,
      steps: [
        t('In OpenHands, open <b>Customize → MCP Servers</b> and choose <b>Add custom server</b>. Set the server type to <b>SHTTP</b> and name it <b>memora</b>.'),
        t('Copy your Memora address and paste it as the URL. {action}'),
        t('For authentication choose <b>Bearer token</b> and paste the key as the API key. {key}'),
        t('Click <b>Test connection</b>, then save. It works in new conversations.'),
      ],
      tech: cloudNote('OpenHands'),
      rules: rules('AGENTS.md'),
    }),
    app({
      id: 'claude-desktop',
      label: t('Claude Desktop (older)'),
      kind: t('Versions without Connectors'),
      method: 'copy',
      group: 'chat',
      file: 'claude_desktop_config.json',
      steps: [
        t('In Claude Desktop, open <b>Settings → Developer → Edit Config</b>. On newer versions, pick <b>Claude</b> instead.'),
        copySetup,
        t('Paste it into the file, save, and restart Claude Desktop. It needs Node.js on this computer.'),
      ],
      tech: t('Other servers in the file already? Add only the <code>memora</code> entry inside <code>mcpServers</code>.'),
      rules: claudeRules,
    }),
    app({
      id: 'lmstudio',
      label: 'LM Studio',
      kind: t('Desktop app for local models'),
      method: 'deeplink',
      group: 'chat',
      steps: [oneClick('LM Studio'), confirm('LM Studio')],
      tech: t('Button does nothing? Choose <b>Copy setup instead</b>, then in LM Studio open the <b>Program</b> tab in the right sidebar, choose <b>Install → Edit mcp.json</b> and paste it.'),
      rules: promptRules,
    }),
    app({
      id: 'cherrystudio',
      label: 'Cherry Studio',
      kind: t('Desktop chat app'),
      method: 'deeplink',
      group: 'chat',
      steps: [
        oneClick('Cherry Studio'),
        confirm('Cherry Studio'),
        t('Turn Memora on under <b>Settings → MCP</b>. For an agent, also turn it on under <b>Edit → MCP</b> in the agent menu.'),
      ],
      tech: [
        t('Button does nothing? Choose <b>Copy setup instead</b> and use <b>Settings → MCP → MCP Servers → Add → Import from JSON</b>.'),
        sse('Cherry Studio', '"type": "streamableHttp"'),
        fieldName('Cherry Studio', 'baseUrl'),
      ].join(' '),
      rules: promptRules,
    }),
    app({
      id: 'hermes',
      label: 'Hermes Agent',
      kind: t('Agent on your computer or server'),
      method: 'copy',
      group: 'auto',
      aka: 'nous research',
      file: '~/.hermes/config.yaml',
      steps: [open('~/.hermes/config.yaml'), copySetup, saved('Hermes Agent')],
      tech: [only('mcp_servers'), t('In a running session, type {cmd} to load it.', { cmd: cd('/reload mcp') })].join(' '),
      rules: rules('HERMES.md', '~/.hermes/SOUL.md'),
    }),
    app({
      id: 'openclaw',
      label: 'OpenClaw',
      kind: t('Agent on your computer or server'),
      method: 'command',
      group: 'auto',
      file: '~/.openclaw/openclaw.json',
      steps: [copyCmd, t('Paste it in a terminal and press <kbd>Enter</kbd>. Check it with {check}.', { check: cd('openclaw mcp doctor memora --probe') })],
      tech: [inFile('~/.openclaw/openclaw.json', 'mcp.servers', 'url'), sse('OpenClaw', 'transport: "streamable-http"')].join(' '),
      rules: t('{file} in the OpenClaw workspace ({folder} by default).', { file: cd('AGENTS.md'), folder: cd('~/.openclaw/workspace') }),
    }),
    app({
      id: 'n8n',
      label: 'n8n',
      kind: t('Workflow automation'),
      method: 'copy',
      group: 'auto',
      fields: true,
      steps: [
        t('In a workflow with an <b>AI Agent</b> node, add the tool <b>MCP Client Tool</b>.'),
        t('Paste your Memora address as the <b>Endpoint</b> and choose <b>HTTP Streamable</b> as the server transport. {action}'),
        t('For authentication choose <b>Bearer Auth</b> and make a credential with the key as its token. {key}'),
        t('Set <b>Tools to Include</b> to <b>All</b>, then save the workflow.'),
      ],
      tech: [cloudNote('n8n'), t('Older versions of the node call the field <b>SSE Endpoint</b> and only use the older SSE transport.')].join(' '),
      rules: t("The AI Agent node's system message."),
    }),
    app({
      id: 'http',
      label: t('Other app'),
      kind: t('Any app that takes a server address'),
      method: 'copy',
      group: 'other',
      fields: true,
      aka: 'mcp custom',
      steps: [
        t('Copy your Memora address. {action}'),
        t('Copy the key. The app takes it where it asks for a key, token or password. {key}'),
        t('Paste both into the app and save. Does it take a JSON setup instead? The ready-made one is under <b>Technical details</b>.'),
      ],
      tech: t('Memora speaks MCP over streamable HTTP. Apps send the key in the header <code>Authorization: Bearer &lt;key&gt;</code>.'),
      rules: promptRules,
    }),
  ];
}

/** What the search box matches for an app. */
export function appSearchText(s: ClientSnippet): string {
  return [s.label, s.kind, t(s.how), s.aka || ''].join(' ').toLowerCase();
}

/** The app with this id, filled in with `secret` when given. */
export function appById(id: string, secret?: string | null): ClientSnippet | undefined {
  return snippets(secret).find((s) => s.id === id);
}

/** A plain name for an agent made for this app: "VS Code / Copilot" -> "VS Code". */
function appAgentName(s: ClientSnippet): string {
  if (s.id === 'http') return 'Agent';
  return s.label.replace(/\s*\(.*?\)\s*/g, ' ').split(' / ')[0].trim();
}

/** Each app wears its own logo; "Other app" (any custom harness) gets a plug. */
const PLUG = '<path d="M9 3v4.5M15 3v4.5M6.5 7.5h11v3.5a5.5 5.5 0 0 1-11 0Z"/><path d="M12 16.5V21"/>';
const APP_LOOK: Record<string, { logo?: string; c?: string }> = {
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
  http: { c: 'var(--text-2)' },
};

/** The app id for an id or a (translated) label. */
function lookOf(idOrLabel: string): { logo?: string; c?: string } | undefined {
  if (APP_LOOK[idOrLabel]) return APP_LOOK[idOrLabel];
  const s = snippets().find((x) => x.label === idOrLabel);
  return s ? APP_LOOK[s.id] : undefined;
}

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
/* An agent's coin with its app as a small badge (monitoring views; the sidebar keeps the plain coin). */
.ag-wa{position:relative;display:inline-flex;flex:none;line-height:0}
.ag-wa>.cn-app{position:absolute;right:-3px;bottom:-3px;box-shadow:0 0 0 2px var(--panel,var(--surface-1))}

`;

/** A rounded-square icon for an app, by id or label (agents get round coins; apps get squares). */
export function appIconHTML(app: string | null | undefined, size = 32): string {
  useStyles('cn-app-css', APP_CSS);
  const l = app ? lookOf(app) : undefined;
  const logo = l?.logo ? appLogo(l.logo) : undefined;
  if (logo) return `<span class="cn-app logo" aria-hidden="true" style="--s:${size}px"><svg viewBox="0 0 24 24">${logo.svg}</svg></span>`;
  return l
    ? `<span class="cn-app plug" aria-hidden="true" style="--s:${size}px"><svg viewBox="0 0 24 24">${PLUG}</svg></span>`
    : `<span class="cn-app none" aria-hidden="true" style="--s:${size}px">?</span>`;
}

/** An agent's coin with its app's icon as a badge, when the app is known. */
export function withAppBadge(coin: string, app: string | null | undefined, size: number): string {
  if (!app || !lookOf(app)) return coin;
  return `<span class="ag-wa">${coin}${appIconHTML(app, Math.max(14, Math.round(size * 0.46)))}</span>`;
}

const CSS = `
.cn-wz{min-width:0}

.cn-prog{margin:0 0 22px}
.cn-prog ol{display:flex;align-items:center;gap:0;margin:0;padding:0;list-style:none;min-width:0}
.cn-prog li{display:flex;align-items:center;flex:1 1 auto;min-width:0}
.cn-prog li:last-child{flex:0 0 auto}
.cn-prog li button{flex:none}
.cn-prog li:not(:last-child)::after{content:"";flex:1;height:1.5px;margin:0 10px;border-radius:2px;background:var(--line-strong);min-width:12px}
.cn-prog li.done:not(:last-child)::after{background:var(--accent-line)}
.cn-prog button{display:flex;align-items:center;gap:8px;min-width:0;padding:4px 6px 4px 4px;margin:-4px -6px -4px -4px;border-radius:99px;
  color:var(--muted);font-size:13px;font-weight:600;white-space:nowrap}
.cn-prog button:not(:disabled):hover{color:var(--fg)}
.cn-prog button:disabled{cursor:default}
.cn-prog .n{display:grid;place-items:center;width:24px;height:24px;border-radius:50%;flex:none;font-size:12px;font-weight:720;
  border:1.5px solid var(--line-strong);color:var(--muted);background:var(--surface-1)}
.cn-prog .n .cc-i{width:13px;height:13px;stroke-width:2.8}
.cn-prog .l{overflow:hidden;text-overflow:ellipsis}
.cn-prog .on button{color:var(--fg)}
.cn-prog .on .n{background:var(--accent);border-color:var(--accent);color:var(--on-accent)}
.cn-prog .done button{color:var(--text-2)}
.cn-prog .done .n{background:var(--accent-soft);border-color:var(--accent-line);color:var(--accent)}
.cn-prog-m{display:none}
.cn-same{display:flex;gap:10px;align-items:flex-start;padding:11px 13px;border-radius:var(--r-sm);margin:0 0 16px;font-size:12.5px;line-height:1.5;
  color:var(--text-2);border:1px solid var(--accent-line);background:color-mix(in srgb,var(--accent) 6%,var(--surface-1))}
.cn-same .ic{display:grid;color:var(--accent);margin-top:1px}
.cn-same b{color:var(--fg)}

.cn-h{margin:0;font-size:18px;font-weight:650;letter-spacing:-.015em;line-height:1.3;outline:none}
.cn-sub{margin:6px 0 20px;font-size:13.5px;color:var(--muted);line-height:1.55}
.cn-sub code,.cn-note code,.cn-where code,.cn-steps code{font:500 12px var(--mono);padding:1px 5px;border-radius:5px;
  background:var(--surface-2);border:1px solid var(--line);word-break:break-word}
.cn-link{display:inline;padding:0;font:inherit;font-weight:620;color:var(--accent);background:none;border:0;cursor:pointer;
  text-decoration:underline;text-decoration-color:color-mix(in srgb,var(--accent) 35%,transparent);text-underline-offset:3px}
.cn-link:hover{text-decoration-color:var(--accent)}
.cn-link:focus-visible{border-radius:4px}
.cn-meta{display:flex;align-items:center;flex-wrap:wrap;gap:6px 10px;margin:6px 0 18px;font-size:13px;color:var(--muted)}
.cn-meta .sep{width:3px;height:3px;border-radius:50%;background:var(--text-3)}
.cn-sub.cn-kind{margin:4px 0 18px}

.cn-search{position:relative;display:block;margin:0 0 20px}
.cn-search svg{position:absolute;left:13px;top:50%;width:16px;height:16px;margin-top:-8px;color:var(--muted);pointer-events:none}
.cn-search .ui-input{padding-left:38px;height:42px;border-radius:var(--r-sm)}
.cn-group{margin:0 0 18px}
.cn-group[hidden]{display:none}
.cn-group>h4{display:flex;align-items:baseline;flex-wrap:wrap;gap:2px 8px;margin:0 0 10px;font-size:14px;font-weight:650;color:var(--fg)}
.cn-group>h4 span{font-weight:500;color:var(--muted)}
.cn-grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(220px,1fr));gap:8px}
.cn-tile{display:flex;align-items:center;gap:11px;padding:10px 12px;min-height:60px;border-radius:var(--r-sm);min-width:0;text-align:left;
  border:1px solid var(--line);background:transparent;color:var(--fg);transition:background .15s}
.cn-tile:hover{background:var(--hover)}
.cn-tile:focus-visible{outline:none;box-shadow:0 0 0 3px var(--accent-soft);border-color:var(--accent-line)}
.cn-tile[aria-pressed=true]{border-color:var(--accent-line);background:var(--accent-soft)}
.cn-tile .tx{flex:1;min-width:0}
.cn-tile b{display:block;font-size:14px;font-weight:600;line-height:1.3;overflow-wrap:anywhere}
.cn-tile small{display:block;font-size:12px;color:var(--muted);margin-top:2px;line-height:1.35}
.cn-how{display:inline-flex;align-items:center;gap:4px;margin-top:5px;height:20px;padding:0 7px;border-radius:99px;font-size:11px;font-weight:650;
  white-space:nowrap;color:var(--text-2);background:var(--surface-2)}
.cn-how .cc-i{width:12px;height:12px}
.cn-how.one{color:var(--accent);background:var(--accent-soft)}
.cn-tile .cn-in{display:inline-flex;align-items:center;gap:4px;color:var(--text-2);font-weight:600}
.cn-tile .cn-in .cc-i{width:12px;height:12px;color:var(--ok)}
.cn-tile .go{display:none}
.cn-empty{padding:18px 4px;text-align:center;color:var(--muted);font-size:13px}

.cn-acc{grid-template-columns:1fr}
.cn-mix{margin:16px 0 0}
.cn-mix[hidden]{display:none}
.cn-mixh{margin:0 0 10px;font-size:12.5px;line-height:1.5;color:var(--muted)}
.cn-mixh b{display:block;margin-bottom:2px;font-size:13px;font-weight:650;color:var(--fg)}
.cn-mixs{margin:8px 0 0;font-size:12.5px;line-height:1.5;color:var(--text-2)}
.cn-mixs:empty{display:none}
.cn-cust{display:flex;align-items:center;gap:12px;width:100%;margin:16px 0 0;padding:12px 14px;border-radius:12px;text-align:left;min-width:0;
  color:var(--fg);border:1px dashed var(--line-strong);background:transparent;transition:background .15s,border-color .15s}
.cn-cust:hover{background:var(--hover)}
.cn-cust:focus-visible{outline:none;box-shadow:0 0 0 3px var(--accent-soft);border-color:var(--accent-line)}
.cn-cust[aria-pressed=true]{border-style:solid;border-color:var(--accent-line);background:var(--accent-soft)}
.cn-cust .ic{display:grid;place-items:center;width:30px;height:30px;flex:none;border-radius:9px;color:var(--muted);background:var(--surface-2)}
.cn-cust[aria-pressed=true] .ic{color:var(--accent);background:var(--surface-1)}
.cn-cust .tx{flex:1;min-width:0}
.cn-cust b{display:block;font-size:14px;font-weight:600}
.cn-cust small{display:block;margin-top:2px;font-size:12.5px;color:var(--muted);line-height:1.45}
.cn-custom{margin-top:18px;padding-top:18px;border-top:1px solid var(--line)}
.cn-custom[hidden]{display:none}
.cn-done{display:flex;align-items:center;gap:12px;padding:14px;border-radius:var(--r-sm);border:1px solid color-mix(in srgb,var(--ok) 35%,var(--line));
  background:var(--ok-soft)}
.cn-done .tx{flex:1;min-width:0}
.cn-done b{display:block;font-size:14px}
.cn-done small{display:block;font-size:12.5px;color:var(--muted);margin-top:1px}

.cn-note{display:flex;gap:12px;align-items:flex-start;padding:13px 14px;border-radius:var(--r-sm);margin:0 0 18px;font-size:13px;line-height:1.55;
  border:1px solid transparent;background:var(--surface-2)}
.cn-note .ic{display:grid;place-items:center;width:30px;height:30px;border-radius:9px;flex:none;background:var(--ok-soft);color:var(--ok)}
.cn-note .tx{flex:1;min-width:0}
.cn-note b{color:var(--fg)}
.cn-key{display:flex;align-items:center;gap:12px;padding:12px 12px 12px 14px;margin:0 0 18px;border-radius:var(--r-sm);min-width:0;
  border:1px solid transparent;background:var(--surface-2)}
.cn-key .kt{flex:1;min-width:0}
.cn-key .kt b{display:block;font-size:13px;font-weight:650}
.cn-key code{display:block;font:500 12.5px/1.4 var(--mono);color:var(--text-2);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.cn-key code.full{white-space:normal;word-break:break-all}
.cn-key .acts{display:flex;gap:6px;flex:none}
.cn-key .btn{height:32px}
.cn-once{display:flex;gap:10px;align-items:flex-start;padding:11px 13px;border-radius:var(--r-sm);margin:0 0 10px;font-size:12.5px;line-height:1.5;
  border:1px solid color-mix(in srgb,var(--warn) 45%,transparent);background:var(--warn-soft)}
.cn-once .cc-i{color:var(--warn);margin-top:1px}
.cn-unlock{padding:14px;margin:0 0 18px;border-radius:var(--r-sm);border:1px solid var(--accent-line);background:color-mix(in srgb,var(--accent) 5%,var(--surface-1))}
.cn-unlock .hd{display:flex;gap:12px;align-items:flex-start;margin:0 0 12px}
.cn-unlock .ic{display:grid;place-items:center;width:32px;height:32px;border-radius:9px;flex:none;background:var(--accent-soft);color:var(--accent)}
.cn-unlock .hd b{display:block;font-size:14px;font-weight:680}
.cn-unlock .hd small{display:block;margin-top:2px;font-size:12.5px;color:var(--muted);line-height:1.5}
.cn-unlock .row{display:flex;gap:8px}
.cn-unlock .row .ui-input{flex:1}
.cn-unlock .row .btn{height:42px;padding:0 16px;border-radius:var(--r-sm)}
.cn-unlock .alt{margin:10px 0 0;font-size:12.5px;color:var(--muted)}
.cn-steps{margin:0 0 18px;padding:0;list-style:none;counter-reset:step;font-size:13.5px;line-height:1.6;min-width:0}
.cn-steps li{position:relative;margin:0 0 12px;padding-left:34px;min-width:0}
.cn-steps li:not(.code)::before{counter-increment:step;content:counter(step);position:absolute;left:0;top:0;width:23px;height:23px;
  border-radius:50%;display:grid;place-items:center;font-size:11.5px;font-weight:720;color:var(--text-2);background:var(--surface-2);
  border:1px solid var(--line-strong)}
.cn-steps li.code{padding-left:34px}
.cn-steps li{padding-bottom:6px}
.cn-steps li:not(:last-child)::after{content:"";position:absolute;left:11px;top:29px;bottom:-6px;width:1.5px;border-radius:2px;background:var(--line)}
.cn-steps .cn-key{margin:10px 0 0}
.cn-later{display:flex;align-items:center;gap:8px;margin:8px 0 0;padding:9px 12px;border-radius:var(--r-sm);border:1px dashed var(--line-strong);font-size:12.5px;color:var(--muted)}
.cn-later .cc-i,.cn-later svg{width:14px;height:14px;flex:none}
.cn-wz .cn-tech .cc-copy{display:grid;place-items:center}
.cn-wz .cn-tech .cc-code{border-radius:var(--r-sm);padding-right:46px}
.cn-tech .cn-tk{margin:12px 0 0;font-size:12px;color:var(--muted)}
.cn-wz .cc-code-wrap{min-width:0;max-width:100%}
.cn-wz .cc-code{max-width:100%;border-radius:8px 8px 0 0;max-height:300px;padding-right:14px}
.cn-wz .cc-copy{display:none}
.cn-copy{display:flex;align-items:center;justify-content:space-between;gap:10px;padding:8px 8px 8px 14px;border:1px solid var(--line);border-top:0;
  border-radius:0 0 8px 8px;background:var(--surface-2);font-size:12px;color:var(--muted)}
.cn-copy .btn{height:34px;border-radius:var(--r-sm)}
.cn-test{padding:16px;border-radius:var(--r);border:1px solid var(--line);background:transparent}
.cn-test p{margin:12px 0 8px;font-size:12.5px;color:var(--muted);line-height:1.5}
.cn-ask{display:flex;align-items:center;gap:8px;padding:8px 6px 8px 12px;border-radius:var(--r-sm);background:var(--surface-2);border:1px solid var(--line);
  font-size:13px;min-width:0}
.cn-ask span{flex:1;min-width:0}
.cn-ask .cc-ibtn{width:34px;height:34px}
.cn-live{display:flex;align-items:center;gap:10px;font-size:13px;color:var(--text-2);min-height:24px;line-height:1.45}
.cn-live b{color:var(--fg);font-weight:650}
.cn-live .pulse{position:relative;width:10px;height:10px;flex:none;border-radius:50%;background:var(--accent)}
.cn-live .pulse::after{content:"";position:absolute;inset:-4px;border-radius:50%;border:2px solid var(--accent);opacity:0;animation:cnPulse 1.6s ease-out infinite}
@keyframes cnPulse{0%{opacity:.7;transform:scale(.5)}100%{opacity:0;transform:scale(1.4)}}
.cn-live .ok{display:grid;place-items:center;width:22px;height:22px;flex:none;border-radius:50%;background:var(--ok);color:var(--surface-1)}
.cn-live .ok .cc-i{width:13px;height:13px;stroke-width:3}
.cn-live.on{color:var(--ok)}
.cn-live.on b{color:var(--ok)}
.cn-live code{font:500 12px var(--mono)}
.cn-live .grow{flex:1;min-width:0}
.cn-live .btn{flex:none;height:34px;border-radius:var(--r-sm)}
.cn-live .btn .cc-i{width:14px;height:14px;margin:0 0 0 2px}

.cn-steps .cn-pre{margin:8px 0 0;border-radius:8px 8px 0 0;white-space:pre-wrap;word-break:break-all;max-height:220px}
.cn-steps .cn-copy{margin:0}
.cn-act{display:flex;align-items:center;flex-wrap:wrap;gap:8px 16px;margin-top:10px}
.cn-act .btn.primary{height:40px;padding:0 18px;border-radius:var(--r-sm)}
.cn-key.once{border-color:color-mix(in srgb,var(--warn) 45%,transparent);background:var(--warn-soft)}
.cn-key .kt small{display:block;margin-top:3px;font-size:12px;line-height:1.45;color:var(--text-2)}
.cn-wait-sub{margin:6px 0 0 20px;font-size:12.5px;color:var(--muted);line-height:1.5}
.cn-test .cn-ask{margin-top:12px}
.cn-test.mini{padding:10px 14px;margin:0 0 16px}
.cn-test:empty,.cn-test:has(>[data-live]:empty){display:none}
.cn-ok{display:flex;gap:14px;align-items:flex-start}
.cn-ok .big{display:grid;place-items:center;width:40px;height:40px;flex:none;border-radius:50%;background:var(--ok);color:var(--surface-1)}
.cn-ok .big .cc-i{width:22px;height:22px;stroke-width:3}
.cn-ok .tx{flex:1;min-width:0}
.cn-ok h4{margin:1px 0 2px;font-size:16px;font-weight:650;color:var(--ok)}
.cn-ok p{margin:2px 0 0;font-size:13px;line-height:1.5;color:var(--text-2)}
.cn-ok p b{color:var(--fg)}
.cn-ok .btn{margin-top:10px;height:36px;border-radius:var(--r-sm)}
.cn-test.won{border-color:color-mix(in srgb,var(--ok) 40%,var(--line));background:var(--ok-soft)}
.cn-trouble{margin:16px 0 0;padding:14px 0 0;border-top:1px solid var(--line)}
.cn-trouble h4{margin:0 0 8px;font-size:13.5px;font-weight:680}
.cn-q{border:1px solid var(--line);border-radius:var(--r-sm);margin:0 0 6px;background:var(--surface-1)}
.cn-q>summary{display:flex;align-items:center;gap:8px;padding:10px 12px;font-size:13px;font-weight:620;cursor:pointer;list-style:none;border-radius:var(--r-sm)}
.cn-q>summary::-webkit-details-marker{display:none}
.cn-q>summary:hover{background:var(--hover)}
.cn-q>summary:focus-visible{outline:2px solid var(--accent);outline-offset:2px}
.cn-q>summary .cc-i{width:15px;height:15px;color:var(--muted);transition:transform .18s var(--ease)}
.cn-q[open]>summary .cc-i{transform:rotate(90deg)}
.cn-q>div{padding:0 12px 12px 35px;font-size:12.5px;line-height:1.55;color:var(--text-2)}
.cn-q>div p{margin:0 0 6px}
.cn-q code{font:500 12px var(--mono);word-break:break-all}
.cn-q .row{display:flex;flex-wrap:wrap;gap:6px;margin-top:8px}
.cn-q ul{margin:0;padding-left:18px}
.cn-tech{margin:18px 0 0;border:1px solid var(--line);border-radius:var(--r-sm)}
.cn-tech>summary{display:flex;align-items:center;gap:8px;padding:11px 14px;font-size:13px;font-weight:620;color:var(--text-2);cursor:pointer;
  list-style:none;border-radius:var(--r-sm)}
.cn-tech>summary::-webkit-details-marker{display:none}
.cn-tech>summary:hover{background:var(--hover);color:var(--fg)}
.cn-tech>summary:focus-visible{outline:2px solid var(--accent);outline-offset:2px}
.cn-tech>summary .cc-i{width:15px;height:15px;color:var(--muted);transition:transform .18s var(--ease)}
.cn-tech[open]>summary .cc-i{transform:rotate(90deg)}
.cn-tech>div{padding:2px 14px 14px;font-size:12.5px;line-height:1.55;color:var(--text-2);min-width:0}
.cn-tech h5{margin:12px 0 5px;font-size:12px;font-weight:680;color:var(--fg)}
.cn-tech p{margin:6px 0 0}
.cn-tech code{font:500 12px var(--mono);padding:1px 5px;border-radius:5px;background:var(--surface-2);border:1px solid var(--line);word-break:break-word}
.cn-tech pre{margin:0;padding:10px 12px;border-radius:var(--r-sm);background:var(--surface-2);border:1px solid var(--line);font:500 12px/1.5 var(--mono);
  white-space:pre-wrap;word-break:break-all;color:var(--text-2);max-height:220px;overflow:auto}

.cn-wz{container:cnwz/inline-size}
.cn-fp{display:grid;grid-template-columns:minmax(0,1fr);gap:14px;margin:0 0 16px}
/* Narrow: the count comes first so it stays in view after copying. */
.cn-count{order:-1}
.cn-count .nr{display:flex;align-items:center;gap:12px;margin-top:6px}
.cn-count .nr .n{margin:0}
@container cnwz (min-width:720px){
  .cn-fp{grid-template-columns:minmax(0,1fr) 240px;align-items:start}
  .cn-count{order:0;position:sticky;top:90px}
  .cn-count .nr{display:block;margin:0}
  .cn-count .nr .n{margin:8px 0 2px}
  .cn-count ul{max-height:260px}
}
.cn-cards{display:flex;flex-direction:column;gap:10px;min-width:0}
.cn-card{padding:14px;border-radius:var(--r-sm);border:1px solid var(--line);background:var(--surface-0);min-width:0}
.cn-card.rec{border-color:var(--accent-line);box-shadow:inset 0 0 0 1px var(--accent-line)}
.cn-card h4{display:flex;align-items:center;flex-wrap:wrap;gap:4px 8px;margin:0 0 8px;font-size:13.5px;font-weight:680}
.cn-card .tag{font-size:11.5px;font-weight:600;color:var(--accent)}
.cn-card blockquote{margin:0 0 10px;padding:10px 12px;border-radius:var(--r-sm);background:var(--surface-2);border:1px solid var(--line);
  font-size:13px;line-height:1.55;color:var(--text-2)}
.cn-card .row{display:flex;justify-content:flex-end}
.cn-card .btn{height:36px;border-radius:var(--r-sm)}
.cn-count{padding:14px;border-radius:var(--r-sm);border:1px solid var(--line);background:var(--surface-0);min-width:0}
.cn-count h4{display:flex;align-items:center;gap:8px;margin:0;font-size:12.5px;font-weight:650;color:var(--text-2)}
.cn-count .n{display:block;margin:8px 0 2px;font-size:40px;font-weight:300;line-height:1;letter-spacing:-.03em;font-variant-numeric:tabular-nums;
  transform-origin:left center}
.cn-count .n.bump{animation:cnBump .5s ease-out}
@keyframes cnBump{0%{transform:scale(1)}40%{transform:scale(1.14);color:var(--ok)}100%{transform:scale(1)}}
.cn-count .sub{margin:0;font-size:12.5px;line-height:1.5;color:var(--muted)}
.cn-count.got .sub{color:var(--ok);font-weight:620}
.cn-count .wr{display:flex;align-items:center;gap:7px;min-height:18px;margin:8px 0 0;font-size:12px;color:var(--text-2)}
.cn-count .wr:empty{display:none}
.cn-count .wr i{width:7px;height:7px;flex:none;border-radius:50%;background:var(--accent);animation:cnBlink 1.2s ease-in-out infinite}
@keyframes cnBlink{0%,100%{opacity:.3}50%{opacity:1}}
.cn-count ul{list-style:none;margin:10px 0 0;padding:0;display:flex;flex-direction:column;gap:5px;max-height:170px;overflow:auto}
.cn-count ul:empty{display:none}
.cn-count li{display:flex;align-items:center;gap:7px;padding:7px 9px;border-radius:8px;background:var(--surface-2);font-size:12.5px;min-width:0}
.cn-count li .cc-i{width:14px;height:14px;flex:none;color:var(--accent)}
.cn-count li span{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.cn-count li.new{animation:cnIn .4s ease-out}
@keyframes cnIn{from{opacity:0;transform:translateY(-5px)}to{opacity:1;transform:none}}
.cn-count .hint{margin:10px 0 0;font-size:12px;line-height:1.5;color:var(--text-2)}
.cn-more{margin:4px 0 0;border:1px solid var(--line);border-radius:var(--r-sm)}
.cn-more>summary{display:flex;align-items:center;gap:8px;padding:12px 14px;font-size:13.5px;font-weight:650;cursor:pointer;list-style:none;border-radius:var(--r-sm)}
.cn-more>summary::-webkit-details-marker{display:none}
.cn-more>summary:hover{background:var(--hover)}
.cn-more>summary:focus-visible{outline:2px solid var(--accent);outline-offset:2px}
.cn-more>summary .cc-i{width:15px;height:15px;color:var(--muted);transition:transform .18s var(--ease)}
.cn-more[open]>summary .cc-i{transform:rotate(90deg)}
.cn-more>summary small{font-size:12px;font-weight:500;color:var(--muted)}
.cn-more>div{padding:4px 14px 14px;min-width:0}
.cn-more .lead{margin:0 0 12px;font-size:12.5px;line-height:1.5;color:var(--muted)}

.cn-where{display:flex;gap:12px;align-items:flex-start;padding:13px 14px;border-radius:var(--r-sm);border:1px solid transparent;background:var(--surface-2);
  font-size:13px;line-height:1.55;margin:0 0 16px}
.cn-where .ic{display:grid;place-items:center;width:30px;height:30px;border-radius:9px;flex:none;background:var(--surface-1);color:var(--muted);
  border:1px solid var(--line)}
.cn-where b.k{display:block;font-size:12px;color:var(--muted);font-weight:650;margin-bottom:1px}
.cn-pstyle{display:flex;flex-wrap:wrap;width:fit-content;overflow:visible;margin:0 0 8px}
.cn-pstyle .rec{font-size:11.5px;font-weight:600;color:var(--accent);margin-left:6px}
.cn-pdesc{margin:0 0 12px;font-size:12.5px;color:var(--muted);line-height:1.5}
.cn-ptabs{margin:0 0 10px}
.cn-ptabs .rec{font-size:11.5px;font-weight:600;color:var(--accent);margin-left:6px}
.cn-prompt .cc-code{white-space:pre-wrap;word-break:break-word;max-height:300px}
.cn-doc{display:inline-flex;align-items:center;gap:6px;margin-top:16px;font-size:13px;font-weight:620;color:var(--accent)}
.cn-doc .cc-i{width:15px;height:15px}

@media (max-width:760px){
  .cn-prog{margin-bottom:18px}
  .cn-prog li:not(:last-child)::after{margin:0 6px;min-width:8px}
  .cn-prog li:not(.on) .l{display:none}
  .cn-prog li.on{flex:1 1 auto}
  .cn-prog li:not(.on){flex:0 1 auto}
  .cn-prog li:not(.on):not(:last-child){flex:1 1 0}
  .cn-h{font-size:17px}
  /* The apps as one list of rows: icon, name over its kind (or who already uses it), how it connects at the end. */
  .cn-grid{grid-template-columns:minmax(0,1fr);gap:0;border:1px solid var(--line);border-radius:var(--r-sm);overflow:hidden}
  .cn-tile{gap:12px;padding:10px 12px;min-height:60px;border:0;border-radius:0}
  .cn-tile:not([hidden])~.cn-tile{border-top:1px solid var(--line)}
  .cn-tile:focus-visible{box-shadow:inset 0 0 0 2px var(--accent-line)}
  .cn-tile .tx{display:grid;grid-template-columns:minmax(0,1fr) auto;align-items:center;column-gap:10px}
  .cn-tile b{font-size:14.5px;overflow-wrap:break-word}
  .cn-tile small{grid-column:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
  .cn-how{grid-column:2;grid-row:1/3;margin:0}
  .cn-group>h4 span{flex-basis:100%}
  .cn-key{flex-wrap:wrap}
  .cn-key .acts{width:100%}
  .cn-key .acts .btn{flex:1;height:40px}
  .cn-unlock .row{flex-direction:column}
  .cn-unlock .row .ui-input{flex:none}
  .cn-unlock .row .btn{height:46px}
  .cn-steps li,.cn-steps li.code{padding-left:32px}
  .cn-steps li.code{padding-left:0}
  .cn-wait-sub{margin-left:0}
}
@media (prefers-reduced-motion:reduce){
  .cn-live .pulse::after,.cn-count .n.bump,.cn-count li.new,.cn-count .wr i{animation:none}
  .cn-q>summary .cc-i,.cn-tech>summary .cc-i,.cn-more>summary .cc-i,.cn-cust{transition:none}
}
`;

type StepId = 'app' | 'access' | 'setup' | 'prompt';
const STEP_LABEL: Record<StepId, string> = { app: t('App'), access: t('Name & access'), setup: t('Set up'), prompt: t('First prompt') };

interface WizardOptions {
  /** Set up this existing agent; without it the wizard makes a new agent. */
  agent?: ConnectKey;
  /** The app: preselected for a new agent, or the app the agent is used with. */
  client?: string;
  /** The agent's secret, when the caller already has it (just created or rolled). */
  secret?: string;
  /** The secret was just made and is shown this once. */
  fresh?: boolean;
  /** Names already taken, so the suggested name is unique. */
  names?: string[];
  /** Agents that exist, with the app each one belongs to ('' when unknown), for the one-agent-per-app notice. */
  existing?: { name: string; app: string }[];
  /** Make the agent; null when it failed (the caller toasts). */
  createAgent: (name: string, perms: Permissions) => Promise<{ key: ConnectKey; secret: string } | null>;
  /** The agent is used with this app from now on. */
  onAppChosen?: (keyId: string, clientId: string) => void;
  /** A key was made or rolled, or an app connected: the caller may repaint. */
  onChange?: () => void;
  /** Footer buttons belong to the caller: show or hide Back, label Next. */
  setNav: (nav: { back: boolean; next: string }) => void;
  /** The chosen app, for the sheet's subtitle. */
  setSub?: (sub: string) => void;
  /** After every repaint: where the run is, for a summary beside it. */
  onInfo?: (info: WizardInfo) => void;
  /** Offered once connected: open the agent's own page. */
  onOpenAgent?: (keyId: string) => void;
}

export interface WizardInfo {
  step: StepId;
  /** The chosen app, if any. */
  client: ClientSnippet | null;
  /** The agent, once it is made (or the one being set up). */
  agent: ConnectKey | null;
  /** The name typed so far (new agent, before it is made). */
  name: string;
  /** "Read & write · all tools" and the like. */
  access: string;
  /** The key id of the agent that connected (an OAuth sign-in makes its own). */
  connectedId: string;
  /** Its first call (or sign-in) arrived while the run was open. */
  connected: boolean;
}

export interface Wizard {
  back: () => void;
  info: () => WizardInfo;
  /** Moves on; resolves true once the last step is done. */
  next: () => Promise<boolean>;
  destroy: () => void;
}

const ICON = {
  lock: '<svg class="cc-i" viewBox="0 0 24 24" aria-hidden="true"><rect x="5" y="11" width="14" height="10" rx="2"/><path d="M8 11V8a4 4 0 0 1 8 0v3"/></svg>',
  file: '<svg class="cc-i" viewBox="0 0 24 24" aria-hidden="true"><path d="M7 3h7l5 5v13H7z"/><path d="M14 3v5h5"/></svg>',
  info: '<svg class="cc-i" viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 8h.01"/></svg>',
  pin: '<svg class="cc-i" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 21s-7-6.2-7-11.5a7 7 0 0 1 14 0C19 14.8 12 21 12 21z"/><circle cx="12" cy="9.5" r="2.5"/></svg>',
  chev: '<svg class="cc-i go" viewBox="0 0 24 24" aria-hidden="true" style="color:var(--muted)"><path d="m9 6 6 6-6 6"/></svg>',
  right: '<svg class="cc-i" viewBox="0 0 24 24" aria-hidden="true"><path d="m9 6 6 6-6 6"/></svg>',
  bolt: '<svg class="cc-i" viewBox="0 0 24 24" aria-hidden="true"><path d="M13 3 5 14h6l-1 7 8-11h-6z"/></svg>',
  sliders: '<svg class="cc-i" viewBox="0 0 24 24" aria-hidden="true"><path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="17" r="2"/></svg>',
};

/** How much an agent may do in the access step: a whole level, ready-made lists, or tool by tool. */
type Access = 'rw' | 'ro' | 'mix' | 'custom';

const sameSet = (a: readonly string[], b: readonly string[]): boolean => a.length === b.length && a.every((x) => b.includes(x));

/** The same scopes and tools. */
function samePerms(a: Permissions, b: Permissions): boolean {
  if (!sameSet(a.scopes, b.scopes)) return false;
  if (a.tools === '*' || b.tools === '*') return a.tools === b.tools;
  return sameSet(a.tools, b.tools);
}

/** After this long without a note the "did you send it?" hint shows (ms). */
const NO_NOTE_HINT = 180_000;

export function mountConnectWizard(host: HTMLElement, o: WizardOptions): Wizard {
  useStyles('cn-css', CSS);
  useFormStyles();
  const forAgent = !!o.agent;
  let agent: ConnectKey | null = o.agent || null;
  const secrets = new Map<string, string>();
  const fresh = new Set<string>();
  if (agent && o.secret) {
    secrets.set(agent.id, o.secret);
    if (o.fresh) fresh.add(agent.id);
  }
  let client = o.client && appById(o.client) ? o.client : '';
  /** The app step is part of this run: always for a new agent, never once an agent has its app. */
  const picking = !forAgent || !client;
  // A new agent always passes the name step, whatever the app (sign-in apps too).
  let step: StepId = forAgent ? (picking ? 'app' : 'setup') : client ? 'access' : 'app';
  let name = '';
  let nameEdited = false;
  let access: Access = 'rw';
  /** The ready-made lists pressed; all of them is the same as All tools. */
  let mix: string[] = [];
  let custom: Permissions | null = null;
  let editor: PermEditor | null = null;
  /** A sign-in app: the name and access it gets once it connects. */
  let pending: { name: string; perms: Permissions } | null = null;
  /** The agent whose permissions the access step shows. */
  let accessOf = '';
  let shown = false;
  let promptKind: 'full' | 'short' | '' = '';
  let promptStyle = savedPromptStyle();
  let moreOpen = false;
  let techOpen = false;
  let destroyed = false;

  const secret = (): string => (agent && secrets.get(agent.id)) || '';
  const cur = (): ClientSnippet | undefined => (client ? appById(client, secret()) : undefined);
  const steps = (): StepId[] => {
    if (forAgent) return picking ? ['app', 'setup', 'prompt'] : ['setup', 'prompt'];
    return ['app', 'access', 'setup', 'prompt'];
  };
  const reachable = (id: StepId): boolean => {
    if (id === 'app') return true;
    const c = cur();
    if (!c) return false;
    if (id === 'access') return !forAgent;
    return forAgent || !!agent || (!!c.oauth && !!pending);
  };
  /** The permissions picked in the access step so far. */
  const permsNow = (): Permissions | null => {
    if (access === 'custom') return editor ? editor.read() : custom;
    if (access === 'mix') return mixToPerms(cachedPresets() || [], mix);
    return presetPerms(access);
  };
  /** The access step shows these permissions: a level, the lists that give them, or tool by tool. */
  const showAccess = (p: Permissions): void => {
    mix = [];
    custom = null;
    if (p.tools === '*' && sameSet(p.scopes, ['mcp', 'read', 'write'])) access = 'rw';
    else if (p.tools === '*' && sameSet(p.scopes, ['mcp', 'read'])) access = 'ro';
    else {
      mix = mixFromPerms(cachedPresets() || [], p, cachedCatalog());
      access = mix.length ? 'mix' : 'custom';
      if (!mix.length) custom = p;
    }
  };
  /** "Reader + Boards · Can read and change · Only 52 chosen tools", or the plain summary. */
  const accessText = (p: Permissions): string => {
    if (!mix.length) return summaryText(p);
    const all = isAllMix(cachedPresets() || [], mix);
    return `${mixLabel(mix, mixName)} · ${all ? t('All tools') : summaryText(p)}`;
  };
  const defaultName = (): string => {
    const c = cur();
    const base = c ? appAgentName(c) : 'Agent';
    const taken = new Set((o.names || []).map((n) => n.trim().toLowerCase()));
    if (!taken.has(base.toLowerCase())) return base;
    for (let i = 2; ; i++) if (!taken.has(`${base} ${i}`.toLowerCase())) return `${base} ${i}`;
  };

  let watchFor = '';
  let stopWatch = (): void => {};
  let connected: { name: string; what: string; at: number } | null = null;
  let connectedId = '';
  let connectedPerms: Permissions | null = null;
  let waitStart = 0;
  let troubleTimer = 0;

  const target = (): string => {
    const c = cur();
    if (!c || (step !== 'setup' && step !== 'prompt')) return '';
    if (c.oauth && (!agent || agent.oauth)) return 'oauth:' + c.id;
    return agent ? 'key:' + agent.id : '';
  };

  /** Start (again) the two minutes before the troubleshooting list opens. */
  const armTrouble = (): void => {
    clearTimeout(troubleTimer);
    waitStart = Date.now();
    troubleTimer = window.setTimeout(() => !destroyed && host.isConnected && paintLive(), TROUBLE_AFTER * 1000 + 50);
  };
  // An agent that worked before only waits for its next call: nothing to troubleshoot.
  const troubleOn = (): boolean =>
    !connected && !!waitStart && Date.now() - waitStart >= TROUBLE_AFTER * 1000 && !(target().startsWith('key:') && agent?.used);

  const say = (text: string): void => {
    const el = host.querySelector<HTMLElement>('[data-say]');
    if (el) el.textContent = text;
  };

  const primaryLabel = (c: ClientSnippet, again = false): string => {
    if (c.method === 'signin' || c.fields) return ICO.copy + t('Copy address');
    if (c.method === 'deeplink') return ICO.arrow + (again ? t('Open {app} again', { app: esc(appAgentName(c)) }) : t('Open in {app}', { app: esc(appAgentName(c)) }));
    return ICO.copy + (c.method === 'command' ? (again ? t('Copy command again') : t('Copy command')) : again ? t('Copy setup again') : t('Copy setup'));
  };

  const troubleHTML = (c: ClientSnippet): string => {
    const url = mcpUrl();
    const app = esc(c.label);
    const q = (id: string, title: string, body: string): string =>
      `<details class="cn-q" data-q="${id}"><summary>${ICON.right}<span>${title}</span></summary><div>${body}</div></details>`;
    const reach =
      `<p>${t('Apps connect to {url}.', { url: `<code>${esc(url)}</code>` })}</p>` +
      (isLocalAddress(url)
        ? c.cloud
          ? `<p>${t('That address only opens on this computer or its network. {app} connects from the internet, so Memora needs an internet address with https. Ask whoever runs Memora to give it one.', { app })}</p>`
          : `<p>${t('That address only opens on this computer or its network, which is fine when {app} runs here too.', { app })}</p>`
        : `<p>${t('Open it in a browser on the device where {app} runs: it should answer, not time out.', { app })}</p>`) +
      (publicOrigin() !== location.origin ? `<p>${t('You opened this page at {host}; apps use the address above.', { host: esc(location.host) })}</p>` : '');
    const parts = [q('reach', t("Can {app} reach Memora's address?", { app }), reach)];
    if (c.oauth) {
      parts.push(
        q(
          'allow',
          t('Did you press Allow on the Memora page?'),
          `<p>${t('{app} opens a Memora page in your browser to ask for permission. If you closed it, start again from step 1.', { app })}</p>`,
        ),
      );
    } else {
      parts.push(
        q('restart', t('Did you restart {app}?', { app }), `<p>${t('Some apps only load a new connection after a restart. Quit {app} fully and open it again.', { app })}</p>`),
        q(
          'again',
          t('Copy it again'),
          `<p>${t('The setup may have been pasted only partly. Copy it again, or make a new key if the old one is lost.')}</p>
          <div class="row"><button type="button" class="btn sm" data-primary>${primaryLabel(c, true)}</button>
          <button type="button" class="btn sm" data-roll>${ICO.key}${t('Make a new key')}</button></div>`,
        ),
        q('refused', t('Refused attempts'), `<div data-refused><p>${t('Checking…')}</p></div>`),
      );
    }
    return `<div class="cn-trouble"><h4>${t('Not connected yet? Check these')}</h4>${parts.join('')}</div>`;
  };

  const liveFull = (c: ClientSnippet): string => {
    if (connected) {
      const id = connectedId || agent?.id || '';
      const open = !forAgent && o.onOpenAgent && id;
      const name = `<b>${esc(connected.name)}</b>`;
      const time = esc(clockOf(connected.at));
      return `<div class="cn-ok"><span class="big" aria-hidden="true">${ICO.check}</span><span class="tx"><h4>${t('Connected')}</h4>
        <p>${
          connected.what
            ? t('{name} called {tool} at {time}.', { name, tool: `<code>${esc(connected.what)}</code>`, time })
            : t('{name} made its first call at {time}.', { name, time })
        }</p>${
          connectedPerms ? `<p>${esc(accessSentence(connectedPerms))}</p>` : ''
        }${open ? `<button type="button" class="btn sm" data-open-agent>${t('Open {name}', { name: esc(connected.name) })} ${ICO.arrow}</button>` : ''}</span></div>`;
    }
    const tg = target();
    if (!tg) return '';
    const who = tg.startsWith('oauth:')
      ? t('Waiting for {app} to sign in…', { app: `<b>${esc(c.label)}</b>` })
      : agent?.used
        ? t('Waiting for the next call from {name}…', { name: `<b>${esc(agent.name)}</b>` })
        : t('Waiting for the first call from {name}…', { name: `<b>${esc(agent!.name)}</b>` });
    const ask = t('Call the Memora healthcheck tool, then search my memory for "project".');
    return `<div class="cn-live"><span class="pulse" aria-hidden="true"></span><span>${who}</span></div>
      <p class="cn-wait-sub">${t('This page notices by itself as soon as {app} connects. Keep it open.', { app: esc(c.label) })}</p>${
        tg.startsWith('key:')
          ? `<div class="cn-ask"><span>${t('Not sure it is on? Ask {app}: “{question}”', { app: esc(c.label), question: esc(ask) })}</span><button type="button" class="cc-ibtn" data-copy="${attr(
              ask,
            )}" aria-label="${t('Copy the test question')}" title="${t('Copy')}">${ICO.copy}</button></div>`
          : ''
      }${troubleOn() ? troubleHTML(c) : ''}`;
  };

  const liveMini = (c: ClientSnippet): string => {
    if (connected)
      return `<div class="cn-live on"><span class="ok" aria-hidden="true">${ICO.check}</span><span class="grow"><b>${t('Connected')}</b> · ${t('{name} can use Memora now.', { name: esc(
        connected.name,
      ) })}</span></div>`;
    const tg = target();
    if (!tg) return '';
    return `<div class="cn-live"><span class="pulse" aria-hidden="true"></span><span>${
      tg.startsWith('oauth:') ? t('Waiting for {app} to sign in…', { app: `<b>${esc(c.label)}</b>` }) : t('Waiting for {name} to connect…', { name: `<b>${esc(agent!.name)}</b>` })
    }</span></div>`;
  };

  const fillRefused = (box: HTMLElement, c: ClientSnippet): void => {
    const el = box.querySelector<HTMLElement>('[data-refused]');
    if (!el) return;
    // A little before the wait began, to catch the very first try.
    const since = waitStart / 1000 - 300;
    void apiGet<LogsResult>('/api/auth/events?limit=200')
      .catch(() => null)
      .then((r) => {
        if (!el.isConnected) return;
        if (!r) {
          el.innerHTML = `<p>${t('Could not check right now.')}</p>`;
          return;
        }
        const n = (r.events || []).filter((e) => e.event === 'key_fail' && Number((e as { at?: number }).at || 0) >= since).length;
        el.innerHTML = n
          ? `<p>${tn(n, 'Something tried to connect with a key that does not work. If that was {app}, copy the setup again.', '{n} times, something tried to connect with a key that does not work. If that was {app}, copy the setup again.', { app: esc(c.label) })}</p>`
          : `<p>${t('None. Memora has not heard from {app} at all yet, so it probably has not loaded the setup.', { app: esc(c.label) })}</p>`;
      });
  };

  const paintLive = (): void => {
    const c = cur();
    host.querySelectorAll<HTMLElement>('[data-live]').forEach((box) => {
      const mini = box.dataset.live === 'mini';
      box.innerHTML = c ? (mini ? liveMini(c) : liveFull(c)) : '';
      (mini ? box : box.closest('.cn-test'))?.classList.toggle('won', !!connected);
      wireCopy(box);
      wireActions(box);
      const ob = box.querySelector<HTMLButtonElement>('[data-open-agent]');
      if (ob) ob.onclick = () => o.onOpenAgent?.(connectedId || agent!.id);
      if (c && box.querySelector('[data-refused]')) fillRefused(box, c);
    });
  };

  const hit = (who: string, what: string, id = '', perms?: Permissions): void => {
    if (connected || destroyed) return;
    connected = { name: who, what, at: Date.now() };
    connectedId = id || agent?.id || '';
    connectedPerms = perms || agent?.perms || null;
    clearTimeout(troubleTimer);
    // The first call proves the app is the right one, so a guessed app is kept.
    if (forAgent && agent && client) o.onAppChosen?.(agent.id, client);
    // The page says so itself when the check is on screen.
    const box = host.querySelector('[data-live]')?.getBoundingClientRect();
    if (!box || box.bottom < 0 || box.top > window.innerHeight) toast(t('{name} is connected', { name: who }), 'ok');
    say(t('Connected. {name} made its first call.', { name: who }));
    if (step === 'prompt') paint();
    else paintLive();
    o.onChange?.();
    o.onInfo?.(info());
  };

  const watch = (): void => {
    const tg = target();
    if (tg === watchFor) return;
    stopWatch();
    watchFor = tg;
    connected = null;
    if (!tg) return;
    armTrouble();
    const since = Date.now();
    let timer = 0;
    let unsub = (): void => {};
    stopWatch = () => {
      clearInterval(timer);
      clearTimeout(troubleTimer);
      unsub();
      stopWatch = () => {};
    };
    const alive = (): boolean => {
      if (destroyed || !host.isConnected) {
        stopWatch();
        return false;
      }
      return true;
    };
    const a = agent;
    const c = cur();
    if (tg.startsWith('key:') && a) {
      // Live over the socket, with a poll of the key's call count as a fallback.
      unsub = onAgents((_n, seen) => {
        const m = seen.find(
          (x) => x.kind === 'agent' && x.lastAt >= since && (x.id ? x.id === a.id : agentKey(x.actor) === agentKey(a.name)),
        );
        if (m) hit(a.name, m.lastAction || '', a.id);
      });
      let base: number | null = null;
      const poll = async (): Promise<void> => {
        if (!alive()) return;
        const d = await apiGet<KeysResult | KeyRow[]>('/api/keys').catch(() => null);
        const row = d ? (Array.isArray(d) ? d : d.keys || []).find((k) => k.id === a.id) : undefined;
        if (!row || watchFor !== tg) return;
        if (base === null) base = row.uses || 0;
        else if ((row.uses || 0) > base) hit(a.name, '', a.id);
      };
      void poll();
      timer = window.setInterval(() => void poll(), 4000);
    } else if (c) {
      let base: Set<string> | null = null;
      const poll = async (): Promise<void> => {
        if (!alive()) return;
        const d = await apiGet<{ connections?: { key_id: string }[] }>('/api/oauth/clients').catch(() => null);
        if (!d || watchFor !== tg) return;
        const ids = (d.connections || []).map((x) => x.key_id);
        if (!base) {
          base = new Set(ids);
          return;
        }
        const added = ids.find((id) => !base!.has(id));
        if (!added) return;
        const k = await apiGet<KeysResult | KeyRow[]>('/api/keys').catch(() => null);
        const row = k ? (Array.isArray(k) ? k : k.keys || []).find((r) => r.id === added) : undefined;
        if (watchFor !== tg || connected) return;
        let who = row?.name || c.label;
        let perms = row ? { scopes: scopesOf(row), tools: toolsOf(row) } : undefined;
        // The sign-in made the agent under the app's own name: it gets the name and access chosen here.
        const want = pending;
        if (row && want && !forAgent) {
          try {
            await apiPost('/api/keys/update', { id: row.id, name: want.name, scopes: want.perms.scopes, tools: want.perms.tools });
            who = want.name;
            perms = want.perms;
          } catch (err) {
            toast(t('{app} is connected, but its name and access were not saved: {error}', { app: c.label, error: (err as Error).message }), 'err', 6000);
          }
        }
        if (row) o.onAppChosen?.(row.id, c.id);
        if (row && !forAgent) agent = { id: row.id, name: who, oauth: true, perms };
        hit(who, '', row?.id || '', perms);
      };
      void poll();
      timer = window.setInterval(() => void poll(), 4000);
    }
  };

  const cnt = {
    id: '',
    name: '',
    /** Count notes created from this server time on; null: everything after the first look. */
    since: null as number | null,
    base: null as Set<string> | null,
    notes: [] as CreatedNote[],
    shown: 0,
    fresh: new Set<string>(),
    writing: '',
    started: 0,
    timer: 0,
    soon: 0,
    wr: 0,
    busy: false,
    again: false,
    offs: [] as (() => void)[],
  };

  const stopCount = (): void => {
    clearInterval(cnt.timer);
    clearTimeout(cnt.soon);
    clearTimeout(cnt.wr);
    cnt.offs.forEach((f) => f());
    cnt.offs = [];
    cnt.timer = 0;
  };

  const paintCount = (): void => {
    const box = host.querySelector<HTMLElement>('[data-count]');
    const c = cur();
    if (!box || !c) return;
    const n = cnt.notes.length;
    const num = box.querySelector<HTMLElement>('.n')!;
    num.textContent = String(n);
    if (n > cnt.shown) {
      num.classList.remove('bump');
      void num.offsetWidth;
      num.classList.add('bump');
    }
    cnt.shown = n;
    box.classList.toggle('got', n > 0);
    box.querySelector<HTMLElement>('.sub')!.textContent = n
      ? tn(n, '{name} saved {n} note so far.', '{name} saved {n} notes so far.', { name: cnt.name })
      : cnt.id
        ? t('Waiting for the first note from {name}…', { name: cnt.name })
        : t('Counting starts once {app} is connected.', { app: c.label });
    box.querySelector<HTMLElement>('.wr')!.innerHTML = cnt.writing ? `<i aria-hidden="true"></i><span>${esc(cnt.writing)}</span>` : '';
    box.querySelector<HTMLElement>('ul')!.innerHTML = cnt.notes
      .slice(0, 30)
      .map((x) => `<li${cnt.fresh.has(x.path) ? ' class="new"' : ''} title="${attr(x.path)}">${ICON.file}<span>${esc(titleOfPath(x.path))}</span></li>`)
      .join('');
    cnt.fresh.clear();
    const hint = box.querySelector<HTMLElement>('.hint')!;
    hint.hidden = !(cnt.id && !n && cnt.started && Date.now() - cnt.started > NO_NOTE_HINT);
  };

  const pollCount = async (): Promise<void> => {
    if (!cnt.id || destroyed) return;
    if (cnt.busy) {
      cnt.again = true;
      return;
    }
    cnt.busy = true;
    const id = cnt.id;
    const r = await apiGet<LogsResult>(`/api/logs?range=7d&actor=${encodeURIComponent(cnt.name)}&limit=1000`).catch(() => null);
    cnt.busy = false;
    if (destroyed || id !== cnt.id) return;
    if (r) {
      let notes = createdBy((r.events || []) as Record<string, unknown>[], cnt.name, cnt.since ?? 0);
      if (cnt.since === null) {
        if (!cnt.base) cnt.base = new Set(notes.map((x) => x.path));
        notes = notes.filter((x) => !cnt.base!.has(x.path));
      }
      const had = new Set(cnt.notes.map((x) => x.path));
      notes.forEach((x) => !had.has(x.path) && cnt.fresh.add(x.path));
      cnt.notes = notes;
    }
    paintCount();
    if (cnt.again) {
      cnt.again = false;
      void pollCount();
    }
  };

  const startCount = async (): Promise<void> => {
    const id = connectedId || agent?.id || '';
    if (!id || (cnt.id === id && cnt.timer)) return;
    stopCount();
    cnt.id = id;
    cnt.name = connectedId && connected ? connected.name : agent?.name || '';
    cnt.since = null;
    cnt.base = null;
    cnt.notes = [];
    cnt.shown = 0;
    cnt.started = Date.now();
    cnt.timer = window.setInterval(() => void pollCount(), 8000);
    // The count shows its notes as they arrive; a toast for each would only cover the page.
    cnt.offs.push(quietToasts(id));
    const soon = (): void => {
      clearTimeout(cnt.soon);
      cnt.soon = window.setTimeout(() => void pollCount(), 400);
    };
    cnt.offs.push(
      on('mutation', (d) => {
        if (d.type === 'node_created' && d.actor === cnt.name) soon();
      }),
      on('activity', (ev) => {
        if (ev.kind === 'user' || (ev.actorId ? ev.actorId !== cnt.id : ev.actor !== cnt.name)) return;
        const note = ev.phase === 'start' && ev.paths[0] ? titleOfPath(ev.paths[0]) : '';
        if (ev.phase === 'start') cnt.writing = note ? t('{name} is working on {note}…', { name: cnt.name, note }) : t('{name} is working…', { name: cnt.name });
        else soon();
        // Not every call reports its end, so the line clears by itself.
        clearTimeout(cnt.wr);
        cnt.wr = window.setTimeout(
          () => {
            cnt.writing = '';
            paintCount();
          },
          ev.phase === 'start' ? 6000 : 2500,
        );
        paintCount();
      }),
    );
    // A new agent counts every note since it was made (its name may be an old one's).
    if (!forAgent) {
      const d = await apiGet<KeysResult | KeyRow[]>('/api/keys').catch(() => null);
      const row = d ? (Array.isArray(d) ? d : d.keys || []).find((k) => k.id === id) : undefined;
      if (cnt.id !== id) return;
      const made = Number((row as { created?: number } | undefined)?.created || 0);
      if (made) cnt.since = made - 1;
    }
    void pollCount();
  };

  const progHTML = (): string => {
    const ids = steps();
    const at = ids.indexOf(step);
    return `<nav class="cn-prog" aria-label="${t('Progress')}"><p class="cn-prog-m" aria-hidden="true">${t('Step {n} of {total}', { n: at + 1, total: ids.length })} · <b>${esc(
      STEP_LABEL[step],
    )}</b></p><ol>${ids
      .map((id, i) => {
        const cls = i < at ? 'done' : i === at ? 'on' : '';
        return `<li class="${cls}"><button type="button" data-go="${id}"${reachable(id) ? '' : ' disabled'}${
          i === at ? ' aria-current="step"' : ''
        } aria-label="${attr(i < at ? t('Step {n} of {total}: {name}, done', { n: i + 1, total: ids.length, name: STEP_LABEL[id] }) : t('Step {n} of {total}: {name}', { n: i + 1, total: ids.length, name: STEP_LABEL[id] }))}"><span class="n" aria-hidden="true">${
          i < at ? ICO.check : i + 1
        }</span><span class="l" aria-hidden="true">${esc(STEP_LABEL[id])}</span></button></li>`;
      })
      .join('')}</ol></nav>`;
  };

  /** Agents that already belong to this app. */
  const sameApp = (id: string): string[] => (o.existing || []).filter((e) => e.app === id).map((e) => e.name);

  const tile = (s: ClientSnippet): string => {
    const used = forAgent ? [] : sameApp(s.id);
    const usedNote = used.length ? (used.length === 1 ? t('{name} already uses it', { name: used[0] }) : t('{n} agents already use it', { n: used.length })) : '';
    const one = s.how === 'One click';
    return `<button type="button" class="cn-tile" data-client="${attr(s.id)}" data-q="${attr(appSearchText(s))}" aria-pressed="${s.id === client}"${usedNote ? ` aria-description="${attr(usedNote)}"` : ''}>${appIconHTML(s.id, 34)}<span class="tx"><b>${esc(
      s.label,
    )}</b><small>${used.length ? `<span class="cn-in">${ICO.check}${used.length === 1 ? t('Already added') : t('{n} already added', { n: used.length })}</span>` : esc(s.kind)}</small><span class="cn-how${one ? ' one' : ''}">${one ? ICON.bolt : ICO.copy}${esc(t(s.how))}</span></span>${ICON.chev}</button>`;
  };

  /** "You already have Cursor for Cursor": shown once an app with an agent is picked; continuing is fine. */
  const sameAppNote = (): string => {
    const c = cur();
    if (forAgent || !c) return '';
    const used = [...new Set(sameApp(c.id))];
    if (!used.length) return '';
    const who =
      used.length === 1
        ? esc(used[0])
        : used.length === 2
          ? t('{list} and {last}', { list: esc(used[0]), last: esc(used[1]) })
          : t('{list} and {n} more', { list: `${esc(used[0])}, ${esc(used[1])}`, n: used.length - 2 });
    return `<div class="cn-same" role="note"><span class="ic">${ICON.info}</span><span>${t('You already have {who} for {app}. A separate agent per device keeps activity apart, so go ahead if this is another computer or setup.', { who: `<b>${who}</b>`, app: esc(
      c.label,
    ) })}</span></div>`;
  };

  const stepApp = (): string => {
    const all = snippets();
    const head = forAgent ? t('Which app is {name} used with?', { name: esc(agent!.name) }) : t('Which app do you want to connect?');
    const sub = forAgent
      ? t("The setup is shown for that app, with {name}'s key filled in.", { name: esc(agent!.name) })
      : t('Give each app or device its own agent. Activity then shows exactly who did what, and you can turn one off without touching the others.');
    const groups: [AppGroup, string, string][] = [
      ['signin', t('Sign in'), t('These apps sign in with your Memora account. Nothing to copy.')],
      ['code', t('Coding agents'), t('Editors and terminal agents. Each one gets its own key from Memora.')],
      ['chat', t('Chat and desktop apps'), t('Chat apps on your computer, each with its own key.')],
      ['auto', t('Automation'), t('Agents and workflows that run on their own, each with its own key.')],
      ['other', t('Other app'), t('Any app that takes a server address')],
    ];
    const section = ([g, title, note]: [AppGroup, string, string]): string => {
      const list = all.filter((s) => s.group === g);
      if (!list.length) return '';
      const id = `cnG-${g}`;
      return `<section class="cn-group" data-group aria-labelledby="${id}"><h4 id="${id}">${title} <span>${note}</span></h4>
        <div class="cn-grid">${list.map(tile).join('')}</div></section>`;
    };
    return `<h3 class="cn-h" tabindex="-1" data-autofocus>${head}</h3><p class="cn-sub">${sub}</p>
      <label class="cn-search">${ICO.search}<span class="sr-only">${t('Search apps')}</span><input class="ui-input" type="search" id="cnQ" placeholder="${t('Search apps')}" autocomplete="off"></label>
      ${groups.map(section).join('')}
      <p class="cn-empty" id="cnNone" role="status" hidden>${t('No app matches. {other} works with any app that takes a server address.', { other: `<b>${t('Other app')}</b>` })}</p>`;
  };

  const accessHTML = (): string => {
    const c = cur()!;
    const made = agent;
    // Back on this step after the agent is made: it shows the agent as it is now.
    if (made && accessOf !== made.id) {
      accessOf = made.id;
      if (made.perms) showAccess(made.perms);
    }
    const value = nameEdited ? name : made ? made.name : pending ? pending.name : defaultName();
    const app = esc(c.label);
    const sub = made
      ? t('{name} is made. Changes here are saved when you continue.', { name: esc(made.name) })
      : c.oauth
        ? t('{app} signs in with your Memora account; this name and access are given to it when it connects.', { app })
        : t('{app} gets its own agent and key. The key is made when you continue.', { app });
    const defs = cachedPresets();
    return `<h3 class="cn-h" tabindex="-1" data-autofocus>${t('Name it and choose what it may do')}</h3>
      <p class="cn-sub">${sub}</p>
      ${made ? '' : sameAppNote()}<div class="ui-fld"><label for="cnName">${t('Agent name')}</label>
        <input class="ui-input" id="cnName" type="text" autocomplete="off" spellcheck="false" maxlength="64" value="${attr(value)}">
        <span class="ui-help">${t('It shows up under this name in Activity, the brain and the graph. Name it after the device when you use {app} in more than one place, like "{example}".', {
          app,
          example: t('{app} laptop', { app: esc(appAgentName(c)) }),
        })}</span></div>
      <div class="ui-fld" style="margin:0"><span class="ui-lbl" id="cnAccL">${t('Access')}</span>
        <div class="ui-rcs cn-acc" role="radiogroup" aria-labelledby="cnAccL">
          ${radioCardHTML('rw', access === 'rw', t('All tools'), t('Searches, reads and saves notes with every tool, new ones included. It cannot manage Memora or other agents.'), t('Recommended'))}
          ${radioCardHTML('ro', access === 'ro', t('Can only read'), t('Searches and reads notes. Any change it tries is refused.'))}
        </div>
        <div class="cn-mix" data-mixbox${defs && !defs.length ? ' hidden' : ''}>
          <p class="cn-mixh"><b id="cnMixL">${t('Ready-made lists')}</b><span id="cnMixD">${t('Pick one or more: their tools add up, and all three together give All tools.')} ${t(
            'Click again, right-click or press Delete to remove one.',
          )}</span></p>
          ${mixChipsHTML(mix, 'cnMixL', 'cnMixD')}
          <p class="cn-mixs" data-mixsum role="status" aria-live="polite"></p>
        </div>
        <button type="button" class="cn-cust" id="cnCust" aria-pressed="${access === 'custom'}" aria-controls="cnCustom"><span class="ic">${ICON.sliders}</span><span class="tx"><b>${t(
          'Custom…',
        )}</b><small>${t('Pick exactly what it may do, tool by tool.')}</small></span></button></div>
      <div class="cn-custom" id="cnCustom" hidden></div>`;
  };

  /** Before the steps: a key that has to be unlocked or made again first, or the no-key note. */
  const keyFirstHTML = (c: ClientSnippet): string => {
    const a = agent;
    if (!a || (c.oauth && a.oauth)) {
      return c.oauth
        ? `<div class="cn-note"><span class="ic">${ICO.check}</span><span class="tx"><b>${t('No key needed.')}</b> ${
            pending
              ? t('{app} signs in with your Memora account and shows up as {name}.', { app: esc(c.label), name: `<b>${esc(pending.name)}</b>` })
              : t('{app} signs in with your Memora account and shows up as its own agent.', { app: esc(c.label) })
          }</span></div>`
        : '';
    }
    if (secrets.get(a.id)) return '';
    if (a.oauth) {
      return `<div class="cn-note"><span class="ic">${ICO.check}</span><span class="tx"><b>${t('{name} signed in with your Memora account.', { name: esc(
        a.name,
      ) })}</b> ${t('The app holds its own key, so there is nothing to paste. To use {app} with a key, connect it as a new agent.', { app: esc(c.label) })}</span></div>`;
    }
    if (a.revealable) {
      return `<form class="cn-unlock" id="cnUnlock"><div class="hd"><span class="ic">${ICON.lock}</span><span><b>${t("Unlock {name}'s key first", { name: esc(
        a.name,
      ) })}</b><small>${t('It is kept locked on the server. Enter your Memora password and the buttons below put it in for you.')}</small></span></div>
        <div class="row"><input class="ui-input" type="password" id="cnPw" autocomplete="current-password" placeholder="${t('Your Memora password')}" aria-label="${t('Your Memora password')}">
        <button type="submit" class="btn primary">${ICON.lock}${t('Unlock key')}</button></div>
        <p class="alt">${t('Or {link}; the current one stops working.', { link: `<button type="button" class="cn-link" data-roll>${t('make a new key instead')}</button>` })}</p></form>`;
    }
    return `<div class="cn-unlock"><div class="hd"><span class="ic">${ICO.key}</span><span><b>${t('Make a new key for {name} first', { name: esc(
      a.name,
    ) })}</b><small>${t('Its key was shown only once, when it was made. A new key replaces it and the old one stops working at once.')}</small></span></div>
      <div class="row"><button type="button" class="btn primary" data-roll>${ICO.key}${t('Make a new key')}</button></div></div>`;
  };

  /** After the steps: the key in its own box, shown once when it was just made. */
  const keyBoxHTML = (c: ClientSnippet): string => {
    const a = agent;
    const s = a ? secrets.get(a.id) : '';
    if (!a || !s || c.oauth) return '';
    const once = fresh.has(a.id);
    const note =
      c.fields
        ? t('Paste it into the app where it asks for a key.')
        : t('The button above already puts it in; copy it only if you need it somewhere else.');
    return `<div class="cn-key${once ? ' once' : ''}">${avatarHTML(a.name, 32, '', a.id)}<span class="kt"><b>${t("{name}'s key", { name: esc(a.name) })}${
      once ? ` · ${t('shown once')}` : ''
    }</b><code class="${shown ? 'full' : ''}">${esc(shown ? s : maskKey(s))}</code><small>${note}${
      once ? ` ${t('Anyone with it can use your notes as {name}.', { name: esc(a.name) })}` : ''
    }</small></span>
      <span class="acts"><button type="button" class="btn sm" id="cnKeyEye" aria-pressed="${shown}">${shown ? t('Hide') : t('Show')}</button>
      <button type="button" class="btn sm" id="cnKeyCopy">${ICO.copy}${t('Copy key')}</button></span></div>`;
  };

  /** In a step that needs the key while it is still locked or not made. */
  const keyLaterHTML = (): string => `<p class="cn-later">${ICON.lock}<span>${t('The key appears here once it is unlocked or made above.')}</span></p>`;

  /** The button (and what it copies, with dots for the key) inside a step. */
  const actionHTML = (c: ClientSnippet): string => {
    if (c.method === 'signin' || c.fields)
      return `<pre class="cc-code cn-pre">${esc(mcpUrl())}</pre><div class="cn-copy"><span>${
        c.oauth ? t('Paste it into {app}', { app: esc(c.label) }) : t('Your Memora address')
      }</span><button type="button" class="btn primary" data-primary>${primaryLabel(c)}</button></div>`;
    if (c.method === 'deeplink')
      return `<div class="cn-act"><button type="button" class="btn primary" data-primary>${primaryLabel(
        c,
      )}</button><button type="button" class="cn-link" data-alt>${t('Copy setup instead')}</button></div>`;
    return `<pre class="cc-code cn-pre" aria-label="${attr(c.method === 'command' ? t('The command') : t('The setup'))}">${esc(
      setupText(c.id, mcpUrl(), KEY_DOTS),
    )}</pre><div class="cn-copy"><span>${secret() ? t('The dots stand for the key; Copy puts it in.') : t('The dots stand for the key. Unlock it above first.')}</span>
      <button type="button" class="btn primary" data-primary>${primaryLabel(c)}</button></div>`;
  };

  const techHTML = (c: ClientSnippet): string => {
    const url = mcpUrl();
    // The key itself goes in when it is at hand (just made or unlocked), so each block copies as is.
    const s = c.oauth ? '' : secret();
    const key = s || KEY_PLACEHOLDER;
    const away =
      publicOrigin() !== location.origin
        ? `<p>${t('Apps use this address (set with {env}), even though this page is open at {host}.', { env: '<code>MEMORA_BASE_URL</code>', host: esc(location.host) })}</p>`
        : '';
    // The key shows in full only after Show; until then dots stand in, and Copy still puts the real key in.
    const masked = s && !shown ? maskKey(s) : key;
    const block = (title: string, text: string, label: string): string =>
      `<h5>${title}</h5>${codeHTML(s && !shown ? text.split(s).join(masked) : text, label, text)}`;
    const conf =
      c.oauth || (c.fields && c.id !== 'http')
      ? ''
      : c.method === 'deeplink' || c.method === 'copy'
        ? block(
            `${c.id === 'http' ? t('Setup (JSON)') : t('Setup')}${c.file ? ` · <code>${esc(c.file)}</code>` : ''}`,
            setupText(c.id, url, key),
            t('Copy the setup'),
          )
        : c.method === 'command'
          ? block(t('Command'), setupText(c.id, url, key), t('Copy the command'))
          : '';
    const header = c.oauth ? '' : block(t('Header'), `Authorization: Bearer ${key}`, t('Copy the header'));
    const test =
      c.id === 'http'
        ? `${block(t('Test it'), testCommand(url, key), t('Copy the test command'))}<p>${t('A list of tools in the answer means the key works.')}</p>`
        : '';
    const keyNote = c.oauth
      ? ''
      : s
        ? `<p class="cn-tk">${shown ? t('These hold the real key: keep them private.') : t('Copy puts the real key in; dots stand for it here.')} <button type="button" class="cn-link" data-keyeye aria-pressed="${shown}">${shown ? t('Hide key') : t('Show key')}</button></p>`
        : `<p class="cn-tk">${t('{key} stands for the key until it is unlocked or made above.', { key: `<code>${esc(KEY_PLACEHOLDER)}</code>` })}</p>`;
    return `<details class="cn-tech"${techOpen ? ' open' : ''}><summary>${ICON.right}${t('Technical details')}</summary><div>
      ${keyNote}${block(t('Memora address (MCP endpoint)'), url, t('Copy the address'))}${away}${conf}${header}${test}${c.tech ? `<p>${c.tech}</p>` : ''}</div></details>`;
  };

  const stepSetup = (): string => {
    const c = cur()!;
    const inStep = c.steps.some((st) => st.includes('{key}'));
    const steps = c.steps
      .map((st) => `<li>${st.includes('{action}') ? st.replace('{action}', '') + actionHTML(c) : st.includes('{key}') ? st.replace('{key}', '') + (keyBoxHTML(c) || keyLaterHTML()) : st}</li>`)
      .join('');
    // An app that connects from the internet cannot reach a local address: said before the steps, not after.
    const away =
      c.cloud && isLocalAddress(mcpUrl())
        ? `<div class="cn-once" role="note">${ICON.info}<span>${t('That address only opens on this computer or its network. {app} connects from the internet, so Memora needs an internet address with https. Ask whoever runs Memora to give it one.', { app: esc(c.label) })}</span></div>`
        : '';
    return `<h3 class="cn-h" tabindex="-1" data-autofocus>${t('Connect {app}', { app: esc(c.label) })}</h3>
      <p class="cn-sub cn-kind">${esc(c.kind)}</p>${away}${keyFirstHTML(c)}
      <ol class="cn-steps">${steps}</ol>${inStep ? '' : keyBoxHTML(c)}
      <section class="cn-test" aria-label="${t('Connection check')}"><p class="sr-only" role="status" aria-live="polite" data-say></p><div data-live="full"></div></section>
      ${techHTML(c)}`;
  };

  const countHTML = (who: string): string =>
    `<aside class="cn-count" data-count aria-labelledby="cnCountH"><h4 id="cnCountH">${t('Notes from {name}', { name: esc(who) })}</h4>
      <div class="nr"><span class="n" aria-hidden="true">0</span><p class="sub" role="status" aria-live="polite"></p></div><p class="wr"></p>
      <ul aria-label="${t('Notes it saved')}"></ul><p class="hint" hidden>${t('No notes yet. Did you send the prompt? Sometimes the app asks before it uses Memora the first time: allow it.')}</p></aside>`;

  const stepPrompt = (): string => {
    const c = cur()!;
    const who = (connectedId && connected?.name) || agent?.name || c.label;
    const kind = promptKind || (c.short ? 'short' : 'full');
    const style = promptStyle;
    const text = kind === 'short' ? style.short : style.full;
    const rec = c.short ? 'short' : 'full';
    const tab = (k: 'full' | 'short', label: string): string =>
      `<button type="button" role="tab" data-pk="${k}" aria-selected="${kind === k}" aria-controls="cnPrompt" tabindex="${kind === k ? 0 : -1}">${label}${
        rec === k ? `<span class="rec">${t('Recommended')}</span>` : ''
      }</button>`;
    const cards = firstPrompts(c.id)
      .map(
        (p, i) => `<section class="cn-card${p.recommended ? ' rec' : ''}" aria-labelledby="cnP${i}"><h4 id="cnP${i}">${esc(t(p.title))}${
          p.recommended ? `<span class="tag">${t('Recommended')}</span>` : ''
        }</h4><blockquote>${esc(t(p.text))}</blockquote>
        <div class="row"><button type="button" class="btn${p.recommended ? ' primary' : ''}" data-prompt="${i}" aria-label="${attr(t('Copy: {title}', { title: t(p.title) }))}">${ICO.copy}${t('Copy')}</button></div></section>`,
      )
      .join('');
    return `<h3 class="cn-h" tabindex="-1" data-autofocus>${t('Now ask {name} to save what it knows', { name: esc(who) })}</h3>
      <p class="cn-sub">${t('Copy one of these and send it to {app} like a normal message. The notes it saves show up here as they arrive.', { app: esc(c.label) })}</p>
      <div class="cn-test mini" data-live="mini"></div>
      <div class="cn-fp"><div class="cn-cards">${cards}</div>${countHTML(who)}</div>
      <details class="cn-more"${moreOpen ? ' open' : ''}><summary>${ICON.right}<span>${t('More instruction styles')} <small>· ${t('for every conversation')}</small></span></summary><div>
      <p class="lead">${t('Paste these once where {app} reads its standing instructions, so it uses Memora in every conversation, not only when asked.', { app: esc(c.label) })}</p>
      <div class="cn-where"><span class="ic">${ICON.pin}</span><span><b class="k">${t('Where to paste it')}</b>${c.rules}</span></div>
      <div class="cc-seg cn-pstyle" role="group" aria-label="${t('Instruction style')}">${PROMPT_STYLES.map(
        (st, i) =>
          `<button type="button" data-pstyle="${st.id}" aria-pressed="${st.id === style.id}">${esc(st.label)}${i === 0 ? `<span class="rec">${t('Recommended')}</span>` : ''}</button>`,
      ).join('')}</div>
      <p class="cn-pdesc">${esc(style.desc)}</p>
      ${style.warning ? `<div class="cn-once" role="note">${ICON.lock}<span><b>${t('Notes are not a password manager.')}</b> ${esc(style.warning)}</span></div>` : ''}
      <div class="cc-seg cn-ptabs" role="tablist" aria-label="${t('Instructions')}">${tab('full', t('Full'))}${tab('short', t('Short'))}</div>
      <div class="cn-prompt" id="cnPrompt" role="tabpanel">${codeHTML(text, t('Copy the instructions'))}
        <div class="cn-copy"><span>${kind === 'short' ? t('A few lines, for small context windows') : t('The complete guide, best for most agents')}</span>
        <button type="button" class="btn primary" data-copy="${attr(text)}">${ICO.copy}${kind === 'short' ? t('Copy short instructions') : t('Copy full instructions')}</button></div></div>
      <a class="cn-doc" href="/docs/agent-instructions" id="cnDoc">${t('Read the full documentation')} ${ICO.arrow}</a></div></details>`;
  };

  const nav = (): void => {
    const first = steps().indexOf(step) <= 0;
    const next = step === 'prompt' ? t('Done') : step === 'access' && !agent && !cur()?.oauth ? t('Create key') : t('Continue');
    o.setNav({ back: !first, next });
  };

  const paint = (focus = false): void => {
    if (destroyed) return;
    const body = step === 'app' ? stepApp() : step === 'access' ? accessHTML() : step === 'setup' ? stepSetup() : stepPrompt();
    host.innerHTML = `<div class="cn-wz">${progHTML()}<div class="cn-step">${body}</div></div>`;
    editor = null;
    wireCopy(host);
    wire();
    nav();
    watch();
    paintLive();
    if (step === 'prompt') {
      void startCount();
      paintCount();
    } else stopCount();
    o.setSub?.(cur()?.label || (forAgent ? agent!.name : t('Pick an app')));
    o.onInfo?.(info());
    if (focus) {
      // The step starts at its top, progress included, wherever the page was scrolled.
      if (host.getBoundingClientRect().top < 0) host.scrollIntoView({ block: 'start' });
      host.querySelector<HTMLElement>('.cn-h')?.focus({ preventScroll: true });
    }
  };

  const info = (): WizardInfo => {
    const input = host.querySelector<HTMLInputElement>('#cnName');
    const typed = input ? input.value.trim() : nameEdited ? name : pending ? pending.name : defaultName();
    let text = '';
    if (agent?.perms && step !== 'access') text = summaryText(agent.perms);
    else if (cur()) {
      const p = permsNow();
      text = p ? accessText(p) : access === 'custom' ? t('Custom') : '';
    }
    const shown = step === 'access' || !agent ? typed : agent.name;
    return { step, client: cur() || null, agent, name: shown, access: text, connectedId, connected: !!connected };
  };

  /** Keep the custom permissions when leaving the access step. */
  const keepAccess = (): void => {
    if (step !== 'access') return;
    const input = host.querySelector<HTMLInputElement>('#cnName');
    if (input && nameEdited) name = input.value;
    if (editor) custom = editor.read();
  };

  const go = (id: StepId): void => {
    if (!reachable(id)) {
      if (!cur()) toast(t('Pick an app first'), 'warn');
      return;
    }
    keepAccess();
    step = id;
    paint(true);
  };

  const chooseApp = (id: string): void => {
    client = id;
    if (agent) {
      o.onAppChosen?.(agent.id, id);
      go('setup');
      return;
    }
    go('access');
  };

  /** Bring the access controls in line with the choice, without a repaint (focus stays). */
  const syncAccess = (): void => {
    const box = host.querySelector<HTMLElement>('.cn-acc');
    if (!box) return;
    const radios = Array.from(box.querySelectorAll<HTMLElement>('.ui-rc'));
    radios.forEach((r) => {
      const on = r.dataset.v === access;
      r.setAttribute('aria-checked', String(on));
      r.tabIndex = on ? 0 : -1;
    });
    if (!radios.some((r) => r.tabIndex === 0) && radios[0]) radios[0].tabIndex = 0;
    const defs = cachedPresets();
    const mixBox = host.querySelector<HTMLElement>('[data-mixbox]');
    if (mixBox) {
      mixBox.hidden = !!defs && !defs.length;
      paintMixChips(mixBox, mix, defs);
      const p = permsNow();
      mixBox.querySelector<HTMLElement>('[data-mixsum]')!.textContent = mix.length && p ? accessText(p) : '';
    }
    const cust = host.querySelector<HTMLElement>('#cnCust');
    cust?.setAttribute('aria-pressed', String(access === 'custom'));
    const ed = host.querySelector<HTMLElement>('#cnCustom');
    if (ed) {
      ed.hidden = access !== 'custom';
      if (access === 'custom' && !editor) {
        const tools = cachedCatalog();
        const start = custom || presetPerms('rw');
        ed.innerHTML = permsHTML(start, tools);
        editor = wirePerms(ed, start, tools);
      } else if (access !== 'custom' && editor) {
        custom = editor.read();
        editor = null;
        ed.innerHTML = '';
      }
    }
    o.onInfo?.(info());
  };

  /** Custom starts from what is picked now; leaving it keeps the closest plain choice. */
  const toggleCustom = (): void => {
    if (access === 'custom') {
      showAccess(editor ? editor.read() : custom || presetPerms('rw'));
      if (access === 'custom') access = 'rw';
    } else {
      custom = permsNow() || presetPerms('rw');
      access = 'custom';
      mix = [];
    }
    syncAccess();
  };

  const create = async (): Promise<void> => {
    const c = cur();
    if (!c) return;
    const input = host.querySelector<HTMLInputElement>('#cnName')!;
    const n = input.value.trim();
    if (!n) {
      toast(t('Give the agent a name'), 'warn');
      input.focus();
      return;
    }
    if (access === 'custom') {
      const why = editor?.problem();
      if (why) {
        toast(why, 'warn');
        return;
      }
    }
    const perms = permsNow() || presetPerms('rw');
    // Made in this run already: the name and access typed here replace what it has.
    if (agent) {
      const a = agent;
      if (n !== a.name || !a.perms || !samePerms(a.perms, perms)) {
        try {
          await apiPost('/api/keys/update', { id: a.id, name: n, scopes: perms.scopes, tools: perms.tools });
        } catch (err) {
          toast(t('Could not save: {error}', { error: (err as Error).message }), 'err');
          return;
        }
        if (destroyed) return;
        agent = { ...a, name: n, perms };
        toast(t('Saved'), 'ok');
        o.onChange?.();
      }
      nameEdited = false;
      go('setup');
      return;
    }
    // A sign-in app makes its own agent when it connects; it gets this name and access then.
    if (c.oauth) {
      pending = { name: n, perms };
      nameEdited = false;
      go('setup');
      return;
    }
    const r = await o.createAgent(n, perms);
    if (!r || destroyed) return;
    agent = { ...r.key, name: n, perms };
    accessOf = agent.id;
    nameEdited = false;
    secrets.set(agent.id, r.secret);
    fresh.add(agent.id);
    o.onAppChosen?.(agent.id, client);
    step = 'setup';
    paint(true);
  };

  /** The step's one action: copy the address, open the app's install link, or copy the setup with the key in. */
  const primary = async (alt = false): Promise<void> => {
    const c = cur();
    if (!c) return;
    if (c.method === 'signin' || c.fields) {
      await copyText(mcpUrl(), t('Address copied'));
    } else {
      const s = secret();
      if (!s) {
        toast(agent?.revealable ? t('Unlock the key first') : t('Make a new key first'), 'warn');
        host.querySelector<HTMLElement>('#cnPw, .cn-unlock [data-roll]')?.focus();
        return;
      }
      if (c.method === 'deeplink' && !alt) {
        window.location.href = oneClickLink(c.id, mcpUrl(), s);
        toast(t('Opening {app}…', { app: appAgentName(c) }), 'info', 2400);
      } else await copyText(setupText(c.id, mcpUrl(), s), c.method === 'command' ? t('Command copied. Paste it in your terminal.') : t('Setup copied'));
    }
    if (!connected && target()) {
      armTrouble();
      if (host.querySelector('.cn-trouble')) paintLive();
    }
  };

  /** Buttons that can show up both in the steps and in the troubleshooting list. */
  const wireActions = (scope: HTMLElement): void => {
    scope.querySelectorAll<HTMLButtonElement>('[data-primary]').forEach((b) => (b.onclick = () => void primary()));
    scope.querySelectorAll<HTMLButtonElement>('[data-alt]').forEach((b) => (b.onclick = () => void primary(true)));
    const a = agent;
    scope.querySelectorAll<HTMLButtonElement>('[data-roll]').forEach((roll) => {
      if (!a) return;
      roll.onclick = () =>
        Modal.confirm(
          t('Make a new key'),
          t("{name}'s current key stops working at once. The new one is put in here; update the app that uses the old one.", { name: a.name }),
          t('Make a new key'),
          async () => {
            try {
              const r = await apiPost<{ key?: string }>('/api/keys/roll', { id: a.id });
              Modal.close();
              if (r && r.key) {
                secrets.set(a.id, r.key);
                fresh.add(a.id);
                shown = false;
                o.onChange?.();
                toast(t('New key made'), 'ok');
                if (!connected && target()) armTrouble();
                paint();
              }
            } catch (err) {
              toast(t('Could not make a new key: {error}', { error: (err as Error).message }), 'err');
            }
          },
          false,
        );
    });
  };

  const wire = (): void => {
    host.querySelectorAll<HTMLButtonElement>('[data-go]').forEach((b) => (b.onclick = () => go(b.dataset.go as StepId)));
    host.querySelectorAll<HTMLButtonElement>('[data-client]').forEach((b) => (b.onclick = () => chooseApp(b.dataset.client!)));
    const q = host.querySelector<HTMLInputElement>('#cnQ');
    if (q) {
      q.oninput = () => {
        const s = q.value.trim().toLowerCase();
        let n = 0;
        host.querySelectorAll<HTMLElement>('[data-group]').forEach((g) => {
          let m = 0;
          g.querySelectorAll<HTMLElement>('[data-client]').forEach((t) => {
            t.hidden = !!s && !t.dataset.q!.includes(s);
            if (!t.hidden) m++;
          });
          g.hidden = !m;
          n += m;
        });
        host.querySelector<HTMLElement>('#cnNone')!.hidden = n > 0;
      };
      q.onkeydown = (e) => {
        if (e.key !== 'Enter') return;
        e.preventDefault();
        const vis = Array.from(host.querySelectorAll<HTMLElement>('[data-client]')).filter((t) => !t.hidden);
        if (vis.length === 1) chooseApp(vis[0].dataset.client!);
      };
    }
    const name = host.querySelector<HTMLInputElement>('#cnName');
    if (name) {
      name.oninput = () => (nameEdited = true);
      name.onkeydown = (e) => {
        if (e.key === 'Enter') {
          e.preventDefault();
          void create();
        }
      };
    }
    const acc = host.querySelector<HTMLElement>('.cn-acc');
    if (acc) {
      wireRadios(acc, (v) => {
        access = v === 'ro' ? 'ro' : 'rw';
        mix = [];
        syncAccess();
      });
      const mixBox = host.querySelector<HTMLElement>('[data-mixbox]');
      if (mixBox)
        wireMixChips(
          mixBox,
          () => mix,
          (next) => {
            mix = next;
            // No list left: back to the recommended whole access. All of them: the same as All tools.
            access = !next.length || isAllMix(cachedPresets() || [], next) ? 'rw' : 'mix';
            syncAccess();
          },
        );
      const cust = host.querySelector<HTMLButtonElement>('#cnCust');
      if (cust) cust.onclick = toggleCustom;
      syncAccess();
    }
    wireActions(host.querySelector<HTMLElement>('.cn-step')!);
    host.querySelectorAll<HTMLButtonElement>('#cnKeyEye,[data-keyeye]').forEach((eye) => {
      const sel = eye.id ? '#cnKeyEye' : '[data-keyeye]';
      eye.onclick = () => {
        shown = !shown;
        paint();
        host.querySelector<HTMLElement>(sel)?.focus();
      };
    });
    const copy = host.querySelector<HTMLButtonElement>('#cnKeyCopy');
    if (copy) copy.onclick = () => void copyText(secret(), t('Key copied'));
    const a = agent;
    const unlock = host.querySelector<HTMLFormElement>('#cnUnlock');
    if (unlock && a) {
      unlock.onsubmit = async (e) => {
        e.preventDefault();
        const pw = host.querySelector<HTMLInputElement>('#cnPw')!;
        if (!pw.value) {
          toast(t('Enter your Memora password'), 'warn');
          pw.focus();
          return;
        }
        const btn = unlock.querySelector<HTMLButtonElement>('button[type=submit]')!;
        btn.disabled = true;
        try {
          const r = await apiPost<{ key?: string }>('/api/keys/reveal', { id: a.id, current: pw.value });
          if (!r || !r.key) throw new Error(t('the server returned no key'));
          secrets.set(a.id, r.key);
          toast(t('Key unlocked'), 'ok');
          paint();
          host.querySelector<HTMLElement>('[data-primary]')?.focus();
        } catch (err) {
          btn.disabled = false;
          toast((err as Error).message || t('Could not unlock the key'), 'err');
          pw.select();
        }
      };
    }
    const tech = host.querySelector<HTMLDetailsElement>('.cn-tech');
    if (tech) tech.ontoggle = () => (techOpen = tech.open);
    const more = host.querySelector<HTMLDetailsElement>('.cn-more');
    if (more) more.ontoggle = () => (moreOpen = more.open);
    host.querySelectorAll<HTMLButtonElement>('[data-prompt]').forEach((b) => {
      const c = cur();
      const p = c ? firstPrompts(c.id)[Number(b.dataset.prompt)] : undefined;
      if (c && p) b.onclick = () => void copyText(t(p.text), t('Copied. Now paste it in {app} and send it.', { app: c.label }));
    });
    host.querySelectorAll<HTMLButtonElement>('[data-pstyle]').forEach((b) => {
      b.onclick = () => {
        const st = PROMPT_STYLES.find((x) => x.id === (b.dataset.pstyle as PromptStyleId));
        if (!st) return;
        promptStyle = st;
        savePromptStyle(st.id);
        paint();
        host.querySelector<HTMLElement>(`[data-pstyle="${st.id}"]`)?.focus();
      };
    });
    const tabs = Array.from(host.querySelectorAll<HTMLButtonElement>('[data-pk]'));
    tabs.forEach((b) => {
      b.onclick = () => {
        promptKind = b.dataset.pk as 'full' | 'short';
        paint();
        host.querySelector<HTMLElement>(`[data-pk="${promptKind}"]`)?.focus();
      };
      b.onkeydown = (e) => {
        if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
        e.preventDefault();
        tabs.find((x) => x !== b)?.click();
      };
    });
    const doc = host.querySelector<HTMLAnchorElement>('#cnDoc');
    if (doc) doc.addEventListener('click', () => closeSheet());
  };

  paint();
  // The ready-made lists come from the server; the access step shows them once they are in.
  if (!cachedPresets())
    void loadPresets().then(() => {
      if (!destroyed && step === 'access') syncAccess();
    });

  return {
    info,
    back: () => {
      const ids = steps();
      const i = ids.indexOf(step);
      if (i > 0) go(ids[i - 1]);
    },
    next: async () => {
      if (step === 'prompt') return true;
      if (step === 'app') {
        if (!cur()) toast(t('Pick an app first'), 'warn');
        else chooseApp(client);
        return false;
      }
      if (step === 'access') {
        await create();
        return false;
      }
      go('prompt');
      return false;
    },
    destroy: () => {
      destroyed = true;
      stopWatch();
      stopCount();
    },
  };
}

function clockOf(ms: number): string {
  return new Date(ms).toLocaleTimeString('en-US', { hour: '2-digit', minute: '2-digit', hour12: false });
}
