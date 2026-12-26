import { InjectionToken, Provider } from '@angular/core';
import { createClient, createConfig } from './generated/client';
import {
  createProject,
  getProject,
  getMe,
  listLabels,
  listProjects,
  deleteProject,
  updateProject,
} from './generated/sdk.gen';
import type {
  LabelUsage,
  Me,
  Problem,
  Project,
  ProjectCreate,
  ProjectUpdate,
  Service,
  ServiceCreate,
  ServiceUpdate,
  Stage,
  StageRequirement,
  StageUpdate,
} from './generated/types.gen';
import { RUNTIME_CONFIG, RuntimeConfig } from '../runtime-config';
import { AuthService } from '../auth/auth.service';
import { PICKER_MAX, readAll } from './paging';

export type MeInfo = Me;
export type ProjectInfo = Project;
export type LabelInfo = LabelUsage;
export type StageInfo = Stage;
export type ServiceInfo = Service;
export type Requirement = StageRequirement;
export type StageRuleInfo = { stageId: string; requirement: Requirement };
export type FieldProblem = { pointer: string; message: string };

/** A failed API call. `traceId` comes from the RFC 9457 problem body so support can find the request. */
export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly title: string,
    readonly traceId?: string,
    readonly detail?: string,
    readonly errors: FieldProblem[] = [],
    /** The problem type URI, to tell apart problems with the same status. */
    readonly type?: string,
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

export interface ProjectSearch {
  q?: string;
  labels?: string[];
  sort?: string;
  cursor?: string;
  archived?: boolean;
}

/** The project screens' calls (T2.3). Separate from `Api` so the shell's fakes stay small. */
export interface ProjectsApi {
  search(query: ProjectSearch): Promise<{ items: ProjectInfo[]; nextCursor?: string }>;
  get(id: string): Promise<{ project: ProjectInfo; etag: string }>;
  create(body: ProjectCreate): Promise<ProjectInfo>;
  update(id: string, etag: string, body: ProjectUpdate): Promise<ProjectInfo>;
  labels(): Promise<LabelInfo[]>;
  delete(id: string, etag: string): Promise<void>;
}
export const PROJECTS_API = new InjectionToken<ProjectsApi>('PROJECTS_API');

/** The stage, service and stage-rule calls of the project settings (T3.4). */
export interface SettingsApi {
  project(id: string): Promise<ProjectInfo>;
  stages(projectId: string, signal?: AbortSignal): Promise<StageInfo[]>;
  createStage(projectId: string, name: string): Promise<StageInfo>;
  updateStage(projectId: string, stageId: string, body: StageUpdate): Promise<StageInfo>;
  reorderStages(projectId: string, stageIds: string[]): Promise<void>;
  services(projectId: string): Promise<ServiceInfo[]>;
  createService(projectId: string, body: ServiceCreate): Promise<ServiceInfo>;
  service(id: string): Promise<{ service: ServiceInfo; etag: string }>;
  updateService(id: string, etag: string, body: ServiceUpdate): Promise<ServiceInfo>;
  rules(serviceId: string): Promise<{ items: StageRuleInfo[]; etag: string }>;
  setRules(
    serviceId: string,
    etag: string,
    items: StageRuleInfo[],
  ): Promise<{ items: StageRuleInfo[]; etag: string }>;
}
export const SETTINGS_API = new InjectionToken<SettingsApi>('SETTINGS_API');

export function toError(error: unknown, response: Response | undefined): ApiError {
  const problem = (error ?? {}) as Partial<Problem>;
  return new ApiError(
    response?.status ?? problem.status ?? 0,
    problem.title ?? response?.statusText ?? 'Request failed',
    problem.traceId,
    problem.detail,
    problem.errors ?? [],
    problem.type,
  );
}

/**
 * Sent on every API request. The gateway lets a write of a browser session
 * through only with it (REQ-AUTH-023): another site cannot add a header
 * without a CORS preflight, which the gateway answers only for the UI origin.
 */
export const CSRF_HEADER = { name: 'X-Tracersaurus-CSRF', value: '1' } as const;

/** Called on a 401: the gateway session has ended (REQ-AUTH-024). */
export type OnUnauthorized = () => void;
const ignore: OnUnauthorized = () => undefined;

/**
 * The UI holds no token (ADR 0020): the gateway adds the session's access
 * token. The client sends the session cookie (same origin) and the CSRF header.
 */
export function makeClient(config: RuntimeConfig, onUnauthorized: OnUnauthorized = ignore) {
  const client = createClient(
    createConfig({ baseUrl: `${config.apiBasePath}/v1`, credentials: 'same-origin' }),
  );
  client.interceptors.request.use((request) => {
    request.headers.set(CSRF_HEADER.name, CSRF_HEADER.value);
    return request;
  });
  client.interceptors.response.use((response) => {
    if (response.status === 401) onUnauthorized();
    return response;
  });
  return client;
}

export function createProjectsApi(
  config: RuntimeConfig,
  onUnauthorized?: OnUnauthorized,
): ProjectsApi {
  const client = makeClient(config, onUnauthorized);
  return {
    async search({ q, labels, sort, cursor, archived }) {
      const { data, error, response } = await listProjects({
        client,
        query: {
          q: q || undefined,
          label: labels?.length ? labels : undefined,
          sort: sort as 'name' | undefined,
          cursor,
          archived: archived || undefined,
          limit: 50,
        },
        querySerializer: { array: { explode: true, style: 'form' } },
      });
      if (data === undefined) throw toError(error, response);
      return data;
    },
    async get(id) {
      const { data, error, response } = await getProject({ client, path: { projectId: id } });
      if (data === undefined) throw toError(error, response);
      return { project: data, etag: response?.headers.get('ETag') ?? '' };
    },
    async create(body) {
      const { data, error, response } = await createProject({ client, body });
      if (data === undefined) throw toError(error, response);
      return data;
    },
    async update(id, etag, body) {
      const { data, error, response } = await updateProject({
        client,
        path: { projectId: id },
        headers: { 'If-Match': etag },
        body,
      });
      if (data === undefined) throw toError(error, response);
      return data;
    },
    async delete(id, etag) {
      const { error, response } = await deleteProject({
        client,
        path: { projectId: id },
        headers: { 'If-Match': etag },
      });
      if (!response?.ok) throw toError(error, response);
    },
    async labels() {
      const { data, error, response } = await listLabels({ client, query: { limit: 200 } });
      if (data === undefined) throw toError(error, response);
      return data.items;
    },
  };
}

export function createApi(config: RuntimeConfig, onUnauthorized?: OnUnauthorized): Api {
  const client = makeClient(config, onUnauthorized);
  return {
    async me() {
      const { data, error, response } = await getMe({ client });
      if (data === undefined) throw toError(error, response);
      return data;
    },
    async projects() {
      return (
        await readAll(async (cursor) => {
          const { data, error, response } = await listProjects({
            client,
            query: { cursor, limit: 200 },
          });
          if (data === undefined) throw toError(error, response);
          return data;
        }, PICKER_MAX)
      ).items;
    },
  };
}

export function provideApi(): Provider[] {
  return [
    {
      provide: PROJECTS_API,
      useFactory: (config: RuntimeConfig, auth: AuthService) =>
        createProjectsApi(config, () => auth.reauthenticate()),
      deps: [RUNTIME_CONFIG, AuthService],
    },
    {
      provide: API,
      useFactory: (config: RuntimeConfig, auth: AuthService) =>
        createApi(config, () => auth.reauthenticate()),
      deps: [RUNTIME_CONFIG, AuthService],
    },
  ];
}
