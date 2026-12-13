import { InjectionToken, Provider } from '@angular/core';
import { createClient, createConfig } from './generated/client';
import { getMe, listProjects } from './generated/sdk.gen';
import type { Me, Problem, Project } from './generated/types.gen';
import { RUNTIME_CONFIG, RuntimeConfig } from '../runtime-config';
import { AuthService } from '../auth/auth.service';

export type MeInfo = Me;
export type ProjectInfo = Project;

/** A failed API call. `traceId` comes from the RFC 9457 problem body so support can find the request. */
export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly title: string,
    readonly traceId?: string,
  ) {
    super(`${status} ${title}`);
  }
}

/** What the UI needs from the API so far. Screens add calls here, from the generated SDK. */
export interface Api {
  me(): Promise<MeInfo>;
  projects(): Promise<ProjectInfo[]>;
}
export const API = new InjectionToken<Api>('API');

function toError(error: unknown, response: Response | undefined): ApiError {
  const problem = (error ?? {}) as Partial<Problem>;
  return new ApiError(
    response?.status ?? problem.status ?? 0,
    problem.title ?? response?.statusText ?? 'Request failed',
    problem.traceId,
  );
}

export function createApi(config: RuntimeConfig, token: () => string | undefined): Api {
  const client = createClient(createConfig({ baseUrl: `${config.apiBasePath}/v1` }));
  client.interceptors.request.use((request) => {
    const value = token();
    if (value) request.headers.set('Authorization', `Bearer ${value}`);
    return request;
  });
  return {
    async me() {
      const { data, error, response } = await getMe({ client });
      if (data === undefined) throw toError(error, response);
      return data;
    },
    async projects() {
      const { data, error, response } = await listProjects({ client, query: { limit: 200 } });
      if (data === undefined) throw toError(error, response);
      return data.items;
    },
  };
}

export function provideApi(): Provider {
  return {
    provide: API,
    useFactory: (config: RuntimeConfig, auth: AuthService) =>
      createApi(config, () => auth.accessToken()),
    deps: [RUNTIME_CONFIG, AuthService],
  };
}
