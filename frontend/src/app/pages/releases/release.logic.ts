import type {
  LinkState,
  ReleaseLink,
  ReleaseStatus,
  StageStatus,
} from '../../api/generated/types.gen';
import { formatDate } from '../../shared/dates';
import { isDone, isPublished, rolledBackNote } from '../versions/versions.logic';

/** A state as shown: words and a symbol, never color alone. `kind` picks the color. */
export interface Shown {
  kind: string;
  label: string;
  symbol: string;
}

/** Overdue first, then At risk, On track, Not planned, Released (REQ-REL-006). */
export function statusOf(r: {
  status: ReleaseStatus;
  atRisk: boolean;
  nextStage?: unknown;
}): Shown {
  if (r.status === 'overdue') return { kind: 'overdue', label: 'Overdue', symbol: '✕' };
  if (r.atRisk) return { kind: 'atRisk', label: 'At risk', symbol: '⚠' };
  if (r.status === 'released') return { kind: 'ready', label: 'Released', symbol: '✓' };
  return r.nextStage
    ? { kind: 'waiting', label: 'On track', symbol: '●' }
    : { kind: 'none', label: 'Not planned', symbol: '○' };
}

export type StepKind = 'published' | 'planned' | 'overdue' | 'rolledBack' | 'skipped' | 'open';

export interface Step {
  id: string;
  name: string;
  kind: StepKind;
  text: string;
  symbol: string;
}

const STEPS: Record<StepKind, [string, string]> = {
  published: ['published', '✓'],
  planned: ['planned', '•'],
  overdue: ['overdue', '!'],
  rolledBack: ['rolled back', '↩'],
  skipped: ['skipped', '–'],
  open: ['open', ''],
};

function stepKind(s: StageStatus, today: string): StepKind {
  if (s.rolledBackAt) return 'rolledBack';
  if (isPublished(s)) return 'published';
  if (s.state === 'skipped') return 'skipped';
  if (s.state !== 'planned') return 'open';
  return s.plannedDate && s.plannedDate < today ? 'overdue' : 'planned';
}

export function stageSteps(stages: readonly StageStatus[], today: string): Step[] {
  return stages.map((s) => {
    const kind = stepKind(s, today);
    const [text, symbol] = STEPS[kind];
    return { id: s.stageId, name: s.stageName, kind, text, symbol };
  });
}

/** The stages of one version as circles; a rolled back one says when (REQ-NAV-009). */
export function versionSteps(stages: readonly StageStatus[], today: string): Step[] {
  return stageSteps(stages, today).map((step, i) => ({
    ...step,
    text: rolledBackNote(stages[i]!) ?? step.text,
  }));
}

/** Done is published or skipped, the rule the app has everywhere. */
export function progressText(stages: readonly StageStatus[]): string {
  return `${stages.filter(isDone).length} of ${stages.length} stages`;
}

const days = (n: number) => `${n} ${n === 1 ? 'day' : 'days'}`;

/** The next planned stage, else the latest release that stands. */
export function nextDate(
  r: {
    stages: readonly StageStatus[];
    nextStage?: { stageId: string; stageName: string; plannedDate: string };
  },
  today: string,
): { date: string; detail: string } | null {
  if (r.nextStage) {
    const { stageName, plannedDate } = r.nextStage;
    const left = (Date.parse(plannedDate) - Date.parse(today)) / 86_400_000;
    const when = left === 0 ? 'today' : left > 0 ? `in ${days(left)}` : `${days(-left)} overdue`;
    return { date: plannedDate, detail: `${stageName} · ${when}` };
  }
  const latest = r.stages
    .filter((s) => isPublished(s) && s.actualAt)
    .sort((a, b) => b.actualAt!.localeCompare(a.actualAt!))[0];
  return latest
    ? { date: latest.actualAt!.slice(0, 10), detail: `released on ${latest.stageName}` }
    : null;
}

export function originLabel(sources: readonly string[]): string {
  return [
    ...(sources.includes('manual') ? ['Manual'] : []),
    ...(sources.includes('sbom') ? ['SBOM'] : []),
  ].join(' + ');
}

export function linkState(link: { state?: LinkState; withdrawn?: boolean }): Shown {
  if (link.withdrawn) return { kind: 'none', label: 'Withdrawn', symbol: '⊘' };
  if (link.state === 'atRisk') return { kind: 'atRisk', label: 'At risk', symbol: '⚠' };
  if (link.state === 'waiting') return { kind: 'waiting', label: 'Waiting', symbol: '◷' };
  if (link.state === 'ready') return { kind: 'ready', label: 'Ready', symbol: '✓' };
  return { kind: 'none', label: 'Nothing planned', symbol: '–' };
}

/**
 * The stage that gave the state, with the date there of the release depended on. In a downstream
 * link that release is not the one linked to, so it is named: give it as `dependedOn`.
 */
export function linkDetail(
  link: { state?: LinkState; stageName?: string; plannedDate?: string },
  today: string,
  dependedOn?: string,
): string {
  const { state, stageName, plannedDate } = link;
  if (!stageName) return '';
  if (state === 'ready' || !plannedDate) {
    const ready = state === 'ready' ? 'ready' : 'not ready';
    return `${dependedOn ? `${dependedOn} is ` : ''}${ready} for ${stageName}`;
  }
  const past = plannedDate < today;
  // At risk with a date that has not passed: by the domain rule, later than needed.
  const late = state === 'atRisk' && !past ? ', too late' : '';
  const what = `${stageName} ${past ? 'was planned' : 'planned'} ${formatDate(plannedDate)}${late}`;
  return dependedOn ? `waits for ${dependedOn}: ${what}` : what;
}

/** The banner of the graph: who puts the release at risk, and why. Empty without a risk. */
export function riskSentence(upstream: readonly ReleaseLink[], today: string): string {
  const risks = upstream
    .filter((l) => l.state === 'atRisk')
    .map((l) => ({
      name: `${l.serviceVersion.serviceName} ${l.serviceVersion.version}`,
      why: linkDetail(l, today),
    }));
  if (risks.length === 0) return '';
  if (risks.length === 1) return `${risks[0].name} puts this release at risk: ${risks[0].why}.`;
  return `These put this release at risk: ${risks.map((r) => `${r.name} (${r.why})`).join('; ')}.`;
}
