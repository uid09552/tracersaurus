import { describe, expect, it } from 'vitest';
import { progressOf, relatedTrains, trainStatus } from './overview.logic';

describe('progressOf (REQ-DSH-022)', () => {
  it('is done when every member with the stage has an actual date', () => {
    const progress = progressOf(
      [
        [
          { stageName: 'dev', actualAt: '2026-12-02T09:00:00Z' },
          { stageName: 'qa', actualAt: '2026-12-09T09:00:00Z' },
          { stageName: 'prod', plannedDate: '2026-12-29' },
        ],
        [{ stageName: 'dev', actualAt: '2026-12-03T09:00:00Z' }],
      ],
      ['dev', 'qa', 'prod'],
    );
    expect(progress).toEqual([
      { stage: 'dev', state: 'done' },
      { stage: 'qa', state: 'done' },
      { stage: 'prod', state: 'expected', date: '2026-12-29' },
    ]);
  });

  it('is expected on the latest planned date while one member lacks an actual date', () => {
    const progress = progressOf(
      [
        [{ stageName: 'qa', actualAt: '2026-12-09T09:00:00Z' }],
        [{ stageName: 'qa', plannedDate: '2026-12-12' }],
        [{ stageName: 'qa', plannedDate: '2026-12-20' }],
      ],
      ['qa'],
    );
    expect(progress).toEqual([{ stage: 'qa', state: 'expected', date: '2026-12-20' }]);
  });

  it('is open without any date', () => {
    expect(progressOf([[{ stageName: 'prod' }]], ['prod'])).toEqual([
      { stage: 'prod', state: 'open' },
    ]);
  });
});

describe('relatedTrains (REQ-DSH-023)', () => {
  const trains = [
    { id: 'a', name: 'RTrain-2026.10', startDate: '2026-10-01', endDate: '2026-11-03' },
    { id: 'b', name: 'RTrain-2026.12', startDate: '2026-12-01', endDate: '2027-01-31' },
    { id: 'c', name: 'RTrain-2026.11', startDate: '2026-11-04', endDate: '2026-12-01' },
  ];
  it('lists the other trains, newest first', () => {
    expect(relatedTrains(trains, 'b').map((t) => t.name)).toEqual([
      'RTrain-2026.11',
      'RTrain-2026.10',
    ]);
  });
});

describe('trainStatus', () => {
  const done = { stage: 'dev', state: 'done' } as const;

  it('is released when every stage is done', () => {
    expect(trainStatus([done, { ...done, stage: 'qa' }], '2026-12-14')).toBe('released');
  });

  it('is on track while expected dates are today or later', () => {
    const open = [done, { stage: 'prod', state: 'expected', date: '2026-12-14' } as const];
    expect(trainStatus(open, '2026-12-14')).toBe('on-track');
  });

  it('is delayed when an expected date has passed', () => {
    const late = [done, { stage: 'prod', state: 'expected', date: '2026-12-13' } as const];
    expect(trainStatus(late, '2026-12-14')).toBe('delayed');
  });

  it('is on track without any stage', () => {
    expect(trainStatus([], '2026-12-14')).toBe('on-track');
  });
});

describe('a rolled back member (REQ-TRN-017)', () => {
  it('does not count as done, so the train is not released', () => {
    const rows = [
      [
        {
          stageName: 'prod',
          actualAt: '2027-01-16T09:30:00Z',
          rolledBackAt: '2027-01-16T11:00:00Z',
        },
      ],
    ];
    const progress = progressOf(rows, ['prod']);
    expect(progress).toEqual([{ stage: 'prod', state: 'open' }]);
    expect(trainStatus(progress, '2027-01-17')).toBe('on-track');
  });
});
