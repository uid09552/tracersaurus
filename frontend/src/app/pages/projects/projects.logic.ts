import type { FieldProblem } from '../../api/api';

/** Labels typed as text: separated by commas or spaces. Case is kept; the server checks the rule. */
export function parseLabels(text: string): string[] {
  return text.split(/[,\s]+/).filter((label) => label.length > 0);
}

/** First message per form field. `/labels/2` belongs to `labels`; a problem without a field is for the form. */
export function fieldErrors(problems: FieldProblem[]): Record<string, string> {
  const out: Record<string, string> = {};
  for (const { pointer, message } of problems) {
    const field = pointer.split('/')[1] || 'form';
    out[field] ??= message;
  }
  return out;
}

export interface Filters {
  q: string;
  labels: string[];
}

/** Router query params for the filters; `null` removes a parameter. */
export function queryFor(filters: Filters): { q: string | null; label: string[] | null } {
  return {
    q: filters.q || null,
    label: filters.labels.length > 0 ? filters.labels : null,
  };
}

/** Works with `URLSearchParams` and Angular's `ParamMap`. */
export function readQuery(params: {
  get(name: string): string | null;
  getAll(name: string): string[];
}): Filters {
  return { q: params.get('q') ?? '', labels: params.getAll('label') };
}
