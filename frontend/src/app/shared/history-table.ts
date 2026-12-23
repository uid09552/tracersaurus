import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  effect,
  inject,
  input,
  signal,
  untracked,
} from '@angular/core';
import { ApiError } from '../api/api';
import {
  HISTORY_API,
  provideHistoryApi,
  type ChangeInfo,
  type HistoryFilter,
} from '../api/history-api';
import { ErrorState } from '../states/error-state';
import { AutoMore } from './auto-more';
import { DataTable, type TableColumn } from './data-table';
import { formatDateTime } from './dates';
import { KINDS, describeChanges } from './history.logic';

/** The changes that match `filter`, newest first (REQ-AUD-003, REQ-AUD-004). */
@Component({
  selector: 'app-history',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  providers: [provideHistoryApi()],
  imports: [AutoMore, DataTable, ErrorState],
  template: `
    @if (error(); as e) {
      <app-error-state [title]="e.title" [traceId]="e.traceId" />
    } @else {
      <app-data-table
        testid="history-table"
        ariaLabel="Changes"
        empty="No changes"
        [rows]="changes()"
        [columns]="columns"
      />
      @if (next()) {
        <ix-button
          variant="secondary"
          data-testid="more-history"
          [appAutoMore]="next()"
          (click)="more()"
          >Show more</ix-button
        >
      }
    }
  `,
})
export class HistoryTable {
  readonly filter = input<HistoryFilter>({});

  private readonly api = inject(HISTORY_API);
  protected readonly changes = signal<ChangeInfo[]>([]);
  protected readonly next = signal<string | undefined>(undefined);
  protected readonly error = signal<ApiError | null>(null);
  private asked = 0;

  protected readonly columns: TableColumn<ChangeInfo>[] = [
    { id: 'at', header: 'When', testid: 'change-at', value: (c) => formatDateTime(c.at) },
    { id: 'who', header: 'Who', testid: 'change-who', value: (c) => c.actor.displayName },
    {
      id: 'what',
      header: 'What',
      testid: 'change-what',
      value: (c) => `${KINDS[c.entity] ?? c.entity} ${c.operation}d`,
    },
    { id: 'subject', header: 'Record', testid: 'change-subject', value: (c) => c.subject },
    { id: 'changes', header: 'Changes', testid: 'change-values', value: describeChanges },
  ];

  constructor() {
    effect(() => {
      const filter = this.filter();
      untracked(() => void this.load(filter));
    });
  }

  /** An answer to an earlier filter that arrives late is dropped. */
  private async load(filter: HistoryFilter, cursor?: string): Promise<void> {
    const ticket = ++this.asked;
    try {
      const page = await this.api.list(filter, cursor);
      if (ticket !== this.asked) return;
      this.changes.update((all) => (cursor ? [...all, ...page.items] : page.items));
      this.next.set(page.nextCursor);
      this.error.set(null);
    } catch (e) {
      if (ticket !== this.asked) return;
      this.error.set(e instanceof ApiError ? e : new ApiError(0, 'Request failed'));
    }
  }

  protected more(): void {
    void this.load(this.filter(), this.next());
  }
}
