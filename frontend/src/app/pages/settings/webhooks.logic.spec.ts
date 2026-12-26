import { describe, expect, it } from 'vitest';
import { ApiError } from '../../api/api';
import {
  checkWebhook,
  createBody,
  deliveryText,
  isDisabled,
  reasonText,
  stateText,
  updateBody,
  type WebhookForm,
} from './webhooks.logic';

const form = (over: Partial<WebhookForm> = {}): WebhookForm => ({
  name: 'relay',
  url: 'https://hooks.example.com/t/abc',
  events: ['release.recorded'],
  active: true,
  ...over,
});

const current = { name: 'relay', events: ['release.recorded' as const], active: true };

describe('webhook form', () => {
  it('needs a name, an address and an event to add one', () => {
    expect(checkWebhook(form(), true)).toEqual({});
    const problems = checkWebhook(form({ name: ' x', url: '', events: [] }), true);
    expect(Object.keys(problems)).toEqual(['name', 'url', 'events']);
  });

  it('keeps the address when it is left empty on a change (REQ-WHK-002)', () => {
    expect(checkWebhook(form({ url: '' }), false)).toEqual({});
    expect(updateBody(current, form({ url: '', name: 'chat' }))).toEqual({ name: 'chat' });
  });

  it('sends only what changed, and nothing for no change', () => {
    expect(updateBody(current, form({ url: '' }))).toBeNull();
    expect(updateBody(current, form({ active: false }))).toEqual({
      url: 'https://hooks.example.com/t/abc',
      active: false,
    });
    expect(
      updateBody(current, form({ url: '', events: ['release.corrected', 'release.recorded'] })),
    ).toEqual({ events: ['release.recorded', 'release.corrected'] });
  });

  it('sends the events in one order', () => {
    expect(createBody(form({ events: ['release.rolledBack', 'release.recorded'] })).events).toEqual(
      ['release.recorded', 'release.rolledBack'],
    );
  });
});

describe('webhook display', () => {
  it('tells on, off and paused apart', () => {
    expect(stateText({ active: true })).toBe('On');
    expect(stateText({ active: false })).toBe('Off');
    expect(stateText({ active: false, pausedAt: '2027-01-02T10:30:00Z' })).toBe(
      'Paused since 02-01-2027 10:30',
    );
  });

  it('describes the last delivery', () => {
    expect(deliveryText(null)).toBe('None in 30 days');
    expect(deliveryText(undefined)).toBe('Unknown');
    expect(deliveryText({ state: 'failed', createdAt: '2027-01-02T10:30:00Z' })).toBe(
      'Failed, 02-01-2027 10:30',
    );
  });

  it('names the reasons', () => {
    expect(reasonText('addressNotAllowed')).toBe('Address not allowed');
    expect(reasonText(undefined)).toBe('');
  });

  it('recognizes that the operator allows no host', () => {
    const problem = (type?: string) => new ApiError(409, 'Conflict', 't', 'd', [], type);
    expect(isDisabled(problem('https://tracersaurus.dev/problems/webhooks-disabled'))).toBe(true);
    expect(isDisabled(problem('about:blank'))).toBe(false);
    expect(isDisabled(problem())).toBe(false);
  });
});
