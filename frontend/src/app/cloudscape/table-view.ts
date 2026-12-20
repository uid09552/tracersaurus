import { createElement as h } from 'react';
import { Root, createRoot } from 'react-dom/client';
import Box from '@cloudscape-design/components/box';
import Button from '@cloudscape-design/components/button';
import Link from '@cloudscape-design/components/link';
import SpaceBetween from '@cloudscape-design/components/space-between';
import Table, { TableProps } from '@cloudscape-design/components/table';

/** A text column; with `href` the text is a link. */
export interface TableColumn<R> {
  id: string;
  header: string;
  value: (row: R) => string;
  href?: (row: R) => string;
  sortable?: boolean;
  mono?: boolean;
  /** Small note behind the text, e.g. "archived". */
  note?: (row: R) => string;
  testid?: string;
}

export interface TableAction<R> {
  id: string;
  label: string;
  visible?: (row: R) => boolean;
}

export interface TableViewProps<R extends { id: string }> {
  rows: readonly R[];
  columns: readonly TableColumn<R>[];
  actions: readonly TableAction<R>[];
  ariaLabel: string;
  empty: string;
  sortColumn: string;
  sortDescending: boolean;
  onSort: (columnId: string) => void;
  onLink: (row: R, columnId: string) => void;
  onAction: (row: R, actionId: string) => void;
  onFooterHost: (el: HTMLElement | null) => void;
  /** Whether a footer element was given. */
  footer: boolean;
}

export interface TableHandle<R extends { id: string }> {
  render(props: TableViewProps<R>): void;
  destroy(): void;
}

function definitions<R extends { id: string }>(
  p: TableViewProps<R>,
): TableProps.ColumnDefinition<R>[] {
  const defs: TableProps.ColumnDefinition<R>[] = p.columns.map((c) => ({
    id: c.id,
    header: c.header,
    sortingField: c.sortable ? c.id : undefined,
    cell: (row) => {
      const text = c.value(row);
      const note = c.note?.(row);
      return h(
        'span',
        { 'data-testid': c.testid, style: c.mono ? { fontFamily: 'monospace' } : undefined },
        c.href
          ? h(
              Link,
              {
                href: c.href(row),
                onFollow: (e) => {
                  e.preventDefault();
                  p.onLink(row, c.id);
                },
              },
              text,
            )
          : text,
        note ? h(Box, { variant: 'small', color: 'text-status-inactive' }, ` ${note}`) : null,
      );
    },
  }));
  if (p.actions.length > 0) {
    defs.push({
      id: 'actions',
      header: 'Actions',
      cell: (row) =>
        h(
          SpaceBetween,
          { direction: 'horizontal', size: 'xs' },
          ...p.actions
            .filter((a) => !a.visible || a.visible(row))
            .map((a) =>
              h(
                Button,
                {
                  key: a.id,
                  onClick: () => p.onAction(row, a.id),
                  ariaLabel: `${a.label} ${p.columns[0]?.value(row) ?? row.id}`,
                },
                a.label,
              ),
            ),
        ),
    });
  }
  return defs;
}

/** Mounts a Cloudscape table into `host`. */
export function mountTable<R extends { id: string }>(host: HTMLElement): TableHandle<R> {
  const root: Root = createRoot(host);
  return {
    render: (p) =>
      root.render(
        h(Table<R>, {
          items: [...p.rows],
          columnDefinitions: definitions(p),
          trackBy: 'id',
          variant: 'container',
          stickyHeader: true,
          ariaLabels: { tableLabel: p.ariaLabel },
          sortingColumn: { sortingField: p.sortColumn },
          sortingDescending: p.sortDescending,
          onSortingChange: (e) => p.onSort(e.detail.sortingColumn.sortingField ?? ''),
          empty: h(Box, { textAlign: 'center', color: 'inherit' }, p.empty),
          footer: p.footer
            ? h('div', { ref: (el: HTMLDivElement | null) => p.onFooterHost(el) })
            : undefined,
        }),
      ),
    destroy: () => root.unmount(),
  };
}
