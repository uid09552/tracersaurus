import type { Page } from '@playwright/test';

/** `GET /schedule` (T5.3), in memory: filters, sorts and pages of three like the server does. */

export interface MockEntry {
  serviceVersionId: string;
  serviceId: string;
  serviceName: string;
  projectId: string;
  projectName: string;
  version: string;
  stageId: string;
  stageName: string;
  state: 'planned' | 'released' | 'skipped' | 'notPlanned';
  plannedDate?: string;
  actualAt?: string;
  rolledBackAt?: string;
  late: boolean;
}

const entry = (
  serviceName: string,
  version: string,
  stageName: string,
  state: MockEntry['state'],
  date: string,
  late = false,
  projectName = 'shop',
): MockEntry => ({
  serviceVersionId: `00000000-0000-4000-8000-${serviceName.length}${version.length}${stageName.length}00000`,
  serviceId: '00000000-0000-4000-8000-000000002001',
  serviceName,
  projectId: '00000000-0000-4000-8000-000000000001',
  projectName,
  version,
  stageId: `stage-${stageName}`,
  stageName,
  state,
  ...(state === 'released' ? { actualAt: `${date}T09:00:00Z` } : { plannedDate: date }),
  late,
});

export const ENTRIES: MockEntry[] = [
  entry('payments', '2.3.0', 'prod', 'released', '2027-01-04'),
  entry('payments', '2.4.0', 'dev', 'released', '2027-01-10'),
  entry('payments', '2.4.0', 'qa', 'planned', '2027-01-15', true),
  entry('orders', '1.2.0', 'qa', 'planned', '2027-02-01'),
  entry('orders', '1.2.0', 'prod', 'planned', '2027-02-10'),
  entry('cart', '0.9.0', 'dev', 'released', '2027-03-01', false, 'web'),
  entry('cart', '0.9.0', 'qa', 'skipped', '2027-03-02', false, 'web'),
];

export const RANGE = '/releases?from=2027-01-01&to=2027-03-31';

export interface MockMilestone {
  id: string;
  trainId: string;
  name: string;
  plannedDate: string;
  state: 'open' | 'reached';
  late: boolean;
}

export const TRAIN = {
  id: '00000000-0000-4000-8000-0000000000c1',
  projectId: '00000000-0000-4000-8000-000000000001',
  name: '2027.01',
  startDate: '2027-01-04',
  endDate: '2027-01-29',
  archived: false,
};

export const MILESTONES: MockMilestone[] = [
  {
    id: 'm1',
    trainId: TRAIN.id,
    name: 'code freeze',
    plannedDate: '2027-01-12',
    state: 'reached',
    late: false,
  },
  {
    id: 'm2',
    trainId: TRAIN.id,
    name: 'go/no-go',
    plannedDate: '2027-01-18',
    state: 'open',
    late: true,
  },
];

export interface MockTrain {
  id: string;
  name: string;
  startDate: string;
  endDate: string;
  milestones: MockMilestone[];
  members: {
    id: string;
    serviceName: string;
    version: string;
    stages: {
      stageId: string;
      stageName: string;
      requirement: string;
      state: string;
      plannedDate?: string;
      actualAt?: string;
    }[];
  }[];
}

export interface Schedule {
  /** The query string of every request, in order. */
  requests: URLSearchParams[];
  /** The query string of every timeline request, in order. */
  timelines: URLSearchParams[];
}

const dateOf = (e: MockEntry) => (e.actualAt ?? e.plannedDate ?? '').slice(0, 10);
const sorters: Record<string, (e: MockEntry) => string> = {
  date: dateOf,
  serviceName: (e) => e.serviceName,
  projectName: (e) => e.projectName,
  stage: (e) => e.stageName,
  version: (e) => e.version,
};

export async function mockSchedule(
  page: Page,
  entries: MockEntry[] = ENTRIES,
  options: {
    fail?: boolean;
    milestones?: MockMilestone[];
    timelineFails?: boolean;
    trains?: MockTrain[];
  } = {},
): Promise<Schedule> {
  const state: Schedule = { requests: [], timelines: [] };
  const trains = options.trains ?? [];
  const trainOf = (t: MockTrain) => ({
    id: t.id,
    projectId: TRAIN.projectId,
    name: t.name,
    startDate: t.startDate,
    endDate: t.endDate,
    archived: false,
    audit: {},
  });
  await page.route(/\/api\/v1\/trains\/[^/]+(\/members)?$/, async (route) => {
    const path = new URL(route.request().url()).pathname;
    const train = trains.find((t) => t.id === path.split('/')[4]);
    if (!train) {
      return route.fulfill({
        status: 404,
        contentType: 'application/problem+json',
        json: { type: 'about:blank', title: 'Not found', status: 404 },
      });
    }
    if (!path.endsWith('/members')) return route.fulfill({ json: trainOf(train) });
    return route.fulfill({
      json: {
        items: train.members.map((m) => ({
          ...m,
          serviceId: '00000000-0000-4000-8000-000000002001',
          projectId: TRAIN.projectId,
          tags: {},
          archived: false,
          audit: {},
        })),
      },
    });
  });
  await page.route(/\/api\/v1\/timeline\?/, async (route) => {
    state.timelines.push(new URL(route.request().url()).searchParams);
    if (options.timelineFails) {
      return route.fulfill({
        status: 503,
        contentType: 'application/problem+json',
        json: {
          type: 'about:blank',
          title: 'Service unavailable',
          status: 503,
          traceId: 'trace-88',
        },
      });
    }
    if (trains.length) {
      const items = trains.map((t) => ({
        train: trainOf(t),
        milestones: t.milestones.map((m) => ({ ...m, audit: {} })),
        stageWindows: [],
      }));
      return route.fulfill({ json: { items, truncated: false } });
    }
    const milestones = options.milestones ?? [];
    const items = milestones.length
      ? [
          {
            train: { ...TRAIN, audit: {} },
            milestones: milestones.map((m) => ({ ...m, audit: {} })),
            stageWindows: [],
          },
        ]
      : [];
    return route.fulfill({ json: { items, truncated: false } });
  });
  await page.route(/\/api\/v1\/schedule(\?.*)?$/, async (route) => {
    const q = new URL(route.request().url()).searchParams;
    state.requests.push(q);
    if (options.fail) {
      return route.fulfill({
        status: 503,
        contentType: 'application/problem+json',
        json: {
          type: 'about:blank',
          title: 'Service unavailable',
          status: 503,
          traceId: 'trace-77',
        },
      });
    }
    const from = q.get('from') ?? '';
    const to = q.get('to') ?? '';
    const text = (q.get('q') ?? '').toLowerCase();
    let rows = entries.filter((e) => dateOf(e) >= from && dateOf(e) <= to);
    if (q.get('state')) rows = rows.filter((e) => e.state === q.get('state'));
    if (q.get('late')) rows = rows.filter((e) => String(e.late) === q.get('late'));
    if (text) {
      rows = rows.filter((e) =>
        [e.serviceName, e.projectName, e.version, e.stageName].some((v) =>
          v.toLowerCase().includes(text),
        ),
      );
    }
    const sort = q.get('sort') ?? 'date';
    const key = sorters[sort.replace(/^-/, '')];
    rows = [...rows].sort((a, b) => key(a).localeCompare(key(b)));
    if (sort.startsWith('-')) rows.reverse();
    const start = Number(q.get('cursor') ?? 0);
    const items = rows.slice(start, start + 3);
    const more = start + 3 < rows.length;
    return route.fulfill({ json: { items, ...(more ? { nextCursor: String(start + 3) } : {}) } });
  });
  return state;
}
