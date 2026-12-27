// Settings, Certificates: the servers of the owner's own that Memora trusts, for model providers,
// webhooks and whatever else connects somewhere.

import { apiGet, apiPost } from '../api';
import { openMenu } from '../control/ui';
import { attr, esc, useStyles } from '../dom';
import { t, tn } from '../i18n';
import { Modal } from '../modal';
import { toast } from '../toast';
import { ts } from '../i18n/server';
import { addCertificate, cardHTML, changeCertificate, endsSoon, ownAddress, PATH, saveOwn, TRUST_CSS_READY, type Own, type Trusted, type TrustedList } from '../ui/certificate';
import { icon } from '../ui/icons';
import { ROWS_CSS } from '../ui/rows';

const CSS = `
.cs-g{margin:0 0 12px;font-size:15px;font-weight:600;color:var(--fg)}
#sCerts+.cs-g{margin-top:32px}
.cs-own{display:grid;gap:16px;margin-top:16px}
.cs-how{display:grid;gap:14px;margin:0;padding:0;list-style:none;font-size:13px}
.cs-how li{display:grid;gap:7px;justify-items:start;min-width:0}
.cs-how b{font-weight:550;color:var(--fg)}
.cs-how code{display:block;width:100%;padding:10px 12px;border-radius:10px;background:var(--surface-2);font:12px/1.6 var(--mono);overflow-wrap:anywhere;color:var(--text-2,var(--fg));user-select:all}
.cs-h{display:flex;justify-content:flex-end;margin:0 0 12px}
.cs-r{display:grid;grid-template-columns:20px minmax(0,1fr) auto;align-items:center}
.cs-r>.i{width:18px;height:18px;color:var(--muted)}
.cs-r .ml-t button{padding:0;border:0;background:none;font:inherit;text-align:start;color:inherit;cursor:pointer}
.cs-r em{font-style:normal;font-weight:550;color:var(--warn,#d97706)}
.cs-r .cc-ibtn{width:36px;height:36px}
.cs-new{padding:20px;border:1px solid var(--line);border-radius:14px;background:var(--surface-1)}
.cs-new h3{margin:0 0 16px;font-size:15px;font-weight:600;color:var(--fg)}
.cs-none{display:flex;flex-direction:column;align-items:center;gap:16px}
.cs-none p{margin:0;max-width:54ch;line-height:1.6}
@media (max-width:760px){.cs-h .btn{width:100%;height:44px;justify-content:center}.cs-new{padding:18px 16px}}
`;

export const certificatesHTML = (): string => `<h3 class="cs-g">${t('Servers Memora connects to')}</h3><div id="sCerts"><p class="ml-none">${t('Loading…')}</p></div>
  <h3 class="cs-g">${t('Memora’s own address')}</h3><div id="sOwn"></div>`;

/** The other way round: agents and browsers check Memora's certificate, and one of the owner's own
 *  has to be trusted on their computers. */
function ownHTML(o: Own): string {
  const line = (ico: string, title: string, text: string): string => `<div class="ct-l">${icon(ico)}<span><b dir="auto">${title}</b><small>${text}</small></span></div>`;
  if (!o.base) return line('info', t('No public address is set'), t('Set MEMORA_BASE_URL to the address your agents use, then restart Memora.'));
  const base = esc(o.base);
  if (!o.https) return line('info', base, t('It is opened without https, so no certificate is involved. Keep it inside your own network.'));
  if (o.error) return line('alert', base, t('Memora could not look at it from here: {error}', { error: esc(ts(o.error)) }));
  const c = o.certificates![0];
  if (o.public) return line('check', base, t('A public authority vouches for it, so agents and browsers accept it by themselves.'));
  const how = (title: string, code: string): string => `<li><b>${title}</b><code dir="ltr">${esc(code)}</code></li>`;
  return `${line('alert', base, t('Its certificate is one of your own. Every computer an agent runs on has to trust it once, or the agent cannot connect.'))}
    <div class="cs-own">${cardHTML(c)}${o.own && c.issuer !== c.name ? `<p class="ct-p">${t('This is only the certificate of the server. If you have the one of its authority, install that instead: it stays when the server gets a new one.')}</p>` : ''}
      <ol class="cs-how"><li><b>${t('Save the certificate on that computer')}</b><button type="button" class="btn sm" data-save>${icon('download')}<span>memora.crt</span></button></li></ol>
      <p class="ct-p">${t('Then run what fits it, in the folder of the file, and start the agent again.')}</p>
      <ul class="cs-how">${how('Linux (Debian, Ubuntu)', 'sudo cp memora.crt /usr/local/share/ca-certificates/ && sudo update-ca-certificates')}${how('macOS', 'sudo security add-trusted-cert -d -r trustRoot -k /Library/Keychains/System.keychain memora.crt')}${how('Windows', 'certutil -addstore -f Root memora.crt')}${how(
        t('Agents built on Node.js that still refuse'),
        'NODE_EXTRA_CA_CERTS=/path/to/memora.crt',
      )}</ul></div>`;
}

/** `ai.example.com · used by Home models` */
function whereOf(c: Trusted): string {
  const where = c.everywhere ? t('Everything Memora connects to') : c.hosts.join(', ');
  const by = c.used_by.map((u) => u.name).join(', ');
  return by ? `${where} · ${t('used by {names}', { names: by })}` : where;
}

function rowHTML(c: Trusted): string {
  const first = c.certificates[0];
  const left = first ? endsSoon(first) : null;
  const until = !first ? '' : left === null ? t('until {date}', { date: first.until }) : `<em>${left < 0 ? t('Ended') : tn(left, 'Ends in {n} day', 'Ends in {n} days')}</em>`;
  return `<li class="ml-r cs-r" data-id="${attr(c.id)}">${icon('shield')}<span class="ml-t"><button type="button" data-open><b dir="auto">${esc(c.name)}</b></button><small dir="auto">${esc(whereOf(c))}</small><small>${until}</small></span>
    <button type="button" class="cc-ibtn" data-more aria-haspopup="menu" aria-label="${t('More for {name}', { name: attr(c.name) })}">${icon('more')}</button></li>`;
}

function fileHTML(f: NonNullable<TrustedList['file']>): string {
  const names = f.certificates.map((c) => c.name).join(', ');
  return `<li class="ml-r cs-r">${icon(f.error ? 'alert' : 'shield')}<span class="ml-t"><b dir="auto">${esc(names || f.path)}</b><small>${t('Everything Memora connects to')} · ${t('from {name}', { name: '<code dir="ltr">MEMORA_CA_FILE</code>' })}</small><small${f.error ? '' : ' dir="ltr"'}>${f.error ? `<em>${esc(ts(f.error))}</em>` : esc(f.path)}</small></span></li>`;
}

export async function wireCertificates(section: HTMLElement): Promise<void> {
  useStyles('rows-css', ROWS_CSS);
  useStyles('certificates-css', CSS);
  TRUST_CSS_READY();
  const host = section.querySelector<HTMLElement>('#sCerts');
  if (!host) return;
  let list: TrustedList;

  const step = (title: string, run: (box: HTMLElement) => void): void => {
    host.innerHTML = `<div class="cs-new"><h3>${title}</h3><div></div></div>`;
    run(host.querySelector<HTMLElement>('.cs-new>div')!);
  };
  const flow = {
    cancel: () => paint(),
    done: (l: TrustedList) => {
      list = l;
      paint();
    },
  };
  const change = (c: Trusted): void => step(esc(c.name), (box) => changeCertificate(box, c, list.phrase, flow));
  const drop = (c: Trusted): void => {
    const by = c.used_by.map((u) => u.name).join(', ');
    Modal.open({
      title: t('Stop trusting {name}?', { name: c.name }),
      body: by ? t('Memora can no longer connect to it. Used by {names}.', { names: esc(by) }) : t('Memora can no longer connect to a server that shows it.'),
      actions: [
        { label: t('Cancel'), cls: 'ghost', run: () => Modal.close() },
        {
          label: t('Stop trusting it'),
          cls: 'danger',
          run: async () => {
            try {
              list = await apiPost<TrustedList>(`${PATH}/${c.id}`, { action: 'delete' });
              Modal.close();
              paint();
            } catch (e) {
              toast((e as Error).message, 'err');
            }
          },
        },
      ],
    });
  };
  const paint = (): void => {
    const add = `<button type="button" class="btn primary" data-add${list.certificates.length >= list.max ? ' disabled' : ''}>${icon('plus')}<span>${t('Add certificate')}</span></button>`;
    host.innerHTML = list.certificates.length || list.file
      ? `<div class="cs-h">${add}</div><ul class="ml">${list.file ? fileHTML(list.file) : ''}${list.certificates.map(rowHTML).join('')}</ul>`
      : `<div class="ml-none cs-none"><p>${t('None yet, and most people need none: Memora trusts the public authorities by itself. Add one for a server at home or at work whose certificate you made yourself.')}</p>${add}</div>`;
    host.querySelector<HTMLElement>('[data-add]')!.onclick = () => step(t('Add certificate'), (box) => addCertificate(box, flow));
    host.querySelectorAll<HTMLElement>('[data-id]').forEach((li) => {
      const c = list.certificates.find((x) => x.id === li.dataset.id)!;
      li.querySelector<HTMLElement>('[data-open]')!.onclick = () => change(c);
      const more = li.querySelector<HTMLElement>('[data-more]')!;
      more.onclick = () =>
        openMenu(
          more,
          [
            { label: t('Look and change'), icon: icon('edit'), run: () => change(c) },
            { label: t('Stop trusting it'), icon: icon('trash'), danger: true, run: () => drop(c) },
          ],
          { title: c.name },
        );
    });
  };
  const own = section.querySelector<HTMLElement>('#sOwn')!;
  own.innerHTML = `<p class="ct-p">${t('Asking the server…')}</p>`;
  void ownAddress().then(
    (o) => {
      own.innerHTML = ownHTML(o);
      const save = own.querySelector<HTMLElement>('[data-save]');
      if (save) save.onclick = () => saveOwn(o.ca!);
    },
    (e) => (own.innerHTML = `<p class="ct-p">${esc((e as Error).message)}</p>`),
  );
  try {
    list = await apiGet<TrustedList>(PATH);
    paint();
  } catch (e) {
    host.innerHTML = `<p class="ml-none">${esc((e as Error).message)}</p>`;
  }
}
