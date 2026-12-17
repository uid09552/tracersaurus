import { formatDate } from '../../shared/dates';
export interface TrainDraft {
  name: string;
  startDate: string;
  endDate: string;
  description: string;
}

/** What is wrong with a train form, by field. The server checks the same rules (422). */
export function checkTrain(draft: TrainDraft): Record<string, string> {
  const problems: Record<string, string> = {};
  const name = nameProblem(draft.name);
  if (name) problems['name'] = name;
  if (!draft.startDate) problems['startDate'] = 'Pick a start date.';
  if (!draft.endDate) problems['endDate'] = 'Pick an end date.';
  else if (draft.startDate && draft.endDate < draft.startDate) {
    problems['endDate'] = 'The end date is before the start date.';
  }
  if (draft.description.length > 2000) {
    problems['description'] = 'The description must be at most 2000 characters.';
  }
  return problems;
}

export interface MilestoneDraft {
  name: string;
  kind: string;
  plannedDate: string;
}

export function checkMilestone(draft: MilestoneDraft): Record<string, string> {
  const problems: Record<string, string> = {};
  const name = nameProblem(draft.name);
  if (name) problems['name'] = name;
  if (!draft.plannedDate) problems['plannedDate'] = 'Pick a date.';
  if (draft.kind.length > 40) problems['kind'] = 'The label must be at most 40 characters.';
  return problems;
}

function nameProblem(name: string): string | null {
  if (name.trim() === '') return 'Enter a name.';
  if (name !== name.trim()) return 'The name must not start or end with a space.';
  if (name.length > 120) return 'The name must be at most 120 characters.';
  return null;
}

export function milestoneState(m: { state: string; late: boolean }): string {
  if (m.state === 'reached') return m.late ? 'Reached late' : 'Reached';
  return m.late ? 'Late' : 'Open';
}

export function windowText(train: { startDate: string; endDate: string }): string {
  return `${formatDate(train.startDate)} to ${formatDate(train.endDate)}`;
}
