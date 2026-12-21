// Tests for the connect flow's pure logic.
// Run: node --experimental-strip-types --test web/scripts/connect-model.test.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  appFromName,
  cherryLink,
  createdBy,
  cursorLink,
  firstPrompts,
  isCodingApp,
  lmstudioLink,
  traeLink,
  howLabel,
  isLocalAddress,
  KEY_DOTS,
  maskKey,
  oneClickLink,
  setupText,
  titleOfPath,
  vscodeLink,
} from '../src/control/connect-model.ts';

const URL_ = 'https://memora.example.com/mcp';
const KEY = 'memora_live_0123456789abcdef0123456789abcdef';

test('tile labels are plain', () => {
  assert.equal(howLabel('signin'), 'One click');
  assert.equal(howLabel('deeplink'), 'One click');
  assert.equal(howLabel('command'), 'Copy setup');
  assert.equal(howLabel('copy'), 'Copy setup');
});

test('the masked key hides the middle', () => {
  const m = maskKey(KEY);
  assert.ok(m.startsWith('memora_live_'));
  assert.ok(m.endsWith('cdef'));
  assert.ok(!m.includes('0123456789abcdef0123'));
  assert.equal(maskKey('short'), '••••••••');
});

const KEYED = [
  'claude-code',
  'codex',
  'gemini',
  'cursor',
  'vscode',
  'windsurf',
  'claude-desktop',
  'http',
  'hermes',
  'openclaw',
  'cline',
  'kilocode',
  'opencode',
  'amp',
  'goose',
  'kiro',
  'antigravity',
  'junie',
  'qwen',
  'kimi',
  'trae',
  'lmstudio',
  'cherrystudio',
];

test('setup text shown on screen never holds the key', () => {
  for (const app of KEYED) {
    const shown = setupText(app, URL_, KEY_DOTS);
    assert.ok(!shown.includes(KEY), app);
    assert.ok(shown.includes(KEY_DOTS), app);
    assert.ok(setupText(app, URL_, KEY).includes(KEY), app);
  }
  assert.equal(setupText('claude-ai', URL_, KEY), URL_);
  // Set up in the app's own screens: only the address is shown as text.
  for (const app of ['lechat', 'openhands', 'n8n']) assert.equal(setupText(app, URL_, KEY), URL_, app);
});

test('terminal apps get one command', () => {
  const cc = setupText('claude-code', URL_, KEY);
  assert.ok(cc.startsWith('claude mcp add '));
  assert.ok(!cc.includes('\n'));
  assert.ok(setupText('gemini', URL_, KEY).startsWith('gemini mcp add '));
});

test('one-click links carry the server', () => {
  const c = cursorLink(URL_, KEY);
  assert.ok(c.startsWith('cursor://anysphere.cursor-deeplink/mcp/install?name=memora&config='));
  const cfg = JSON.parse(atob(decodeURIComponent(c.split('config=')[1])));
  assert.deepEqual(cfg, { url: URL_, headers: { Authorization: `Bearer ${KEY}` } });
  const v = vscodeLink(URL_, KEY);
  assert.ok(v.startsWith('vscode:mcp/install?'));
  const vc = JSON.parse(decodeURIComponent(v.slice('vscode:mcp/install?'.length)));
  assert.equal(vc.name, 'memora');
  assert.equal(vc.type, 'http');
  assert.equal(vc.url, URL_);
  assert.equal(oneClickLink('claude-code', URL_, KEY), '');
});

test('local addresses are recognised', () => {
  for (const u of ['http://localhost:8300/mcp', 'http://127.0.0.1:8300', 'http://192.168.1.4/mcp', 'http://10.0.0.2', 'http://172.20.1.1', 'http://nas.local', 'http://[::1]:8300'])
    assert.ok(isLocalAddress(u), u);
  for (const u of ['https://memora.example.com/mcp', 'http://172.32.0.1', 'not a url']) assert.ok(!isLocalAddress(u), u);
});

test('first prompts fit the app', () => {
  const coding = firstPrompts('cursor');
  assert.equal(coding.length, 3);
  assert.equal(coding[0].id, 'saveAll');
  assert.ok(coding[0].recommended && !coding[1].recommended && !coding[2].recommended);
  assert.equal(coding[1].id, 'project');
  assert.equal(firstPrompts('chatgpt')[1].id, 'work');
  assert.equal(firstPrompts('chatgpt')[2].id, 'slow');
});

test('notes created by one agent, newest first, once per path', () => {
  const ev = [
    { type: 'node_created', actor: 'Cursor', _ts: 100, node: { path: 'Old.md' } },
    { type: 'node_created', actor: 'Cursor', _ts: 210, node: { path: 'Projects/A_b.md' } },
    { type: 'node_created', actor: 'Other', _ts: 220, node: { path: 'X.md' } },
    { type: 'node_updated', actor: 'Cursor', _ts: 230, node: { path: 'Y.md' } },
    { type: 'node_created', actor: 'Cursor', _ts: 240, node: { path: 'B.md' } },
    { type: 'node_created', actor: 'Cursor', _ts: 250, node: { path: 'Projects/A_b.md' } },
  ];
  assert.deepEqual(createdBy(ev, 'Cursor', 200), [
    { path: 'Projects/A_b.md', at: 250 },
    { path: 'B.md', at: 240 },
  ]);
  assert.equal(titleOfPath('Projects/A_b.md'), 'A b');
});

const AUTH = { Authorization: `Bearer ${KEY}` };

/** A tiny reader for the two-space YAML the setup uses: nested maps of scalars. */
function yaml(text: string): Record<string, unknown> {
  const root: Record<string, unknown> = {};
  const stack: { indent: number; obj: Record<string, unknown> }[] = [{ indent: -1, obj: root }];
  for (const line of text.split('\n')) {
    if (!line.trim()) continue;
    const indent = line.length - line.trimStart().length;
    assert.equal(indent % 2, 0, line);
    const m = /^([\w.-]+):(?: (.*))?$/.exec(line.trim());
    assert.ok(m, line);
    while (stack[stack.length - 1].indent >= indent) stack.pop();
    const parent = stack[stack.length - 1].obj;
    if (m[2] === undefined) {
      const child: Record<string, unknown> = {};
      parent[m[1]] = child;
      stack.push({ indent, obj: child });
    } else {
      const v = m[2];
      parent[m[1]] = v.startsWith('"') ? JSON.parse(v) : v === 'true' ? true : /^\d+$/.test(v) ? Number(v) : v;
    }
  }
  return root;
}

test('JSON setups use each app’s own key names', () => {
  const j = (app: string) => JSON.parse(setupText(app, URL_, KEY));
  assert.deepEqual(j('cline'), { mcpServers: { memora: { type: 'streamableHttp', url: URL_, headers: AUTH, disabled: false, autoApprove: [] } } });
  assert.deepEqual(j('kilocode'), { mcp: { memora: { type: 'remote', url: URL_, headers: AUTH, oauth: false, enabled: true } } });
  assert.deepEqual(j('opencode'), {
    $schema: 'https://opencode.ai/config.json',
    mcp: { servers: { memora: { type: 'remote', url: URL_, oauth: false, headers: AUTH } } },
  });
  assert.deepEqual(j('amp'), { 'amp.mcpServers': { memora: { url: URL_, headers: AUTH } } });
  assert.deepEqual(j('kiro'), { mcpServers: { memora: { url: URL_, headers: AUTH, disabled: false, autoApprove: [] } } });
  assert.deepEqual(j('antigravity'), { mcpServers: { memora: { serverUrl: URL_, headers: AUTH } } });
  assert.deepEqual(j('cherrystudio'), { mcpServers: { memora: { type: 'streamableHttp', baseUrl: URL_, headers: AUTH } } });
  for (const app of ['junie', 'trae', 'lmstudio']) assert.deepEqual(j(app), { mcpServers: { memora: { url: URL_, headers: AUTH } } }, app);
});

test('YAML setups for Hermes and Goose', () => {
  assert.deepEqual(yaml(setupText('hermes', URL_, KEY)), { mcp_servers: { memora: { url: URL_, headers: AUTH } } });
  assert.deepEqual(yaml(setupText('goose', URL_, KEY)), {
    extensions: { memora: { name: 'memora', type: 'streamable_http', uri: URL_, headers: AUTH, enabled: true, timeout: 300 } },
  });
});

test('commands for OpenClaw, Qwen Code and Kimi', () => {
  const oc = setupText('openclaw', URL_, KEY);
  assert.ok(oc.startsWith("openclaw mcp set memora '") && oc.endsWith("'"));
  assert.ok(!oc.includes('\n'));
  assert.deepEqual(JSON.parse(oc.slice("openclaw mcp set memora '".length, -1)), { url: URL_, transport: 'streamable-http', headers: AUTH });
  // A quote in the address cannot end the shell string early.
  assert.ok(setupText('openclaw', "https://x/it's/mcp", KEY).includes(`it'\\''s`));
  assert.equal(setupText('qwen', URL_, KEY), `qwen mcp add --scope user --transport http memora ${URL_} --header "Authorization: Bearer ${KEY}"`);
  assert.equal(setupText('kimi', URL_, KEY), `kimi mcp add --transport http memora ${URL_} --header "Authorization: Bearer ${KEY}"`);
});

test('install links of Trae, LM Studio and Cherry Studio carry the header', () => {
  const cfg = (link: string, param: string) => JSON.parse(atob(decodeURIComponent(link.split(param + '=')[1])));
  const tr = traeLink(URL_, KEY);
  assert.ok(tr.startsWith('trae://trae.ai-ide/mcp-import?type=http&name=memora&config='));
  assert.deepEqual(cfg(tr, 'config'), { url: URL_, headers: AUTH });
  const lm = lmstudioLink(URL_, KEY);
  assert.ok(lm.startsWith('lmstudio://add_mcp?name=memora&config='));
  assert.ok(!lm.slice(lm.indexOf('config=') + 7).includes('='), 'padding is encoded');
  assert.deepEqual(cfg(lm, 'config'), { url: URL_, headers: AUTH });
  const ch = cherryLink(URL_, KEY);
  assert.ok(ch.startsWith('cherrystudio://mcp/install?servers='));
  assert.deepEqual(cfg(ch, 'servers'), { mcpServers: { memora: { type: 'streamableHttp', baseUrl: URL_, headers: AUTH } } });
  for (const app of ['trae', 'lmstudio', 'cherrystudio']) assert.ok(oneClickLink(app, URL_, KEY), app);
  for (const app of ['kiro', 'goose', 'cline']) assert.equal(oneClickLink(app, URL_, KEY), '', app);
});

test('coding agents get the project prompt', () => {
  for (const app of ['cline', 'kilocode', 'opencode', 'amp', 'goose', 'kiro', 'antigravity', 'junie', 'qwen', 'kimi', 'trae', 'openhands'])
    assert.ok(isCodingApp(app), app);
  for (const app of ['hermes', 'openclaw', 'lmstudio', 'cherrystudio', 'lechat', 'n8n', 'chatgpt']) assert.ok(!isCodingApp(app), app);
});

test('apps are recognised by their client name', () => {
  const cases: [string, string][] = [
    ['Claude Code', 'claude-code'],
    ['claude-ai', 'claude-ai'],
    ['Kilo Code', 'kilocode'],
    ['Cline', 'cline'],
    ['opencode', 'opencode'],
    ['OpenHands', 'openhands'],
    ['openclaw-gateway', 'openclaw'],
    ['Hermes Agent', 'hermes'],
    ['amp', 'amp'],
    ['goose', 'goose'],
    ['Kiro', 'kiro'],
    ['antigravity', 'antigravity'],
    ['Junie', 'junie'],
    ['qwen-code', 'qwen'],
    ['Kimi Code CLI', 'kimi'],
    ['Trae', 'trae'],
    ['LM Studio', 'lmstudio'],
    ['Cherry Studio', 'cherrystudio'],
    ['Le Chat', 'lechat'],
    ['Mistral', 'lechat'],
    ['n8n', 'n8n'],
    ['cursor-laptop', 'cursor'],
    ['gemini-cli-mcp-client', 'gemini'],
    ['ChatGPT', 'chatgpt'],
  ];
  for (const [name, id] of cases) assert.equal(appFromName(name), id, name);
  assert.equal(appFromName('example', 'Cline laptop'), 'cline');
  assert.equal(appFromName('lamp', 'trapeze', 'incline'), '');
});
