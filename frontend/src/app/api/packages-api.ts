import { InjectionToken, Provider } from '@angular/core';
import { RUNTIME_CONFIG, RuntimeConfig } from '../runtime-config';
import { AuthService } from '../auth/auth.service';
import { makeClient, toError, type OnUnauthorized } from './api';
import type { DependentPage, Package, PackagePage } from './generated/types.gen';

export type PackageInfo = Package;
export type PackageResult = PackagePage;
export type DependentResult = DependentPage;
export type DependentInfo = DependentPage['items'][number];

export interface PackagesApi {
  /** Packages by name, purl or namespace text. */
  search(q: string, cursor?: string): Promise<PackageResult>;
  /** One package with the ETag that a tag update must send back. */
  get(packageId: string): Promise<{ package: PackageInfo; etag: string }>;
  /** Replaces the tags of a package (`user` only). */
  updateTags(
    packageId: string,
    etag: string,
    tags: Record<string, string>,
  ): Promise<{ package: PackageInfo; etag: string }>;
  /** The service versions that contain the package; `transitive` adds the indirect ones. */
  dependents(
    packageId: string,
    transitive: boolean,
    cursor?: string,
    filter?: DependentFilter,
  ): Promise<DependentResult>;
  /** The stages of a project, for the stage filter. */
  stages(projectId: string): Promise<{ id: string; name: string }[]>;
}

/** Only versions published to the stage: now, or at `asOf` (RFC 3339). */
export interface DependentFilter {
  stageId?: string;
  asOf?: string;
}
export const PACKAGES_API = new InjectionToken<PackagesApi>('PACKAGES_API');

/** Uses the generated client directly, like the other lazy pages (no `sdk.gen` in a lazy page). */
export function createPackagesApi(
  config: RuntimeConfig,
  onUnauthorized?: OnUnauthorized,
): PackagesApi {
  const client = makeClient(config, onUnauthorized);
  return {
    async search(q, cursor) {
      const result = await client.get<{ 200: PackageResult }>({
        url: '/packages',
        query: { q, cursor, limit: 25 },
      });
      if (result.data === undefined) throw toError(result.error, result.response);
      return result.data;
    },
    async get(packageId) {
      const result = await client.get<{ 200: PackageInfo }>({
        url: '/packages/{packageId}',
        path: { packageId },
      });
      if (result.data === undefined) throw toError(result.error, result.response);
      return { package: result.data, etag: result.response?.headers.get('ETag') ?? '' };
    },
    async updateTags(packageId, etag, tags) {
      const result = await client.patch<{ 200: PackageInfo }>({
        url: '/packages/{packageId}',
        path: { packageId },
        headers: { 'Content-Type': 'application/json', 'If-Match': etag },
        body: { tags },
      });
      if (result.data === undefined) throw toError(result.error, result.response);
      return { package: result.data, etag: result.response?.headers.get('ETag') ?? '' };
    },
    async stages(projectId) {
      const result = await client.get<{ 200: { items: { id: string; name: string }[] } }>({
        url: '/projects/{projectId}/stages',
        path: { projectId },
      });
      if (result.data === undefined) throw toError(result.error, result.response);
      return result.data.items;
    },
    async dependents(packageId, transitive, cursor, filter) {
      const result = await client.get<{ 200: DependentResult }>({
        url: '/packages/{packageId}/dependents',
        path: { packageId },
        query: { transitive: transitive || undefined, cursor, limit: 50, ...filter },
      });
      if (result.data === undefined) throw toError(result.error, result.response);
      return result.data;
    },
  };
}

export function providePackagesApi(): Provider {
  return {
    provide: PACKAGES_API,
    useFactory: (config: RuntimeConfig, auth: AuthService) =>
      createPackagesApi(config, () => auth.reauthenticate()),
    deps: [RUNTIME_CONFIG, AuthService],
  };
}
