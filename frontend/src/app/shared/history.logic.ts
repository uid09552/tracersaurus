/** The kinds of records in the history, as shown to people. */
export const KINDS: Record<string, string> = {
  project: 'Project',
  stage: 'Stage',
  service: 'Service',
  stageRule: 'Stage rule',
  serviceVersion: 'Version',
  stageEvent: 'Stage date',
  releaseTrain: 'Release train',
  trainMember: 'Train member',
  milestone: 'Milestone',
  dependency: 'Dependency',
  sbom: 'SBOM',
  sprint: 'Sprint',
  webhook: 'Webhook',
};

const LONGEST = 120;

function shown(value: unknown): string {
  if (value === null || value === undefined) return '–';
  const text = typeof value === 'string' ? value : JSON.stringify(value);
  return text.length > LONGEST ? `${text.slice(0, LONGEST)}…` : text;
}

export interface Described {
  operation: string;
  changes: readonly { field: string; from: unknown; to: unknown }[];
}

/** One line: what each field was and what it is now. */
export function describeChanges(change: Described): string {
  return change.changes
    .map(({ field, from, to }) => {
      if (change.operation === 'create') return `${field}: ${shown(to)}`;
      if (change.operation === 'delete') return `${field}: ${shown(from)}`;
      return `${field}: ${shown(from)} → ${shown(to)}`;
    })
    .join('; ');
}
