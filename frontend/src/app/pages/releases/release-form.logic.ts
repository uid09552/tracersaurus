import type { TrainsApi } from '../../api/trains-api';
import type { VersionsApi } from '../../api/versions-api';
import { type EventKind, checkEvent, releasedAt } from '../versions/versions.logic';

/** What the release form collects (the calendar's "Add release" and "New release"). */
export interface ReleaseDraft {
  projectId: string;
  serviceId: string;
  stageId: string;
  trainId: string;
  version: string;
  kind: EventKind;
  date: string;
  actualAt: string;
}

export const EMPTY_RELEASE: ReleaseDraft = {
  projectId: '',
  serviceId: '',
  stageId: '',
  trainId: '',
  version: '',
  kind: 'planned',
  date: '',
  actualAt: '',
};

export function releaseProblems(d: ReleaseDraft, askProject: boolean): Record<string, string> {
  const missing: Record<string, string> = {};
  if (askProject && !d.projectId) missing['projectId'] = 'Choose a project.';
  if (!d.serviceId) missing['serviceId'] = 'Choose a service.';
  if (!d.version.trim()) missing['version'] = 'Enter a version.';
  if (!d.stageId) missing['stageId'] = 'Choose a stage.';
  return { ...missing, ...checkEvent({ kind: d.kind, plannedDate: d.date, reason: '' }, false) };
}

/** The body of the stage event of a draft. */
export function eventOf(d: Pick<ReleaseDraft, 'stageId' | 'kind' | 'date' | 'actualAt'>) {
  return {
    stageId: d.stageId,
    kind: d.kind,
    ...(d.kind === 'planned' ? { plannedDate: d.date } : {}),
    ...(d.kind === 'released' ? { actualAt: releasedAt(d.actualAt, new Date()) } : {}),
  };
}

/** Each step can be repeated without harm, so a retry after a failure goes on. */
export async function saveRelease(
  apis: {
    versions: Pick<VersionsApi, 'create' | 'record'>;
    trains: Pick<TrainsApi, 'addMember'>;
  },
  d: ReleaseDraft,
  key: string,
): Promise<string> {
  const version = d.version.trim();
  const { id } = await apis.versions.create(d.serviceId, version);
  await apis.versions.record(id, key, eventOf(d));
  if (d.trainId) await apis.trains.addMember(d.trainId, id);
  return `${version} saved`;
}
