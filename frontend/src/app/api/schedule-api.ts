import { InjectionToken, Provider } from '@angular/core';
import { RUNTIME_CONFIG, RuntimeConfig } from '../runtime-config';
import { AuthService } from '../auth/auth.service';
import { makeClient, toError, type OnUnauthorized } from './api';
import type { SchedulePage, ServiceVersion, Timeline, Train } from './generated/types.gen';

export type CalendarTrain = Train;
export type CalendarMember = ServiceVersion;

export type ScheduleResult = SchedulePage;
export type ScheduleEntryInfo = SchedulePage['items'][number];

/** What the schedule table sends: the filters of the page, mapped one to one to API parameters. */
export interface ScheduleQuery {
  from: string;
  to: string;
  q?: string;
  state?: string;
  late?: boolean;
  includeArchived: boolean;
  sort: string;
  cursor?: string;
  /** Entries per page, 1 to 200; 50 when omitted. */
  limit?: number;
}

export type TimelineResult = Timeline;

export interface ScheduleApi {
  search(query: ScheduleQuery): Promise<ScheduleResult>;
  /** Trains of the tenant that overlap the range, with their milestones (the calendar shows the milestones). */
  timeline(from: string, to: string, includeArchived: boolean): Promise<TimelineResult>;
  train(id: string): Promise<CalendarTrain>;
  /** The service versions in a train, with their stage status. */
  members(trainId: string): Promise<CalendarMember[]>;
}
export const SCHEDULE_API = new InjectionToken<ScheduleApi>('SCHEDULE_API');

/** Uses the generated client directly, like the other lazy pages (no `sdk.gen` in a lazy page). */
export function createScheduleApi(
  config: RuntimeConfig,
  onUnauthorized?: OnUnauthorized,
): ScheduleApi {
  const client = makeClient(config, onUnauthorized);
  return {
    async search(query) {
      const result = await client.get<{ 200: ScheduleResult }>({
        url: '/schedule',
        query: {
          from: query.from,
          to: query.to,
          q: query.q || undefined,
          state: query.state || undefined,
          late: query.late,
          includeArchived: query.includeArchived || undefined,
          sort: query.sort,
          cursor: query.cursor,
          limit: query.limit ?? 50,
        },
      });
      if (result.data === undefined) throw toError(result.error, result.response);
      return result.data;
    },
    async timeline(from, to, includeArchived) {
      const result = await client.get<{ 200: TimelineResult }>({
        url: '/timeline',
        query: { from, to, includeArchived: includeArchived || undefined },
      });
      if (result.data === undefined) throw toError(result.error, result.response);
      return result.data;
    },
    async train(id) {
      const result = await client.get<{ 200: CalendarTrain }>({
        url: '/trains/{trainId}',
        path: { trainId: id },
      });
      if (result.data === undefined) throw toError(result.error, result.response);
      return result.data;
    },
    async members(trainId) {
      const result = await client.get<{ 200: { items: CalendarMember[] } }>({
        url: '/trains/{trainId}/members',
        path: { trainId },
      });
      if (result.data === undefined) throw toError(result.error, result.response);
      return result.data.items;
    },
  };
}

export function provideScheduleApi(): Provider {
  return {
    provide: SCHEDULE_API,
    useFactory: (config: RuntimeConfig, auth: AuthService) =>
      createScheduleApi(config, () => auth.reauthenticate()),
    deps: [RUNTIME_CONFIG, AuthService],
  };
}
