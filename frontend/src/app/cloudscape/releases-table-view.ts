import './generated/releases-table-view.styles';
import { createElement as h } from 'react';
import { Root, createRoot } from 'react-dom/client';
import Box from '@cloudscape-design/components/box';
import Button from '@cloudscape-design/components/button';
import Link from '@cloudscape-design/components/link';
import Table, { TableProps } from '@cloudscape-design/components/table';
import type { ReleaseRow } from '../pages/releases/release-row';
import { stageStepsView } from './stage-steps-view';

/** Tags of a row: links first, then this many at most; the rest is in the side panel. */
const TAGS_SHOWN = 4;

export interface ReleasesTableProps {
  rows: readonly ReleaseRow[];
  /** The release whose dependencies are open. */
  openId: string | null;
  sortColumn: string;
  sortDescending: boolean;
  onSort: (columnId: string) => void;
  onService: (row: ReleaseRow) => void;
  onVersion: (row: ReleaseRow) => void;
  onDependencies: (row: ReleaseRow) => void;
  onMenu: (row: ReleaseRow, x: number, y: number) => void;
}

export interface ReleasesTableHandle {
  render(props: ReleasesTableProps): void;
  destroy(): void;
}

const weak = (text: string, key?: string) => h('div', { key, className: 'weak' }, text);
const symbol = (text: string) => h('span', { 'aria-hidden': 'true' }, text);

function link(href: string, text: string, open: () => void) {
  return h(
    Link,
    {
      href,
      onFollow: (e) => {
        e.preventDefault();
        open();
      },
    },
    text,
  );
}

function release(p: ReleasesTableProps, row: ReleaseRow) {
  return h(
    'div',
    { 'data-testid': 'release-version' },
    h(
      'div',
      null,
      link(row.serviceHref, row.serviceName, () => p.onService(row)),
    ),
    h(
      'div',
      null,
      link(row.href, row.version, () => p.onVersion(row)),
    ),
    weak(row.projectName),
  );
}

function stages(row: ReleaseRow) {
  return h('div', null, stageStepsView(`Stages of ${row.name}`, row.steps), weak(row.progress));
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
    row.risk ? h('div', { className: 'weak risk' }, symbol('⚠ '), row.risk) : null,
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
    {
      id: 'actions',
      header: 'Actions',
      minWidth: 70,
      cell: (row) =>
        h(
          'span',
          { 'data-testid': 'row-actions', 'data-release': row.id },
          h(Button, {
            variant: 'inline-icon',
            iconName: 'ellipsis',
            ariaLabel: `Actions for ${row.name}`,
            onClick: () => {
              // At the button, so it also works from the keyboard and by touch.
              const box = document
                .querySelector(`[data-testid="row-actions"][data-release="${CSS.escape(row.id)}"]`)
                ?.getBoundingClientRect();
              p.onMenu(row, box?.left ?? 0, box?.bottom ?? 0);
            },
          }),
        ),
    },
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
          // The menu button stays in sight when the table scrolls sideways.
          stickyColumns: { last: 1 },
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
