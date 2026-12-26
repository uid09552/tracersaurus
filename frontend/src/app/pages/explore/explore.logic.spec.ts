import { describe, expect, it } from 'vitest';
import {
  CARD,
  buildGraph,
  curveOf,
  detailsOf,
  fit,
  layoutOf,
  monthsOf,
  pathOf,
  rangeFor,
  type ExploreData,
} from './explore.logic';

describe('explore time range (REQ-PKG-006)', () => {
  it('accepts 3, 6 and 12 months and falls back to 3', () => {
    expect([null, '3', '6', '12', '7', 'x'].map(monthsOf)).toEqual([3, 3, 6, 12, 3, 3]);
  });

  it('runs from the same day N months ago to today', () => {
    expect(rangeFor(3, '2026-12-17')).toEqual({ from: '2026-09-17', to: '2026-12-17' });
    expect(rangeFor(12, '2026-12-17')).toEqual({ from: '2025-12-17', to: '2026-12-17' });
  });

  it('clips to the end of a shorter month', () => {
    expect(rangeFor(3, '2027-05-31')).toEqual({ from: '2027-02-28', to: '2027-05-31' });
  });
});

const version = (id: string, serviceName: string, stages: [string, string][] = []) => ({
  id,
  projectId: 'p1',
  serviceName,
  version: '1.0.0',
  stages: stages.map(([stageName, state]) => ({ stageId: stageName, stageName, state })),
});
const sv = (id: string, serviceName: string) => ({
  target: {
    kind: 'serviceVersion' as const,
    serviceVersionId: id,
    projectId: 'p1',
    serviceName,
    version: '2.0.0',
  },
});
const pkg = (id: string, name: string) => ({
  target: { kind: 'package' as const, packageId: id, name, version: '4.1.0' },
});

const data = (patch: Partial<ExploreData> = {}): ExploreData => ({
  releases: [
    {
      train: { id: 't1', projectId: 'p1', name: 'RT-1' },
      members: [
        version('v1', 'payments', [
          ['dev', 'released'],
          ['qa', 'planned'],
          ['prod', 'notPlanned'],
        ]),
      ],
    },
  ],
  dependencies: new Map(),
  children: new Map(),
  ...patch,
});
const links = (g: ReturnType<typeof buildGraph>) => g.links.map((l) => `${l.source}>${l.target}`);

describe('explore graph (REQ-PKG-007)', () => {
  it('connects a release to its services with version, and those to the stages they reached or plan', () => {
    const g = buildGraph(data(), new Set());
    expect(g.nodes.map((n) => [n.id, n.kind, n.label])).toEqual([
      ['release:t1', 'release', 'RT-1'],
      ['version:v1', 'service', 'payments 1.0.0'],
      ['stage:dev', 'stage', 'dev'],
      ['stage:qa', 'stage', 'qa'],
    ]);
    expect(links(g)).toEqual([
      'release:t1>version:v1',
      'version:v1>stage:dev',
      'version:v1>stage:qa',
    ]);
  });

  it('adds service dependencies as sub-services, transitively', () => {
    const g = buildGraph(
      data({
        dependencies: new Map([
          ['v1', [sv('v2', 'auth')]],
          ['v2', [sv('v3', 'audit')]],
        ]),
      }),
      new Set(),
    );
    expect(g.nodes.filter((n) => n.kind === 'sub-service').map((n) => n.label)).toEqual([
      'auth 2.0.0',
      'audit 2.0.0',
    ]);
    expect(links(g)).toContain('version:v2>version:v3');
  });

  it('keeps a member a service even when another member depends on it, and survives a cycle', () => {
    const g = buildGraph(
      data({
        dependencies: new Map([
          ['v1', [sv('v2', 'auth')]],
          ['v2', [sv('v1', 'payments')]],
        ]),
      }),
      new Set(),
    );
    expect(g.nodes.find((n) => n.id === 'version:v1')?.kind).toBe('service');
    expect(links(g).filter((l) => l === 'version:v2>version:v1')).toHaveLength(1);
  });

  it('shows the packages of a service only when the service is expanded', () => {
    const d = data({ dependencies: new Map([['v1', [pkg('k1', 'lodash')]]]) });
    expect(buildGraph(d, new Set()).nodes.some((n) => n.kind === 'component')).toBe(false);
    const g = buildGraph(d, new Set(['version:v1']));
    expect(g.nodes.find((n) => n.id === 'package:k1')?.label).toBe('lodash 4.1.0');
    expect(links(g)).toContain('version:v1>package:k1');
  });

  it('shows the sub-components of a package only when the package is expanded', () => {
    const d = data({
      dependencies: new Map([['v1', [pkg('k1', 'express')]]]),
      children: new Map([['k1', [pkg('k2', 'qs')]]]),
    });
    expect(buildGraph(d, new Set(['version:v1'])).nodes.some((n) => n.id === 'package:k2')).toBe(
      false,
    );
    expect(links(buildGraph(d, new Set(['version:v1', 'package:k1'])))).toContain(
      'package:k1>package:k2',
    );
  });

  it('remembers which service version a package was reached from, to load its children', () => {
    const g = buildGraph(
      data({ dependencies: new Map([['v1', [pkg('k1', 'express')]]]) }),
      new Set(['version:v1']),
    );
    expect(g.nodes.find((n) => n.id === 'package:k1')?.versionId).toBe('v1');
  });

  it('shares one node between releases that contain the same version', () => {
    const d = data();
    d.releases.push({
      train: { id: 't2', projectId: 'p1', name: 'RT-2' },
      members: d.releases[0].members,
    });
    const g = buildGraph(d, new Set());
    expect(g.nodes.filter((n) => n.id === 'version:v1')).toHaveLength(1);
    expect(links(g)).toContain('release:t2>version:v1');
  });
});

describe('explore highlight (REQ-PKG-008)', () => {
  // RT-1 has payments (dev, qa) which depends on auth; RT-2 has orders (dev).
  const graph = buildGraph(
    {
      releases: [
        data().releases[0],
        {
          train: { id: 't2', projectId: 'p1', name: 'RT-2' },
          members: [version('v9', 'orders', [['dev', 'released']])],
        },
      ],
      dependencies: new Map([['v1', [sv('v2', 'auth')]]]),
      children: new Map(),
    },
    new Set(),
  );

  it('a release lights up its services, their stages and their dependencies', () => {
    const path = pathOf(graph, 'release:t1')!;
    expect([...path.nodes].sort()).toEqual(
      ['release:t1', 'version:v1', 'version:v2', 'stage:dev', 'stage:qa'].sort(),
    );
    expect(path.links.has('version:v1>stage:dev')).toBe(true);
    expect(path.links.has('version:v9>stage:dev')).toBe(false);
  });

  it('a stage lights up its services, their releases and dependencies, but not their other stages', () => {
    const path = pathOf(graph, 'stage:qa')!;
    expect([...path.nodes].sort()).toEqual(
      ['stage:qa', 'version:v1', 'version:v2', 'release:t1'].sort(),
    );
    expect(path.links.has('version:v1>stage:dev')).toBe(false);
  });

  it('nothing is grayed out without a selection or for other kinds of node', () => {
    expect(pathOf(graph, null)).toBeNull();
    expect(pathOf(graph, 'version:v1')).toBeNull();
    expect(pathOf(graph, 'release:gone')).toBeNull();
  });
});

describe('explore details (REQ-PKG-009)', () => {
  const d = data({
    releases: [
      {
        train: {
          id: 't1',
          projectId: 'p1',
          name: 'RT-1',
          startDate: '2026-12-01',
          endDate: '2026-12-19',
          description: 'Winter',
        },
        milestones: [
          { name: 'code freeze', plannedDate: '2026-12-10', reachedAt: '2026-12-11T08:00:00Z' },
          { name: 'go live', plannedDate: '2026-12-18' },
        ],
        members: [
          {
            id: 'v1',
            projectId: 'p1',
            serviceName: 'payments',
            version: '1.0.0',
            releasedAt: '2026-12-15T09:00:00Z',
            stages: [
              {
                stageId: 'dev',
                stageName: 'dev',
                state: 'released',
                plannedDate: '2026-12-04',
                actualAt: '2026-12-05T10:00:00Z',
              },
              { stageId: 'qa', stageName: 'qa', state: 'planned', plannedDate: '2026-12-12' },
              { stageId: 'prod', stageName: 'prod', state: 'notPlanned' },
            ],
          },
        ],
      },
    ],
  });
  const of = (id: string) =>
    detailsOf(
      buildGraph(d, new Set()).nodes.find((n) => n.id === id)!,
      d,
    );

  it('a release has its dates, description and milestones', () => {
    expect(of('release:t1')).toEqual([
      { term: 'Start', value: '01-12-2026' },
      { term: 'End', value: '19-12-2026' },
      { term: 'Description', value: 'Winter' },
      { term: 'Services', value: '1' },
      { term: 'Milestone code freeze', value: 'planned 10-12-2026, reached 11-12-2026' },
      { term: 'Milestone go live', value: 'planned 18-12-2026, open' },
    ]);
  });

  it('a service has its releases and every stage with its dates', () => {
    expect(of('version:v1')).toEqual([
      { term: 'In releases', value: 'RT-1' },
      { term: 'Release date', value: '15-12-2026' },
      { term: 'dev', value: 'Released 05-12-2026 (planned 04-12-2026)' },
      { term: 'qa', value: 'Planned 12-12-2026' },
      { term: 'prod', value: 'Not planned' },
    ]);
  });

  it('a stage lists its services with their date in that stage', () => {
    expect(of('stage:qa')).toEqual([{ term: 'payments 1.0.0', value: 'Planned 12-12-2026' }]);
  });
});

describe('explore flow layout (REQ-PKG-007)', () => {
  const graph = buildGraph(
    data({
      releases: [
        {
          train: { id: 't1', projectId: 'p1', name: 'RT-1' },
          members: [version('v2', 'orders'), version('v1', 'payments', [['dev', 'released']])],
        },
      ],
      dependencies: new Map([['v1', [sv('v3', 'auth')]]]),
    }),
    new Set(),
  );

  it('puts releases, services, stages and dependencies in columns from left to right', () => {
    const layout = layoutOf(graph);
    expect(layout.columns.map((c) => [c.title, c.count])).toEqual([
      ['Release trains', 1],
      ['Services & versions', 2],
      ['Stages', 1],
      ['Dependencies', 1],
    ]);
    const column = (id: string) => layout.nodes.get(id)!.column;
    expect(['release:t1', 'version:v1', 'stage:dev', 'version:v3'].map(column)).toEqual([
      0, 1, 2, 3,
    ]);
  });

  it('sorts services by name and leaves out columns that are empty', () => {
    const only = layoutOf(buildGraph(data({ releases: [] }), new Set()));
    expect(only.columns).toEqual([]);
    const layout = layoutOf(graph);
    expect(layout.nodes.get('version:v2')!.y).toBeLessThan(layout.nodes.get('version:v1')!.y);
  });

  it('spreads a short column evenly over the height of the tallest one', () => {
    const layout = layoutOf(graph);
    const release = layout.nodes.get('release:t1')!;
    const [first, second] = ['version:v2', 'version:v1'].map((id) => layout.nodes.get(id)!);
    expect(release.y + CARD.height / 2).toBeCloseTo((first.y + second.y + CARD.height) / 2);
    expect(layout.height).toBeGreaterThanOrEqual(second.y + CARD.height);
  });

  it('draws a link from the right edge of a card to the left edge of the next', () => {
    const layout = layoutOf(graph);
    const d = curveOf(layout.nodes.get('release:t1')!, layout.nodes.get('version:v1')!);
    const from = layout.nodes.get('release:t1')!;
    expect(d.startsWith(`M ${from.x + CARD.width} `)).toBe(true);
    expect(
      d.endsWith(
        ` ${layout.nodes.get('version:v1')!.x} ${layout.nodes.get('version:v1')!.y + CARD.height / 2}`,
      ),
    ).toBe(true);
  });

  it('loops out of the right edge for a link inside one column', () => {
    const g = buildGraph(data({ dependencies: new Map([['v1', [sv('v2', 'auth')]]]) }), new Set());
    const layout = layoutOf(g);
    const a = layout.nodes.get('version:v2')!;
    const d = curveOf(a, { ...a, y: a.y + 100 });
    expect(d).toContain(`C ${a.x + CARD.width + CARD.loop}`);
  });

  it('widens the gaps between columns to fill the width it is given', () => {
    const narrow = layoutOf(graph);
    const wide = layoutOf(graph, 1400);
    expect(wide.width).toBe(1400);
    expect(wide.columns[0].x).toBe(narrow.columns[0].x);
    expect(wide.columns[3].x).toBeGreaterThan(narrow.columns[3].x);
    expect(layoutOf(graph, 100).width).toBe(narrow.width);
  });

  it('shortens long texts', () => {
    expect(fit('short', 10)).toBe('short');
    expect(fit('a-very-long-service-name', 10)).toBe('a-very-lo…');
  });
});

describe('explore stage dates (REQ-PKG-007)', () => {
  it('a stage card shows the date or the range of dates its services reach it', () => {
    const dated = (id: string, name: string, actualAt: string, plannedDate: string) => ({
      ...version(id, name),
      stages: [{ stageId: 'dev', stageName: 'dev', state: 'released', actualAt, plannedDate }],
    });
    const g = buildGraph(
      data({
        releases: [
          {
            train: { id: 't1', projectId: 'p1', name: 'RT-1' },
            members: [
              dated('a', 'a', '2026-12-05T10:00:00Z', '2026-12-01'),
              dated('b', 'b', '2026-12-09T10:00:00Z', '2026-12-09'),
            ],
          },
        ],
      }),
      new Set(),
    );
    expect(g.nodes.find((n) => n.id === 'stage:dev')?.subtitle).toBe('05-12-2026 – 09-12-2026');
  });
});

describe('a rolled back version in the graph (REQ-SCH-015)', () => {
  const stage = {
    stageId: 'prod',
    stageName: 'prod',
    state: 'released',
    actualAt: '2027-01-16T09:30:00Z',
    rolledBackAt: '2027-01-17T11:00:00Z',
  };
  const data = {
    releases: [
      {
        train: { id: 't', projectId: 'p', name: 'RT' },
        members: [
          { id: 'v', projectId: 'p', serviceName: 'orders', version: '2.5.0', stages: [stage] },
        ],
      },
    ],
    dependencies: new Map(),
    children: new Map(),
  };

  it('keeps the link to the stage, marked, and says so in the details', () => {
    const graph = buildGraph(data, new Set());
    expect(graph.links.find((l) => l.target === 'stage:prod')?.rolledBack).toBe(true);
    expect(graph.links.find((l) => l.target === 'version:v')?.rolledBack).toBeUndefined();
    const node = graph.nodes.find((n) => n.id === 'version:v')!;
    expect(detailsOf(node, data)).toContainEqual({
      term: 'prod',
      value: 'Rolled back 17-01-2027 (released 16-01-2027)',
    });
  });
});
