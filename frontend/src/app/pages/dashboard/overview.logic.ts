import type { StageLike } from './timeline.logic';

export interface StageProgress {
  stage: string;
  state: 'done' | 'expected' | 'open';
  /** The latest planned date, when the stage is expected. */
  date?: string;
}

/**
 * How far the train is, stage by stage (REQ-DSH-022): done when every member
 * that has the stage has an actual date, else expected on the latest planned
 * date of the members still waiting, else open.
 */
export function progressOf(rows: StageLike[][], stages: string[]): StageProgress[] {
  return stages.map((stage) => {
    const statuses = rows.flatMap((r) => r.filter((s) => s.stageName === stage));
    if (statuses.length > 0 && statuses.every((s) => s.actualAt)) return { stage, state: 'done' };
    const planned = statuses
      .filter((s) => !s.actualAt && s.plannedDate)
      .map((s) => s.plannedDate as string)
      .sort();
    const date = planned.at(-1);
    return date ? { stage, state: 'expected', date } : { stage, state: 'open' };
  });
}

/** The project's other trains, newest first (REQ-DSH-023). */
export function relatedTrains<T extends { id: string; startDate: string }>(
  trains: T[],
  selectedId: string | undefined,
): T[] {
  return trains
    .filter((t) => t.id !== selectedId)
    .sort((a, b) => b.startDate.localeCompare(a.startDate));
}
