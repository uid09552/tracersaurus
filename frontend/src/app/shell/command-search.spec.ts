import { TestBed } from '@angular/core/testing';
import { COMMAND_SEARCH_API, type SearchData, type VersionHit } from '../api/command-search-api';
import {
  CommandSearch,
  type SearchItem,
  completion,
  counts,
  matches,
  searchItems,
  versionTerms,
} from './command-search';

const DATA: SearchData = {
  projects: [
    { id: 'shop', name: 'shop' },
    { id: 'web', name: 'web' },
  ],
  services: [
    { id: '1', projectId: 'shop', projectName: 'shop', name: 'payments', latestVersion: '2.10.0' },
    { id: '2', projectId: 'shop', projectName: 'shop', name: 'orders' },
    { id: '3', projectId: 'web', projectName: 'web', name: 'cart' },
  ],
  trains: [
    {
      id: 't1',
      projectId: 'shop',
      name: 'RT-2027-01',
      startDate: '2027-01-04',
      endDate: '2027-01-29',
    },
  ],
};
const VERSIONS: VersionHit[] = [
  { id: 'v1', projectId: 'shop', projectName: 'shop', serviceName: 'payments', version: '2.10.0' },
  { id: 'v2', projectId: 'web', projectName: 'web', serviceName: 'cart', version: '0.9.0' },
];
const items = (canWrite = true, project: string | undefined = 'shop') =>
  searchItems(DATA, VERSIONS, { canWrite, project });
const labels = (found: SearchItem[]) => found.map((i) => `${i.kind}:${i.label}`);
const hit = (q: string, tab: Parameters<typeof matches>[2] = 'all') =>
  labels(matches(items(), q, tab));

describe('searchItems (REQ-NAV-002)', () => {
  it('links every kind to its page and says where it belongs', () => {
    const find = (kind: string, label: string) =>
      items().find((i) => i.kind === kind && i.label === label);
    expect(find('menu', 'Calendar')).toMatchObject({
      href: '/calendar',
      description: 'Release Management',
    });
    expect(find('project', 'shop')).toMatchObject({ href: '/projects/shop' });
    expect(find('service', 'payments')).toMatchObject({
      href: '/projects/shop/services/1',
      description: 'Service in shop · latest version 2.10.0',
    });
    expect(find('version', 'payments 2.10.0')).toMatchObject({
      href: '/projects/shop/versions/v1',
      description: 'Version in shop',
    });
    expect(find('train', 'RT-2027-01')).toMatchObject({
      href: '/projects/shop/trains/t1',
      description: 'Release train in shop · 04-01-2027 to 29-01-2027',
    });
  });

  it('offers the create commands to callers who may write', () => {
    const commands = (canWrite: boolean, project?: string) =>
      searchItems(DATA, [], { canWrite, project })
        .filter((i) => i.kind === 'command')
        .map((i) => i.label);
    expect(commands(true, 'shop')).toEqual([
      'New project',
      'New service',
      'New release train',
      'Guided tour',
      'Show late releases',
      'Explore dependencies',
      'Log out',
    ]);
    // A release train needs a project to be in.
    expect(commands(true)).not.toContain('New release train');
    expect(commands(false, 'shop')).toEqual([
      'Show late releases',
      'Explore dependencies',
      'Log out',
    ]);
  });
});

describe('commands that open a tab', () => {
  it('names the Stage dates tab for the late releases (REQ-REL-005)', () => {
    const late = searchItems(DATA, [], { canWrite: false, project: undefined }).find(
      (i) => i.label === 'Show late releases',
    );
    expect(late?.href).toBe('/releases?tab=dates&late=true');
  });
});

describe('matches (REQ-NAV-002)', () => {
  it('starts with the menu and the commands', () => {
    const found = matches(items(), '', 'all');
    expect(new Set(found.map((i) => i.kind))).toEqual(new Set(['menu', 'command']));
    expect(found[0].label).toBe('Dashboard');
  });

  it('puts the exact name first, then names that start with the query', () => {
    expect(hit('payments')).toEqual(['service:payments', 'version:payments 2.10.0']);
    expect(hit('RELEASE')[0]).toBe('menu:Releases');
  });

  it('shows the newest version of a service first', () => {
    const found = searchItems(
      DATA,
      ['2.9.0', '2.10.0'].map((version) => ({ ...VERSIONS[0], id: version, version })),
      { canWrite: true, project: undefined },
    );
    expect(labels(matches(found, 'payments', 'version'))).toEqual([
      'version:payments 2.10.0',
      'version:payments 2.9.0',
    ]);
  });

  it('needs every word, in the name or the description', () => {
    expect(hit('payments 2.10')).toEqual(['version:payments 2.10.0', 'service:payments']);
    expect(hit('cart 2.10')).toEqual([]);
    expect(hit('rt-2027')).toEqual(['train:RT-2027-01']);
  });

  it('shows one kind in its tab', () => {
    expect(hit('shop', 'project')).toEqual(['project:shop']);
    expect(hit('shop', 'service')).toEqual(['service:orders', 'service:payments']);
  });

  it('shows five of a kind among all results, and all of them in the tab', () => {
    const many: SearchItem[] = Array.from({ length: 9 }, (_, i) => ({
      id: `s${i}`,
      kind: 'service',
      label: `svc-${i}`,
      description: '',
      href: '/',
    }));
    expect(matches(many, 'svc', 'all').length).toBe(5);
    expect(matches(many, 'svc', 'service').length).toBe(9);
    expect(counts(many, 'svc')).toMatchObject({ all: 9, service: 9, menu: 0 });
  });
});

describe('completion (REQ-NAV-002)', () => {
  it('is the rest of the first match when it starts with the query', () => {
    const first = (q: string) => completion(q, matches(items(), q, 'all')[0]);
    expect(first('pay')).toBe('ments');
    expect(first('CAL')).toBe('endar');
    expect(first('ments')).toBe('');
    expect(first('')).toBe('');
    expect(completion('zzz', undefined)).toBe('');
  });
});

describe('versionTerms (REQ-NAV-002)', () => {
  it('asks for the versions of matching services and for the version text', () => {
    expect(versionTerms('payments 2.1', DATA.services)).toEqual({ services: ['1'], q: '2.1' });
    expect(versionTerms('pay', DATA.services)).toEqual({ services: ['1'], q: 'pay' });
    expect(versionTerms('2.10', DATA.services)).toEqual({ services: [], q: '2.10' });
    expect(versionTerms('p', DATA.services)).toBeUndefined();
  });
});

describe('CommandSearch (REQ-NAV-002)', () => {
  const load = vi.fn<() => Promise<SearchData>>();
  const versions = vi.fn<() => Promise<VersionHit[]>>();
  const make = () => {
    TestBed.configureTestingModule({
      providers: [{ provide: COMMAND_SEARCH_API, useValue: { load, versions } }],
    });
    return TestBed.inject(CommandSearch);
  };

  beforeEach(() => {
    load.mockReset().mockResolvedValue(DATA);
    versions.mockReset().mockResolvedValue(VERSIONS);
    vi.useFakeTimers();
  });
  afterEach(() => vi.useRealTimers());

  it('reads when it opens, and not again while the data is fresh', async () => {
    const search = make();
    expect(load).not.toHaveBeenCalled();
    const first = search.open();
    expect(search.status()).toBe('loading');
    void search.open();
    await first;
    expect(search.status()).toBe('finished');
    await search.open();
    expect(load).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(61_000);
    await search.open();
    expect(load).toHaveBeenCalledTimes(2);
  });

  it('reports a failure and reads again on the next try', async () => {
    load.mockRejectedValueOnce(new Error('down'));
    const search = make();
    await search.open();
    expect(search.status()).toBe('error');
    await search.open();
    expect(search.status()).toBe('finished');
  });

  it('looks for versions once the caller stops typing', async () => {
    const search = make();
    await search.open();
    search.type('pa');
    search.type('payments');
    expect(search.status()).toBe('loading');
    expect(versions).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(300);
    expect(versions).toHaveBeenCalledExactlyOnceWith({ services: ['1'], q: 'payments' });
    expect(search.versions().length).toBe(2);
    expect(search.status()).toBe('finished');
  });

  it('keeps versions already found and reports a failed version search', async () => {
    const search = make();
    await search.open();
    search.type('cart');
    await vi.advanceTimersByTimeAsync(300);
    versions.mockRejectedValue(new Error('down'));
    search.type('orders');
    await vi.advanceTimersByTimeAsync(300);
    expect(search.status()).toBe('error');
    expect(search.versions().length).toBe(2);
    versions.mockResolvedValue([]);
    await search.open();
    await vi.advanceTimersByTimeAsync(300);
    expect(search.status()).toBe('finished');
  });
});
