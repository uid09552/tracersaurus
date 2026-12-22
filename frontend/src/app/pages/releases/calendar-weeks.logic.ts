/** Pure rules of the calendar's week rows: bars, bands, the day's tree and the heights. */
import type { SprintSchedule } from '../../api/generated/types.gen';
import { type SprintBand, sprintBands } from '../../shared/sprints';
import type { TrainLike } from './release-view.logic';

const DAY = 86_400_000;
const parse = (iso: string) => Date.parse(`${iso}T00:00:00Z`);
const daysFrom = (from: string, to: string) => Math.round((parse(to) - parse(from)) / DAY);

/** The ISO 8601 week number of the week that starts on `monday`. */
export function isoWeek(monday: string): number {
  // The Thursday decides which year the week belongs to.
  const thursday = parse(monday) + 3 * DAY;
  const year = new Date(thursday).getUTCFullYear();
  return 1 + Math.floor((thursday - Date.UTC(year, 0, 1)) / (7 * DAY));
}

/** A part of a lane: a train on some days, or the gap before, between or after trains. */
export interface Segment<T> {
  train?: T;
  days: number;
  starts?: boolean;
  ends?: boolean;
}

/** The trains of one week as bars in at most `max` lanes; `hidden` counts the ones without a lane. */
export function weekLanes<T extends TrainLike>(
  trains: T[],
  from: string,
  to: string,
  max: number,
): { lanes: Segment<T>[][]; hidden: number } {
  const lanes: { next: number; segments: Segment<T>[] }[] = [];
  let hidden = 0;
  const inWeek = trains
    .filter((t) => t.startDate <= to && t.endDate >= from)
    .sort((a, b) => a.startDate.localeCompare(b.startDate) || a.name.localeCompare(b.name));
  for (const train of inWeek) {
    const first = Math.max(0, daysFrom(from, train.startDate));
    const last = Math.min(6, daysFrom(from, train.endDate));
    let lane = lanes.find((l) => l.next <= first);
    if (!lane) {
      if (lanes.length >= max) {
        hidden += 1;
        continue;
      }
      lane = { next: 0, segments: [] };
      lanes.push(lane);
    }
    if (first > lane.next) lane.segments.push({ days: first - lane.next });
    lane.segments.push({
      train,
      days: last - first + 1,
      starts: train.startDate >= from,
      ends: train.endDate <= to,
    });
    lane.next = last + 1;
  }
  for (const lane of lanes) if (lane.next < 7) lane.segments.push({ days: 7 - lane.next });
  return { lanes: lanes.map((l) => l.segments), hidden };
}

export interface SprintRow {
  projects: string[];
  bands: SprintBand[];
}

/** The sprints of one week. Projects with the same sprints share a row. */
export function weekSprints(
  schedules: { project: string; schedule: SprintSchedule }[],
  from: string,
  to: string,
  max: number,
): SprintRow[] {
  const rows = new Map<string, SprintRow>();
  for (const { project, schedule } of schedules) {
    const bands = sprintBands(schedule, from, to);
    if (bands.every((b) => b.number === undefined)) continue;
    const key = JSON.stringify(bands);
    const row = rows.get(key);
    if (row) row.projects.push(project);
    else rows.set(key, { projects: [project], bands });
  }
  return [...rows.values()].slice(0, max);
}

export interface TreeEntry {
  projectId: string;
  projectName: string;
  serviceId: string;
  serviceName: string;
  serviceVersionId: string;
  version: string;
  stageName: string;
}

export interface TreeVersion<T> {
  id: string;
  version: string;
  stages: T[];
}

export interface TreeProject<T> {
  id: string;
  name: string;
  services: { id: string; name: string; versions: TreeVersion<T>[] }[];
}

/** The entries of a day as a tree: project, service, version, and the stages of the version. */
export function dayTree<T extends TreeEntry>(entries: T[]): TreeProject<T>[] {
  const projects = new Map<string, TreeProject<T>>();
  for (const e of entries) {
    let project = projects.get(e.projectId);
    if (!project) {
      project = { id: e.projectId, name: e.projectName, services: [] };
      projects.set(e.projectId, project);
    }
    let service = project.services.find((s) => s.id === e.serviceId);
    if (!service) {
      service = { id: e.serviceId, name: e.serviceName, versions: [] };
      project.services.push(service);
    }
    const version = service.versions.find((v) => v.id === e.serviceVersionId);
    if (version) version.stages.push(e);
    else service.versions.push({ id: e.serviceVersionId, version: e.version, stages: [e] });
  }
  const tree = [...projects.values()].sort((a, b) => a.name.localeCompare(b.name));
  for (const project of tree) {
    project.services.sort((a, b) => a.name.localeCompare(b.name));
    for (const service of project.services) {
      service.versions.sort((a, b) =>
        b.version.localeCompare(a.version, undefined, { numeric: true }),
      );
    }
  }
  return tree;
}

/** Row heights of the grid in pixels, and how many entries fit into a day. */
export interface Layout {
  head: number;
  sprint: number;
  lane: number;
  day: number;
  entries: number;
}

const HEAD = 26;
const SPRINT = 16;
/** Bars and entries can be picked: 24 pixels apart is the least for a pointer (WCAG 2.5.8). */
const LANE = 24;
const ENTRY = 24;
/** Padding and border of a day. */
const FRAME = 5;
/** Room for one entry: less is of no use, so the page may scroll on very small screens. */
const MIN_DAY = FRAME + ENTRY;
/** A day with two entries is worth more than a second row of bars. */
const GOOD_DAY = FRAME + 2 * ENTRY;

/** How many rows of bars, up to `wanted`, the height has room for in each of the weeks. */
function rowsFor(height: number, weeks: number, used: number, row: number, wanted: number): number {
  const room = (height - HEAD) / Math.max(1, weeks) - used - GOOD_DAY;
  return Math.min(wanted, Math.max(1, Math.floor(room / row)));
}

/** The rows of sprints and release trains per week that fit; sprints first, they are lower. */
export function rowLimits(
  height: number,
  weeks: number,
  sprintRows: number,
  wanted: { sprints: number; lanes: number },
): { sprints: number; lanes: number } {
  const sprints = rowsFor(height, weeks, LANE, SPRINT, Math.min(sprintRows, wanted.sprints));
  return {
    sprints: Math.min(sprintRows, sprints),
    lanes: rowsFor(height, weeks, Math.min(sprintRows, sprints) * SPRINT, LANE, wanted.lanes),
  };
}

/** Shares the height between the weeks. `lanes` and `sprints` are the rows of each week. */
export function layoutOf(height: number, lanes: number[], sprints: number[]): Layout {
  const sum = (list: number[]) => list.reduce((a, b) => a + b, 0);
  const rest = height - HEAD - sum(lanes) * LANE - sum(sprints) * SPRINT;
  const day = Math.max(MIN_DAY, Math.floor(rest / Math.max(1, lanes.length)));
  return {
    head: HEAD,
    sprint: SPRINT,
    lane: LANE,
    day,
    entries: Math.floor((day - FRAME) / ENTRY),
  };
}
