import './generated/board-view.styles';
import { ReactNode, createElement as h } from 'react';
import { Root, createRoot } from 'react-dom/client';
import Board, { BoardProps } from '@cloudscape-design/board-components/board';
import BoardItem from '@cloudscape-design/board-components/board-item';
import Header from '@cloudscape-design/components/header';

/** One panel of a board: its place and size in the grid. */
export interface BoardEntry {
  id: string;
  title: string;
  columnSpan: number;
  rowSpan: number;
  /** The column the panel was put in, per number of columns of the board. */
  columnOffset?: Record<number, number>;
  /** The content brings its own heading: the panel shows none, `title` names it for readers. */
  plain?: boolean;
}

export interface BoardViewProps {
  entries: readonly BoardEntry[];
  /** Gets the element that is to hold the content (or the header actions) of a panel. */
  onContentHost: (id: string, el: HTMLElement | null) => void;
  onActionsHost: (id: string, el: HTMLElement | null) => void;
  onChange: (entries: BoardEntry[]) => void;
}

type Data = { title: string; plain: boolean };
type Item = BoardProps.Item<Data>;

const ITEM_STRINGS = {
  dragHandleAriaLabel: 'Drag handle',
  dragHandleAriaDescription:
    'Use Space or Enter to activate drag, arrow keys to move, Space or Enter to submit, or Escape to discard.',
  resizeHandleAriaLabel: 'Resize handle',
  resizeHandleAriaDescription:
    'Use Space or Enter to activate resize, arrow keys to move, Space or Enter to submit, or Escape to discard.',
};

function announce(operation: string, conflicts: readonly Item[], disturbed: readonly Item[]) {
  const c =
    conflicts.length > 0 ? `Conflicts with ${conflicts.map((i) => i.data.title).join(', ')}.` : '';
  const d = disturbed.length > 0 ? `Disturbed ${disturbed.length} items.` : '';
  return [operation, c, d].filter(Boolean).join(' ');
}

const BOARD_STRINGS: BoardProps.I18nStrings<Data> = {
  liveAnnouncementDndStarted: (type) => (type === 'resize' ? 'Resizing' : 'Dragging'),
  liveAnnouncementDndItemReordered: (op) =>
    announce(
      `Item moved to ${
        op.direction === 'horizontal' ? `column ${op.placement.x + 1}` : `row ${op.placement.y + 1}`
      }.`,
      op.conflicts,
      op.disturbed,
    ),
  liveAnnouncementDndItemResized: (op) =>
    announce(
      `Item resized to ${
        op.direction === 'horizontal'
          ? `columns ${op.placement.width}`
          : `rows ${op.placement.height}`
      }.`,
      op.conflicts,
      op.disturbed,
    ),
  liveAnnouncementDndItemInserted: (op) =>
    announce(
      `Item inserted to column ${op.placement.x + 1}, row ${op.placement.y + 1}.`,
      op.conflicts,
      op.disturbed,
    ),
  liveAnnouncementDndCommitted: (type) => `${type} committed`,
  liveAnnouncementDndDiscarded: (type) => `${type} discarded`,
  liveAnnouncementItemRemoved: (op) =>
    announce(`Removed item ${op.item.data.title}.`, [], op.disturbed),
  navigationAriaLabel: 'Board navigation',
  navigationAriaDescription: 'Click on non-empty item to move focus over',
  navigationItemAriaLabel: (item) => (item ? item.data.title : 'Empty'),
};

function tree(p: BoardViewProps): ReactNode {
  const items: Item[] = p.entries.map((e) => ({
    id: e.id,
    columnSpan: e.columnSpan,
    rowSpan: e.rowSpan,
    columnOffset: e.columnOffset,
    data: { title: e.title, plain: e.plain ?? false },
  }));
  return h(Board<Data>, {
    items,
    empty: 'No sections',
    i18nStrings: BOARD_STRINGS,
    onItemsChange: (e) =>
      p.onChange(
        e.detail.items.map((i) => ({
          id: i.id,
          title: i.data.title,
          columnSpan: i.columnSpan ?? 2,
          rowSpan: i.rowSpan ?? 3,
          columnOffset: i.columnOffset,
        })),
      ),
    renderItem: (item) =>
      h(
        BoardItem,
        {
          header: item.data.plain
            ? undefined
            : h(
                Header,
                {
                  variant: 'h2',
                  actions: h('div', {
                    ref: (el: HTMLDivElement | null) => p.onActionsHost(item.id, el),
                  }),
                },
                item.data.title,
              ),
          i18nStrings: ITEM_STRINGS,
        },
        h('div', { ref: (el: HTMLDivElement | null) => p.onContentHost(item.id, el) }),
      ),
  });
}

export interface BoardHandle {
  render(props: BoardViewProps): void;
  destroy(): void;
}

/** Mounts a Cloudscape board into `host`. */
export function mountBoard(host: HTMLElement): BoardHandle {
  const root: Root = createRoot(host);
  return {
    render: (props) => root.render(tree(props)),
    destroy: () => root.unmount(),
  };
}
