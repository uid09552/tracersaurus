import { InjectionToken, Provider } from '@angular/core';
import { AuthService } from '../auth/auth.service';
import { RUNTIME_CONFIG, RuntimeConfig } from '../runtime-config';
import { makeClient, toError, type OnUnauthorized } from './api';
import type { SchedulePage, ServiceVersionPage, Timeline } from './generated/types.gen';
import { createServicesTableApi } from './services-table-api';

export interface SearchService {
  id: string;
  projectId: string;
  projectName: string;
  name: string;
  latestVersion?: string;
}

export interface SearchTrain {
  id: string;
  projectId: string;
  name: string;
  startDate: string;
  endDate: string;
}

/** What the global search reads once when it opens. Archived entries are left out. */
export interface SearchData {
  projects: { id: string; name: string }[];
  services: SearchService[];
  trains: SearchTrain[];
}

export interface VersionHit {
  id: string;
  projectId: string;
  projectName?: string;
  serviceName: string;
  version: string;
}

export interface VersionTerms {
  /** Services whose newest versions are read. */
  services: string[];
  /** Text to look for in the schedule (service, project, version or stage). */
  q: string;
}

export interface CommandSearchApi {
  load(): Promise<SearchData>;
  versions(terms: VersionTerms): Promise<VersionHit[]>;
}
export const COMMAND_SEARCH_API = new InjectionToken<CommandSearchApi>('COMMAND_SEARCH_API');

const DAY_MS = 86_400_000;
/** Newest versions read per service. */
const VERSIONS_PER_SERVICE = 50;
/** Schedule entries read per search; a version has one entry per stage. */
const SCHEDULE_ENTRIES = 100;

/** 200 days back to 199 ahead: the API allows ranges of at most 400 days. */
function range(): { from: string; to: string } {
  const day = (offset: number) => new Date(Date.now() + offset * DAY_MS).toISOString().slice(0, 10);
  return { from: day(-200), to: day(199) };
}

export function createCommandSearchApi(
  config: RuntimeConfig,
  onUnauthorized?: OnUnauthorized,
): CommandSearchApi {
  const client = makeClient(config, onUnauthorized);
  const services = createServicesTableApi(config, onUnauthorized);

  /** The API has no version search over all services, so the schedule stands in for it. */
  async function scheduled(q: string): Promise<VersionHit[]> {
    const { data, error, response } = await client.get<{ 200: SchedulePage }>({
      url: '/schedule',
      query: { ...range(), q, sort: '-date', limit: SCHEDULE_ENTRIES },
    });
    if (data === undefined) throw toError(error, response);
    return data.items.map((e) => ({
      id: e.serviceVersionId,
      projectId: e.projectId,
      projectName: e.projectName,
      serviceName: e.serviceName,
      version: e.version,
    }));
  }

  async function ofService(serviceId: string): Promise<VersionHit[]> {
    const { data, error, response } = await client.get<{ 200: ServiceVersionPage }>({
      url: '/services/{serviceId}/versions',
      path: { serviceId },
      query: { limit: VERSIONS_PER_SERVICE, sort: '-version' },
    });
    if (data === undefined) throw toError(error, response);
    return data.items.map((v) => ({
      id: v.id,
      projectId: v.projectId,
      serviceName: v.serviceName ?? '',
      version: v.version,
    }));
  }

  return {
    async load() {
      const [table, timeline] = await Promise.all([
        services.load(),
        client.get<{ 200: Timeline }>({ url: '/timeline', query: range() }),
      ]);
      if (timeline.data === undefined) throw toError(timeline.error, timeline.response);
      return {
        projects: table.projects,
        services: table.items.filter((s) => !s.archived),
        trains: timeline.data.items.map((t) => t.train),
      };
    },
    async versions(terms) {
      const found = await Promise.all([scheduled(terms.q), ...terms.services.map(ofService)]);
      return found.flat();
    },
  };
}

export function provideCommandSearchApi(): Provider {
  return {
    provide: COMMAND_SEARCH_API,
    useFactory: (config: RuntimeConfig, auth: AuthService) =>
      createCommandSearchApi(config, () => auth.reauthenticate()),
    deps: [RUNTIME_CONFIG, AuthService],
  };
}
