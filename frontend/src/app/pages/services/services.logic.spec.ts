import { describe, expect, it } from 'vitest';
import {
  ServiceRow,
  ariaSort,
  nextSort,
  queryFor,
  readQuery,
  tagText,
  visibleRows,
  inStages,
} from './services.logic';

const row = (name: string, project: string, extra: Partial<ServiceRow> = {}): ServiceRow => ({
  id: `s-${name}-${project}`,
  projectId: `p-${project}`,
  projectName: project,
  name,
  description: '',
  purl: '',
  tags: '',
  tagMap: {},
  latestVersion: '',
  archived: false,
  createdAt: '2027-01-01',
  ...extra,
});

const rows = [
  row('payments', 'shop', { latestVersion: '2.10.0', purl: 'pkg:generic/acme/payments' }),
  row('orders', 'shop', { latestVersion: '2.9.0', tags: 'team=checkout' }),
  row('cart', 'web', { description: 'The shopping cart', archived: true }),
];
const all = { q: '', project: '', includeArchived: true, sort: 'name' as const };

describe('visibleRows', () => {
  it('hides archived services unless asked for and sorts by name', () => {
    expect(visibleRows(rows, { ...all, includeArchived: false }).map((r) => r.name)).toEqual([
      'orders',
      'payments',
    ]);
    expect(visibleRows(rows, all).map((r) => r.name)).toEqual(['cart', 'orders', 'payments']);
  });

  it('filters by project and by a text over every column, ignoring case', () => {
    expect(visibleRows(rows, { ...all, project: 'p-web' }).map((r) => r.name)).toEqual(['cart']);
    expect(visibleRows(rows, { ...all, q: 'CHECKOUT' }).map((r) => r.name)).toEqual(['orders']);
    expect(visibleRows(rows, { ...all, q: 'shopping' }).map((r) => r.name)).toEqual(['cart']);
    expect(visibleRows(rows, { ...all, q: 'generic/acme' }).map((r) => r.name)).toEqual([
      'payments',
    ]);
  });

  it('sorts versions as numbers, either way', () => {
    expect(visibleRows(rows, { ...all, sort: 'latestVersion' }).map((r) => r.name)).toEqual([
      'cart',
      'orders',
      'payments',
    ]);
    expect(visibleRows(rows, { ...all, sort: '-latestVersion' }).map((r) => r.name)).toEqual([
      'payments',
      'orders',
      'cart',
    ]);
  });
});

describe('URL and sort state', () => {
  it('reads the filters and drops what is default', () => {
    const f = readQuery(new URLSearchParams('q=pay&project=p1&includeArchived=true&sort=-project'));
    expect(f).toEqual({ q: 'pay', project: 'p1', includeArchived: true, sort: '-project' });
    expect(queryFor(readQuery(new URLSearchParams('sort=nonsense')))).toEqual({
      q: null,
      project: null,
      includeArchived: null,
      sort: null,
    });
  });

  it('flips the direction of the same column and starts a new one ascending', () => {
    expect(nextSort('name', 'name')).toBe('-name');
    expect(nextSort('-name', 'project')).toBe('project');
    expect(ariaSort('-purl', 'purl')).toBe('descending');
    expect(ariaSort('name', 'purl')).toBe('none');
  });

  it('writes tags sorted as key=value', () => {
    expect(tagText({ team: 'checkout', env: 'prod' })).toBe('env=prod, team=checkout');
    expect(tagText(undefined)).toBe('');
  });
});

describe('the version in each stage (REQ-SVC-009)', () => {
  const stages = [
    { id: 'd', name: 'dev' },
    { id: 'p', name: 'prod' },
  ];
  const released = (version: string) => ({ latestReleased: { version } });

  it('names them in stage order, leaving out stages without one', () => {
    const map = inStages({
      stages,
      rows: [
        {
          serviceId: 'a',
          cells: [
            { stageId: 'p', ...released('2.3.0') },
            { stageId: 'd', ...released('2.4.0') },
          ],
        },
        { serviceId: 'b', cells: [{ stageId: 'd' }, { stageId: 'p', ...released('1.0.0') }] },
        { serviceId: 'c', cells: [] },
      ],
    });
    expect(map).toEqual({ a: 'dev 2.4.0 · prod 2.3.0', b: 'prod 1.0.0', c: '' });
  });
});
