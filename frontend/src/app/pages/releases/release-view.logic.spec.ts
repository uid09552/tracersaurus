import { describe, expect, it } from 'vitest';
import {
  csvOf,
  filterEntries,
  monthOptions,
  stageOrder,
  stripRange,
  stripTrains,
  trainsByVersion,
  trainPhase,
} from './release-view.logic';

const train = (id: string, startDate: string, endDate: string) => ({
  id,
  name: id,
  startDate,
  endDate,
});
const entry = (serviceVersionId: string, stageName: string, serviceName = 'orders') => ({
  serviceVersionId,
  serviceName,
  version: '1.0.0',
  projectName: 'shop',
  stageName,
  state: 'planned',
  plannedDate: '2026-12-21',
  late: false,
});

describe('trains of an entry (REQ-SCH-007)', () => {
  it('maps a service version to every train it is a member of, by name', () => {
    const map = trainsByVersion([
      { train: train('b', '2026-12-01', '2026-12-19'), memberIds: ['v1', 'v2'] },
      { train: train('a', '2026-12-15', '2026-12-31'), memberIds: ['v1'] },
    ]);
    expect(map.get('v1')?.map((t) => t.name)).toEqual(['a', 'b']);
    expect(map.get('v2')?.map((t) => t.name)).toEqual(['b']);
    expect(map.get('v3')).toBeUndefined();
  });
});

describe('the train strip (REQ-SCH-008)', () => {
  const trains = [
    train('next', '2027-01-05', '2027-01-23'),
    train('old', '2026-11-01', '2026-11-20'),
    train('now', '2026-12-01', '2026-12-19'),
  ];

  it('covers 30 days before the shown month to 120 days after its start', () => {
    expect(stripRange('2026-12-17')).toEqual({ from: '2026-11-01', to: '2027-03-31' });
  });

  it('orders by start and leaves out ended trains unless past releases are shown', () => {
    expect(stripTrains(trains, '2026-12-17', false).map((t) => t.id)).toEqual(['now', 'next']);
    expect(stripTrains(trains, '2026-12-17', true).map((t) => t.id)).toEqual([
      'old',
      'now',
      'next',
    ]);
  });

  it('names the phase from the dates, both ends inclusive', () => {
    expect(trainPhase(trains[0], '2026-12-17')).toBe('Planned');
    expect(trainPhase(trains[1], '2026-12-17')).toBe('Ended');
    expect(trainPhase(trains[2], '2026-12-19')).toBe('In progress');
    expect(trainPhase(trains[2], '2026-12-01')).toBe('In progress');
  });
});

describe('stage and train filters (REQ-SCH-010)', () => {
  const entries = [entry('v1', 'qa'), entry('v1', 'prod'), entry('v2', 'qa')];

  it('keeps everything without a filter', () => {
    expect(filterEntries(entries, { stages: [], members: null })).toHaveLength(3);
  });

  it('keeps the chosen stages of the chosen train', () => {
    expect(filterEntries(entries, { stages: ['qa'], members: new Set(['v1']) })).toEqual([
      entries[0],
    ]);
  });

  it('shows nothing for a train without members', () => {
    expect(filterEntries(entries, { stages: [], members: new Set() })).toEqual([]);
  });
});

describe('stage order', () => {
  it('follows the stage windows first and appends the other names', () => {
    expect(
      stageOrder(
        [[{ stageName: 'dev' }, { stageName: 'qa' }], [{ stageName: 'prod' }]],
        ['zz', 'qa', 'canary'],
      ),
    ).toEqual(['dev', 'qa', 'prod', 'canary', 'zz']);
  });
});

describe('month choices', () => {
  it('offers six months before and twelve after the shown month', () => {
    const options = monthOptions('2026-12-17');
    expect(options).toHaveLength(19);
    expect(options[0]).toEqual({ value: '2026-06', label: 'Jun 2026' });
    expect(options[6]).toEqual({ value: '2026-12', label: 'Dec 2026' });
    expect(options[18]).toEqual({ value: '2027-12', label: 'Dec 2027' });
  });
});

describe('CSV export (REQ-SCH-011)', () => {
  it('writes one row per entry with its trains', () => {
    const csv = csvOf([entry('v1', 'qa')], new Map([['v1', [train('RT-1', '', '')]]]));
    expect(csv).toBe(
      'Project,Service,Version,Stage,State,Planned,Actual,Late,Release trains\r\n' +
        'shop,orders,1.0.0,qa,planned,2026-12-21,,no,RT-1',
    );
  });

  it('quotes separators and quotes', () => {
    expect(csvOf([entry('v1', 'qa', 'a,"b"')], new Map())).toContain('shop,"a,""b""",1.0.0');
  });

  it.each(['=cmd', '+1', '-1', '@x', '\tx', '\rx'])('neutralizes the formula start of %j', (s) => {
    const row = csvOf([entry('v1', 'qa', s)], new Map())
      .split('\r\n')
      .slice(1)
      .join('\r\n');
    expect(row.replace(/^shop,"?/, '').startsWith(`'${s}`)).toBe(true);
  });
});
