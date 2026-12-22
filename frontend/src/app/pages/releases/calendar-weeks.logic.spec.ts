import type { SprintSchedule } from '../../api/generated/types.gen';
import {
  dayTree,
  isoWeek,
  layoutOf,
  rowLimits,
  weekLanes,
  weekSprints,
} from './calendar-weeks.logic';

const train = (id: string, startDate: string, endDate: string) => ({
  id,
  name: id,
  startDate,
  endDate,
});

describe('isoWeek (REQ-SCH-005)', () => {
  it.each([
    ['2027-01-04', 1],
    ['2026-12-28', 53],
    ['2027-12-27', 52],
    ['2024-12-30', 1],
  ])('%s is in week %i', (monday, week) => {
    expect(isoWeek(monday)).toBe(week);
  });
});

describe('weekLanes (REQ-SCH-008)', () => {
  const week = ['2027-01-11', '2027-01-17'] as const;

  it('cuts a train to the week and says whether it starts or ends there', () => {
    const through = train('a', '2027-01-04', '2027-01-29');
    expect(weekLanes([through], ...week, 2).lanes).toEqual([
      [{ train: through, days: 7, starts: false, ends: false }],
    ]);
    const inside = train('b', '2027-01-12', '2027-01-14');
    expect(weekLanes([inside], ...week, 2).lanes).toEqual([
      [{ days: 1 }, { train: inside, days: 3, starts: true, ends: true }, { days: 3 }],
    ]);
  });

  it('shares a lane when trains do not overlap, and counts the ones without a lane', () => {
    const trains = [
      train('a', '2027-01-04', '2027-01-12'),
      train('b', '2027-01-13', '2027-01-29'),
      train('c', '2027-01-11', '2027-01-17'),
      train('d', '2027-01-15', '2027-01-16'),
      train('later', '2027-02-01', '2027-02-05'),
    ];
    const { lanes, hidden } = weekLanes(trains, ...week, 2);
    expect(lanes.map((l) => l.map((s) => s.train?.id))).toEqual([['a', 'b'], ['c']]);
    expect(hidden).toBe(1);
  });
});

describe('weekSprints (REQ-SPR-006)', () => {
  const schedule = (startNumber: number): SprintSchedule =>
    ({
      endExclusive: '2027-03-01',
      segments: [{ startDate: '2027-01-04', startNumber, cycleWeeks: 2 }],
    }) as unknown as SprintSchedule;

  it('shows projects with the same sprints once, others in a row of their own', () => {
    const rows = weekSprints(
      [
        { project: 'shop', schedule: schedule(1) },
        { project: 'web', schedule: schedule(1) },
        { project: 'ops', schedule: schedule(7) },
      ],
      '2027-01-11',
      '2027-01-17',
      4,
    );
    expect(rows).toEqual([
      { projects: ['shop', 'web'], bands: [{ number: 1, tone: 1, days: 7 }] },
      { projects: ['ops'], bands: [{ number: 7, tone: 1, days: 7 }] },
    ]);
  });

  it('leaves out projects without a sprint in the week, and rows over the limit', () => {
    const all = [
      { project: 'shop', schedule: schedule(1) },
      { project: 'ops', schedule: schedule(7) },
    ];
    expect(weekSprints(all, '2027-04-05', '2027-04-11', 4)).toEqual([]);
    expect(weekSprints(all, '2027-01-11', '2027-01-17', 1).length).toBe(1);
  });
});

describe('dayTree (REQ-SCH-012)', () => {
  const entry = (projectName: string, serviceName: string, version: string, stageName: string) => ({
    projectId: projectName,
    projectName,
    serviceId: serviceName,
    serviceName,
    serviceVersionId: `${serviceName}-${version}`,
    version,
    stageName,
  });

  it('groups by project, service and version, versions newest first', () => {
    const tree = dayTree([
      entry('web', 'cart', '1.0.0', 'qa'),
      entry('shop', 'payments', '2.9.0', 'prod'),
      entry('shop', 'payments', '2.10.0', 'dev'),
      entry('shop', 'payments', '2.10.0', 'qa'),
    ]);
    expect(
      tree.map((p) => [
        p.name,
        p.services.map((s) => [
          s.name,
          s.versions.map((v) => [v.version, v.stages.map((e) => e.stageName)]),
        ]),
      ]),
    ).toEqual([
      [
        'shop',
        [
          [
            'payments',
            [
              ['2.10.0', ['dev', 'qa']],
              ['2.9.0', ['prod']],
            ],
          ],
        ],
      ],
      ['web', [['cart', [['1.0.0', ['qa']]]]]],
    ]);
  });
});

describe('rowLimits (REQ-SCH-005)', () => {
  const wanted = { sprints: 2, lanes: 2 };

  it('gives up bars before the days get too low: six weeks fit in a small window', () => {
    const small = rowLimits(480, 6, 2, wanted);
    expect(small).toEqual({ sprints: 1, lanes: 1 });
    const l = layoutOf(480, Array(6).fill(small.lanes), Array(6).fill(small.sprints));
    expect(l.head + 6 * (l.sprint + l.lane + l.day)).toBeLessThanOrEqual(480);
  });

  it('shows all rows when there is room, and none for projects without sprints', () => {
    expect(rowLimits(900, 5, 2, wanted)).toEqual({ sprints: 2, lanes: 2 });
    expect(rowLimits(900, 5, 0, wanted)).toEqual({ sprints: 0, lanes: 2 });
  });
});

describe('layoutOf (REQ-SCH-005)', () => {
  it('shares the height that is left between the weeks and counts the entries that fit', () => {
    const l = layoutOf(500, [2, 1, 0, 1, 2], [1, 1, 1, 0, 0]);
    const bands = 6 * l.lane + 3 * l.sprint;
    expect(l.head + bands + 5 * l.day).toBeLessThanOrEqual(500);
    expect(l.head + bands + 5 * (l.day + 1)).toBeGreaterThan(500);
    expect(l.entries).toBe(Math.floor((l.day - 5) / 24));
  });

  it('keeps a day usable when there is almost no room', () => {
    expect(layoutOf(100, [2, 2], [1, 1])).toMatchObject({ day: 29, entries: 1 });
  });
});
