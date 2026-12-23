import { CUSTOM_ELEMENTS_SCHEMA, Component, computed, signal } from '@angular/core';
import type { HistoryFilter } from '../../api/history-api';
import { AppInput, AppSelect } from '../../shared/fields';
import { HistoryTable } from '../../shared/history-table';
import { KINDS } from '../../shared/history.logic';
import { PageHeader } from '../../shared/page-header';
import { dayRange } from './audit-log.logic';

/** Every change in the tenant, searchable (REQ-AUD-003). */
@Component({
  selector: 'app-audit-log',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  imports: [AppInput, AppSelect, HistoryTable, PageHeader],
  template: `
    <app-page-header
      icon="history"
      titleTestId="page-title"
      heading="Audit log"
      subtitle="Who changed what and when, with the old and the new value"
    />
    <div class="filters">
      <app-input
        data-testid="history-search"
        label="Search"
        placeholder="Record, person or value"
        [value]="q()"
        (valueChange)="q.set($event.detail)"
      />
      <app-select
        data-testid="history-kind"
        label="Kind"
        [value]="kind()"
        (valueChange)="pick($event.detail)"
      >
        <ix-select-item label="All kinds" value="all" />
        @for (k of kinds; track k.value) {
          <ix-select-item [label]="k.label" [value]="k.value" />
        }
      </app-select>
      <app-input
        data-testid="history-from"
        label="From"
        type="date"
        [value]="from()"
        (valueChange)="from.set($event.detail)"
      />
      <app-input
        data-testid="history-to"
        label="To"
        type="date"
        [value]="to()"
        (valueChange)="to.set($event.detail)"
      />
    </div>
    <app-history [filter]="filter()" />
  `,
  styles: `
    .filters {
      display: flex;
      flex-wrap: wrap;
      align-items: flex-end;
      gap: var(--theme-space-3, 0.75rem);
      margin-block: var(--theme-space-3, 0.75rem);
    }
    .filters > * {
      min-width: 14rem;
    }
  `,
})
export class AuditLog {
  protected readonly q = signal('');
  protected readonly kind = signal('all');
  protected readonly from = signal('');
  protected readonly to = signal('');
  protected readonly kinds = Object.entries(KINDS).map(([value, label]) => ({ value, label }));

  protected readonly filter = computed<HistoryFilter>(() => ({
    q: this.q().trim(),
    entity: this.kind() === 'all' ? '' : this.kind(),
    ...dayRange(this.from(), this.to()),
  }));

  protected pick(value: string | string[]): void {
    this.kind.set(Array.isArray(value) ? (value[0] ?? 'all') : value);
  }
}
