import { InjectionToken, Provider } from '@angular/core';
import { RUNTIME_CONFIG, RuntimeConfig } from '../runtime-config';
import { AuthService } from '../auth/auth.service';
import { makeClient, toError, type OnUnauthorized } from './api';
import type {
  Service,
  ServiceVersion,
  ServiceVersionUpdate,
  Stage,
  StageEvent,
  StageEventCreate,
  StagingBoard,
} from './generated/types.gen';

export type VersionInfo = ServiceVersion;
export type EventRecord = StageEvent;
export type NewEvent = StageEventCreate;
export type VersionChange = ServiceVersionUpdate;
export type BoardInfo = StagingBoard;
export interface BoardQuery {
  includeArchived: boolean;
  /** The time whose state is shown; none for the current board. A cursor belongs to one. */
  asOf?: string;
  cursor?: string;
}

/** Versions, their stage history and the staging board (T4.6). */
export interface VersionsApi {
  service(serviceId: string): Promise<Service>;
  stages(projectId: string): Promise<Stage[]>;
  versions(
    serviceId: string,
    query: { includeArchived: boolean; cursor?: string },
  ): Promise<{ items: VersionInfo[]; nextCursor?: string }>;
  version(id: string): Promise<{ version: VersionInfo; etag: string }>;
  update(id: string, etag: string, body: VersionChange): Promise<VersionInfo>;
  /** Creates the version if it is new. An existing one is left as it is (`created: false`). */
  create(serviceId: string, version: string): Promise<{ id: string; created: boolean }>;
  events(id: string): Promise<EventRecord[]>;
  record(id: string, key: string, body: NewEvent): Promise<EventRecord>;
  board(projectId: string, query: BoardQuery): Promise<BoardInfo>;
}
export const VERSIONS_API = new InjectionToken<VersionsApi>('VERSIONS_API');

/** Uses the generated client directly, like the settings calls: no `sdk.gen` in a lazy page. */
export function createVersionsApi(
  config: RuntimeConfig,
  onUnauthorized?: OnUnauthorized,
): VersionsApi {
  const client = makeClient(config, onUnauthorized);
  const json = { 'Content-Type': 'application/json' };
  const need = <T>(result: { data?: T; error?: unknown; response?: Response }): T => {
    if (result.data === undefined) throw toError(result.error, result.response);
    return result.data;
  };
  return {
    async service(serviceId) {
      return need(
        await client.get<{ 200: Service }>({ url: '/services/{serviceId}', path: { serviceId } }),
      );
    },
    async stages(projectId) {
      const result = await client.get<{ 200: { items: Stage[] } }>({
        url: '/projects/{projectId}/stages',
        path: { projectId },
      });
      return need(result).items;
    },
    async versions(serviceId, { includeArchived, cursor }) {
      return need(
        await client.get<{ 200: { items: VersionInfo[]; nextCursor?: string } }>({
          url: '/services/{serviceId}/versions',
          path: { serviceId },
          query: { includeArchived, cursor, limit: 50, sort: '-version' },
        }),
      );
    },
    async version(id) {
      const result = await client.get<{ 200: VersionInfo }>({
        url: '/service-versions/{serviceVersionId}',
        path: { serviceVersionId: id },
      });
      return { version: need(result), etag: result.response?.headers.get('ETag') ?? '' };
    },
    async create(serviceId, version) {
      // The empty body matters: this PUT also updates, and only the fields sent are changed.
      const result = await client.put<{ 200: VersionInfo; 201: VersionInfo }>({
        url: '/services/{serviceId}/versions/{version}',
        path: { serviceId, version },
        headers: json,
        body: {},
      });
      return { id: need(result).id, created: result.response?.status === 201 };
    },
    async update(id, etag, body) {
      return need(
        await client.patch<{ 200: VersionInfo }>({
          url: '/service-versions/{serviceVersionId}',
          path: { serviceVersionId: id },
          headers: { ...json, 'If-Match': etag },
          body,
        }),
      );
    },
    async events(id) {
      const result = await client.get<{ 200: { items: EventRecord[] } }>({
        url: '/service-versions/{serviceVersionId}/stage-events',
        path: { serviceVersionId: id },
        query: { limit: 200 },
      });
      return need(result).items;
    },
    async record(id, key, body) {
      return need(
        await client.post<{ 201: EventRecord }>({
          url: '/service-versions/{serviceVersionId}/stage-events',
          path: { serviceVersionId: id },
          headers: { ...json, 'Idempotency-Key': key },
          body,
        }),
      );
    },
    async board(projectId, { includeArchived, asOf, cursor }) {
      return need(
        await client.get<{ 200: BoardInfo }>({
          url: '/projects/{projectId}/staging',
          path: { projectId },
          query: { includeArchived, asOf, cursor, limit: 100 },
        }),
      );
    },
  };
}

export function provideVersionsApi(): Provider {
  return {
    provide: VERSIONS_API,
    useFactory: (config: RuntimeConfig, auth: AuthService) =>
      createVersionsApi(config, () => auth.reauthenticate()),
    deps: [RUNTIME_CONFIG, AuthService],
  };
}
