import { describe, expect, it } from 'vitest';
import {
  checkEvent,
  releasedAt,
  historyOf,
  liveEvent,
  stateLabel,
  type EventInfo,
  amendTarget,
  isDone,
  isPublished,
  rollbackTime,
  statusLabel,
  nextRelease,
  stageCell,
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

describe('two events in the same second (#262)', () => {
  // The API leaves out trailing zeros, so the text does not sort by time.
  const events = [
    ev({ id: 'first', recordedAt: '2027-01-01T00:00:12.7Z' }),
    ev({ id: 'second', recordedAt: '2027-01-01T00:00:12.71Z' }),
    ev({ id: 'third', recordedAt: '2027-01-01T00:00:12.710001Z' }),
  ];

  it('are ordered by time', () => {
    expect(liveEvent(events, 's1')?.id).toBe('third');
    expect(historyOf(events, ['s1'])[0].events.map((e) => e.id)).toEqual([
      'third',
      'second',
      'first',
    ]);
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

describe('rolled back stages (REQ-VER-014, REQ-TRN-017)', () => {
  const released = { state: 'released', actualAt: '2027-01-16T09:30:00Z' };
  const back = { ...released, rolledBackAt: '2027-01-16T11:00:00Z' };

  it('are not published and not done, and are named', () => {
    expect([isPublished(released), isPublished(back)]).toEqual([true, false]);
    expect([isDone(released), isDone(back), isDone({ state: 'skipped' })]).toEqual([
      true,
      false,
      true,
    ]);
    expect([statusLabel(released), statusLabel(back)]).toEqual(['Released', 'Rolled back']);
  });

  it('need a reason', () => {
    expect(checkEvent({ kind: 'rolledBack', reason: ' ' }, false)).toEqual({
      reason: 'Say why the version is rolled back.',
    });
    expect(checkEvent({ kind: 'rolledBack', reason: 'Checkout errors' }, false)).toEqual({});
  });

  it('take the time now unless one is given, never a future one', () => {
    const now = new Date('2027-01-16T11:00:30Z');
    expect(rollbackTime('', '', now)).toEqual({});
    expect(rollbackTime('2027-01-16', '', now)).toEqual({});
    expect(rollbackTime('', '10:15', now)).toEqual({ actualAt: '2027-01-16T10:15:00Z' });
    expect(rollbackTime('2027-01-15', '23:00', now)).toEqual({ actualAt: '2027-01-15T23:00:00Z' });
    expect(rollbackTime('2027-01-15', '', now)).toEqual({ error: 'Enter the time.' });
    expect(rollbackTime('', '25:00', now)).toEqual({ error: 'Enter the time as HH:MM.' });
    expect(rollbackTime('', '11:01', now)).toEqual({
      error: 'The time must not be in the future.',
    });
  });

  it('amends the release or rollback that was chosen, else the newest event', () => {
    const release = ev({ id: 'r', kind: 'released', recordedAt: '2027-01-01T00:00:00Z' });
    const rollback = ev({ id: 'b', kind: 'rolledBack', recordedAt: '2027-01-02T00:00:00Z' });
    const planned = ev({ id: 'p', kind: 'planned', recordedAt: '2026-12-31T00:00:00Z' });
    const events = [planned, release, rollback];
    expect(amendTarget(events, release).id).toBe('r');
    expect(amendTarget(events, rollback).id).toBe('b');
    expect(amendTarget(events, planned).id).toBe('b');
  });
});

describe('pipeline table (REQ-VER-015, REQ-VER-016)', () => {
  const stage = (stageName: string, extra: object) => ({
    stageId: stageName,
    stageName,
    requirement: 'optional' as const,
    state: 'notPlanned' as const,
    ...extra,
  });
  const actualAt = '2027-01-10T09:00:00Z';

  it('says what each stage of a version shows', () => {
    expect(stageCell(stage('dev', { state: 'released', actualAt }))).toEqual({
      state: 'published',
      date: '2027-01-10',
    });
    expect(stageCell(stage('qa', { state: 'planned', plannedDate: '2027-01-15' }))).toEqual({
      state: 'planned',
      date: '2027-01-15',
    });
    expect(stageCell(stage('qa', { state: 'skipped' }))).toEqual({ state: 'skipped' });
    expect(stageCell(stage('qa', { state: 'released', actualAt, rolledBackAt: actualAt }))).toEqual(
      { state: 'rolledBack', date: '2027-01-10' },
    );
    expect(stageCell(stage('prod', {}))).toEqual({ state: 'none' });
  });

  it('offers the first stage that is neither published nor skipped', () => {
    const dev = stage('dev', { state: 'released', actualAt });
    const qa = stage('qa', { state: 'skipped' });
    const prod = stage('prod', { state: 'planned', plannedDate: '2027-02-01' });
    expect(nextRelease([dev, qa, prod])?.stageName).toBe('prod');
    expect(nextRelease([{ ...dev, rolledBackAt: actualAt }, qa, prod])?.stageName).toBe('dev');
    expect(nextRelease([dev, qa])).toBeUndefined();
  });
});
