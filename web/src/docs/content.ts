// The documentation sections: the repository's Markdown docs (bundled at build time, so they match what shipped)
// plus a few hand-written guides that only make sense inside the app.

import readme from '../../../README.md?raw';
import installMd from '../../../docs/INSTALL.md?raw';
import configMd from '../../../docs/CONFIGURATION.md?raw';
import mcpMd from '../../../docs/MCP.md?raw';
import mnemoMd from '../../../docs/MNEMO.md?raw';
import kanbanMd from '../../../docs/KANBAN.md?raw';
import apiMd from '../../../docs/API.md?raw';
import deployMd from '../../../docs/DEPLOYMENT.md?raw';
import archMd from '../../../docs/ARCHITECTURE.md?raw';
import dbMd from '../../../docs/DATABASE.md?raw';
import hooksMd from '../../../docs/WEBHOOKS.md?raw';
import permsMd from '../../../docs/contracts/tools-permissions.md?raw';
import securityMd from '../../../SECURITY.md?raw';
import changelogMd from '../../../CHANGELOG.md?raw';
import { fetchTools } from '../api';
import { attr, esc } from '../dom';
import { t } from '../i18n';
import { PAGE_META, PAGES } from '../router';
import { categoryDesc, categoryLabel, groupTools, riskChip, toolRisk, toolTitle } from '../views/tools';
import { PROMPT_STYLES, savedPromptStyle, savePromptStyle, type PromptStyle, type PromptStyleId } from './agent-prompt';
import { calloutHTML, codeBlockHTML, headingHTML, inline, mdPart, renderMarkdown, uniqueSlug, type LinkTarget, type MdOptions } from './markdown';

const REPO_URL = 'https://github.com/Codrihub/memora';
const BLOB = REPO_URL + '/blob/main/';

/** Builds one page; `slugs` keeps heading anchors unique across its parts. */
interface PageCtx {
  slugs: Map<string, number>;
  h2(text: string): string;
  h3(text: string): string;
  /** Render Markdown from `file` (links resolve relative to it). */
  md(src: string, file: string, shift?: number): string;
}

export interface DocSection {
  slug: string;
  title: string;
  group: string;
  /** One line under the title. */
  lead: string;
  /** Repository file the page renders, for the "View on GitHub" link. */
  source?: string;
  render(ctx: PageCtx): string;
  /** Fill in live parts after the page is in the DOM; resolves when done. */
  mount?(root: HTMLElement, ctx: PageCtx): Promise<void>;
}

const FILE_SLUG: Record<string, string> = {
  'README.md': 'get-started',
  'docs/INSTALL.md': 'install',
  'docs/CONFIGURATION.md': 'configuration',
  'docs/MCP.md': 'mcp',
  'docs/MNEMO.md': 'mnemo',
  'docs/KANBAN.md': 'kanban',
  'docs/API.md': 'api',
  'docs/DEPLOYMENT.md': 'deployment',
  'docs/ARCHITECTURE.md': 'architecture',
  'docs/DATABASE.md': 'database',
  'docs/contracts/tools-permissions.md': 'tool-reference',
  'SECURITY.md': 'security',
  'CHANGELOG.md': 'changelog',
};

/** `file`'s directory joined with a relative path; null when it leaves the repository. */
function joinPath(file: string, rel: string): string | null {
  const parts = file.split('/').slice(0, -1);
  for (const seg of rel.split('/')) {
    if (seg === '' || seg === '.') continue;
    if (seg === '..') {
      if (!parts.length) return null;
      parts.pop();
    } else parts.push(seg);
  }
  return parts.join('/');
}

/** How a link in `file` resolves: another docs page, GitHub, or nothing. */
function linkResolver(file: string, selfSlug: string): (href: string) => LinkTarget {
  return (href) => {
    if (!href) return null;
    if (href.startsWith('#')) return { kind: 'doc', slug: selfSlug, hash: decodeHash(href.slice(1)) };
    if (/^(https?:\/\/|mailto:)/i.test(href)) return { kind: 'external', href };
    // Any other scheme (javascript:, data: ...) is not a link.
    if (/^[a-z][a-z0-9+.-]*:/i.test(href) || href.startsWith('//')) return null;
    const [path, hash = ''] = href.split('#');
    const full = joinPath(file, path);
    if (full === null) return null;
    const slug = FILE_SLUG[full];
    if (slug) return { kind: 'doc', slug, hash: decodeHash(hash) };
    return full ? { kind: 'external', href: BLOB + full.split('/').map(encodeURIComponent).join('/') } : null;
  };
}

function decodeHash(h: string): string {
  try {
    return decodeURIComponent(h);
  } catch {
    return h;
  }
}

/** Fresh page context for `slug`. */
export function pageCtx(slug: string): PageCtx {
  const slugs = new Map<string, number>();
  const md = (src: string, file: string, shift = 0): string => {
    const o: MdOptions = { link: linkResolver(file, slug), slugs, dropH1: true };
    const html = renderMarkdown(src, o);
    if (!shift) return html;
    return html.replace(/<(\/?)h([1-6])\b/g, (_, close: string, n: string) => `<${close}h${Math.min(6, Number(n) + shift)}`);
  };
  const h = (level: number) => (text: string) => headingHTML(level, uniqueSlug(text, slugs), esc(text));
  return { slugs, h2: h(2), h3: h(3), md };
}

const p = (html: string): string => `<p>${html}</p>`;
const code = (s: string): string => `<code>${esc(s)}</code>`;
const docLink = (slug: string, text: string, hash = ''): string =>
  `<a href="/docs/${slug}${hash ? '#' + hash : ''}" data-doc="${slug}" data-hash="${esc(hash)}">${esc(text)}</a>`;
/** Opens the connect wizard on the Agents page. */
const connectLink = (text: string): string => `<a href="/agents#connect">${esc(text)}</a>`;
const appLink = (page: string, text: string): string => `<a href="${esc(PAGE_META[page as keyof typeof PAGE_META].path)}" data-app="${esc(page)}">${esc(text)}</a>`;

function steps(items: [string, string][]): string {
  return `<ol class="dc-steps">${items.map(([t, body]) => `<li><b>${esc(t)}</b><div>${body}</div></li>`).join('')}</ol>`;
}

function cards(items: [string, string, string][]): string {
  return `<div class="dc-cards">${items
    .map(([slug, t, d]) => `<a class="dc-card" href="/docs/${slug}" data-doc="${slug}" data-hash=""><b>${esc(t)}</b><span>${esc(d)}</span></a>`)
    .join('')}</div>`;
}

function table(head: string[], rows: string[][]): string {
  return `<div class="dc-table"><table><thead><tr>${head.map((h) => `<th>${esc(h)}</th>`).join('')}</tr></thead><tbody>${rows
    .map((r) => `<tr>${r.map((c) => `<td>${c}</td>`).join('')}</tr>`)
    .join('')}</tbody></table></div>`;
}

/** A prompt block: wraps long lines instead of scrolling. `kind` lets the style picker swap its text. */
const prompt = (text: string, label: string, kind = ''): string =>
  `<div class="dc-prompt"${kind ? ` data-pkind="${kind}"` : ''}>${codeBlockHTML(text, '', label)}</div>`;

const isMac = (): boolean => /mac|iphone|ipad/i.test(navigator.platform || navigator.userAgent);
const keys = (...k: string[]): string => `<span class="dc-keys">${k.map((x) => `<kbd>${esc(x)}</kbd>`).join('')}</span>`;

function mcpUrlHere(): string {
  return location.origin + '/mcp';
}

function getStarted(c: PageCtx): string {
  return (
    c.h2('What Memora is') +
    p(
      'Memora is long-term memory for your AI agents, on your own server. Every memory is a plain Markdown note in a folder you own (the <b>vault</b>), with <code>[[wikilinks]]</code>, <code>#tags</code> and full git history.',
    ) +
    `<ul>
      <li><b>Agents</b> read and write the vault over the Model Context Protocol (MCP), each with its own API key or an OAuth approval.</li>
      <li><b>You</b> browse, edit and govern it here: notes and Kanban boards, the brain and graph views, Mnemo (the built-in notes agent), live activity, agents and keys, tool switches and access rules.</li>
      <li><b>One process</b> serves the web UI, the HTTP API, MCP and realtime updates on a single port, with server state in one SQLite file.</li>
    </ul>` +
    c.h2('First run') +
    p('Four steps take a fresh server to an agent that remembers.') +
    steps([
      [
        'Install Memora',
        p('With npm, Docker or the native installer, in that order of ease. Every other option is in ' + docLink('install', 'Install') + '.') +
          codeBlockHTML(
            `# npm (Linux x86_64 / arm64, Node.js 22 or newer), then keep it running
npm install -g @codrihub/memora && memora

# Docker
docker run -d --name memora --restart unless-stopped -p 8400:8400 \\
  -v memora-data:/data -v memora-state:/state ghcr.io/codrihub/memora:latest

# Native installer (Linux server with systemd)
curl -fsSL https://raw.githubusercontent.com/Codrihub/memora/main/scripts/install.sh | sudo sh`,
            'bash',
          ),
      ],
      [
        'Get a one-time code',
        p(
          `Run ${code('memora-cli setup --minutes 15')} (Docker: ${code('docker exec -it memora memora-cli setup --minutes 15')}, native: ${code('sudo memora-cli setup --minutes 15')}). It prints a one-time code and the link to open. Open it, enter the code and create the owner account.`,
        ),
      ],
      [
        'Choose the vault',
        p(
          `Pick the folder that holds your notes (${code('/var/lib/memora/vault')} natively, ${code(
            '/data',
          )} in Docker). An existing folder of Markdown works as is. You can switch it later in ${appLink('settings', 'Settings')}.`,
        ),
      ],
      [
        'Connect an agent',
        p(
          `Open ${connectLink('New agent')} (Agents → New agent), pick the app and copy its config. Then paste the ${docLink(
            'agent-instructions',
            'agent instructions',
          )} so the agent knows when to recall and when to remember.`,
        ),
      ],
    ]) +
    calloutHTML(
      'note',
      'Setup window',
      p(`If a setup window expires unused, the instance locks until you run ${code('memora-cli setup')} or ${code('memora-cli unlock')} on the server.`),
    ) +
    c.h2('Find your way around') +
    `<ul>
      <li><b>Sidebar</b> (desktops and tablets): five icons that never change (Overview, Notes, Brain, Mnemo, Agents), and beside them the panel of the area you are in. <b>Library</b> has Boards, Tags, Trash, your pins and the folder tree; <b>Agents</b> has Approvals, Activity, Access rules, Tools and your agents. Closed, only the icons stay: point at Notes or Agents (or tap it) and its panel opens over the page. Mnemo has a sidebar of its own in the same place: New chat, Search, All chats, Schedules and Activity, with your chats beside them. Point at Brain to go straight to 3D, Graph or Canvas. The buttons at the bottom close the sidebar, switch between light and dark, and open Settings and your account.</li>
      <li><b>Notes</b> opens on Structure, the whole tree on one page: a row opens and closes its folder, and the arrow at its end goes to it. Folders and Notes are the tabs beside it.</li>
      <li><b>Sort</b> any folder by last change, creation, title, file name, folder or size, either way: with the button over the list, or <b>Sort by…</b> in the folder's menu. The order is kept for that folder and the ones in it, on every device and for your AIs. Ask Mnemo or an agent to sort a folder and the same order changes; Activity shows who did it. Your files keep their names.</li>
      <li><b>Approvals</b>, tab Agents: choose for each agent whether a change it wants to make is refused, waits for you or goes through. When a note changed while an approval waited, both changes are kept; if they are in the same place, Memora asks before the newer version is replaced. History lists what you approved and rejected.</li>
      <li><b>The menu under your avatar</b>: the theme, help (Documentation, Help &amp; shortcuts, What's new) and sign out.</li>
      <li><b>Phones</b>: the bottom bar has Overview, Notes, Brain, Boards and <b>More</b>, a sheet with every other page in the same groups.</li>
      <li><b>New</b> (+) at the top of the Library makes a note, a board or a folder; Overview and the folder view have a <b>New</b> button too, and ${keys('N')} and ${keys('B')} work in the open folder. ${docLink('shortcuts', 'Keyboard shortcuts')} lists every key.</li>
    </ul>` +
    c.h2('Write notes') +
    p(
      `Press ${keys('E')} or <b>Edit</b> on a note. The <b>Canvas editor</b> edits the note the way it looks: headings, lists, tasks, quotes, code, tables, pictures and boards appear as they do when you read, and the note is still saved as plain Markdown. Only the parts you change are written again, so the rest of the file stays exactly as it was.`,
    ) +
    `<ul>
      <li>Type ${keys('/')} for a list of blocks (headings, lists, tasks, quote, code, table, divider, picture, a link to a note, a board, Ask Mnemo), or use the ${code('+')} beside a block. Drag the handle beside a block to move it; click it to turn the block into another kind, duplicate, delete or edit that block as Markdown.</li>
      <li>Markdown you know still works as you type: ${code('#')} and a space for a heading, ${code('-')} for a list, ${code('[]')} for a task, ${code('>')} for a quote, ${code('```')} for code, ${code('---')} for a divider, and ${code('**bold**')}, ${code('*italic*')}, ${code('~~strike~~')}, ${code('`code`')} inside a line.</li>
      <li>${code('[[')} links a note and ${code('@')} mentions Mnemo. Links, tags, mentions and pictures in the text are chips: click one to open, edit or remove it (${keys(isMac() ? '⌘' : 'Ctrl')} + click opens it right away).</li>
      <li><b>Markdown</b> in the editor bar shows the note's text as it is saved; <b>Canvas</b> goes back. The choice is remembered on this device. A board's own Markdown always opens as text.</li>
    </ul>` +
    c.h2('Where to next') +
    cards([
      ['agent-instructions', 'Agent instructions', 'The recommended prompt and where to paste it.'],
      ['connect', 'Connect an agent', 'MCP URL, keys and client configs.'],
      ['mnemo', 'Mnemo', 'The notes agent built into Memora.'],
      ['kanban', 'Kanban boards', 'Boards for you and your agents, in the Obsidian Kanban format.'],
      ['tool-reference', 'Tool reference', 'Every MCP tool this server offers.'],
      ['configuration', 'Configuration', 'Every setting and where it lives.'],
      ['deployment', 'Deployment', 'TLS, reverse proxies and hardening.'],
      ['security', 'Security & privacy', 'The security model and how to report issues.'],
    ]) +
    c.md(mdPart(readme, 'Features'), 'README.md') +
    c.md(mdPart(readme, 'Project layout'), 'README.md') +
    c.md(mdPart(readme, 'Versioning'), 'README.md')
  );
}

/** The update, uninstall and troubleshooting parts of INSTALL.md, so the commands match the install guide. */
function updateGuide(c: PageCtx): string {
  return (
    calloutHTML(
      'note',
      'From the install guide',
      p(`These sections are part of ${docLink('install', 'Install')}, which also covers installing from scratch. Not sure which version runs? ${code('memora --version')} and ${code('memora-cli --version')}.`),
    ) +
    c.md(part(installMd, 'Update', 'Uninstall with memora-cli', 'Uninstall by hand (versions before 1.3.2)', 'Troubleshooting'), 'docs/INSTALL.md')
  );
}

const CURSOR_HEAD = '---\ndescription: Use Memora as long-term memory\nalwaysApply: true\n---\n\n';

function agentInstructions(c: PageCtx): string {
  const style = savedPromptStyle();
  const where: [string, string, string][] = [
    [
      'Claude (claude.ai and Claude Desktop)',
      'In a project: <b>Project instructions</b>. For every chat: Settings → Profile → personal preferences.',
      'Full in a project, short in preferences',
    ],
    [
      'ChatGPT',
      'In a project: the project <b>Instructions</b>. For every chat: Settings → Personalization → <b>Custom instructions</b>.',
      'Full in a project, short in custom instructions',
    ],
    ['Claude Code', `${code('CLAUDE.md')} in the project root, or ${code('~/.claude/CLAUDE.md')} for every project.`, 'Full'],
    [
      'Cursor',
      `A project rule in ${code('.cursor/rules/')} (for example ${code('.cursor/rules/memora.mdc')}), or Cursor Settings → Rules → <b>User Rules</b> for every project.`,
      'Full',
    ],
    ['VS Code (GitHub Copilot)', `${code('.github/copilot-instructions.md')} in the repository.`, 'Full'],
    ['Codex CLI', `${code('AGENTS.md')} in the repository, or ${code('~/.codex/AGENTS.md')} for every project.`, 'Full'],
    ['Gemini CLI', `${code('GEMINI.md')} in the project root, or ${code('~/.gemini/GEMINI.md')} for every project.`, 'Full'],
    [
      'Windsurf',
      `Customizations → <b>Rules</b>: a global rule, or a workspace rule in ${code('.windsurf/rules/')} (older versions read ${code('.windsurfrules')} in the project root).`,
      'Full',
    ],
    ['Cline', `${code('.clinerules/')} in the project, or ${code('~/Documents/Cline/Rules')} for every project.`, 'Full'],
    ['Kilo Code, Kimi Code CLI, OpenHands', `${code('AGENTS.md')} in the project.`, 'Full'],
    ['opencode', `${code('AGENTS.md')} in the project, or ${code('~/.config/opencode/AGENTS.md')} for every project.`, 'Full'],
    ['Amp', `${code('AGENTS.md')} in the project, or ${code('~/.config/amp/AGENTS.md')} for every project.`, 'Full'],
    ['Goose', `${code('AGENTS.md')} or ${code('.goosehints')} in the project, or ${code('~/.config/goose/.goosehints')} for every project.`, 'Full'],
    ['Kiro', `Steering files in ${code('.kiro/steering/')}, or ${code('~/.kiro/steering/')} for every workspace.`, 'Full'],
    ['Antigravity', `${code('AGENTS.md')} in the project, or ${code('~/.gemini/AGENTS.md')} for every project.`, 'Full'],
    ['Junie', `${code('.junie/AGENTS.md')} in the project, or ${code('~/.junie/AGENTS.md')} for every project.`, 'Full'],
    ['Qwen Code', `${code('QWEN.md')} in the project, or ${code('~/.qwen/QWEN.md')} for every project.`, 'Full'],
    ['Trae', `Rules in ${code('.trae/rules/')} in the project.`, 'Full'],
    ['Hermes Agent', `${code('HERMES.md')} or ${code('AGENTS.md')} in the project, or ${code('SOUL.md')} in the Hermes home folder.`, 'Full'],
    ['OpenClaw', `${code('AGENTS.md')} in the OpenClaw workspace (${code('~/.openclaw/workspace')} by default).`, 'Full'],
    ['n8n', 'The <b>System Message</b> of the AI Agent node.', 'Short'],
    ['Any other client (LM Studio, Cherry Studio, Le Chat…)', 'Its system prompt or custom instructions field.', 'Full, or short if space is tight'],
  ];
  return (
    p(
      'Connecting an agent gives it the tools; these instructions tell it when to use them. Paste them once per client and the agent searches Memora before it answers and saves what is worth keeping.',
    ) +
    calloutHTML(
      'note',
      'Connect first',
      p(`The prompt assumes the MCP server is named ${code('memora')} and connected. See ${docLink('connect', 'Connect an agent')}.`),
    ) +
    c.h2('Pick a style') +
    p('Each style comes in a full and a short version. Balanced fits most people; pick another when you want the agent to save more, less or nothing at all.') +
    `<div class="seg dc-pstyle" role="group" aria-label="${attr(t('Instruction style'))}">${PROMPT_STYLES.map(
      (s, i) =>
        `<button type="button" data-pstyle="${s.id}" aria-pressed="${s.id === style.id}"><span>${esc(s.label)}</span>${
          i === 0 ? `<span class="rec">${t('Recommended')}</span>` : ''
        }</button>`,
    ).join('')}</div>` +
    `<p class="dc-pstyle-desc" data-pstyle-desc aria-live="polite">${esc(style.desc)}</p>` +
    `<div data-pstyle-warn${style.warning ? '' : ' hidden'}>${calloutHTML('warning', 'Notes are not a password manager', `<p data-pstyle-warn-text>${esc(style.warning || '')}</p>`)}</div>` +
    c.h2('Full instructions') +
    p('For a system prompt, project instructions or a rules file.') +
    prompt(style.full, t('Full prompt'), 'full') +
    c.h2('Short version') +
    p('One paragraph for clients with a small instructions field.') +
    prompt(style.short, t('Short prompt'), 'short') +
    c.h2('Where to paste it') +
    table(
      ['Client', 'Where', 'Version'],
      where.map(([a, b, v]) => [`<b>${esc(a)}</b>`, b, esc(v)]),
    ) +
    c.h3('Cursor rule file') +
    p(`A rule in ${code('.cursor/rules/')} applies to every chat when its header sets ${code('alwaysApply: true')}:`) +
    `<div data-pkind="cursor">${codeBlockHTML(CURSOR_HEAD + style.full, 'markdown', '.cursor/rules/memora.mdc')}</div>` +
    c.h2('Tips') +
    `<ul>
      <li>In a file such as ${code('CLAUDE.md')} or ${code('AGENTS.md')} that already has content, add the text under its own heading, for example ${code('## Memory')}.</li>
      <li>The prompt names tools such as ${code('search_memory')}, ${code('read_memory')} and ${code('patch_memory')}. If you switch tools off on ${appLink(
        'tools',
        'Tools',
      )} or narrow a key, adjust the text to match.</li>
      <li>Give an agent with a read-only key the <b>Read only</b> style, so it does not try to write.</li>
      <li>Every agent that shares the vault should get the same instructions (or styles that agree), so they write notes the same way.</li>
    </ul>`
  );
}

/** Wire the style picker: swap both prompts, the Cursor file and the warning in place. */
async function mountAgentInstructions(root: HTMLElement): Promise<void> {
  const setText = (kind: string, text: string): void => {
    const pre = root.querySelector(`[data-pkind="${kind}"] pre code`);
    if (pre) pre.textContent = text;
  };
  const apply = (s: PromptStyle): void => {
    root.querySelectorAll<HTMLButtonElement>('[data-pstyle]').forEach((b) => b.setAttribute('aria-pressed', String(b.dataset.pstyle === s.id)));
    const desc = root.querySelector('[data-pstyle-desc]');
    if (desc) desc.textContent = s.desc;
    const warn = root.querySelector<HTMLElement>('[data-pstyle-warn]');
    if (warn) warn.hidden = !s.warning;
    const warnText = root.querySelector('[data-pstyle-warn-text]');
    if (warnText) warnText.textContent = s.warning || '';
    setText('full', s.full);
    setText('short', s.short);
    setText('cursor', CURSOR_HEAD + s.full);
  };
  root.querySelectorAll<HTMLButtonElement>('[data-pstyle]').forEach((b) => {
    b.addEventListener('click', () => {
      const s = PROMPT_STYLES.find((x) => x.id === (b.dataset.pstyle as PromptStyleId));
      if (!s) return;
      savePromptStyle(s.id);
      apply(s);
    });
  });
  apply(savedPromptStyle());
}

function connect(c: PageCtx): string {
  const url = mcpUrlHere();
  return (
    p('Agents reach Memora over MCP at one URL. Each agent gets its own API key, or connects with OAuth after you approve it in the browser.') +
    c.h2('This server') +
    codeBlockHTML(url, '', 'MCP URL') +
    p(
      `Behind a reverse proxy, use the public URL (the one set in ${code('MEMORA_BASE_URL')}). Requests for any other host than ${code(
        'MEMORA_DOMAIN',
      )} get 404.`,
    ) +
    c.h2('Steps') +
    steps([
      ['Open Agents & API keys', p(`Open ${connectLink('New agent')} on Agents & API keys (Agents in the sidebar).`)],
      ['Pick the app', p('Claude, ChatGPT, Le Chat, Claude Code, Cursor, VS Code, Codex, Cline, opencode, Goose, Hermes Agent, n8n and others each get ready-made steps.')],
      [
        'Name it and choose its access',
        p('Type the agent name (every app, sign-in apps too), then pick Can only read, Asks first, Can read and change or Full control. Or pick one or more ready-made lists (Reader, Notes, Boards: their tools add up), or go tool by tool under Advanced. The Access tab of the agent shows the same choices later.'),
      ],
      ['Create the key and copy the config', p('The raw key is shown once. Give each agent its own key so you can see, limit and revoke it on its own.')],
      ['Add the instructions', p(`Paste the ${docLink('agent-instructions', 'agent instructions')} into the client.`)],
    ]) +
    `<p><a class="btn primary dc-btn" href="${esc(PAGE_META.keys.path)}" data-app="keys">${esc(t('Open Agents & API keys'))}</a></p>` +
    c.h2('Quick configs') +
    c.h3('Claude Code') +
    codeBlockHTML(`claude mcp add --transport http memora ${url} \\\n  --header "Authorization: Bearer memora_live_REPLACE_WITH_YOUR_KEY"`, 'bash') +
    c.h3('Clients with an mcpServers config') +
    p(`Cursor, Windsurf and others. VS Code uses the key ${code('servers')} in ${code('.vscode/mcp.json')}.`) +
    codeBlockHTML(
      JSON.stringify(
        { mcpServers: { memora: { type: 'http', url, headers: { Authorization: 'Bearer memora_live_REPLACE_WITH_YOUR_KEY' } } } },
        null,
        2,
      ),
      'json',
    ) +
    c.h3('More apps') +
    p('New agent has the exact steps for each. What differs from the config above:') +
    table(
      ['App', 'Where', 'Mind'],
      [
        ['Cline', code('cline_mcp_settings.json'), `${code('"type": "streamableHttp"')}; without it Cline uses the older SSE transport.`],
        ['Kilo Code', code('~/.config/kilo/kilo.jsonc'), `Under ${code('mcp')}, with ${code('"type": "remote"')} and ${code('"oauth": false')}.`],
        ['opencode', code('~/.config/opencode/opencode.json'), `Under ${code('mcp.servers')}, with ${code('"type": "remote"')} and ${code('"oauth": false')}.`],
        ['Amp', code('~/.config/amp/settings.json'), `Under ${code('amp.mcpServers')}.`],
        ['Goose', code('~/.config/goose/config.yaml'), `YAML under ${code('extensions')}: ${code('type: streamable_http')} and the address as ${code('uri')}.`],
        ['Kiro', code('~/.kiro/settings/mcp.json'), `Plain ${code('url')} and ${code('headers')}.`],
        ['Antigravity', code('~/.gemini/config/mcp_config.json'), `The address as ${code('serverUrl')}.`],
        ['Junie', code('~/.junie/mcp/mcp.json'), `Plain ${code('url')} and ${code('headers')}.`],
        ['Qwen Code', code('qwen mcp add --scope user --transport http'), `In ${code('~/.qwen/settings.json')} the address is ${code('httpUrl')}.`],
        ['Kimi Code CLI', code('kimi mcp add --transport http'), `With ${code('--header "Authorization: Bearer …"')}.`],
        ['Trae, LM Studio', 'One-click link, or their mcp.json in the app', `Plain ${code('url')} and ${code('headers')}.`],
        ['Cherry Studio', 'One-click link, or Settings → MCP', `${code('"type": "streamableHttp"')} and the address as ${code('baseUrl')}.`],
        ['Hermes Agent', code('~/.hermes/config.yaml'), `YAML under ${code('mcp_servers')}, with ${code('url')} and ${code('headers')}.`],
        ['OpenClaw', code("openclaw mcp set memora '<json>'"), `${code('"transport": "streamable-http"')}; without it OpenClaw uses SSE.`],
        ['OpenHands', 'Customize → MCP Servers', 'Type SHTTP, authentication Bearer token.'],
        ['n8n', 'MCP Client Tool node', 'Server transport HTTP Streamable, authentication Bearer Auth.'],
        ['Le Chat', 'Connectors → Custom MCP Connector', 'Signs in with OAuth; needs a public https address.'],
      ],
    ) +
    c.h3('OAuth') +
    p(
      `Clients that support MCP authorization (Claude, ChatGPT and Le Chat custom connectors, or Claude Code without ${code(
        '--header',
      )}) need only the URL. You approve them in the browser and they show up as keys you can restrict or revoke.`,
    ) +
    calloutHTML(
      'tip',
      'More clients',
      p(`Codex, stdio-only clients and testing from a shell are covered in ${docLink('mcp', 'MCP', 'connecting-an-agent')}.`),
    ) +
    c.h2('Limit what an agent can do') +
    `<ul>
      <li><b>Scopes</b> on the key: ${code('read')}, ${code('write')}, ${code('admin')}.</li>
      <li><b>Tool lists</b> per key, and server-wide switches on ${appLink('tools', 'Tools')}.</li>
      <li><b>Privacy rules</b> that hide notes or folders from chosen agents.</li>
      <li><b>Access rules</b> by IP, range and domain on ${appLink('access', 'Access rules')}.</li>
    </ul>` +
    p(`Details: ${docLink('tool-reference', 'Tool reference', 'switches-and-permissions')}.`)
  );
}

function shortcuts(c: PageCtx): string {
  const mod = isMac() ? '⌘' : 'Ctrl';
  const alt = isMac() ? '⌥' : 'Alt';
  const rows = (list: [string, string][]): string => table(['Keys', 'Action'], list.map(([k, a]) => [k, esc(a)]));
  const pages = PAGES.slice(0, 9).map((pg, i) => [keys(alt, String(i + 1)), PAGE_META[pg].label] as [string, string]);
  return (
    p('Shortcuts work anywhere outside a text field unless noted. On a Mac, Ctrl is ⌘ and Alt is ⌥.') +
    c.h2('Everywhere') +
    rows([
      [keys(mod, 'K'), 'Search notes, jump to pages, run actions'],
      [keys('/'), 'Open search'],
      [keys('?'), 'Help & shortcuts'],
      [keys('['), 'Collapse or expand the sidebar'],
      [keys(mod, 'J'), 'Open or leave Mnemo'],
      [keys('Esc'), 'Close a dialog, menu or panel'],
    ]) +
    c.h2('Pages') +
    rows(pages) +
    c.h2('Search') +
    rows([
      [keys('>'), 'Typed first: actions only (new note, theme ...)'],
      [code('tag:name'), 'Narrow results by tag'],
      [code('in:folder'), 'Only notes in that folder'],
      [keys('↑') + keys('↓'), 'Move through results'],
      [keys('Enter'), 'Open the result'],
    ]) +
    p(
      'Search looks at names, titles, cards, lanes, headings, folders, tags and text, and at this documentation. You can ask in plain words. A slip, a missing accent, two words written as one or another form of a word still finds it, and the rare words of a question count the most. No model is asked: all of it happens on your server.',
    ) +
    c.h2('Notes') +
    rows([
      [keys('N'), 'New note in the open folder'],
      [keys('B'), 'New board in the open folder'],
      [keys('E'), 'Edit the open note'],
      [keys(mod, 'E'), 'Switch between reading and editing'],
      [keys('P'), 'Pin or unpin the note'],
      [keys('M'), 'Move the note'],
      [keys('F2'), 'Rename the note'],
      [keys('F'), 'Hide or show the toolbar (Esc also brings it back)'],
      [keys('Delete'), 'Move the note to the Trash (Undo brings it back)'],
    ]) +
    c.h2('On a board') +
    p('Click a card or tab to it first.') +
    rows([
      [keys('←') + keys('→') + keys('↑') + keys('↓'), 'Move between cards and lanes'],
      [keys('Enter'), 'Open the card (a side panel; a full sheet on tablets and phones)'],
      [keys('Space'), 'Mark the card as done or not done'],
      [keys(alt, '←') + keys(alt, '→'), 'Move the card to the next lane'],
      [keys(alt, '↑') + keys(alt, '↓'), 'Move the card up or down'],
      [keys('N'), 'Add a card to this lane (a box at the bottom of the lane: Enter adds, Esc closes)'],
      [keys('F2'), 'Rename the focused lane'],
      [keys('Delete'), 'Archive the card (with Undo)'],
      [keys('J') + keys('K'), 'In an open card: the next or previous card (also ' + alt + ' with ↓ or ↑)'],
      [keys('Esc'), 'Close the open card'],
      [keys('?'), 'Show these shortcuts'],
    ]) +
    c.h2('Boards page') +
    rows([
      [keys('F2'), 'Rename the focused board'],
      [keys('Delete'), 'Move the focused board to the Trash (with Undo)'],
      [keys('Shift', 'F10'), 'Open the board card menu'],
    ]) +
    c.h2('Editor') +
    rows([
      [keys(mod, 'S'), 'Save now'],
      [keys(mod, 'B'), 'Bold'],
      [keys(mod, 'I'), 'Italic'],
      [keys(mod, 'K'), 'Link'],
      [keys(mod, 'Shift', 'H'), 'Highlight or underline, with a colour and what it means'],
      [keys(mod, 'U'), 'Underline'],
      [keys(mod, '`'), 'Inline code'],
      [keys(mod, alt, 'H'), 'Heading'],
      [keys(mod, 'Shift', '8'), 'Bullet list'],
      [keys(mod, 'Shift', '9'), 'Task list'],
      [keys('Tab') + keys('Shift', 'Tab'), 'Indent or outdent'],
      [keys('Esc'), 'Back to reading (asks first when there are unsaved changes)'],
    ]) +
    c.h2('Canvas editor') +
    p('These add to the editor keys above.') +
    rows([
      [keys('/'), 'Blocks: headings, lists, tasks, quote, code, table, divider, picture, note link, board, Ask Mnemo'],
      [keys('[[') + keys('@'), 'Link a note, mention Mnemo'],
      [keys(mod, 'E'), 'Inline code'],
      [keys(mod, 'Shift', 'X'), 'Strikethrough'],
      [keys(mod, alt, '1') + keys(mod, alt, '2') + keys(mod, alt, '3'), 'Heading 1, 2 or 3 (' + keys(mod, alt, '0') + ' back to text)'],
      [keys(mod, 'Shift', '7'), 'Numbered list'],
      [keys(mod, 'Enter'), 'Tick or untick a task'],
      [keys('Enter') + keys('Backspace'), 'Split a block, or join it to the one above'],
      [keys(mod, 'Z') + keys(mod, 'Shift', 'Z'), 'Undo, redo'],
    ]) +
    c.h2('Graph') +
    rows([
      [keys('/'), 'Find a node'],
      [keys('F'), 'Fit everything in view'],
      [keys('1') + keys('2') + keys('3'), 'Force, radial or cluster layout'],
      [keys('P'), 'Pin the selected node'],
      [keys('Esc'), 'Close the card and panels'],
    ])
  );
}

function toolReference(c: PageCtx): string {
  return (
    p(
      `Every MCP tool this server offers, read live from the server, grouped as on ${appLink(
        'tools',
        'Tools',
      )}. Agents call a tool by the name in code. A tool that is off on the Tools page does not exist for any agent; one that is on follows each agent's Access page.`,
    ) +
    `<div class="dc-legend">${riskChip('read')}${riskChip('write')}${riskChip('admin')}</div>` +
    `<div id="dcTools" class="dc-tools" aria-busy="true"><p class="dc-muted">${t('Loading the tool catalog…')}</p></div>` +
    c.h2('Switches and permissions') +
    c.md(permsMd, 'docs/contracts/tools-permissions.md', 1)
  );
}

async function mountTools(root: HTMLElement, c: PageCtx): Promise<void> {
  const host = root.querySelector<HTMLElement>('#dcTools');
  if (!host) return;
  let html = '';
  try {
    const tools = await fetchTools();
    const off = tools.filter((x) => !x.enabled).length;
    const offBadge = `<span class="badge">${t('Off')}</span>`;
    html =
      p(off ? t('{n} tools, {off} switched off on this server.', { n: tools.length, off }) : t('{n} tools.', { n: tools.length })) +
      groupTools(tools)
        .map(
          ([cat, list]) =>
            c.h2(categoryLabel(cat)) +
            (categoryDesc(cat) ? p(esc(categoryDesc(cat))) : '') +
            `<div class="dc-toolrows">${list
              .map(
                (t) => `<div class="dc-tool${t.enabled ? '' : ' off'}" id="tool-${esc(t.name)}">
                  <div class="dc-tool-h"><code>${esc(t.name)}</code><span class="dc-tool-t">${esc(toolTitle(t.name))}</span>${riskChip(toolRisk(t))}${
                    t.enabled ? '' : offBadge
                  }</div>
                  ${t.description ? `<div class="dc-tool-d">${inline(t.description, { link: () => null, slugs: c.slugs })}</div>` : ''}
                </div>`,
              )
              .join('')}</div>`,
        )
        .join('');
  } catch {
    html = calloutHTML(
      'warning',
      t('Could not load the tools'),
      p(t('The server did not answer. The public catalog is at {link}.', { link: '<a href="/tools" target="_blank" rel="noopener">/tools</a>' })),
    );
  }
  if (!host.isConnected) return;
  host.innerHTML = html;
  host.removeAttribute('aria-busy');
}

const part = (src: string, ...names: string[]): string => names.map((n) => mdPart(src, n)).join('\n\n');

export const SECTIONS: DocSection[] = [
  { slug: 'get-started', title: t('Get started'), group: t('Getting started'), lead: t('What Memora is and how to go from install to an agent that remembers.'), source: 'README.md', render: getStarted },
  { slug: 'agent-instructions', title: t('Agent instructions'), group: t('Getting started'), lead: t('Ready-made prompts, in several styles, for agents that use Memora as their memory.'), render: agentInstructions, mount: mountAgentInstructions },
  { slug: 'connect', title: t('Connect an agent'), group: t('Getting started'), lead: t('The MCP URL, API keys and ready-made client configs.'), render: connect },
  { slug: 'mnemo', title: 'Mnemo', group: t('Guides'), lead: t('The notes agent built into Memora: setup, chats, plans, sub-agents, what it may use and see.'), source: 'docs/MNEMO.md', render: (c) => c.md(mnemoMd, 'docs/MNEMO.md') },
  { slug: 'kanban', title: t('Kanban boards'), group: t('Guides'), lead: t('Boards in the Obsidian Kanban format: on their own, inside notes, in the Mnemo chat, and for agents.'), source: 'docs/KANBAN.md', render: (c) => c.md(kanbanMd, 'docs/KANBAN.md') },
  { slug: 'webhooks', title: t('Webhooks'), group: t('Guides'), lead: t('Tell your phone, a chat or your own program that something happened: setup, events, JSON and signatures.'), source: 'docs/WEBHOOKS.md', render: (c) => c.md(hooksMd, 'docs/WEBHOOKS.md') },
  { slug: 'install', title: t('Install'), group: t('Guides'), lead: t('npm, Docker, the native installer, updates, uninstall, reverse proxy and backups.'), source: 'docs/INSTALL.md', render: (c) => c.md(installMd, 'docs/INSTALL.md') },
  {
    slug: 'update',
    title: t('Update & uninstall'),
    group: t('Guides'),
    lead: t('Update per install method, uninstall (also by hand on older versions) and fixes for common problems.'),
    source: 'docs/INSTALL.md',
    render: updateGuide,
  },
  { slug: 'configuration', title: t('Configuration'), group: t('Guides'), lead: t('Every setting and where it lives.'), source: 'docs/CONFIGURATION.md', render: (c) => c.md(configMd, 'docs/CONFIGURATION.md') },
  { slug: 'mcp', title: 'MCP', group: t('Guides'), lead: t('Transport, connecting clients, OAuth, results and errors.'), source: 'docs/MCP.md', render: (c) => c.md(mcpMd, 'docs/MCP.md') },
  { slug: 'tool-reference', title: t('Tool reference'), group: t('Reference'), lead: t('The MCP tool catalog, switches and per-key permissions.'), source: 'docs/contracts/tools-permissions.md', render: toolReference, mount: mountTools },
  { slug: 'api', title: 'API', group: t('Reference'), lead: t('The HTTP API: auth, endpoints and payloads.'), source: 'docs/API.md', render: (c) => c.md(apiMd, 'docs/API.md') },
  {
    slug: 'security',
    title: t('Security & privacy'),
    group: t('Reference'),
    lead: t('The security model, deployment guidance and how to report a vulnerability.'),
    source: 'SECURITY.md',
    render: (c) => c.md(part(readme, 'Security notes'), 'README.md') + c.md(securityMd, 'SECURITY.md'),
  },
  { slug: 'deployment', title: t('Deployment'), group: t('Operations'), lead: t('Production deployment, TLS, reverse proxies and hardening.'), source: 'docs/DEPLOYMENT.md', render: (c) => c.md(deployMd, 'docs/DEPLOYMENT.md') },
  { slug: 'architecture', title: t('Architecture'), group: t('Operations'), lead: t('Crates, request flow and the files in a vault.'), source: 'docs/ARCHITECTURE.md', render: (c) => c.md(archMd, 'docs/ARCHITECTURE.md') },
  { slug: 'database', title: t('Database'), group: t('Operations'), lead: t('The state database: schema, migrations, backup and restore.'), source: 'docs/DATABASE.md', render: (c) => c.md(dbMd, 'docs/DATABASE.md') },
  { slug: 'changelog', title: t('Changelog'), group: t('More'), lead: t('What changed in each release.'), source: 'CHANGELOG.md', render: (c) => c.md(changelogMd, 'CHANGELOG.md') },
  { slug: 'shortcuts', title: t('Keyboard shortcuts'), group: t('More'), lead: t('Every shortcut in the web UI.'), render: shortcuts },
];

export const SOURCE_URL = (file: string): string => BLOB + file;

export function findSection(slug: string): DocSection | undefined {
  return SECTIONS.find((s) => s.slug === slug);
}
