import type { StageLike } from './timeline.logic';

export interface StageProgress {
  stage: string;
  state: 'done' | 'skipped' | 'expected' | 'open';
  /** The latest planned date, when the stage is expected. */
  date?: string;
}

/**
 * How far the train is, stage by stage (REQ-DSH-022). Members that skipped a
 * stage are not counted for it: skipped when all of them did, done when every
 * other member has an actual date and is not rolled back (REQ-TRN-017), else
 * expected on the latest planned date of the members still waiting, else open.
 */
export function progressOf(rows: StageLike[][], stages: string[]): StageProgress[] {
  return stages.map((stage) => {
    const all = rows.flatMap((r) => r.filter((s) => s.stageName === stage));
    const statuses = all.filter((s) => s.state !== 'skipped');
    if (all.length > 0 && statuses.length === 0) return { stage, state: 'skipped' };
    if (statuses.length > 0 && statuses.every(reached)) return { stage, state: 'done' };
    const planned = statuses
      .filter((s) => !reached(s) && s.plannedDate)
      .map((s) => s.plannedDate as string)
      .sort();
    const date = planned.at(-1);
    return date ? { stage, state: 'expected', date } : { stage, state: 'open' };
  });
}

const reached = (s: StageLike) => !!s.actualAt && !s.rolledBackAt;

/** The project's other trains, newest first (REQ-DSH-023). */
export function relatedTrains<T extends { id: string; startDate: string }>(
  trains: T[],
  selectedId: string | undefined,
): T[] {
  return trains
    .filter((t) => t.id !== selectedId)
    .sort((a, b) => b.startDate.localeCompare(a.startDate));
}

export type TrainStatus = 'released' | 'delayed' | 'on-track';

/**
 * The train as a whole (REQ-DSH-032): released when every stage is done or skipped,
 * delayed when a stage is still expected on a date before `today` (YYYY-MM-DD),
 * else on track.
 */
export function trainStatus(progress: StageProgress[], today: string): TrainStatus {
  if (progress.length > 0 && progress.every((p) => p.state === 'done' || p.state === 'skipped'))
    return 'released';
  if (progress.some((p) => p.state === 'expected' && p.date !== undefined && p.date < today)) {
    return 'delayed';
  }
  return 'on-track';
}
