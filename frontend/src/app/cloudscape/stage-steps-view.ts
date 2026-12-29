import { createElement as h } from 'react';
import type { Step } from '../pages/releases/release.logic';

/** The stages of a version as circles on a line, as every table shows them. */
export function stageStepsView(label: string, steps: readonly Step[]) {
  return h(
    'ol',
    { className: 'stage-steps', 'aria-label': label },
    ...steps.map((s) =>
      h(
        'li',
        { key: s.id, className: `step-${s.kind}`, title: `${s.name}: ${s.text}` },
        h('span', { className: 'dot', 'aria-hidden': 'true' }, s.symbol),
        s.name,
        h('span', { className: 'sr-only' }, `: ${s.text}`),
      ),
    ),
  );
}
