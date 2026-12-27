// Certificates of the owner's own servers: get one from the server or pick the file, compare what it
// says, choose where it counts, type that you trust it. They are kept in Settings, Certificates; a
// form with an address shows one line about its server. The server checks all of it again. Also the typed yes on its own, for
// anything Memora only does at the owner's risk.

import { apiGet, apiPost } from '../api';
import { attr, esc, useStyles } from '../dom';
import { t, tn } from '../i18n';
import { ts } from '../i18n/server';
import { toast } from '../toast';
import { icon } from './icons';

export interface Certificate {
  name: string;
  issuer: string;
  from: string;
  until: string;
  fingerprint: string;
}

const CSS = `
.ct{display:flex;flex-direction:column;align-items:flex-start;gap:12px;min-width:0}
.ct-c{display:grid;width:100%;margin:0;padding:4px 16px;border:1px solid var(--line);border-radius:12px;font-size:13px;line-height:1.5}
.ct-c>div{display:grid;grid-template-columns:104px minmax(0,1fr);gap:12px;align-items:baseline;padding:10px 0}
.ct-c>div+div{border-top:1px solid var(--line)}
.ct-c dt{color:var(--muted)}
.ct-c dd{margin:0;color:var(--fg);overflow-wrap:anywhere}
.ct-c b{font-size:14px;font-weight:600}
.ct-c code{font:12px/1.6 var(--mono);overflow-wrap:anywhere;color:var(--text-2,var(--fg))}
.ct-c em{margin-inline-start:6px;font-style:normal;font-weight:550;color:var(--warn,#d97706)}
.ct-p{margin:0;font-size:13px;line-height:1.55;color:var(--text-2,var(--fg))}
.ct-how{width:100%;font-size:13px;color:var(--muted)}
.ct-how summary{display:flex;align-items:center;gap:7px;list-style:none;cursor:pointer;color:var(--text-2,var(--fg))}
.ct-how summary::-webkit-details-marker{display:none}
.ct-how summary .i{flex:none;width:15px;height:15px;color:var(--muted);transition:transform .18s ease}
.ct-how[open] summary .i{transform:rotate(90deg)}
.ct-how p{margin:8px 0;line-height:1.55}
.ct-how code{display:block;padding:10px 12px;border-radius:10px;background:var(--surface-2);font:12px/1.6 var(--mono);overflow-wrap:anywhere;color:var(--text-2,var(--fg));user-select:all}
.ct>.ui-fld{width:100%;margin:0}
.ct-w{width:100%;margin:0;padding:0;list-style:none;border:1px solid var(--line);border-radius:12px}
.ct-w li{padding:12px 14px}
.ct-w li+li{border-top:1px solid var(--line)}
.ct-w label{display:grid;grid-template-columns:20px minmax(0,1fr);gap:12px;align-items:start;cursor:pointer}
.ct-w input[type=radio]{width:18px;height:18px;margin:1px 0 0;accent-color:var(--accent)}
.ct-w b{display:block;font-size:14px;font-weight:550;color:var(--fg)}
.ct-w small{display:block;margin-top:2px;font-size:12.5px;line-height:1.5;color:var(--muted)}
.ct-w .ui-input{width:calc(100% - 32px);margin:10px 0 2px;margin-inline-start:32px}
.ct-w li:not(:has(input[type=radio]:checked)) .ui-input{display:none}
.ct-get{display:flex;gap:8px}
.ct-get .ui-input{flex:1;min-width:0}
.ct-get .btn{flex:none}
.ct-foot{display:flex;justify-content:flex-end;gap:8px;width:100%}
.ct-l{display:flex;align-items:center;gap:12px;width:100%;padding:12px 14px;border:1px solid var(--line);border-radius:12px}
.ct-l>.i{flex:none;width:18px;height:18px;color:var(--muted)}
.ct-l>span{flex:1;min-width:0}
.ct-l b{display:block;font-size:13.5px;font-weight:550;color:var(--fg);overflow-wrap:anywhere}
.ct-l small{display:block;margin-top:2px;font-size:12.5px;line-height:1.45;color:var(--muted)}
.ct-l .btn{flex:none}
@media (max-width:760px){
  .ct-get{flex-direction:column}
  .ct-get .ui-input{flex:none;width:100%;height:46px}
  .ct-get .btn,.ct-foot .btn{height:44px;justify-content:center}
  .ct-foot .btn{flex:1 1 0}
  .ct-c>div{grid-template-columns:92px minmax(0,1fr)}
}
.yes{display:flex;flex-direction:column;gap:10px;width:100%;padding:14px 16px;border:1px solid color-mix(in srgb,var(--warn,#d97706) 40%,var(--line));border-radius:12px;font-size:13px;line-height:1.55;color:var(--text-2,var(--fg))}
.yes p{margin:0}
.yes p:first-child{display:flex;gap:10px}
.yes .i{flex:none;width:18px;height:18px;margin-top:1px;color:var(--warn,#d97706)}
.yes label{display:flex;flex-direction:column;gap:7px}
.yes label b{font-weight:600;color:var(--fg);user-select:all}
.yes .ui-input{height:44px}
@media (max-width:760px){.yes .ui-input{font-size:16px}}
`;

/** A warning and a field for the exact words; `typedYes` reads it. */
export function yesHTML(warning: string, phrase: string): string {
  useStyles('cert-css', CSS);
  return `<div class="yes" data-yes="${attr(phrase)}"><p>${icon('alert')}<span>${esc(warning)}</span></p>
    <label><span>${t('Type {phrase} to go on', { phrase: `<b>${esc(phrase)}</b>` })}</span><input class="ui-input" type="text" autocomplete="off" autocapitalize="off" spellcheck="false"></label></div>`;
}

/** The typed words, or null (with a hint) while they are not the exact ones. */
export function typedYes(root: HTMLElement): string | null {
  const box = root.querySelector<HTMLElement>('[data-yes]');
  if (!box) return '';
  const input = box.querySelector<HTMLInputElement>('input')!;
  if (input.value.trim() === box.dataset.yes) return box.dataset.yes!;
  toast(t('Type the words exactly as shown'), 'warn');
  input.focus();
  return null;
}

/** Days until it ends, for one that needs a look; null while there is time. */
export function endsSoon(c: Certificate): number | null {
  const days = Math.floor((Date.parse(`${c.until}T23:59:59Z`) - Date.now()) / 86_400_000);
  return days < 30 ? days : null;
}

export function cardHTML(c: Certificate): string {
  const left = endsSoon(c);
  const row = (k: string, v: string): string => `<div><dt>${k}</dt><dd>${v}</dd></div>`;
  return `<dl class="ct-c">${row(t('Name'), `<b dir="auto">${esc(c.name || '-')}</b>`)}${row(t('Issued by'), esc(c.issuer === c.name ? t('Itself') : c.issuer || '-'))}${row(
    t('Valid'),
    `${esc(c.from)} – ${esc(c.until)}${left === null ? '' : ` <em>${left < 0 ? t('Ended') : tn(left, 'Ends in {n} day', 'Ends in {n} days')}</em>`}`,
  )}${row(t('Fingerprint'), `<code dir="ltr">${esc(c.fingerprint)}</code>`)}</dl>`;
}

/** One that is trusted, as the server lists it (Settings, Certificates). */
export interface Trusted {
  id: string;
  name: string;
  hosts: string[];
  everywhere: boolean;
  created_at: number;
  used_by: { kind: 'provider' | 'webhook'; name: string; id: string }[];
  certificates: Certificate[];
}

export interface TrustedList {
  certificates: Trusted[];
  /** The one of MEMORA_CA_FILE: trusted for everything, set outside this page. */
  file: { path: string; certificates: Certificate[]; error?: string } | null;
  phrase: string;
  max: number;
}

/** What a server shows, or a file holds. */
interface Read {
  certificates: Certificate[];
  phrase: string;
  ca?: string;
  own?: boolean;
  public?: boolean;
  host?: string;
}

/** Where a server is: its address, or the webhook that has it. */
export type Whereabouts = { url: string } | { webhook: string };

export const PATH = '/api/certificates';
export const TRUST_CSS_READY = (): void => useStyles('cert-css', CSS);

/** The one a server's certificate is checked against, if any. */
export const trustedFor = (l: TrustedList, host: string): Trusted | undefined => l.certificates.find((c) => c.hosts.includes(host)) ?? l.certificates.find((c) => c.everywhere);

/** Memora's own public address, as whoever connects to it sees its certificate. */
export interface Own {
  base: string | null;
  https: boolean;
  public?: boolean;
  own?: boolean;
  ca?: string;
  certificates?: Certificate[];
  error?: string;
}

let ownNow: Promise<Own> | null = null;
/** Asked once: it takes a connection, and it does not change while the page is open. */
export const ownAddress = (): Promise<Own> => (ownNow ??= apiGet<Own>(`${PATH}/self`));

/** Save the certificate as a file, for the computer of an agent. */
export function saveOwn(ca: string): void {
  const a = document.createElement('a');
  a.href = URL.createObjectURL(new Blob([ca], { type: 'application/x-pem-file' }));
  a.download = 'memora.crt';
  a.click();
  window.setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}

/** `ai.example.com` from an https address; null for anything else. */
export function httpsHost(address: string): string | null {
  try {
    const u = new URL(address.trim());
    return u.protocol === 'https:' ? u.hostname.toLowerCase() : null;
  } catch {
    return null;
  }
}

/** A certificate file as text: `.cer` and `.der` files are often bytes. */
async function textOf(f: File): Promise<string> {
  if (f.size > 64 * 1024) throw new Error(t('This file is too large for a certificate'));
  const bytes = new Uint8Array(await f.arrayBuffer());
  if (bytes[0] !== 0x30) return new TextDecoder().decode(bytes);
  const b64 = btoa(Array.from(bytes, (b) => String.fromCharCode(b)).join(''));
  return `-----BEGIN CERTIFICATE-----\n${b64.replace(/(.{64})/g, '$1\n').trim()}\n-----END CERTIFICATE-----\n`;
}

function pickFile(run: (ca: string) => Promise<void>): void {
  const file = document.createElement('input');
  file.type = 'file';
  file.accept = '.pem,.crt,.cer,.der,application/x-pem-file,application/x-x509-ca-cert';
  file.onchange = () => {
    const f = file.files?.[0];
    if (f)
      void textOf(f)
        .then(run)
        .catch((e) => toast(ts((e as Error).message), 'err'));
  };
  file.click();
}

/** The names of servers in a field, however they are set apart. */
const serversIn = (text: string): string[] => text.split(/[\s,;]+/).filter(Boolean);

/** Name and servers, as both adding and changing ask for them. */
function aboutHTML(c: { name: string; hosts: string[]; everywhere: boolean }): string {
  const way = (v: string, on: boolean, title: string, text: string, inside = ''): string => `<li><label><input type="radio" name="ctw" value="${v}"${on ? ' checked' : ''}><span><b>${title}</b><small>${text}</small></span></label>${inside}</li>`;
  return `<div class="ui-fld"><label for="ctN">${t('Name')}</label><input id="ctN" class="ui-input" type="text" maxlength="60" value="${attr(c.name)}" placeholder="${attr(t('e.g. Home server'))}"></div>
    <div class="ui-fld"><span class="ui-lbl">${t('Where it counts')}</span><ul class="ct-w">${way('some', !c.everywhere, t('For these servers'), t('Their names, without https:// or a port.'), `<input id="ctH" class="ui-input" type="text" dir="ltr" spellcheck="false" autocapitalize="off" value="${attr(c.hosts.join(', '))}" placeholder="ai.example.com" aria-label="${attr(t('For these servers'))}">`)}${way(
      'all',
      c.everywhere,
      t('For everything Memora connects to'),
      t('Only for an authority you run yourself: whoever holds its key could then pose as any server.'),
    )}</ul></div>`;
}

const readAbout = (root: HTMLElement): { name: string; hosts: string[]; everywhere: boolean } => ({
  name: root.querySelector<HTMLInputElement>('#ctN')!.value.trim(),
  hosts: serversIn(root.querySelector<HTMLInputElement>('#ctH')!.value),
  everywhere: root.querySelector<HTMLInputElement>('[name=ctw]:checked')?.value === 'all',
});

interface Flow {
  /** Known already: it is asked right away. */
  at?: Whereabouts;
  done: (l: TrustedList) => void;
  cancel: () => void;
}

/** Trust one more, in `host`: where it comes from, what it says, where it counts, the typed yes. */
export function addCertificate(host: HTMLElement, o: Flow): void {
  TRUST_CSS_READY();
  const compare = (r: Read, ca: string): void => {
    const about =
      r.own === undefined
        ? ''
        : r.own
          ? t('This is the certificate of the server itself. Memora trusts exactly this one, so when the server gets a new one, trust that again.')
          : t('This is the authority that signed the certificate of the server. New certificates it signs are trusted too.');
    host.innerHTML = `<div class="ct">${r.certificates.map(cardHTML).join('')}${about ? `<p class="ct-p">${about}</p>` : ''}
      <details class="ct-how"><summary>${icon('chev-right')}<span>${t('How to compare the fingerprint')}</span></summary><p>${t('On your server, run this with the certificate file it uses. Both have to be the same.')}</p><code dir="ltr">openssl x509 -noout -fingerprint -sha256 -in cert.pem</code></details>
      ${aboutHTML({ name: r.host || r.certificates[0]?.name || '', hosts: r.host ? [r.host] : [], everywhere: false })}
      ${yesHTML(t('Whoever holds the key of this certificate can pose as this server, read what Memora sends it and change the answers. Trust it only if it is your own, and compare the fingerprint with the one on your server. You do this at your own risk.'), r.phrase)}
      <div class="ct-foot"><button type="button" class="btn ghost" data-no>${t('Cancel')}</button><button type="button" class="btn primary" data-ok>${t('Trust it')}</button></div></div>`;
    host.querySelector<HTMLElement>('[data-no]')!.onclick = o.cancel;
    const ok = host.querySelector<HTMLButtonElement>('[data-ok]')!;
    ok.onclick = async () => {
      const b = readAbout(host);
      if (!b.everywhere && !b.hosts.length) {
        toast(t('Name the server it is for'), 'warn');
        return host.querySelector<HTMLElement>('#ctH')!.focus();
      }
      const yes = typedYes(host);
      if (yes === null) return;
      ok.disabled = true;
      try {
        const l = await apiPost<TrustedList>(PATH, { ...b, ca, confirm: yes });
        toast(t('Trusted'), 'ok');
        o.done(l);
      } catch (e) {
        toast(ts((e as Error).message), 'err');
        ok.disabled = false;
      }
    };
    host.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
  };
  const ask = async (at: Whereabouts): Promise<boolean> => {
    const r = await apiPost<Read>(`${PATH}/look`, at);
    if (r.public) {
      toast(t('A public authority vouches for this server already. There is nothing to add.'), 'ok');
      return false;
    }
    compare(r, r.ca!);
    return true;
  };
  if (o.at) {
    host.innerHTML = `<p class="ct-p">${t('Asking the server…')}</p>`;
    void ask(o.at)
      .then((shown) => shown || o.cancel())
      .catch((e) => {
        toast(ts((e as Error).message), 'err');
        o.cancel();
      });
    return;
  }
  host.innerHTML = `<div class="ct"><div class="ui-fld"><label for="ctU">${t('Address of the server')}</label><div class="ct-get"><input id="ctU" class="ui-input" type="text" inputmode="url" dir="ltr" spellcheck="false" autocapitalize="off" placeholder="https://ai.example.com"><button type="button" class="btn primary" data-get>${t('Get its certificate')}</button></div><span class="ui-help">${t('Memora only looks at what the server shows and sends it nothing.')}</span></div>
    <div class="ct-foot"><button type="button" class="btn ghost" data-no>${t('Cancel')}</button><button type="button" class="btn" data-file>${t('Use a file instead')}</button></div></div>`;
  const u = host.querySelector<HTMLInputElement>('#ctU')!;
  const get = host.querySelector<HTMLButtonElement>('[data-get]')!;
  get.onclick = async () => {
    if (!u.value.trim()) return u.focus();
    get.disabled = true;
    try {
      await ask({ url: u.value.trim() });
    } catch (e) {
      toast(ts((e as Error).message), 'err');
    } finally {
      get.disabled = false;
    }
  };
  u.onkeydown = (e) => {
    if (e.key !== 'Enter') return;
    e.preventDefault();
    get.click();
  };
  host.querySelector<HTMLElement>('[data-no]')!.onclick = o.cancel;
  host.querySelector<HTMLElement>('[data-file]')!.onclick = () =>
    pickFile(async (ca) => {
      compare(await apiPost<Read>(`${PATH}/look`, { ca }), ca);
    });
  u.focus({ preventScroll: true });
}

/** Change the name of one and where it counts. */
export function changeCertificate(host: HTMLElement, c: Trusted, phrase: string, o: Flow): void {
  TRUST_CSS_READY();
  host.innerHTML = `<div class="ct">${c.certificates.map(cardHTML).join('')}${aboutHTML(c)}<div data-wider></div>
    <div class="ct-foot"><button type="button" class="btn ghost" data-no>${t('Cancel')}</button><button type="button" class="btn primary" data-ok>${t('Save')}</button></div></div>`;
  const wider = host.querySelector<HTMLElement>('[data-wider]')!;
  host.querySelectorAll<HTMLInputElement>('[name=ctw]').forEach((r) => {
    r.onchange = () => {
      wider.innerHTML = r.value === 'all' && !c.everywhere ? yesHTML(t('Whoever holds the key of this certificate could then pose as any server Memora connects to. You do this at your own risk.'), phrase) : '';
    };
  });
  host.querySelector<HTMLElement>('[data-no]')!.onclick = o.cancel;
  host.querySelector<HTMLElement>('[data-ok]')!.onclick = async () => {
    const yes = typedYes(wider);
    if (yes === null) return;
    try {
      o.done(await apiPost<TrustedList>(PATH, { id: c.id, ...readAbout(host), confirm: yes }));
      toast(t('Saved'), 'ok');
    } catch (e) {
      toast(ts((e as Error).message), 'err');
    }
  };
}

/** One line in a form that has an address: whether Memora can check that server, and the way to
 *  trust it. `at` is where the form goes now; null while there is no https address. */
export function certificateLine(host: HTMLElement, at: () => { host: string; ask: Whereabouts } | null, manage: () => void): { paint: () => void } {
  TRUST_CSS_READY();
  let list: TrustedList | null = null;
  let busy = false;
  const paint = (): void => {
    if (busy) return;
    const now = at();
    host.hidden = !now;
    if (!now || !list) return;
    const c = trustedFor(list, now.host);
    host.innerHTML = c
      ? `<div class="ct-l">${icon('shield')}<span><b dir="auto">${esc(c.name)}</b><small>${t('Trusted for this server')}</small></span><button type="button" class="btn sm" data-all>${t('Manage')}</button></div>`
      : `<div class="ct-l">${icon('shield')}<span><b>${t('Certificate')}</b><small>${t('Public ones work by themselves. One you made yourself has to be trusted once.')}</small></span><button type="button" class="btn sm" data-get>${t('Trust it')}</button></div>`;
    host.querySelector<HTMLElement>('[data-all]')?.addEventListener('click', manage);
    host.querySelector<HTMLElement>('[data-get]')?.addEventListener('click', () => {
      busy = true;
      const back = (): void => {
        busy = false;
        paint();
      };
      addCertificate(host, {
        at: now.ask,
        cancel: back,
        done: (l) => {
          list = l;
          back();
        },
      });
    });
  };
  void apiGet<TrustedList>(PATH).then((l) => {
    list = l;
    paint();
  }, () => undefined);
  return { paint };
}
