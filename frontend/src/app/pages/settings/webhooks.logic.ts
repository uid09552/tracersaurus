/** Form and display rules of the webhooks of a project (REQ-WHK-010). The server checks again. */
import { ApiError } from '../../api/api';
import type {
  Webhook,
  WebhookCreate,
  WebhookDelivery,
  WebhookEventType,
  WebhookUpdate,
} from '../../api/generated/types.gen';
import { formatDateTime } from '../../shared/dates';

export const EVENT_TYPES: readonly { value: WebhookEventType; label: string }[] = [
  { value: 'release.recorded', label: 'Release recorded' },
  { value: 'release.rolledBack', label: 'Release rolled back' },
  { value: 'release.corrected', label: 'Release corrected' },
];

export interface WebhookForm {
  name: string;
  /** Write-only: empty on a change keeps the stored address. */
  url: string;
  events: readonly WebhookEventType[];
  active: boolean;
}

/** Field problems by field name; empty if the form can be sent. */
export function checkWebhook(form: WebhookForm, adding: boolean): Record<string, string> {
  const errors: Record<string, string> = {};
  const name = form.name;
  if (name === '' || name.trim() !== name || name.length > 120) {
    errors['name'] = 'Enter a name of 1 to 120 characters, without spaces at either end.';
  }
  if (adding && form.url === '') errors['url'] = 'Enter the https address to send to.';
  if (form.events.length === 0) errors['events'] = 'Choose at least one event.';
  return errors;
}

/** The chosen events, in the order the page lists them. */
const ordered = (events: readonly WebhookEventType[]): WebhookEventType[] =>
  EVENT_TYPES.map((t) => t.value).filter((t) => events.includes(t));

export function createBody(form: WebhookForm): WebhookCreate {
  return { name: form.name, url: form.url, events: ordered(form.events), active: form.active };
}

/** Only what differs from the stored webhook; `null` if nothing does. */
export function updateBody(
  current: Pick<Webhook, 'name' | 'events' | 'active'>,
  form: WebhookForm,
): WebhookUpdate | null {
  const body: WebhookUpdate = {};
  if (form.name !== current.name) body.name = form.name;
  if (form.url !== '') body.url = form.url;
  const events = ordered(form.events);
  if (events.join() !== ordered(current.events).join()) body.events = events;
  if (form.active !== current.active) body.active = form.active;
  return Object.keys(body).length > 0 ? body : null;
}

export function eventsText(events: readonly WebhookEventType[]): string {
  return ordered(events)
    .map((e) => EVENT_TYPES.find((t) => t.value === e)?.label ?? e)
    .join(', ');
}

export function stateText(webhook: { active: boolean; pausedAt?: string }): string {
  if (webhook.pausedAt) return `Paused since ${formatDateTime(webhook.pausedAt)}`;
  return webhook.active ? 'On' : 'Off';
}

export const DELIVERY_STATES: Record<WebhookDelivery['state'], string> = {
  waiting: 'Waiting',
  succeeded: 'Succeeded',
  failed: 'Failed',
};

/** `null`: nothing was sent in the last 30 days; `undefined`: it could not be read. */
export function deliveryText(
  last: Pick<WebhookDelivery, 'state' | 'createdAt'> | null | undefined,
): string {
  if (last === undefined) return 'Unknown';
  if (last === null) return 'None in 30 days';
  return `${DELIVERY_STATES[last.state]}, ${formatDateTime(last.createdAt)}`;
}

const REASONS: Record<NonNullable<WebhookDelivery['lastError']>, string> = {
  status: 'Error status',
  redirect: 'Redirect',
  timeout: 'Timed out',
  connectionFailed: 'Connection failed',
  certificateNotTrusted: 'Certificate not trusted',
  addressNotAllowed: 'Address not allowed',
  switchedOff: 'Switched off',
  queueFull: 'Queue full',
};

export const reasonText = (reason: WebhookDelivery['lastError']): string =>
  reason ? REASONS[reason] : '';

/** The operator allows no webhook host: only they can change that. */
export const isDisabled = (problem: ApiError): boolean =>
  problem.type === 'https://tracersaurus.dev/problems/webhooks-disabled';
