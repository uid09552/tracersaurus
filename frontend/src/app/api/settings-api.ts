import { Provider } from '@angular/core';
import { RUNTIME_CONFIG, RuntimeConfig } from '../runtime-config';
import { AuthService } from '../auth/auth.service';
import { SETTINGS_API, SettingsApi, makeClient, toError, type OnUnauthorized } from './api';
import { PICKER_MAX, PageOf, readAll } from './paging';
import type { Project, Service, Stage, StageRules } from './generated/types.gen';

/**
 * The settings calls live in their own file and use the generated client
 * directly: a function of `sdk.gen` that a lazy page uses would be bundled into
 * the first bundle (budget 1 MB), because that module is shared.
 */
export function createSettingsApi(
  config: RuntimeConfig,
  onUnauthorized?: OnUnauthorized,
): SettingsApi {
  const client = makeClient(config, onUnauthorized);
  const json = { 'Content-Type': 'application/json' };
  const need = <T>(result: { data?: T; error?: unknown; response?: Response }): T => {
    if (result.data === undefined) throw toError(result.error, result.response);
    return result.data;
  };
  const etagOf = (result: { response?: Response }) => result.response?.headers.get('ETag') ?? '';
  return {
    async project(id) {
      return need(
        await client.get<{ 200: Project }>({
          url: '/projects/{projectId}',
          path: { projectId: id },
        }),
      );
    },
    async stages(projectId, signal) {
      const result = await client.get<{ 200: { items: Stage[] } }>({
        url: '/projects/{projectId}/stages',
        path: { projectId },
        signal,
      });
      return need(result).items;
    },
    async createStage(projectId, name) {
      return need(
        await client.post<{ 201: Stage }>({
          url: '/projects/{projectId}/stages',
          path: { projectId },
          headers: json,
          body: { name },
        }),
      );
    },
    async updateStage(projectId, stageId, body) {
      return need(
        await client.patch<{ 200: Stage }>({
          url: '/projects/{projectId}/stages/{stageId}',
          path: { projectId, stageId },
          headers: json,
          body,
        }),
      );
    },
    async reorderStages(projectId, stageIds) {
      const { error, response } = await client.put({
        url: '/projects/{projectId}/stage-order',
        path: { projectId },
        headers: json,
        body: { stageIds },
      });
      if (!response?.ok) throw toError(error, response);
    },
    async services(projectId) {
      return (
        await readAll(
          async (cursor) =>
            need(
              await client.get<{ 200: PageOf<Service> }>({
                url: '/projects/{projectId}/services',
                path: { projectId },
                query: { cursor, limit: 200, sort: 'name' },
              }),
            ),
          PICKER_MAX,
        )
      ).items;
    },
    async createService(projectId, body) {
      return need(
        await client.post<{ 201: Service }>({
          url: '/projects/{projectId}/services',
          path: { projectId },
          headers: json,
          body,
        }),
      );
    },
    async service(id) {
      const result = await client.get<{ 200: Service }>({
        url: '/services/{serviceId}',
        path: { serviceId: id },
      });
      return { service: need(result), etag: etagOf(result) };
    },
    async updateService(id, etag, body) {
      return need(
        await client.patch<{ 200: Service }>({
          url: '/services/{serviceId}',
          path: { serviceId: id },
          headers: { ...json, 'If-Match': etag },
          body,
        }),
      );
    },
    async rules(serviceId) {
      const result = await client.get<{ 200: StageRules }>({
        url: '/services/{serviceId}/stage-rules',
        path: { serviceId },
      });
      return { items: need(result).items, etag: etagOf(result) };
    },
    async setRules(serviceId, etag, items) {
      const result = await client.put<{ 200: StageRules }>({
        url: '/services/{serviceId}/stage-rules',
        path: { serviceId },
        headers: { ...json, 'If-Match': etag },
        body: { items },
      });
      return { items: need(result).items, etag: etagOf(result) };
    },
  };
}

export function provideSettingsApi(): Provider {
  return {
    provide: SETTINGS_API,
    useFactory: (config: RuntimeConfig, auth: AuthService) =>
      createSettingsApi(config, () => auth.reauthenticate()),
    deps: [RUNTIME_CONFIG, AuthService],
  };
}
