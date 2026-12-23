/** Form and display rules of the personal API key list (T4.7). The server checks the same rules. */

export type KeyRole = 'user' | 'viewer';

/** A key lives at most 365 days (REQ-KEY-002); the form offers 90 days. */
export const DEFAULT_DAYS = 90;
export const MAX_DAYS = 365;

/** `YYYY-MM-DD` (UTC) of `now` plus `days`. */
export function addDays(now: Date, days: number): string {
  return new Date(now.getTime() + days * 86_400_000).toISOString().slice(0, 10);
}

export const defaultExpiry = (now: Date): string => addDays(now, DEFAULT_DAYS);

/** The last day the form accepts: the key then ends before 365 days have passed. */
export const latestExpiry = (now: Date): string => addDays(now, MAX_DAYS - 1);

/** A key is never stronger than its owner: a viewer may only create viewer keys. */
export function rolesFor(own: KeyRole): KeyRole[] {
  return own === 'user' ? ['user', 'viewer'] : ['viewer'];
}

/** The end of the chosen day, in UTC, as the API wants it. */
export const expiryTimestamp = (date: string): string => `${date}T23:59:59Z`;

export interface KeyForm {
  name: string;
  expiry: string;
}

/** Field problems by field name; empty if the form can be sent. */
export function checkKey(form: KeyForm, now: Date): Record<string, string> {
  const errors: Record<string, string> = {};
  const name = form.name;
  if (name === '' || name.trim() !== name || name.length > 120) {
    errors['name'] = 'Enter a name of 1 to 120 characters, without spaces at either end.';
  }
  if (!/^\d{4}-\d{2}-\d{2}$/.test(form.expiry)) {
    errors['expiry'] = 'Choose an expiry date.';
  } else if (form.expiry <= now.toISOString().slice(0, 10)) {
    errors['expiry'] = 'The expiry date must be in the future.';
  } else if (form.expiry > latestExpiry(now)) {
    errors['expiry'] = 'A key can last at most 365 days.';
  }
  return errors;
}

export type KeyState = 'active' | 'expired' | 'revoked';

export function stateOf(key: { expiresAt?: string; revokedAt?: string }, now: Date): KeyState {
  if (key.revokedAt) return 'revoked';
  if (key.expiresAt && new Date(key.expiresAt).getTime() <= now.getTime()) return 'expired';
  return 'active';
}

/** Stands for the key where the page does not have it: only its hash is stored. */
export const KEY_PLACEHOLDER = '${TRACERSAURUS_KEY}';

/** The MCP client configuration for this server (REQ-KEY-009). */
export function mcpConfig(origin: string, key: string = KEY_PLACEHOLDER): string {
  const server = { type: 'http', url: `${origin}/mcp`, headers: { 'X-API-Key': key } };
  return JSON.stringify({ mcpServers: { tracersaurus: server } }, null, 2);
}
