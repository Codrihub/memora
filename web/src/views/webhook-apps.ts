// Where a webhook goes: the apps whose address Memora puts together from its parts, and any other
// app by its whole address. Each part is asked for and checked on its own, so nobody edits an
// address by hand.

import { attr, esc } from '../dom';
import { t } from '../i18n';

export interface Part {
  key: string;
  label: string;
  /** What it looks like. */
  like: string;
  /** Where to find it (trusted HTML), told with what is filled in so far. */
  help: (v: Values) => string;
  /** Whether it is what it should be, once tidied (`tidy`). */
  ok: (v: string) => boolean;
  bad: string;
  /** Filled in from the start: what nearly everybody has here. */
  usual?: string;
  /** It goes along as this header and is no part of the address. */
  header?: string;
  /** Out of sight while typed. */
  hidden?: boolean;
  /** A button that makes one up. */
  make?: { label: string; run: () => string };
}

export type Group = 'chat' | 'phone' | 'auto' | 'other';

export type Values = Record<string, string>;

export interface HookApp {
  id: string;
  name: string;
  group: Group;
  hint: string;
  /** Where its makers explain it. */
  docs?: string;
  is: (host: string) => boolean;
  parts: Part[];
  /** The address: fixed text, and `{key}` where a part goes. */
  address: string;
  /** The parts of a whole address that was pasted, if it is one of this app's. */
  read: (url: string) => Values | null;
  /** Whether it may ask for a token or a header. */
  asks: boolean;
}

const web = (v: string): URL | null => {
  try {
    const u = new URL(v);
    return /^https?:$/.test(u.protocol) && u.hostname && !u.username ? u : null;
  } catch {
    return null;
  }
};
const at = (hosts: RegExp, path: RegExp) => (v: string): boolean => {
  const u = web(v);
  return !!u && hosts.test(u.hostname) && path.test(u.pathname);
};
const under = (domain: string): RegExp => new RegExp(`(^|\\.)${domain.replace(/\./g, '\\.')}$`);
const EMPTY = t('It is not filled in yet.');

/** An app that hands out a whole address: there is nothing to put together, only to check. */
function whole(o: { id: string; name: string; group: Group; docs?: string; hint: string; like: string; help: string; ok: (v: string) => boolean; bad: string; is: (host: string) => boolean; asks?: boolean }): HookApp {
  return {
    id: o.id,
    name: o.name,
    group: o.group,
    docs: o.docs,
    hint: o.hint,
    is: o.is,
    asks: !!o.asks,
    address: '{url}',
    read: () => null,
    parts: [{ key: 'url', label: t('Address'), like: o.like, help: () => o.help, ok: o.ok, bad: o.bad }],
  };
}

/** `https://host[:port]`, from whatever was typed. */
const server = (key: string, like: string, help: string, usual?: string): Part => ({
  key,
  label: t('Server'),
  like,
  help: () => help,
  usual,
  ok: (v) => {
    const u = web(v);
    return !!u && u.pathname === '/' && !u.search && !u.hash;
  },
  bad: t('Only the address of the server, such as {like}', { like }),
});

function randomName(): string {
  const abc = 'ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789';
  return 'memora-' + Array.from(crypto.getRandomValues(new Uint8Array(20)), (b) => abc[b % abc.length]).join('');
}

export const TOPIC_SHORT = 16;

export const APPS: HookApp[] = [
  {
    id: 'telegram',
    name: 'Telegram',
    group: 'chat',
    docs: 'https://core.telegram.org/bots/api#sendmessage',
    hint: t('A chat or group, through a bot of yours'),
    is: (h) => h === 'api.telegram.org',
    asks: false,
    address: 'https://api.telegram.org/bot{token}/sendMessage?chat_id={chat}',
    read: (url) => {
      const m = /\/bot(\d+:[\w-]+)/.exec(url);
      return m ? { token: m[1], chat: web(url)?.searchParams.get('chat_id') ?? '' } : null;
    },
    parts: [
      {
        key: 'token',
        label: t('Bot token'),
        like: '123456789:AAF…',
        help: () => t('Write to {bot} in the app, send {command} and follow it. It answers with the token.', { bot: '<b>@BotFather</b>', command: '<code>/newbot</code>' }),
        ok: (v) => /^\d{5,}:[\w-]{30,}$/.test(v),
        bad: t('A bot token is a number, a colon and a long text.'),
      },
      {
        key: 'chat',
        label: t('Chat ID'),
        like: '123456789',
        help: (v) =>
          /^\d{5,}:[\w-]{30,}$/.test(v.token || '')
            ? t('Send your bot any message, then {open} and copy the number after {what}. The one of a group starts with a minus sign.', {
                open: `<a href="${attr(`https://api.telegram.org/bot${v.token}/getUpdates`)}" target="_blank" rel="noopener noreferrer">${t('open this page')}</a>`,
                what: '<code dir="ltr">"chat":{"id":</code>',
              })
            : t('Fill in the bot token first: the page where you find this number opens with it.'),
        ok: (v) => /^-?\d{3,}$/.test(v) || /^@[A-Za-z]\w{3,}$/.test(v),
        bad: t('A chat ID is a number, with a minus sign for groups, or the @name of a channel.'),
      },
    ],
  },
  {
    id: 'whatsapp',
    name: 'WhatsApp',
    group: 'chat',
    docs: 'https://waha.devlike.pro/docs/how-to/send-messages/',
    hint: t('Through a WAHA gateway of yours'),
    is: () => false,
    asks: false,
    address: '{server}/api/sendText?session={session}&chatId={chat}',
    read: (url) => {
      const u = web(url);
      return u && u.pathname === '/api/sendText' ? { server: u.origin, session: u.searchParams.get('session') ?? 'default', chat: u.searchParams.get('chatId') ?? '' } : null;
    },
    parts: [
      server('server', 'https://waha.example.com', t('The address of the gateway, where you scanned the QR code.')),
      {
        key: 'session',
        label: t('Session'),
        like: 'default',
        usual: 'default',
        help: () => t('The name of the session that sends.'),
        ok: (v) => /^[\w-]{1,64}$/.test(v),
        bad: t('Letters, digits, - and _.'),
      },
      {
        key: 'chat',
        label: t('Number or group'),
        like: '628123456789',
        help: () => t('A phone number with its country code and no plus sign, or the ID of a group, which ends in {end}.', { end: '<code dir="ltr">@g.us</code>' }),
        ok: (v) => /^(\d{7,20}@(c\.us|lid)|[\d-]{10,40}@g\.us|\d{10,25}@newsletter)$/.test(v),
        bad: t('A number with its country code, such as 628123456789, or the ID of a group.'),
      },
      { key: 'key', label: t('API key'), like: '', header: 'X-Api-Key', hidden: true, help: () => t('The key the gateway was started with.'), ok: (v) => v.length > 0, bad: '' },
    ],
  },
  whole({
    id: 'discord',
    name: 'Discord',
    group: 'chat',
    docs: 'https://support.discord.com/hc/en-us/articles/228383668',
    hint: t('A channel of your server'),
    like: 'https://discord.com/api/webhooks/…',
    help: t('In the settings of the channel: Integrations, Webhooks, New Webhook, then copy its address.'),
    is: (h) => under('discord.com').test(h) || under('discordapp.com').test(h),
    ok: at(/(^|\.)discord(app)?\.com$/, /^\/api(\/v\d+)?\/webhooks\/\d+\/[\w-]+\/?$/),
    bad: t('This is not the address of a webhook there. It starts with {start}', { start: 'https://discord.com/api/webhooks/' }),
  }),
  whole({
    id: 'slack',
    name: 'Slack',
    group: 'chat',
    docs: 'https://docs.slack.dev/messaging/sending-messages-using-incoming-webhooks/',
    hint: t('A channel of your workspace'),
    like: 'https://hooks.slack.com/services/…',
    help: t('Make an app with Incoming Webhooks switched on, add it to a channel, then copy its address.'),
    is: (h) => under('slack.com').test(h),
    ok: at(/^hooks\.slack(-gov)?\.com$/, /^\/(services|workflows|triggers)\/.+/),
    bad: t('This is not the address of a webhook there. It starts with {start}', { start: 'https://hooks.slack.com/services/' }),
  }),
  whole({
    id: 'teams',
    name: 'Microsoft Teams',
    group: 'chat',
    docs: 'https://support.microsoft.com/en-us/office/create-incoming-webhooks-with-workflows-for-microsoft-teams-8ae491c7-0394-4861-ba59-055e33f75498',
    hint: t('A channel or chat, through Workflows'),
    like: 'https://….environment.api.powerplatform.com/…',
    help: t('In Workflows, take the template Send webhook alerts to a channel (or to a chat), save it, then copy its address.'),
    is: (h) => under('logic.azure.com').test(h) || under('api.powerplatform.com').test(h),
    ok: at(/(^|\.)(logic\.azure\.com|api\.powerplatform\.com)$/, /\/workflows\/.+/),
    bad: t('This is not the address of a workflow. Addresses of the older connectors no longer work.'),
  }),
  whole({
    id: 'googlechat',
    name: 'Google Chat',
    group: 'chat',
    docs: 'https://developers.google.com/workspace/chat/quickstart/webhooks',
    hint: t('A space of your organization'),
    like: 'https://chat.googleapis.com/v1/spaces/…',
    help: t('On a computer, open the menu of the space: Apps & integrations, Add webhooks, then copy its link.'),
    is: (h) => h === 'chat.googleapis.com',
    ok: (v) => at(/^chat\.googleapis\.com$/, /^\/v1\/spaces\/[^/]+\/messages$/)(v) && web(v)!.searchParams.has('key') && web(v)!.searchParams.has('token'),
    bad: t('Copy the whole link: it has a key and a token at its end.'),
  }),
  whole({
    id: 'mattermost',
    name: 'Mattermost',
    group: 'chat',
    docs: 'https://developers.mattermost.com/integrate/webhooks/incoming/',
    hint: t('A channel of your team'),
    like: 'https://chat.example.com/hooks/…',
    help: t('Product menu, Integrations, Incoming Webhooks, Add, then copy its address.'),
    is: () => false,
    ok: at(/./, /\/hooks\/[a-z0-9]{20,}\/?$/),
    bad: t('The address has {part} in it, with the key at its end.', { part: '/hooks/' }),
  }),
  whole({
    id: 'rocketchat',
    name: 'Rocket.Chat',
    group: 'chat',
    docs: 'https://docs.rocket.chat/docs/integrations',
    hint: t('A room of your workspace'),
    like: 'https://chat.example.com/hooks/…',
    help: t('Manage, Workspace, Integrations, New, Incoming: switch it on, save, then copy the webhook URL.'),
    is: () => false,
    ok: at(/./, /\/hooks\/[^/]+\/[^/]+\/?$/),
    bad: t('The address has {part} in it, with the key at its end.', { part: '/hooks/' }),
  }),
  {
    id: 'ntfy',
    name: 'ntfy',
    group: 'phone',
    docs: 'https://docs.ntfy.sh/publish/',
    hint: t('Notifications on your phone'),
    is: (h) => /(^|\.)ntfy(\.|$)/.test(h),
    asks: true,
    address: '{server}/{topic}',
    read: (url) => {
      const u = web(url);
      const topic = u?.pathname.slice(1) ?? '';
      return u && topic ? { server: u.origin, topic } : null;
    },
    parts: [
      server('server', 'https://ntfy.sh', t('The public one, or a server of your own.'), 'https://ntfy.sh'),
      {
        key: 'topic',
        label: t('Topic'),
        like: 'memora-x7Kq92mPzR4t',
        help: (v) =>
          v.topic && v.topic.length < TOPIC_SHORT
            ? t('This name is easy to guess, and whoever guesses it reads the messages.')
            : t('As good as a password: whoever knows it reads the messages. Subscribe to the same name in the app.'),
        ok: (v) => /^[\w-]{1,64}$/.test(v),
        bad: t('Up to 64 letters, digits, - and _.'),
        make: { label: t('Random name'), run: randomName },
      },
    ],
  },
  {
    id: 'gotify',
    name: 'Gotify',
    group: 'phone',
    docs: 'https://gotify.net/docs/pushmsg',
    hint: t('Notifications from a server of your own'),
    is: (h) => /(^|\.)gotify(\.|$)/.test(h),
    asks: false,
    address: '{server}/message',
    read: () => null,
    parts: [
      server('server', 'https://gotify.example.com', t('The address you open it with, without what follows.')),
      { key: 'key', label: t('App token'), like: 'A…', header: 'X-Gotify-Key', hidden: true, help: () => t('Apps, Create application: it shows the token once.'), ok: (v) => /^\S{8,}$/.test(v), bad: t('This is too short for a token.') },
    ],
  },
  {
    id: 'pushover',
    name: 'Pushover',
    group: 'phone',
    docs: 'https://pushover.net/api',
    hint: t('Notifications on your phone'),
    is: (h) => h === 'api.pushover.net',
    asks: false,
    address: 'https://api.pushover.net/1/messages.json?token={token}&user={user}',
    read: (url) => {
      const q = web(url)?.searchParams;
      return q?.get('token') ? { token: q.get('token')!, user: q.get('user') ?? '' } : null;
    },
    parts: [
      { key: 'user', label: t('User key'), like: 'uQiRzpo4DXghDmr9QzzfQu27cmVRsG', help: () => t('On the first page after you sign in there, or the key of a group.'), ok: (v) => /^[A-Za-z0-9]{30}$/.test(v), bad: t('It has exactly 30 letters and digits.') },
      { key: 'token', label: t('App token'), like: 'azGDORePK8gMaC0QOYAMyEEuzJnyUi', help: () => t('Create an application there. It has a token of its own.'), ok: (v) => /^[A-Za-z0-9]{30}$/.test(v), bad: t('It has exactly 30 letters and digits.') },
    ],
  },
  {
    id: 'homeassistant',
    name: 'Home Assistant',
    group: 'auto',
    docs: 'https://www.home-assistant.io/docs/automation/trigger/#webhook-trigger',
    hint: t('Starts an automation at home'),
    is: () => false,
    asks: false,
    address: '{server}/api/webhook/{id}',
    read: (url) => {
      const u = web(url);
      const m = /^\/api\/webhook\/([^/]+)$/.exec(u?.pathname ?? '');
      return u && m ? { server: u.origin, id: m[1] } : null;
    },
    parts: [
      server('server', 'https://home.example.com', t('The address you open it with, without what follows.')),
      {
        key: 'id',
        label: t('Webhook ID'),
        like: 'memora-x7Kq92mPzR4t',
        help: () => t('From the Webhook trigger of your automation. Allow POST there, and more than the local network if Memora runs elsewhere.'),
        ok: (v) => /^[\w.~-]{1,128}$/.test(v),
        bad: t('Only the ID, without the address before it.'),
      },
    ],
  },
  whole({
    id: 'n8n',
    name: 'n8n',
    group: 'auto',
    docs: 'https://docs.n8n.io/integrations/builtin/core-nodes/n8n-nodes-base.webhook/',
    hint: t('Starts a workflow'),
    like: 'https://flows.example.com/webhook/…',
    help: t('Add a Webhook node with the method POST, copy its Production URL and switch the workflow on. Header Auth there goes with a header here.'),
    is: (h) => /(^|\.)n8n(\.|$)/.test(h),
    asks: true,
    ok: (v) => !!web(v) && !/\/webhook-test\//.test(v) && web(v)!.pathname.length > 1,
    bad: t('Copy the Production URL. The one with webhook-test works only while you look at the workflow.'),
  }),
  whole({
    id: 'make',
    name: 'Make',
    group: 'auto',
    docs: 'https://help.make.com/webhooks',
    hint: t('Starts a scenario'),
    like: 'https://hook.eu1.make.com/…',
    help: t('Add the module Webhooks, Custom webhook, then copy its address.'),
    is: (h) => under('make.com').test(h),
    ok: at(/^hook\.([\w-]+\.)*make\.com$/, /^\/.+/),
    bad: t('This is not the address of a webhook there. It starts with {start}', { start: 'https://hook.' }),
  }),
  whole({
    id: 'zapier',
    name: 'Zapier',
    group: 'auto',
    docs: 'https://help.zapier.com/hc/en-us/articles/8496288690317',
    hint: t('Starts a Zap'),
    like: 'https://hooks.zapier.com/hooks/catch/…',
    help: t('Take Webhooks by Zapier with Catch Hook as the trigger, then copy its address.'),
    is: (h) => under('zapier.com').test(h),
    ok: at(/^hooks\.zapier\.com$/, /^\/hooks\/.+/),
    bad: t('This is not the address of a webhook there. It starts with {start}', { start: 'https://hooks.zapier.com/hooks/' }),
  }),
  {
    id: 'ifttt',
    name: 'IFTTT',
    group: 'auto',
    docs: 'https://ifttt.com/maker_webhooks',
    hint: t('Starts an Applet'),
    is: (h) => h === 'maker.ifttt.com',
    asks: false,
    address: 'https://maker.ifttt.com/trigger/{event}/json/with/key/{key}',
    read: (url) => {
      const m = /\/trigger\/([^/]+)\/(?:json\/)?with\/key\/([\w-]+)/.exec(url);
      return m ? { event: m[1], key: m[2] } : null;
    },
    parts: [
      { key: 'event', label: t('Event name'), like: 'memora', help: () => t('Start the Applet with Webhooks, Receive a web request with a JSON payload, and give the event this name.'), ok: (v) => /^\w{1,64}$/.test(v), bad: t('Letters, digits and _.') },
      { key: 'key', label: t('Your key'), like: '', help: () => t('On the Webhooks service page, under Documentation.'), ok: (v) => /^[\w-]{10,}$/.test(v), bad: t('This is too short for a key.') },
    ],
  },
  whole({
    id: 'any',
    name: t('Any app'),
    group: 'other',
    hint: t('Any address that takes a POST with JSON'),
    like: 'https://',
    help: t('Any address that takes a POST with JSON.'),
    is: () => false,
    asks: true,
    ok: (v) => !!web(v),
    bad: t('A web address starts with https://'),
  }),
];

export const appOf = (id: string, host: string): HookApp | undefined => APPS.find((a) => a.id === id) ?? APPS.find((a) => a.is(host));

/** Runs at its makers' only, so its certificate is always a public one. */
export const onlyPublic = (a: HookApp): boolean => ['telegram', 'discord', 'slack', 'teams', 'googlechat', 'pushover', 'make', 'zapier', 'ifttt'].includes(a.id);

/** What was typed, without what never belongs there: spaces, a slash at the end of a server. */
export function tidy(p: Part, raw: string): string {
  let v = raw.trim().replace(/\s+/g, '');
  if (p.key === 'server' && v) {
    if (!/^[a-z]+:\/\//i.test(v)) v = 'https://' + v;
    v = v.replace(/\/+$/, '');
  }
  if (p.key === 'token') v = v.replace(/^bot(?=\d)/, '');
  if (p.like === '628123456789') {
    v = v.replace(/^\+/, '').replace(/(?<=\d)[-().](?=\d)(?!.*@)/g, '');
    if (/^\d{7,20}$/.test(v)) v += '@c.us';
  }
  return v;
}

export const wrong = (p: Part, v: string): string => (!v ? EMPTY : p.ok(v) ? '' : p.bad);

/** The finished address, or null while a part is missing or wrong. */
export function addressOf(a: HookApp, v: Values): string | null {
  return a.parts.some((p) => !p.ok(v[p.key] || '')) ? null : a.address.replace(/\{(\w+)\}/g, (_, k: string) => v[k]);
}

/** The parts that go along as headers. */
export const headersOf = (a: HookApp, v: Values): { name: string; value: string }[] => a.parts.filter((p) => p.header && v[p.key]).map((p) => ({ name: p.header!, value: v[p.key] }));

/** The address as it stands: each part marked, with its name while it is missing. */
export function addressHTML(a: HookApp, v: Values): string {
  return a.address
    .split(/(\{\w+\})/)
    .map((x) => {
      const p = a.parts.find((y) => `{${y.key}}` === x);
      if (!p) return esc(x);
      const got = v[p.key] || '';
      return `<mark class="${!got ? 'gap' : p.ok(got) ? '' : 'bad'}">${esc(got || p.label)}</mark>`;
    })
    .join('');
}
