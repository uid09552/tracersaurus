import { InjectionToken, Provider } from '@angular/core';
import { RUNTIME_CONFIG, RuntimeConfig } from '../runtime-config';
import { AuthService } from '../auth/auth.service';
import { makeClient, toError, type OnUnauthorized } from './api';
import { PICKER_MAX, PageOf, readAll } from './paging';
import type {
  Milestone,
  MilestoneReached,
  Service,
  ServiceVersion,
  Timeline,
  Train,
  TrainPut,
  TrainUpdate,
} from './generated/types.gen';

export type TrainInfo = Train;
export type MilestoneInfo = Milestone;
export type MemberInfo = ServiceVersion;
export type ServiceRef = Service;
export type TrainChange = TrainUpdate;
export type NewTrain = TrainPut & { name: string };
export type NewMilestone = { name: string; kind?: string; plannedDate: string };

/** Release trains, their members and milestones (T4.11). */
export interface TrainsApi {
  trains(
    projectId: string,
    query: { includeArchived: boolean; cursor?: string },
  ): Promise<{ items: TrainInfo[]; nextCursor?: string }>;
  create(projectId: string, body: NewTrain): Promise<TrainInfo>;
  train(id: string): Promise<{ train: TrainInfo; etag: string }>;
  update(id: string, etag: string, body: TrainChange): Promise<TrainInfo>;
  /** The trains of a project that overlap a date range, with milestones and stage windows, in one call. */
  timeline(projectId: string, from: string, to: string, signal?: AbortSignal): Promise<Timeline>;
  members(id: string): Promise<MemberInfo[]>;
  addMember(trainId: string, versionId: string): Promise<void>;
  removeMember(trainId: string, versionId: string): Promise<void>;
  milestones(id: string, signal?: AbortSignal): Promise<MilestoneInfo[]>;
  putMilestone(trainId: string, body: NewMilestone): Promise<MilestoneInfo>;
  deleteMilestone(trainId: string, name: string): Promise<void>;
  reached(trainId: string, name: string, body: MilestoneReached): Promise<MilestoneInfo>;
  services(projectId: string): Promise<ServiceRef[]>;
  versions(serviceId: string): Promise<{ id: string; version: string }[]>;
}
export const TRAINS_API = new InjectionToken<TrainsApi>('TRAINS_API');

/** Names go into the path as they are: the generated client percent-encodes them. Uses the generated client directly, like the other lazy pages (no `sdk.gen` in a lazy page). */
export function createTrainsApi(config: RuntimeConfig, onUnauthorized?: OnUnauthorized): TrainsApi {
  const client = makeClient(config, onUnauthorized);
  const json = { 'Content-Type': 'application/json' };
  const need = <T>(result: { data?: T; error?: unknown; response?: Response }): T => {
    if (result.data === undefined) throw toError(result.error, result.response);
    return result.data;
  };
  const done = (result: { error?: unknown; response?: Response }) => {
    if (!result.response?.ok) throw toError(result.error, result.response);
  };
  return {
    async trains(projectId, { includeArchived, cursor }) {
      return need(
        await client.get<{ 200: { items: TrainInfo[]; nextCursor?: string } }>({
          url: '/projects/{projectId}/trains',
          path: { projectId },
          query: { includeArchived: includeArchived || undefined, cursor, limit: 50 },
        }),
      );
    },
    async create(projectId, { name, ...body }) {
      return need(
        await client.put<{ 201: TrainInfo }>({
          url: '/projects/{projectId}/trains/{name}',
          path: { projectId, name },
          headers: json,
          body,
        }),
      );
    },
    async train(id) {
      const result = await client.get<{ 200: TrainInfo }>({
        url: '/trains/{trainId}',
        path: { trainId: id },
      });
      return { train: need(result), etag: result.response?.headers.get('ETag') ?? '' };
    },
    async update(id, etag, body) {
      return need(
        await client.patch<{ 200: TrainInfo }>({
          url: '/trains/{trainId}',
          path: { trainId: id },
          headers: { ...json, 'If-Match': etag },
          body,
        }),
      );
    },
    async timeline(projectId, from, to, signal) {
      const result = await client.get<{ 200: Timeline }>({
        url: '/timeline',
        query: { projectId, from, to },
        signal,
      });
      return need(result);
    },
    async members(id) {
      const result = await client.get<{ 200: { items: MemberInfo[] } }>({
        url: '/trains/{trainId}/members',
        path: { trainId: id },
      });
      return need(result).items;
    },
    async addMember(trainId, versionId) {
      done(
        await client.put({
          url: '/trains/{trainId}/members/{serviceVersionId}',
          path: { trainId, serviceVersionId: versionId },
        }),
      );
    },
    async removeMember(trainId, versionId) {
      done(
        await client.delete({
          url: '/trains/{trainId}/members/{serviceVersionId}',
          path: { trainId, serviceVersionId: versionId },
        }),
      );
    },
    async milestones(id, signal) {
      const result = await client.get<{ 200: { items: MilestoneInfo[] } }>({
        url: '/trains/{trainId}/milestones',
        path: { trainId: id },
        signal,
      });
      return need(result).items;
    },
    async putMilestone(trainId, { name, ...body }) {
      return need(
        await client.put<{ 200: MilestoneInfo }>({
          url: '/trains/{trainId}/milestones/{name}',
          path: { trainId, name },
          headers: json,
          body,
        }),
      );
    },
    async deleteMilestone(trainId, name) {
      done(
        await client.delete({
          url: '/trains/{trainId}/milestones/{name}',
          path: { trainId, name },
        }),
      );
    },
    async reached(trainId, name, body) {
      return need(
        await client.post<{ 200: MilestoneInfo }>({
          url: '/trains/{trainId}/milestones/{name}/reached',
          path: { trainId, name },
          headers: json,
          body,
        }),
      );
    },
    async services(projectId) {
      return (
        await readAll(
          async (cursor) =>
            need(
              await client.get<{ 200: PageOf<ServiceRef> }>({
                url: '/projects/{projectId}/services',
                path: { projectId },
                query: { cursor, limit: 200, sort: 'name' },
              }),
            ),
          PICKER_MAX,
        )
      ).items;
    },
    async versions(serviceId) {
      const all = await readAll(
        async (cursor) =>
          need(
            await client.get<{ 200: PageOf<ServiceVersion> }>({
              url: '/services/{serviceId}/versions',
              path: { serviceId },
              query: { cursor, limit: 200, sort: '-version' },
            }),
          ),
        PICKER_MAX,
      );
      return all.items.map((v) => ({ id: v.id, version: v.version }));
    },
  };
}

export function provideTrainsApi(): Provider {
  return {
    provide: TRAINS_API,
    useFactory: (config: RuntimeConfig, auth: AuthService) =>
      createTrainsApi(config, () => auth.reauthenticate()),
    deps: [RUNTIME_CONFIG, AuthService],
  };
}
