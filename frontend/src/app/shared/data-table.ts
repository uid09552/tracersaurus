import {
  Component,
  ElementRef,
  InjectionToken,
  OnDestroy,
  effect,
  inject,
  input,
  output,
  signal,
  viewChild,
} from '@angular/core';
import type {
  TableAction,
  TableColumn,
  TableHandle,
  TableViewProps,
} from '../cloudscape/table-view';

export type { TableAction, TableColumn };

/** Loads and mounts the Cloudscape table. A token so tests can replace the React tree. */
export const MOUNT_TABLE = new InjectionToken<
  (host: HTMLElement) => Promise<TableHandle<{ id: string }>>
>('MOUNT_TABLE', {
  providedIn: 'root',
  factory: () => async (host) => (await import('../cloudscape/table-view')).mountTable(host),
});

/**
 * A Cloudscape table: text and link columns, sortable headers, row actions.
 * Content marked `data-table-footer` inside this component is shown under the rows
 * (e.g. a "Show more" button).
 */
@Component({
  selector: 'app-data-table',
  template: `<div #table [attr.data-testid]="testid()"></div>
    <div #stash class="stash"><ng-content /></div>`,
  styles: `
    :host {
      display: block;
    }
    .stash {
      display: none;
    }
  `,
})
export class DataTable<R extends { id: string }> implements OnDestroy {
  readonly rows = input.required<readonly R[]>();
  readonly columns = input.required<readonly TableColumn<R>[]>();
  readonly actions = input<readonly TableAction<R>[]>([]);
  readonly ariaLabel = input.required<string>();
  readonly empty = input('No rows');
  readonly sortColumn = input('');
  readonly sortDescending = input(false);
  readonly testid = input('table');
  readonly sorted = output<string>();
  readonly linked = output<{ row: R; column: string }>();
  readonly opened = output<R>();
  readonly tagged = output<string>();
  readonly acted = output<{ row: R; action: string }>();

  private readonly mount = inject(MOUNT_TABLE);
  private readonly tableHost = viewChild.required<ElementRef<HTMLElement>>('table');
  private readonly stash = viewChild.required<ElementRef<HTMLElement>>('stash');
  private readonly handle = signal<TableHandle<R> | null>(null);
  private footer: HTMLElement | null = null;

  constructor() {
    effect(() => {
      const handle = this.handle();
      if (!handle) return;
      const props: TableViewProps<R> = {
        rows: this.rows(),
        columns: this.columns(),
        actions: this.actions(),
        ariaLabel: this.ariaLabel(),
        empty: this.empty(),
        sortColumn: this.sortColumn(),
        sortDescending: this.sortDescending(),
        footer: this.footer !== null,
        onSort: (c) => this.sorted.emit(c),
        onLink: (row, column) => this.linked.emit({ row, column }),
        onOpen: (row) => this.opened.emit(row),
        onTag: (_row, choose) => this.tagged.emit(choose),
        onAction: (row, action) => this.acted.emit({ row, action }),
        onFooterHost: (slot) => {
          if (slot && this.footer && this.footer.parentElement !== slot)
            slot.appendChild(this.footer);
        },
      };
      handle.render(props);
    });
    void this.start();
  }

  private async start(): Promise<void> {
    await Promise.resolve();
    this.footer = this.stash().nativeElement.querySelector<HTMLElement>('[data-table-footer]');
    this.handle.set(
      (await this.mount(this.tableHost().nativeElement)) as unknown as TableHandle<R>,
    );
  }

  ngOnDestroy(): void {
    this.handle()?.destroy();
  }
}
