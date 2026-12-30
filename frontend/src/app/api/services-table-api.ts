import { InjectionToken, Provider } from '@angular/core';
import { RUNTIME_CONFIG, RuntimeConfig } from '../runtime-config';
import { AuthService } from '../auth/auth.service';
import { makeClient, toError, type OnUnauthorized } from './api';
import { readAll } from './paging';
import type { ProjectPage, ServicePage, StagingBoard } from './generated/types.gen';
import { inStages } from '../pages/services/services.logic';

/** One service with the name of its project, as the services table shows it. */
export type ServiceEntry = ServicePage['items'][number] & { projectName: string };

export interface ServicesTableResult {
  items: ServiceEntry[];
  projects: { id: string; name: string }[];
  /** More projects or services exist than were read. */
  cut: boolean;
}

export interface ServicesTableApi {
  /** The services of every project of the tenant. */
  load(): Promise<ServicesTableResult>;
  create(projectId: string, body: { name: string; description?: string }): Promise<void>;
  setArchived(serviceId: string, archived: boolean): Promise<void>;
  /** Which version of each service is in which stage, per service ID. */
  stages(projectId: string): Promise<Record<string, string>>;
}
export const SERVICES_TABLE_API = new InjectionToken<ServicesTableApi>('SERVICES_TABLE_API');

/** Projects read at most. */
const MAX_PROJECTS = 200;
/** Services read per project at most (a project holds up to 1000, with headroom). */
const MAX_SERVICES = 2000;
/** Projects asked for services at the same time. */
const PARALLEL = 5;

/** Uses the generated client directly, like the other lazy pages (no `sdk.gen` in a lazy page). */
export function createServicesTableApi(
  config: RuntimeConfig,
  onUnauthorized?: OnUnauthorized,
): ServicesTableApi {
  const client = makeClient(config, onUnauthorized);
  return {
    async stages(projectId) {
      const found: Record<string, string> = {};
      let cursor: string | undefined;
      do {
        const result = await client.get<{ 200: StagingBoard }>({
          url: '/projects/{projectId}/staging',
          path: { projectId },
          query: { cursor, limit: 100 },
        });
        if (result.data === undefined) throw toError(result.error, result.response);
        Object.assign(found, inStages(result.data));
        cursor = result.data.nextCursor;
      } while (cursor);
      return found;
    },
    async create(projectId, body) {
      const { error, response } = await client.post({
        url: '/projects/{projectId}/services',
        path: { projectId },
        headers: { 'Content-Type': 'application/json' },
        body,
      });
      if (!response?.ok) throw toError(error, response);
    },
    async setArchived(serviceId, archived) {
      const read = await client.get({ url: '/services/{serviceId}', path: { serviceId } });
      if (!read.response?.ok) throw toError(read.error, read.response);
      const { error, response } = await client.patch({
        url: '/services/{serviceId}',
        path: { serviceId },
        headers: {
          'Content-Type': 'application/json',
          'If-Match': read.response.headers.get('ETag') ?? '',
        },
        body: { archived },
      });
      if (!response?.ok) throw toError(error, response);
    },
    async load() {
      const projects: ProjectPage['items'] = [];
      let cursor: string | undefined;
      let cut = false;
      do {
        const result = await client.get<{ 200: ProjectPage }>({
          url: '/projects',
          query: { cursor, limit: 100, sort: 'name' },
        });
        if (result.data === undefined) throw toError(result.error, result.response);
        projects.push(...result.data.items);
        cursor = result.data.nextCursor;
        if (projects.length >= MAX_PROJECTS) {
          cut = Boolean(cursor);
          break;
        }
      } while (cursor);

      const items: ServiceEntry[] = [];
      for (let at = 0; at < projects.length; at += PARALLEL) {
        const pages = await Promise.all(
          projects.slice(at, at + PARALLEL).map(async (project) => {
            const all = await readAll(async (cursor) => {
              const result = await client.get<{ 200: ServicePage }>({
                url: '/projects/{projectId}/services',
                path: { projectId: project.id },
                query: { cursor, limit: 200, sort: 'name' },
              });
              if (result.data === undefined) throw toError(result.error, result.response);
              return result.data;
            }, MAX_SERVICES);
            if (all.cut) cut = true;
            return all.items.map((s) => ({ ...s, projectName: project.name }));
          }),
        );
        items.push(...pages.flat());
      }
      return { items, projects: projects.map((p) => ({ id: p.id, name: p.name })), cut };
    },
  };
}

export function provideServicesTableApi(): Provider {
  return {
    provide: SERVICES_TABLE_API,
    useFactory: (config: RuntimeConfig, auth: AuthService) =>
      createServicesTableApi(config, () => auth.reauthenticate()),
    deps: [RUNTIME_CONFIG, AuthService],
  };
}
