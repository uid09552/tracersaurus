import { InjectionToken, Provider } from '@angular/core';
import { AuthService } from '../auth/auth.service';
import { RUNTIME_CONFIG, RuntimeConfig } from '../runtime-config';
import { ApiError, makeClient, toError, type OnUnauthorized } from './api';
import type { SprintSchedule, SprintScheduleChange } from './generated/types.gen';

export interface SprintApi {
  get(project: string, signal?: AbortSignal): Promise<{ schedule: SprintSchedule; etag: string }>;
  change(
    project: string,
    etag: string,
    body: SprintScheduleChange,
  ): Promise<{ schedule: SprintSchedule; etag: string }>;
}

export const SPRINT_API = new InjectionToken<SprintApi>('SPRINT_API');

export function createSprintApi(config: RuntimeConfig, onUnauthorized?: OnUnauthorized): SprintApi {
  const client = makeClient(config, onUnauthorized);
  const result = (response: { data?: SprintSchedule; error?: unknown; response?: Response }) => {
    if (response.data === undefined) throw toError(response.error, response.response);
    const etag = response.response?.headers.get('ETag');
    if (!etag) throw new ApiError(0, 'Sprint schedule response is missing its ETag');
    return { schedule: response.data, etag };
  };
  return {
    async get(project, signal) {
      return result(
        await client.get<{ 200: SprintSchedule }>({
          url: '/projects/{projectId}/sprint-schedule',
          path: { projectId: project },
          signal,
        }),
      );
    },
    async change(project, etag, body) {
      return result(
        await client.put<{ 200: SprintSchedule }>({
          url: '/projects/{projectId}/sprint-schedule',
          path: { projectId: project },
          headers: { 'Content-Type': 'application/json', 'If-Match': etag },
          body,
        }),
      );
    },
  };
}

export function provideSprintApi(): Provider {
  return {
    provide: SPRINT_API,
    useFactory: (config: RuntimeConfig, auth: AuthService) =>
      createSprintApi(config, () => auth.reauthenticate()),
    deps: [RUNTIME_CONFIG, AuthService],
  };
}
