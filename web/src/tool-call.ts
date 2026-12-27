import { apiPost } from './api';
import { t } from './i18n';
import { ts } from './i18n/server';

let rpc = 0;

/** One MCP tool call as the signed-in owner (POST /mcp, the same tools agents use). */
export async function callTool<T>(name: string, args: Record<string, unknown>): Promise<T> {
  const r = await apiPost<{ result?: { content?: { text?: string }[]; isError?: boolean }; error?: { message?: string } }>('/mcp', {
    jsonrpc: '2.0',
    id: ++rpc,
    method: 'tools/call',
    params: { name, arguments: args },
  });
  if (r.error) throw new Error((r.error.message && ts(r.error.message)) || t('the server refused'));
  const text = r.result?.content?.[0]?.text || '';
  if (r.result?.isError) throw new Error(ts(text.replace(new RegExp('^' + name + ':\\s*'), '')) || t('it failed'));
  try {
    return JSON.parse(text) as T;
  } catch {
    return text as unknown as T;
  }
}
