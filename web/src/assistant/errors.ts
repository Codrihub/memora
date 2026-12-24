// Provider errors in plain words: what the chat and Settings show instead of raw bodies.

import { t } from '../i18n';
import { ts } from '../i18n/server';

/** An error's text without HTML: an error page becomes its title, spaces folded. */
export function plainError(msg: string): string {
  const title = /<title[^>]*>([^<]*)<\/title>/i.exec(msg)?.[1]?.trim();
  const plain = msg.replace(/<!doctype[\s\S]*?<\/html>/gi, title || t('an HTML error page')).replace(/<[^>]+>/g, ' ');
  return plain.replace(/\s+/g, ' ').trim();
}

/** A provider error in plain words; HTTP codes and raw bodies stay behind "Show the full error".
 *  The status the provider answered with decides first (numbers inside a body can be anything). */
export function friendlyError(msg: string, fallback = t('Something went wrong with this reply.')): { text: string; setup: boolean } {
  const KEY = { text: t('The AI provider did not accept the key. Check it in Settings.'), setup: true };
  const LOST = { text: t('The AI provider could not find this model or address. Check it in Settings.'), setup: true };
  const BUSY = { text: t('The AI provider is busy or out of quota. Try again in a moment.'), setup: false };
  const DOWN = { text: t('The AI provider is not answering right now. Try again in a moment.'), setup: false };
  const NET = { text: t('Could not reach the AI provider. Check the connection and try again.'), setup: false };
  const code = Number(/answered (\d{3})/i.exec(msg)?.[1] || 0);
  if (code === 401 || code === 403) return KEY;
  if (code === 404) return LOST;
  if (code === 429) return BUSY;
  if (code >= 500) return DOWN;
  const m = plainError(msg).toLowerCase().slice(0, 400);
  const has = (...xs: string[]): boolean => xs.some((x) => m.includes(x));
  if (has('v1/responses')) return { text: t('This model needs the Responses API. Switch this provider to Responses in Settings.'), setup: true };
  if (has('unauthori', 'forbidden', 'api key', 'invalid key')) return KEY;
  if (has('no such model', 'model_not_found', 'model not found')) return LOST;
  if (has('rate limit', 'quota', 'too many requests')) return BUSY;
  if (has('overload', 'unavailable', 'bad gateway', 'gateway timeout')) return DOWN;
  if (has('could not reach', 'timed out', 'timeout', 'failed to fetch', 'networkerror', 'connection refused', 'dns')) return NET;
  if (!m.trim() || m.includes('no reply came back')) return { text: t('No reply came back.'), setup: false };
  if (has('no provider', 'add a provider', 'no model')) return { text: ts(msg.trim()), setup: true };
  // Memora's own short messages are already plain; raw provider bodies are not.
  const short = msg.trim();
  if (!code && short.length <= 160 && !/[{}<>]|\b\d{3}\b/.test(short)) {
    const tr = ts(short);
    return { text: tr.charAt(0).toUpperCase() + tr.slice(1), setup: false };
  }
  return { text: fallback, setup: false };
}
