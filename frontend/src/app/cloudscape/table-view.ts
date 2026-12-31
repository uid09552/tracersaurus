import './generated/table-view.styles';
import { createElement as h } from 'react';
import { Root, createRoot } from 'react-dom/client';
import Badge from '@cloudscape-design/components/badge';
import Box from '@cloudscape-design/components/box';
import Button from '@cloudscape-design/components/button';
import Link from '@cloudscape-design/components/link';
import SpaceBetween from '@cloudscape-design/components/space-between';
import Table, { TableProps } from '@cloudscape-design/components/table';
import type { Step } from '../pages/releases/release.logic';
import { stageStepsView } from './stage-steps-view';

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
  /** A second, smaller line under the text. */
  sub?: (row: R) => string;
  /** Chips shown after the text; one with `muted` is weak, with that note as its tooltip. */
  badges?: (row: R) => readonly (string | { text: string; muted: string })[];
  /** Weak text on the same line, cut off when long. */
  detail?: (row: R) => string;
  /** Tag chips instead of the text: a link opens, any other is chosen. */
  tags?: (row: R) => readonly { label: string; href?: string; choose: string }[];
  /** Stages shown as circles on a line, instead of the text. */
  steps?: (row: R) => { label: string; items: readonly Step[] };
  /** When it returns a note, the cell is shown weak with the note as its tooltip. */
  muted?: (row: R) => string | undefined;
  /** Id of the element the text is wrapped in, for tests of the text alone. */
  textTestid?: string;
  bold?: boolean;
  /** A double click on the cell opens the row. */
  opens?: boolean;
  testid?: string;
}

export interface TableAction<R> {
  id: string;
  label: string;
  /** A Cloudscape icon name; with `iconOnly` the label is only the accessible name. */
  icon?: string;
  /** The accessible name of the button of a row; default: the label and the first column. */
  name?: (row: R) => string;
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
  onTag: (row: R, choose: string) => void;
  onAction: (row: R, actionId: string) => void;
  onOpen: (row: R) => void;
  onFooterHost: (el: HTMLElement | null) => void;
  /** Whether a footer element was given. */
  footer: boolean;
}

export interface TableHandle<R extends { id: string }> {
  render(props: TableViewProps<R>): void;
  destroy(): void;
}

const WEAK = { color: 'var(--si-sys-color-text-weak)' };

function definitions<R extends { id: string }>(
  p: TableViewProps<R>,
): TableProps.ColumnDefinition<R>[] {
  const defs: TableProps.ColumnDefinition<R>[] = p.columns.map((c) => ({
    id: c.id,
    header: c.header,
    sortingField: c.sortable ? c.id : undefined,
    cell: (row) => {
      const steps = c.steps?.(row);
      if (steps) {
        return h('div', { 'data-testid': c.testid }, stageStepsView(steps.label, steps.items));
      }
      const tags = c.tags?.(row);
      if (tags) {
        return h(
          'span',
          { 'data-testid': c.testid, className: 'tag-chips' },
          ...tags.map((t) =>
            t.href
              ? h(
                  'a',
                  {
                    key: t.label,
                    className: 'tag-chip',
                    href: t.href,
                    target: '_blank',
                    rel: 'noopener noreferrer',
                  },
                  t.label,
                )
              : h(
                  'button',
                  {
                    key: t.label,
                    type: 'button',
                    className: 'tag-chip',
                    onClick: () => p.onTag(row, t.choose),
                  },
                  t.label,
                ),
          ),
        );
      }
      const text = c.value(row);
      const detail = c.detail?.(row);
      const note = c.note?.(row);
      const sub = c.sub?.(row);
      const badges = c.badges?.(row) ?? [];
      const href = c.href?.(row);
      const muted = c.muted?.(row);
      const body = href
        ? h(
            Link,
            {
              href,
              onFollow: (e) => {
                e.preventDefault();
                p.onLink(row, c.id);
              },
            },
            text,
          )
        : c.bold
          ? h('strong', { 'data-testid': c.textTestid }, text)
          : text;
      return h(
        'span',
        {
          'data-testid': c.testid,
          style: { ...(c.mono && { fontFamily: 'monospace' }), ...(muted && WEAK) },
          title: muted,
          onDoubleClick: c.opens ? () => p.onOpen(row) : undefined,
        },
        body,
        detail
          ? h(
              'span',
              {
                title: detail,
                style: {
                  ...WEAK,
                  display: 'inline-block',
                  maxWidth: '18rem',
                  overflow: 'hidden',
                  textOverflow: 'ellipsis',
                  whiteSpace: 'nowrap',
                  verticalAlign: 'bottom',
                  marginInlineStart: '0.5rem',
                },
              },
              detail,
            )
          : null,
        note ? h(Box, { variant: 'small', color: 'text-status-inactive' }, ` ${note}`) : null,
        sub ? h(Box, { variant: 'small', color: 'text-body-secondary' }, sub) : null,
        badges.length > 0
          ? h(
              SpaceBetween,
              { direction: 'horizontal', size: 'xxs' },
              ...badges.map((b) =>
                typeof b === 'string'
                  ? h(Badge, { key: b }, b)
                  : h('span', { key: b.text, title: b.muted, style: WEAK }, b.text),
              ),
            )
          : null,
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
                'span',
                { key: a.id, 'data-testid': a.id, title: a.icon ? a.label : undefined },
                h(Button, {
                  onClick: () => p.onAction(row, a.id),
                  ariaLabel: a.name
                    ? a.name(row)
                    : `${a.label} ${p.columns[0]?.value(row) ?? row.id}`,
                  iconName: a.icon as never,
                  variant: a.icon ? 'icon' : 'normal',
                  children: a.icon ? undefined : a.label,
                }),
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
