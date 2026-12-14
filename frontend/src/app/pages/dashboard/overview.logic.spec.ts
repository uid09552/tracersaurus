import { describe, expect, it } from 'vitest';
import { progressOf, relatedTrains } from './overview.logic';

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
