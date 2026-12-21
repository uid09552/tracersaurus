import { InjectionToken, Provider } from '@angular/core';
import { RUNTIME_CONFIG, RuntimeConfig } from '../runtime-config';
import { AuthService } from '../auth/auth.service';
import { makeClient, toError, type OnUnauthorized } from './api';
import type { Dependency, DependencyPage, Sbom, ServiceVersion } from './generated/types.gen';

export type DependencyInfo = Dependency;
export type VersionInfo = ServiceVersion;
export type SbomInfo = Sbom;

/** The direct dependencies of a service version, for the dashboard's tree (REQ-DSH-009, REQ-DSH-010). */
export interface DependenciesApi {
  /** Without `parentPackageId`: the dependencies of the version. With it: the children of that package node. */
  list(versionId: string, parentPackageId?: string): Promise<DependencyInfo[]>;
  /** One service version, with its stage status: a dependency row of the dashboard needs its own bars. */
  version(versionId: string): Promise<VersionInfo>;
  /** One SBOM revision, for the summary in the details panel (REQ-DSH-028). */
  sbom(sbomId: string): Promise<SbomInfo>;
  /** Links a package by its package URL (with version) to the service version. */
  add(versionId: string, purl: string): Promise<void>;
  /** Removes a dependency that was linked by hand. */
  remove(versionId: string, dependencyId: string): Promise<void>;
}
export const DEPENDENCIES_API = new InjectionToken<DependenciesApi>('DEPENDENCIES_API');

const PAGE = 100;
const MAX_PAGES = 10;

/** Uses the generated client directly, like the other lazy pages (no `sdk.gen` in a lazy page). */
export function createDependenciesApi(
  config: RuntimeConfig,
  onUnauthorized?: OnUnauthorized,
): DependenciesApi {
  const client = makeClient(config, onUnauthorized);
  return {
    async add(versionId, purl) {
      const { error, response } = await client.post({
        url: '/service-versions/{serviceVersionId}/dependencies',
        path: { serviceVersionId: versionId },
        headers: { 'Content-Type': 'application/json' },
        body: { target: { kind: 'package', purl } },
      });
      if (!response?.ok) throw toError(error, response);
    },
    async remove(versionId, dependencyId) {
      const { error, response } = await client.delete({
        url: '/service-versions/{serviceVersionId}/dependencies/{dependencyId}',
        path: { serviceVersionId: versionId, dependencyId },
      });
      if (!response?.ok) throw toError(error, response);
    },
    async sbom(sbomId) {
      const result = await client.get<{ 200: SbomInfo }>({
        url: '/sboms/{sbomId}',
        path: { sbomId },
      });
      if (result.data === undefined) throw toError(result.error, result.response);
      return result.data;
    },
    async version(versionId) {
      const result = await client.get<{ 200: VersionInfo }>({
        url: '/service-versions/{serviceVersionId}',
        path: { serviceVersionId: versionId },
      });
      if (result.data === undefined) throw toError(result.error, result.response);
      return result.data;
    },
    async list(versionId, parentPackageId) {
      const items: DependencyInfo[] = [];
      let cursor: string | undefined;
      for (let page = 0; page < MAX_PAGES; page++) {
        const result = await client.get<{ 200: DependencyPage }>({
          url: '/service-versions/{serviceVersionId}/dependencies',
          path: { serviceVersionId: versionId },
          query: { parentPackageId, cursor, limit: PAGE },
        });
        if (result.data === undefined) throw toError(result.error, result.response);
        items.push(...result.data.items);
        cursor = result.data.nextCursor;
        if (!cursor) break;
      }
      return items;
    },
  };
}

export function provideDependenciesApi(): Provider {
  return {
    provide: DEPENDENCIES_API,
    useFactory: (config: RuntimeConfig, auth: AuthService) =>
      createDependenciesApi(config, () => auth.reauthenticate()),
    deps: [RUNTIME_CONFIG, AuthService],
  };
}
