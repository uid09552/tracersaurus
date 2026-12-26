import { describe, expect, it } from 'vitest';
import {
  backLabel,
  checkEvent,
  releasedAt,
  historyOf,
  liveEvent,
  stateLabel,
  type EventInfo,
} from './versions.logic';

const ev = (over: Partial<EventInfo>): EventInfo => ({
  id: 'e1',
  stageId: 's1',
  kind: 'planned',
  recordedAt: '2027-01-01T00:00:00Z',
  ...over,
});

describe('historyOf', () => {
  it('groups a stage newest first and marks superseded events', () => {
    const events = [
      ev({ id: 'a', plannedDate: '2027-01-10', supersededBy: 'b' }),
      ev({
        id: 'b',
        recordedAt: '2027-01-02T00:00:00Z',
        plannedDate: '2027-01-12',
        supersedes: 'a',
      }),
      ev({ id: 'c', stageId: 's2', kind: 'released', actualAt: '2027-01-05T10:00:00Z' }),
    ];
    const history = historyOf(events, ['s2', 's1']);
    expect(history.map((h) => h.stageId)).toEqual(['s2', 's1']);
    expect(history[1].events.map((e) => e.id)).toEqual(['b', 'a']);
    expect(history[1].events[1].superseded).toBe(true);
    expect(history[1].events[0].superseded).toBe(false);
  });
});

describe('liveEvent', () => {
  it('is the newest event of the stage that nothing supersedes', () => {
    const events = [
      ev({ id: 'a', supersededBy: 'b' }),
      ev({ id: 'b', recordedAt: '2027-01-02T00:00:00Z' }),
    ];
    expect(liveEvent(events, 's1')?.id).toBe('b');
    expect(liveEvent(events, 'nope')).toBeUndefined();
  });
});

describe('checkEvent', () => {
  it('needs a date for planned, a reason for skipped and for an amendment', () => {
    expect(checkEvent({ kind: 'planned', plannedDate: '' }, false)).toEqual({
      plannedDate: 'Pick a date.',
    });
    expect(checkEvent({ kind: 'skipped', reason: ' ' }, false)).toEqual({
      reason: 'Say why the stage is skipped.',
    });
    expect(checkEvent({ kind: 'released' }, false)).toEqual({});
    expect(checkEvent({ kind: 'released', reason: '' }, true)).toEqual({
      reason: 'Say why the event is corrected.',
    });
    expect(
      checkEvent({ kind: 'planned', plannedDate: '2027-02-01', reason: 'moved' }, true),
    ).toEqual({});
  });
  it('limits the reason to 1000 characters', () => {
    expect(checkEvent({ kind: 'skipped', reason: 'x'.repeat(1001) }, false)).toEqual({
      reason: 'The reason must be at most 1000 characters.',
    });
  });
});

describe('stateLabel', () => {
  it('names the stage states', () => {
    expect(stateLabel('released')).toBe('Released');
    expect(stateLabel('planned')).toBe('Planned');
    expect(stateLabel('skipped')).toBe('Skipped');
    expect(stateLabel('notPlanned')).toBe('Not planned');
  });
});

describe('backLabel', () => {
  it.each([
    ['/', 'Dashboard'],
    ['/?project=p1&train=t1', 'Dashboard'],
    ['/services?q=pay', 'Services'],
    ['/search?q=lodash', 'Search'],
    ['/search?tab=explore&months=6', 'Explore'],
    ['/calendar?month=2026-12', 'Calendar'],
    ['/releases', 'Releases'],
    ['/projects', 'Projects'],
    ['/projects/p1', 'Project'],
    ['/projects/p1/staging', 'Staging board'],
    ['/projects/p1/trains', 'Release trains'],
    ['/projects/p1/trains/t1', 'Release train'],
    ['/projects/p1/services/s1', 'Service'],
    ['/projects/p1/services/s1/versions', 'Versions'],
    ['/projects/p1/versions/v2', 'previous version'],
  ])('%s is "%s"', (url, label) => {
    expect(backLabel(url)).toBe(label);
  });

  it.each(['/auth/callback?code=1', '/somewhere/else'])(
    '%s is not a place to go back to',
    (url) => {
      expect(backLabel(url)).toBeNull();
    },
  );
});

describe('releasedAt (REQ-EVT-002)', () => {
  const now = new Date('2027-01-20T15:30:00Z');

  it('leaves the time to the server for a blank date or today', () => {
    expect(releasedAt('', now)).toBeUndefined();
    expect(releasedAt('2027-01-20', now)).toBeUndefined();
  });

  it('records another day at midnight UTC', () => {
    expect(releasedAt('2027-01-18', now)).toBe('2027-01-18T00:00:00Z');
    expect(releasedAt('2027-01-22', now)).toBe('2027-01-22T00:00:00Z');
  });
});
