import { InjectionToken, Provider } from '@angular/core';
import { RUNTIME_CONFIG, RuntimeConfig } from '../runtime-config';
import { AuthService } from '../auth/auth.service';
import { makeClient, toError, type OnUnauthorized } from './api';
import { readAll } from './paging';
import type {
  Webhook,
  WebhookCreate,
  WebhookCreated,
  WebhookDeliveryPage,
  WebhookPage,
  WebhookUpdate,
} from './generated/types.gen';

/** The webhooks of a project (REQ-WHK-010). The server decides what is allowed. */
export interface WebhooksApi {
  list(projectId: string): Promise<Webhook[]>;
  get(id: string): Promise<{ webhook: Webhook; etag: string }>;
  create(projectId: string, body: WebhookCreate): Promise<WebhookCreated>;
  update(id: string, etag: string, body: WebhookUpdate): Promise<Webhook>;
  delete(id: string): Promise<void>;
  deliveries(id: string, limit: number, cursor?: string): Promise<WebhookDeliveryPage>;
}
export const WEBHOOKS_API = new InjectionToken<WebhooksApi>('WEBHOOKS_API');

/** Uses the generated client directly, not `sdk.gen` (see settings-api). */
export function createWebhooksApi(
  config: RuntimeConfig,
  onUnauthorized?: OnUnauthorized,
): WebhooksApi {
  const client = makeClient(config, onUnauthorized);
  const json = { 'Content-Type': 'application/json' };
  const need = <T>(result: { data?: T; error?: unknown; response?: Response }): T => {
    if (result.data === undefined) throw toError(result.error, result.response);
    return result.data;
  };
  return {
    async list(projectId) {
      return (
        await readAll(
          async (cursor) =>
            need(
              await client.get<{ 200: WebhookPage }>({
                url: '/projects/{projectId}/webhooks',
                path: { projectId },
                query: { cursor, limit: 200 },
              }),
            ),
          // A project has at most 5.
          200,
        )
      ).items;
    },
    async get(id) {
      const result = await client.get<{ 200: Webhook }>({
        url: '/webhooks/{webhookId}',
        path: { webhookId: id },
      });
      return { webhook: need(result), etag: result.response?.headers.get('ETag') ?? '' };
    },
    async create(projectId, body) {
      return need(
        await client.post<{ 201: WebhookCreated }>({
          url: '/projects/{projectId}/webhooks',
          path: { projectId },
          headers: json,
          body,
        }),
      );
    },
    async update(id, etag, body) {
      return need(
        await client.patch<{ 200: Webhook }>({
          url: '/webhooks/{webhookId}',
          path: { webhookId: id },
          headers: { ...json, 'If-Match': etag },
          body,
        }),
      );
    },
    async delete(id) {
      const { error, response } = await client.delete({
        url: '/webhooks/{webhookId}',
        path: { webhookId: id },
      });
      if (!response?.ok) throw toError(error, response);
    },
    async deliveries(id, limit, cursor) {
      return need(
        await client.get<{ 200: WebhookDeliveryPage }>({
          url: '/webhooks/{webhookId}/deliveries',
          path: { webhookId: id },
          query: { limit, ...(cursor ? { cursor } : {}) },
        }),
      );
    },
  };
}

export function provideWebhooksApi(): Provider {
  return {
    provide: WEBHOOKS_API,
    useFactory: (config: RuntimeConfig, auth: AuthService) =>
      createWebhooksApi(config, () => auth.reauthenticate()),
    deps: [RUNTIME_CONFIG, AuthService],
  };
}
