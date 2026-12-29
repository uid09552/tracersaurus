import { describe, expect, it, vi } from 'vitest';
import { EMPTY_RELEASE, releaseProblems, saveRelease } from './release-form.logic';

const full = {
  ...EMPTY_RELEASE,
  projectId: 'p',
  serviceId: 's',
  stageId: 'st',
  version: ' 2.5.0 ',
  date: '2027-01-21',
};

/** REQ-SCH-013, REQ-REL-006: the release form of the calendar and of "New release". */
describe('release form', () => {
  it('asks for service, version, stage and date', () => {
    expect(Object.keys(releaseProblems(EMPTY_RELEASE, true)).sort()).toEqual([
      'plannedDate',
      'projectId',
      'serviceId',
      'stageId',
      'version',
    ]);
    expect(releaseProblems(full, false)).toEqual({});
  });

  it('creates the version, records the stage and adds it to the train', async () => {
    const versions = {
      create: vi.fn().mockResolvedValue({ id: 'v1' }),
      record: vi.fn().mockResolvedValue({}),
    };
    const trains = { addMember: vi.fn().mockResolvedValue(undefined) };
    const text = await saveRelease({ versions, trains }, { ...full, trainId: 't' }, 'key');
    expect(text).toBe('2.5.0 saved');
    expect(versions.create).toHaveBeenCalledWith('s', '2.5.0');
    expect(versions.record).toHaveBeenCalledWith('v1', 'key', {
      stageId: 'st',
      kind: 'planned',
      plannedDate: '2027-01-21',
    });
    expect(trains.addMember).toHaveBeenCalledWith('t', 'v1');
  });
});
