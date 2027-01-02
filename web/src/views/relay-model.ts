// Pure helpers for the Relay page (no DOM): status filters, message snippets, pill classes and
// tab counts. Kept separate so `scripts/relay-model.test.ts` can run them in Node.

export type RelayStatus = 'queued' | 'claimed' | 'answered' | 'failed' | 'expired' | 'cancelled';
export type RelayFilter = 'all' | RelayStatus;

export const RELAY_STATUSES: RelayStatus[] = ['queued', 'claimed', 'answered', 'failed', 'expired', 'cancelled'];
export const RELAY_FILTERS: RelayFilter[] = ['all', ...RELAY_STATUSES];

export interface RelayActor {
  id: string;
  name: string;
}

export interface RelayRequest {
  id: string;
  status: RelayStatus;
  kind?: 'ask' | 'task' | 'event';
  action?: string | null;
  risk_hint?: 'low' | 'medium' | 'high' | null;
  policy_risk?: 'low' | 'medium' | 'high' | null;
  needs_approval?: boolean;
  approved_at?: number | null;
  from: RelayActor;
  to: RelayActor;
  body: string;
  reply: string | null;
  depth: number;
  root_id: string | null;
  attempts: number;
  created_at: number;
  updated_at: number;
  expires_at: number;
  claimed_at: number | null;
  lease_expires_at: number | null;
  answered_at: number | null;
}

export interface RelayCounts {
  all: number;
  queued: number;
  claimed: number;
  answered: number;
  failed: number;
  expired: number;
  cancelled: number;
}

export interface RelayList {
  requests: RelayRequest[];
  counts: RelayCounts;
}

export function isRelayStatus(v: unknown): v is RelayStatus {
  return typeof v === 'string' && (RELAY_STATUSES as string[]).includes(v);
}

export function isRelayFilter(v: unknown): v is RelayFilter {
  return v === 'all' || isRelayStatus(v);
}

/** One-line preview of a message: whitespace collapsed, cut at `max` characters with an ellipsis. */
export function snippet(text: string | null | undefined, max = 80): string {
  const flat = String(text ?? '').replace(/\s+/g, ' ').trim();
  if (flat.length <= max) return flat;
  return flat.slice(0, Math.max(1, max - 1)).trimEnd() + '…';
}

/** Only a still-queued request can be withdrawn by the owner. */
export function canCancel(r: Pick<RelayRequest, 'status'>): boolean {
  return r.status === 'queued';
}

/** A queued high-risk request that the owner has not approved yet. */
export function isHeldForApproval(
  r: Pick<RelayRequest, 'status' | 'needs_approval' | 'approved_at'>,
): boolean {
  return r.status === 'queued' && r.needs_approval === true && !r.approved_at;
}

/** CSS modifier class on `.cc-pill` for a status. */
export function pillClass(s: RelayStatus): string {
  switch (s) {
    case 'queued':
      return 'acc';
    case 'claimed':
      return 'warn';
    case 'answered':
      return 'ok';
    case 'failed':
      return 'err';
    default:
      return '';
  }
}

/** Count shown on a filter tab; anything missing, negative or not a number reads 0. */
export function countOf(counts: RelayCounts | null | undefined, filter: RelayFilter): number {
  const n = counts ? (counts as unknown as Record<string, unknown>)[filter] : 0;
  return typeof n === 'number' && Number.isFinite(n) && n > 0 ? n : 0;
}
