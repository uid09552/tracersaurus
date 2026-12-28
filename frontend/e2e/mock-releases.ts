import type { Page } from '@playwright/test';

/** `GET /releases` and `GET /releases/{id}` (REQ-REL-001, 004), in memory, with sample data. */

export type State = 'ready' | 'waiting' | 'atRisk';

export interface MockStage {
  stageId: string;
  stageName: string;
  requirement: 'mandatory' | 'optional';
  state: 'planned' | 'released' | 'skipped' | 'notPlanned';
  plannedDate?: string;
  actualAt?: string;
}

export interface MockRef {
  kind: 'serviceVersion';
  serviceVersionId: string;
  serviceId: string;
  serviceName: string;
  projectId: string;
  version: string;
  archived?: boolean;
}

export interface MockLink {
  serviceVersion: MockRef;
  projectName: string;
  sources: ('manual' | 'sbom')[];
  state?: State;
  stageName?: string;
  plannedDate?: string;
  withdrawn?: boolean;
}

export interface MockRelease {
  serviceVersionId: string;
  serviceId: string;
  serviceName: string;
  projectId: string;
  projectName: string;
  version: string;
  tags: Record<string, string>;
  stages: MockStage[];
  status: 'open' | 'overdue' | 'released';
  archived?: boolean;
}

export interface MockEdge {
  /** The release that depends on `on`. */
  from: string;
  on: string;
  sources: ('manual' | 'sbom')[];
  state?: State;
  stageName?: string;
  plannedDate?: string;
}

export const TODAY = '2027-01-04';
export const PROJECTS: Record<string, string> = {
  shop: '00000000-0000-4000-8000-000000000001',
  platform: '00000000-0000-4000-8000-000000000002',
  data: '00000000-0000-4000-8000-000000000003',
};
const STAGE_NAMES = ['dev', 'qa', 'staging', 'prod'];
export const stageId = (project: string, stage: string) =>
  `00000000-0000-4000-8000-${PROJECTS[project].slice(-4)}0000000${STAGE_NAMES.indexOf(stage)}`;
export const idOf = (n: number) =>
  `00000000-0000-4000-8000-${String(700000 + n).padStart(12, '0')}`;

/**
 * One release. `marks` has one letter per stage: d published, p planned, s skipped, o open;
 * a planned date before today makes it overdue. `dates` are those of the marks that have one.
 */
export function release(
  n: number,
  project: string,
  serviceName: string,
  version: string,
  marks: string,
  dates: (string | undefined)[],
  tags: Record<string, string> = {},
): MockRelease {
  const stages = STAGE_NAMES.map((stageName, i): MockStage => {
    const mark = marks[i];
    const state =
      mark === 'd'
        ? 'released'
        : mark === 'p'
          ? 'planned'
          : mark === 's'
            ? 'skipped'
            : 'notPlanned';
    return {
      stageId: stageId(project, stageName),
      stageName,
      requirement: stageName === 'dev' ? 'optional' : 'mandatory',
      state,
      ...(mark === 'p' ? { plannedDate: dates[i] } : {}),
      ...(mark === 'd' ? { actualAt: `${dates[i] ?? '2027-01-01'}T09:00:00Z` } : {}),
    };
  });
  const overdue = stages.some((s) => s.state === 'planned' && s.plannedDate! < TODAY);
  return {
    serviceVersionId: idOf(n),
    serviceId: `00000000-0000-4000-8000-${String(2000 + n).padStart(12, '0')}`,
    serviceName,
    projectId: PROJECTS[project],
    projectName: project,
    version,
    tags,
    stages,
    status: overdue ? 'overdue' : marks.endsWith('d') ? 'released' : 'open',
  };
}

export const CHECKOUT = idOf(1);
export const AUTH = idOf(5);
export const WEB = idOf(8);
export const CART = idOf(9);

export const RELEASES: MockRelease[] = [
  release(1, 'shop', 'checkout', '3.4.0', 'ddpp', [, , '2027-01-07', '2027-01-08'], {
    'release-notes': 'https://wiki.example/r/34',
    'qa-report': 'https://qa.example/run/812',
    ci: 'https://ci.example/b/991',
    commit: '4f2a9c1',
    owner: 'team-checkout',
    window: 'evening',
  }),
  release(2, 'platform', 'identity', '2.18.3', 'ddpp', [, , '2027-01-12', '2027-01-15'], {
    docs: 'https://wiki.example/id',
    commit: '91be0d2',
  }),
  release(3, 'data', 'analytics', '4.1.0', 'dppp', [, '2027-01-02', '2027-01-09', '2027-01-13'], {
    ticket: 'https://jira.example/DATA-77',
    type: 'major',
  }),
  release(4, 'shop', 'payment-gateway', '3.3.9', 'dddd', [, , , '2027-01-03'], {
    hotfix: 'yes',
    'release-notes': 'https://wiki.example/r/339',
  }),
  release(5, 'platform', 'auth', '2.8.0', 'ddsp', [, , , '2027-01-11'], { commit: '77aa012' }),
  release(6, 'shop', 'billing', '3.1.2', 'dddd', [, , , '2027-01-02'], {
    docs: 'https://wiki.example/billing',
  }),
  release(7, 'platform', 'core-db', '4.12.0', 'dddp', [, , , '2027-01-07'], {
    runbook: 'https://wiki.example/db',
  }),
  release(8, 'shop', 'web', '4.2.0', 'dopp', [, , '2027-01-08', '2027-01-09'], {
    commit: 'c01d5ee',
  }),
  release(9, 'shop', 'cart', '2.0.0', 'dooo', []),
];

export const EDGES: MockEdge[] = [
  {
    from: CHECKOUT,
    on: AUTH,
    sources: ['manual'],
    state: 'atRisk',
    stageName: 'prod',
    plannedDate: '2027-01-11',
  },
  { from: CHECKOUT, on: idOf(6), sources: ['sbom'], state: 'ready', stageName: 'prod' },
  {
    from: CHECKOUT,
    on: idOf(7),
    sources: ['manual', 'sbom'],
    state: 'waiting',
    stageName: 'prod',
    plannedDate: '2027-01-07',
  },
  {
    from: WEB,
    on: CHECKOUT,
    sources: ['sbom'],
    state: 'waiting',
    stageName: 'prod',
    plannedDate: '2027-01-08',
  },
  {
    from: idOf(3),
    on: idOf(2),
    sources: ['manual'],
    state: 'atRisk',
    stageName: 'prod',
    plannedDate: '2027-01-15',
  },
];

export interface Releases {
  /** The query of every list request, in order. */
  lists: URLSearchParams[];
  /** The id of every detail request, in order. */
  details: string[];
}

export interface Options {
  releases?: MockRelease[];
  edges?: MockEdge[];
  /** Entries per page; the server's default is 25. */
  pageSize?: number;
  /** Answer the list, or a detail, with this status instead. */
  listStatus?: number;
  detailStatus?: number;
  /** An answer of its own for one request; return false for the usual one. */
  cursorExpired?: boolean;
  /** Releases whose downstream side was cut at 100. */
  truncated?: string[];
  /** Hold back the answer until this resolves. */
  delay?: (url: URL) => Promise<void> | undefined;
}

const problem = (status: number) => ({
  status,
  contentType: 'application/problem+json',
  json: { type: 'about:blank', title: `Problem ${status}`, status, traceId: 'trace-rel' },
});

export async function mockReleases(page: Page, options: Options = {}): Promise<Releases> {
  const releases = options.releases ?? RELEASES;
  const edges = options.edges ?? EDGES;
  const seen: Releases = { lists: [], details: [] };
  const byId = (id: string) => releases.find((r) => r.serviceVersionId === id);
  const link = (r: MockRelease, e: MockEdge): MockLink => ({
    serviceVersion: {
      kind: 'serviceVersion',
      serviceVersionId: r.serviceVersionId,
      serviceId: r.serviceId,
      serviceName: r.serviceName,
      projectId: r.projectId,
      version: r.version,
      ...(r.archived ? { archived: true } : {}),
    },
    projectName: r.projectName,
    sources: e.sources,
    ...(r.archived
      ? { withdrawn: true }
      : { state: e.state, stageName: e.stageName, plannedDate: e.plannedDate }),
  });
  const links = (id: string) => {
    const upstream = edges.filter((e) => e.from === id && byId(e.on));
    const downstream = edges.filter((e) => e.on === id && byId(e.from));
    return {
      upstream: upstream.map((e) => link(byId(e.on)!, e)),
      downstream: downstream.map((e) => link(byId(e.from)!, e)),
    };
  };
  const summary = (r: MockRelease) => {
    const { upstream, downstream } = links(r.serviceVersionId);
    const next = r.stages
      .filter((s) => s.state === 'planned')
      .sort((a, b) => a.plannedDate!.localeCompare(b.plannedDate!))[0];
    const risk = upstream.find((l) => l.state === 'atRisk');
    const cut = options.truncated?.includes(r.serviceVersionId) ?? false;
    return {
      ...r,
      ...(next
        ? {
            nextStage: {
              stageId: next.stageId,
              stageName: next.stageName,
              plannedDate: next.plannedDate,
            },
          }
        : {}),
      atRisk: !!risk,
      ...(risk ? { firstRisk: risk } : {}),
      upstreamCount: upstream.length,
      downstreamCount: cut ? 100 : downstream.length,
      linksTruncated: cut,
    };
  };

  await page.route(/\/api\/v1\/releases(\?.*)?$/, async (route) => {
    const url = new URL(route.request().url());
    const q = url.searchParams;
    seen.lists.push(q);
    await options.delay?.(url);
    if (options.listStatus) return route.fulfill(problem(options.listStatus));
    if (q.get('cursor') && options.cursorExpired) return route.fulfill(problem(400));
    const text = (q.get('q') ?? '').toLowerCase();
    let found = releases
      .filter((r) => !r.archived)
      .filter((r) => !q.get('projectId') || r.projectId === q.get('projectId'))
      .filter((r) => !q.get('stageId') || r.stages.some((s) => s.stageId === q.get('stageId')))
      .filter(
        (r) =>
          !text || `${r.serviceName} ${r.projectName} ${r.version}`.toLowerCase().includes(text),
      )
      .map(summary);
    const counts = {
      open: found.filter((r) => r.status === 'open').length,
      overdue: found.filter((r) => r.status === 'overdue').length,
      released: found.filter((r) => r.status === 'released').length,
      dueSoon: found.filter(
        (r) =>
          r.status === 'open' &&
          r.nextStage &&
          (Date.parse(r.nextStage.plannedDate!) - Date.parse(TODAY)) / 86_400_000 <= 6,
      ).length,
    };
    if (q.get('status')) found = found.filter((r) => r.status === q.get('status'));
    const sort = q.get('sort') ?? 'date';
    if (sort.endsWith('serviceName')) {
      found.sort((a, b) => a.serviceName.localeCompare(b.serviceName));
      if (sort.startsWith('-')) found.reverse();
    } else if (sort === '-date') found.reverse();
    const size = options.pageSize ?? 25;
    const start = Number(q.get('cursor') ?? 0);
    const more = start + size < found.length;
    return route.fulfill({
      json: {
        items: found.slice(start, start + size),
        counts,
        ...(more ? { nextCursor: String(start + size) } : {}),
      },
    });
  });

  await page.route(/\/api\/v1\/releases\/[^/?]+$/, async (route) => {
    const url = new URL(route.request().url());
    const id = url.pathname.split('/').pop()!;
    seen.details.push(id);
    await options.delay?.(url);
    const r = byId(id);
    if (options.detailStatus) return route.fulfill(problem(options.detailStatus));
    if (!r) return route.fulfill(problem(404));
    return route.fulfill({ json: { release: summary(r), ...links(id) } });
  });

  await page.route(/\/api\/v1\/projects\/[^/]+\/stages$/, (route) => {
    const project = new URL(route.request().url()).pathname.split('/')[4];
    const name = Object.keys(PROJECTS).find((k) => PROJECTS[k] === project) ?? 'shop';
    return route.fulfill({
      json: { items: STAGE_NAMES.map((s) => ({ id: stageId(name, s), name: s })) },
    });
  });
  return seen;
}
