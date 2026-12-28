import { createElement as h } from 'react';
import { Root, createRoot } from 'react-dom/client';
import Box from '@cloudscape-design/components/box';
import Button from '@cloudscape-design/components/button';
import Link from '@cloudscape-design/components/link';
import Table, { TableProps } from '@cloudscape-design/components/table';
import type { ReleaseRow } from '../pages/releases/release-row';

/** Tags of a row: links first, then this many at most; the rest is in the side panel. */
const TAGS_SHOWN = 4;

export interface ReleasesTableProps {
  rows: readonly ReleaseRow[];
  /** The release whose dependencies are open. */
  openId: string | null;
  sortColumn: string;
  sortDescending: boolean;
  onSort: (columnId: string) => void;
  onVersion: (row: ReleaseRow) => void;
  onDependencies: (row: ReleaseRow) => void;
}

export interface ReleasesTableHandle {
  render(props: ReleasesTableProps): void;
  destroy(): void;
}

const weak = (text: string, key?: string) => h('div', { key, className: 'weak' }, text);
const symbol = (text: string) => h('span', { 'aria-hidden': 'true' }, text);

function release(p: ReleasesTableProps, row: ReleaseRow) {
  return h(
    'div',
    { 'data-testid': 'release-version' },
    h(
      Link,
      {
        href: row.href,
        onFollow: (e) => {
          e.preventDefault();
          p.onVersion(row);
        },
      },
      row.version,
    ),
    h('div', null, row.serviceName),
    weak(row.projectName),
  );
}

function stages(row: ReleaseRow) {
  return h(
    'div',
    null,
    h(
      'ol',
      { className: 'stage-steps', 'aria-label': `Stages of ${row.name}` },
      ...row.steps.map((s) =>
        h(
          'li',
          { key: s.id, className: `step-${s.kind}`, title: `${s.name}: ${s.text}` },
          h('span', { className: 'dot', 'aria-hidden': 'true' }, s.symbol),
          s.name,
          h('span', { className: 'sr-only' }, `: ${s.text}`),
        ),
      ),
    ),
    weak(row.progress),
  );
}

function dependencies(p: ReleasesTableProps, row: ReleaseRow) {
  return h(
    'div',
    null,
    h('div', null, row.upstream),
    h('div', null, row.downstream),
    h(
      'span',
      { 'data-testid': 'open-dependencies', 'data-release': row.id },
      h(
        Button,
        {
          variant: 'inline-link',
          ariaLabel: `Show dependencies of ${row.name}`,
          ariaExpanded: p.openId === row.id,
          onClick: () => p.onDependencies(row),
        },
        'Show dependencies',
      ),
    ),
    row.risk ? h('div', { className: 'weak risk' }, symbol('⚠ '), `${row.risk} at risk`) : null,
  );
}

function tags(p: ReleasesTableProps, row: ReleaseRow) {
  const more = row.tags.length - TAGS_SHOWN;
  return h(
    'div',
    { 'data-testid': 'release-tags' },
    h(
      'ul',
      { className: 'tag-chips', 'aria-label': `Tags of ${row.name}` },
      ...row.tags.slice(0, TAGS_SHOWN).map((t) =>
        h(
          'li',
          { key: t.key },
          t.href
            ? h(
                'a',
                {
                  className: 'tag-chip',
                  href: t.href,
                  target: '_blank',
                  rel: 'noopener noreferrer',
                },
                t.label,
              )
            : h('span', { className: 'tag-chip' }, t.label),
        ),
      ),
      more > 0
        ? h(
            'li',
            { key: ' more' },
            h(
              Button,
              { variant: 'inline-link', onClick: () => p.onDependencies(row) },
              `+${more} more`,
            ),
          )
        : null,
    ),
  );
}

function columns(p: ReleasesTableProps): TableProps.ColumnDefinition<ReleaseRow>[] {
  return [
    {
      id: 'serviceName',
      header: 'Release',
      sortingField: 'serviceName',
      minWidth: 130,
      cell: (row) => release(p, row),
    },
    {
      id: 'date',
      header: 'Next date',
      sortingField: 'date',
      minWidth: 120,
      cell: (row) =>
        row.next
          ? h('div', null, h('strong', { className: 'date' }, row.next.date), weak(row.next.detail))
          : h('span', { className: 'weak' }, 'No date'),
    },
    { id: 'stages', header: 'Stages', minWidth: 210, cell: stages },
    {
      id: 'dependencies',
      header: 'Dependencies',
      minWidth: 170,
      cell: (row) => dependencies(p, row),
    },
    {
      id: 'status',
      header: 'Status',
      minWidth: 120,
      cell: (row) =>
        h(
          'span',
          { className: `state-badge state-${row.status.kind}`, 'data-testid': 'release-status' },
          symbol(row.status.symbol),
          row.status.label,
        ),
    },
    { id: 'tags', header: 'Tags', minWidth: 200, cell: (row) => tags(p, row) },
  ];
}

/** Mounts the table of the releases tab into `host`. */
export function mountReleasesTable(host: HTMLElement): ReleasesTableHandle {
  const root: Root = createRoot(host);
  return {
    render: (p) =>
      root.render(
        h(Table<ReleaseRow>, {
          items: [...p.rows],
          columnDefinitions: columns(p),
          trackBy: 'id',
          variant: 'container',
          wrapLines: true,
          ariaLabels: { tableLabel: 'Releases' },
          sortingColumn: { sortingField: p.sortColumn },
          sortingDescending: p.sortDescending,
          onSortingChange: (e) => p.onSort(e.detail.sortingColumn.sortingField ?? ''),
          empty: h(Box, { textAlign: 'center', color: 'inherit' }, 'No releases'),
        }),
      ),
    destroy: () => root.unmount(),
  };
}
