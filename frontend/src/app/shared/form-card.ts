import { CUSTOM_ELEMENTS_SCHEMA, Component, input } from '@angular/core';
import { Icon } from '../pages/dashboard/icon';

/** A section of an edit page: a card with an icon and a title. */
@Component({
  selector: 'app-form-card',
  imports: [Icon],
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  host: { '[class.compact]': 'compact()' },
  template: `
    <section [attr.aria-labelledby]="headingId()">
      <header>
        <app-icon [name]="icon()" [size]="20" />
        <h2 [id]="headingId()">
          <ix-typography [format]="compact() ? 'h5' : 'h4'">{{ heading() }}</ix-typography>
        </h2>
        <div class="actions"><ng-content select="[cardActions]" /></div>
      </header>
      <div class="body"><ng-content /></div>
    </section>
  `,
  styles: `
    :host {
      display: block;
      margin-block: var(--theme-space-4, 1rem);
    }
    section {
      overflow: hidden;
      border: 1px solid var(--si-sys-color-border-3);
      border-radius: var(--theme-space-2, 0.5rem);
      background: var(--si-sys-color-background-1);
    }
    header {
      display: flex;
      align-items: center;
      gap: var(--theme-space-3, 0.75rem);
      padding: var(--theme-space-2, 0.5rem) var(--theme-space-4, 1rem);
      background: var(--form-card-header-background, var(--si-sys-color-background-2));
      color: var(--form-card-header-color, var(--si-sys-color-text-primary));
    }
    h2 {
      margin: 0;
      display: flex;
    }
    ix-typography {
      color: inherit;
    }
    .actions {
      display: flex;
      gap: var(--theme-space-2, 0.5rem);
      margin-inline-start: auto;
      border-radius: var(--theme-space-1, 0.25rem);
    }
    .actions:empty {
      display: none;
    }
    .body {
      padding: var(--theme-space-4, 1rem) var(--theme-space-6, 1.5rem);
    }
    :host(.compact) {
      margin-block: var(--theme-space-2, 0.5rem);
    }
    :host(.compact) .body {
      padding: var(--theme-space-3, 0.75rem) var(--theme-space-4, 1rem);
    }
  `,
})
export class FormCard {
  readonly heading = input.required<string>();
  readonly headingId = input.required<string>();
  readonly icon = input.required<string>();
  readonly compact = input(false);
}
