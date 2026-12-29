import { InjectionToken, Provider } from '@angular/core';
import { RUNTIME_CONFIG, RuntimeConfig } from '../runtime-config';
import { AuthService } from '../auth/auth.service';
import { makeClient, toError, type OnUnauthorized } from './api';
import type { ReleaseDetail, ReleasePage, ReleaseStatus } from './generated/types.gen';

export type ReleaseSort = 'date' | '-date' | 'serviceName' | '-serviceName';

export interface ReleaseQuery {
  from: string;
  to: string;
  projectId?: string;
  stageId?: string;
  status?: ReleaseStatus;
  q?: string;
  sort: ReleaseSort;
  cursor?: string;
}

/** The releases overview (REQ-REL-001, 004). */
export interface ReleasesApi {
  list(query: ReleaseQuery): Promise<ReleasePage>;
  get(serviceVersionId: string): Promise<ReleaseDetail>;
}
export const RELEASES_API = new InjectionToken<ReleasesApi>('RELEASES_API');

/** Uses the generated client directly, like the other lazy pages (no `sdk.gen` in a lazy page). */
export function createReleasesApi(
  config: RuntimeConfig,
  onUnauthorized?: OnUnauthorized,
): ReleasesApi {
  const client = makeClient(config, onUnauthorized);
  return {
    async list(query) {
      const result = await client.get<{ 200: ReleasePage }>({
        url: '/releases',
        query: { ...query },
      });
      if (result.data === undefined) throw toError(result.error, result.response);
      return result.data;
    },
    async get(serviceVersionId) {
      const result = await client.get<{ 200: ReleaseDetail }>({
        url: '/releases/{serviceVersionId}',
        path: { serviceVersionId },
      });
      if (result.data === undefined) throw toError(result.error, result.response);
      return result.data;
    },
  };
}

export function provideReleasesApi(): Provider {
  return {
    provide: RELEASES_API,
    useFactory: (config: RuntimeConfig, auth: AuthService) =>
      createReleasesApi(config, () => auth.reauthenticate()),
    deps: [RUNTIME_CONFIG, AuthService],
  };
}
