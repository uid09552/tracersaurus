import { InjectionToken, Provider } from '@angular/core';
import { RUNTIME_CONFIG, RuntimeConfig } from '../runtime-config';
import { AuthService } from '../auth/auth.service';
import { makeClient, toError } from './api';
import type { ProjectPage, ServicePage } from './generated/types.gen';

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
}
export const SERVICES_TABLE_API = new InjectionToken<ServicesTableApi>('SERVICES_TABLE_API');

/** Projects read at most (four pages of 50 at the API's page size). */
const MAX_PROJECTS = 200;
/** Projects asked for services at the same time. */
const PARALLEL = 5;

/** Uses the generated client directly, like the other lazy pages (no `sdk.gen` in a lazy page). */
export function createServicesTableApi(
  config: RuntimeConfig,
  token: () => string | undefined,
): ServicesTableApi {
  const client = makeClient(config, token);
  return {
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
            const result = await client.get<{ 200: ServicePage }>({
              url: '/projects/{projectId}/services',
              path: { projectId: project.id },
              query: { limit: 200 },
            });
            if (result.data === undefined) throw toError(result.error, result.response);
            if (result.data.nextCursor) cut = true;
            return result.data.items.map((s) => ({ ...s, projectName: project.name }));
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
      createServicesTableApi(config, () => auth.accessToken()),
    deps: [RUNTIME_CONFIG, AuthService],
  };
}
