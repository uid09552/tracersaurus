import { InjectionToken, Provider } from '@angular/core';
import { RUNTIME_CONFIG, RuntimeConfig } from '../runtime-config';
import { AuthService } from '../auth/auth.service';
import { makeClient, toError, type OnUnauthorized } from './api';
import type { DependentPage } from './generated/types.gen';

export type VersionDependentPage = DependentPage;
export type VersionDependent = DependentPage['items'][number];

export interface DependentsApi {
  /** The service versions that depend on this one; `transitive` adds the indirect ones. */
  of(versionId: string, transitive: boolean, cursor?: string): Promise<VersionDependentPage>;
}
export const DEPENDENTS_API = new InjectionToken<DependentsApi>('DEPENDENTS_API');

/** Uses the generated client directly, like the other lazy pages (no `sdk.gen` in a lazy page). */
export function createDependentsApi(
  config: RuntimeConfig,
  onUnauthorized?: OnUnauthorized,
): DependentsApi {
  const client = makeClient(config, onUnauthorized);
  return {
    async of(versionId, transitive, cursor) {
      const result = await client.get<{ 200: VersionDependentPage }>({
        url: '/service-versions/{serviceVersionId}/dependents',
        path: { serviceVersionId: versionId },
        query: { transitive: transitive || undefined, cursor, limit: 50 },
      });
      if (result.data === undefined) throw toError(result.error, result.response);
      return result.data;
    },
  };
}

export function provideDependentsApi(): Provider {
  return {
    provide: DEPENDENTS_API,
    useFactory: (config: RuntimeConfig, auth: AuthService) =>
      createDependentsApi(config, () => auth.reauthenticate()),
    deps: [RUNTIME_CONFIG, AuthService],
  };
}
