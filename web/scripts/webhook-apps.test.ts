// Tests for the addresses webhooks are put together from.
// Run: node scripts/run-tests.ts
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { addressHTML, addressOf, appOf, APPS, headersOf, tidy, type Values } from '../src/views/webhook-apps.ts';

const app = (id: string) => APPS.find((a) => a.id === id)!;
/** The values as the form keeps them. */
const typed = (id: string, v: Values): Values => Object.fromEntries(app(id).parts.map((p) => [p.key, tidy(p, v[p.key] ?? p.usual ?? '')]));
const goes = (id: string, v: Values) => addressOf(app(id), typed(id, v));
const TOKEN = '123456789:AAFabcdefghijklmnopqrstuvwxyz012345';

test('parts make the address, and slips are put right', () => {
  assert.equal(goes('telegram', { token: ` bot${TOKEN} `, chat: '-1001234' }), `https://api.telegram.org/bot${TOKEN}/sendMessage?chat_id=-1001234`);
  assert.equal(goes('whatsapp', { server: 'waha.example.com/', chat: '+62 812-3456-789', key: 'k' }), 'https://waha.example.com/api/sendText?session=default&chatId=628123456789@c.us');
  assert.equal(goes('whatsapp', { server: 'http://10.0.0.2:3000', chat: '123456-7890123@g.us', key: 'k' }), 'http://10.0.0.2:3000/api/sendText?session=default&chatId=123456-7890123@g.us');
  assert.equal(goes('ntfy', { topic: 'memora-abc' }), 'https://ntfy.sh/memora-abc');
  assert.equal(goes('homeassistant', { server: 'http://home.local:8123', id: 'abc-1' }), 'http://home.local:8123/api/webhook/abc-1');
  assert.equal(goes('gotify', { server: 'push.example.com', key: 'Abcdefghijk' }), 'https://push.example.com/message');
  assert.deepEqual(headersOf(app('gotify'), typed('gotify', { key: 'Abcdefghijk' })), [{ name: 'X-Gotify-Key', value: 'Abcdefghijk' }]);
});

test('nothing is made of a part that is missing or wrong', () => {
  assert.equal(goes('telegram', { token: TOKEN }), null);
  assert.equal(goes('telegram', { token: '123', chat: '1234' }), null);
  assert.equal(goes('whatsapp', { server: 'waha.example.com', chat: '0812', key: 'k' }), null);
  assert.equal(goes('discord', { url: 'https://discord.com/channels/1/2' }), null);
  assert.equal(goes('n8n', { url: 'https://flows.example.com/webhook-test/a' }), null);
  assert.equal(goes('googlechat', { url: 'https://chat.googleapis.com/v1/spaces/A/messages' }), null);
  assert.equal(goes('any', { url: 'ftp://a.example.com' }), null);
  assert.match(addressHTML(app('telegram'), { token: '' }), /class="gap"/);
});

test('whole addresses pass as their makers write them', () => {
  for (const [id, url] of [
    ['discord', 'https://discord.com/api/webhooks/123/abc_D-e'],
    ['slack', 'https://hooks.slack.com/services/T00/B00/XXX'],
    ['teams', 'https://prod-1.westus.logic.azure.com:443/workflows/abc/triggers/manual/paths/invoke?api-version=2016-06-01&sig=x'],
    ['googlechat', 'https://chat.googleapis.com/v1/spaces/AAA/messages?key=K&token=T'],
    ['mattermost', 'https://chat.example.com/hooks/abcdefghijklmnopqrstuvwxyz'],
    ['rocketchat', 'https://chat.example.com/hooks/65a/abcDEF'],
    ['make', 'https://hook.eu1.make.com/abc'],
    ['zapier', 'https://hooks.zapier.com/hooks/catch/1/abc/'],
    ['n8n', 'https://flows.example.com/webhook/abc'],
  ])
    assert.equal(goes(id, { url }), url, id);
});

test('a pasted address is taken apart again, and an app is known by its host', () => {
  for (const [id, v] of [
    ['telegram', { token: TOKEN, chat: '99999' }],
    ['ntfy', { server: 'https://push.example.com', topic: 'abc' }],
    ['ifttt', { event: 'memora', key: 'abcdefghijkl' }],
    ['pushover', { user: 'u'.repeat(30), token: 'a'.repeat(30) }],
  ] as [string, Values][])
    assert.deepEqual({ ...app(id).read(goes(id, v)!) }, v, id);
  assert.equal(appOf('', 'api.telegram.org')?.id, 'telegram');
  assert.equal(appOf('any', 'api.telegram.org')?.id, 'any');
  assert.equal(appOf('', 'evil-slack.com.example.com'), undefined);
});
