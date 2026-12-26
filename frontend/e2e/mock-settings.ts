import type { Page } from '@playwright/test';
import { mockWebhooks } from './mock-webhooks';

/** The stage, service and rule endpoints behind the project settings (T3.4), in memory. */

interface MockStage {
  id: string;
  name: string;
  releaseOfRecord: boolean;
  archived: boolean;
}

interface MockService {
  id: string;
  projectId: string;
  name: string;
  description?: string;
  purl?: string;
  tags: Record<string, string>;
  versionRule?: { format: string; pattern?: string };
  archived: boolean;
  version: number;
}

const problem = (status: number, title: string, extra: object = {}) => ({
  status,
  contentType: 'application/problem+json',
  json: { type: 'about:blank', title, status, traceId: 'trace-mock', ...extra },
});
const audit = {
  createdAt: '2026-01-01T00:00:00Z',
  createdBy: { kind: 'user', id: 'user-1', displayName: 'Release Manager' },
};

/** What the tests can look at afterwards. */
export interface Settings {
  stages: Map<string, MockStage[]>;
  services: MockService[];
  rules: Map<string, { version: number; items: Map<string, 'mandatory' | 'optional'> }>;
  /** Every request body the API got for a write, in order, with method and path. */
  writes: { method: string; path: string; body: unknown }[];
}

const id = (prefix: string, n: number) =>
  `${prefix}0000000-0000-4000-8000-${String(n).padStart(12, '0')}`;

export async function mockSettings(page: Page): Promise<Settings> {
  const state: Settings = { stages: new Map(), services: [], rules: new Map(), writes: [] };
  let counter = 100;
  await mockWebhooks(page);

  const stagesOf = (project: string): MockStage[] => {
    if (!state.stages.has(project)) {
      state.stages.set(
        project,
        ['dev', 'qa', 'prod'].map((name, i) => ({
          id: id('1', Number(project.slice(-3)) * 10 + i),
          name,
          releaseOfRecord: name === 'prod',
          archived: false,
        })),
      );
    }
    return state.stages.get(project) ?? [];
  };
  const stageView = (project: string, s: MockStage, position: number) => ({
    id: s.id,
    projectId: project,
    name: s.name,
    position,
    releaseOfRecord: s.releaseOfRecord,
    archived: s.archived,
    audit,
  });
  const serviceView = (s: MockService) => ({
    id: s.id,
    projectId: s.projectId,
    name: s.name,
    ...(s.description ? { description: s.description } : {}),
    ...(s.purl ? { purl: s.purl } : {}),
    ...(s.versionRule ? { versionRule: s.versionRule } : {}),
    tags: s.tags,
    archived: s.archived,
    audit,
  });
  const record = (route: {
    request(): { method(): string; url(): string; postDataJSON(): unknown };
  }) => {
    const r = route.request();
    if (r.method() !== 'GET') {
      let body: unknown = null;
      try {
        body = r.postDataJSON();
      } catch {
        body = null;
      }
      state.writes.push({ method: r.method(), path: new URL(r.url()).pathname, body });
    }
  };

  await page.route(/\/api\/v1\/projects\/[0-9a-f-]+\/stages(\?.*)?$/, async (route) => {
    record(route);
    const request = route.request();
    const project = request.url().split('/projects/')[1].split('/')[0];
    const stages = stagesOf(project);
    if (request.method() === 'POST') {
      const { name } = request.postDataJSON() as { name: string };
      if (stages.some((s) => !s.archived && s.name.toLowerCase() === name.toLowerCase())) {
        return route.fulfill(
          problem(409, 'Conflict', { detail: 'a stage with this name already exists' }),
        );
      }
      const made = { id: id('1', ++counter), name, releaseOfRecord: false, archived: false };
      stages.push(made);
      return route.fulfill({ status: 201, json: stageView(project, made, stages.length - 1) });
    }
    const all = new URL(request.url()).searchParams.get('includeArchived') === 'true';
    return route.fulfill({
      json: {
        items: stages.filter((s) => all || !s.archived).map((s, i) => stageView(project, s, i)),
      },
    });
  });

  await page.route(/\/api\/v1\/projects\/[0-9a-f-]+\/stages\/[0-9a-f-]+$/, async (route) => {
    record(route);
    const request = route.request();
    const [project, stageId] = request.url().split('/projects/')[1].split('/stages/');
    const stages = stagesOf(project);
    const stage = stages.find((s) => s.id === stageId);
    if (!stage) return route.fulfill(problem(404, 'Not found'));
    const body = request.postDataJSON() as {
      name?: string;
      archived?: boolean;
      releaseOfRecord?: true;
    };
    if (body.archived && stage.releaseOfRecord) {
      return route.fulfill(
        problem(409, 'Conflict', {
          detail: 'move the release-of-record flag to another stage first',
        }),
      );
    }
    if (body.name !== undefined) stage.name = body.name;
    if (body.archived !== undefined) stage.archived = body.archived;
    if (body.releaseOfRecord) {
      for (const s of stages) s.releaseOfRecord = s === stage;
    }
    return route.fulfill({ json: stageView(project, stage, stages.indexOf(stage)) });
  });

  await page.route(/\/api\/v1\/projects\/[0-9a-f-]+\/stage-order$/, async (route) => {
    record(route);
    const request = route.request();
    const project = request.url().split('/projects/')[1].split('/')[0];
    const stages = stagesOf(project);
    const { stageIds } = request.postDataJSON() as { stageIds: string[] };
    const active = stages.filter((s) => !s.archived);
    const reordered = stageIds.map((sid) => active.find((s) => s.id === sid));
    if (reordered.some((s) => !s) || stageIds.length !== active.length) {
      return route.fulfill(problem(422, 'Unprocessable request'));
    }
    const archived = stages.filter((s) => s.archived);
    stages.splice(0, stages.length, ...(reordered as MockStage[]), ...archived);
    return route.fulfill({
      json: {
        items: stages.filter((s) => !s.archived).map((s, i) => stageView(project, s, i)),
      },
    });
  });

  await page.route(/\/api\/v1\/projects\/[0-9a-f-]+\/services(\?.*)?$/, async (route) => {
    record(route);
    const request = route.request();
    const project = request.url().split('/projects/')[1].split('/')[0];
    if (request.method() === 'POST') {
      const body = request.postDataJSON() as {
        name: string;
        description?: string;
        purl?: string;
        tags?: Record<string, string>;
      };
      if (body.purl?.includes('@')) {
        return route.fulfill(
          problem(422, 'Unprocessable request', {
            errors: [{ pointer: '/purl', message: 'must not carry a version' }],
          }),
        );
      }
      if (state.services.some((s) => s.projectId === project && s.name === body.name)) {
        return route.fulfill(
          problem(409, 'Conflict', {
            detail: 'a service with this name already exists in the project',
          }),
        );
      }
      const made: MockService = {
        id: id('2', ++counter),
        projectId: project,
        name: body.name,
        description: body.description,
        purl: body.purl,
        tags: body.tags ?? {},
        archived: false,
        version: 1,
      };
      state.services.push(made);
      return route.fulfill({
        status: 201,
        headers: { etag: `"${made.version}"` },
        json: serviceView(made),
      });
    }
    const q = new URL(request.url()).searchParams.get('q')?.toLowerCase();
    const items = state.services
      .filter((s) => s.projectId === project && !s.archived)
      .filter((s) => !q || s.name.toLowerCase().includes(q))
      .sort((a, b) => a.name.localeCompare(b.name));
    return route.fulfill({ json: { items: items.map(serviceView) } });
  });

  await page.route(/\/api\/v1\/services\/[0-9a-f-]+$/, async (route) => {
    record(route);
    const request = route.request();
    const service = state.services.find((s) => s.id === request.url().split('/').pop());
    if (!service) return route.fulfill(problem(404, 'Not found'));
    if (request.method() === 'PATCH') {
      if (request.headers()['if-match'] !== `"${service.version}"`) {
        return route.fulfill(problem(412, 'Precondition failed'));
      }
      const patch = request.postDataJSON() as Partial<MockService>;
      if (patch.versionRule?.pattern === '(') {
        return route.fulfill(
          problem(422, 'Unprocessable', {
            errors: [{ pointer: '/versionRule/pattern', message: 'must be a regular expression' }],
          }),
        );
      }
      Object.assign(service, patch, { version: service.version + 1 });
      if (service.versionRule?.format === 'none') delete service.versionRule;
    }
    return route.fulfill({ headers: { etag: `"${service.version}"` }, json: serviceView(service) });
  });

  await page.route(/\/api\/v1\/services\/[0-9a-f-]+\/stage-rules$/, async (route) => {
    record(route);
    const request = route.request();
    const serviceId = request.url().split('/services/')[1].split('/')[0];
    const service = state.services.find((s) => s.id === serviceId);
    if (!service) return route.fulfill(problem(404, 'Not found'));
    const stored = state.rules.get(serviceId) ?? { version: 0, items: new Map() };
    if (request.method() === 'PUT') {
      if (request.headers()['if-match'] !== `"${stored.version}"`) {
        return route.fulfill(problem(412, 'Precondition failed'));
      }
      const { items } = request.postDataJSON() as {
        items: { stageId: string; requirement: 'mandatory' | 'optional' }[];
      };
      stored.version += 1;
      stored.items = new Map(items.map((i) => [i.stageId, i.requirement]));
      state.rules.set(serviceId, stored);
    }
    return route.fulfill({
      headers: { etag: `"${stored.version}"` },
      json: {
        items: stagesOf(service.projectId)
          .filter((s) => !s.archived)
          .map((s) => ({ stageId: s.id, requirement: stored.items.get(s.id) ?? 'optional' })),
      },
    });
  });

  return state;
}
