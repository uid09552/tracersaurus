import { Component, input } from '@angular/core';
import { Icon } from '../pages/dashboard/icon';

/** The head of an edit page: a large icon, the h1, a subtitle and optional actions. */
@Component({
  selector: 'app-page-header',
  imports: [Icon],
  template: `
    <app-icon class="icon" [name]="icon()" [size]="64" />
    <div class="text">
      <h1 class="ix-text-h1" [attr.data-testid]="titleTestId()">{{ heading() }}</h1>
      <p>{{ subtitle() }}</p>
    </div>
    <div class="actions"><ng-content /></div>
  `,
  styles: `
    :host {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      gap: var(--theme-space-4, 1rem);
      margin-block: var(--theme-space-3, 0.75rem);
      padding-block-end: var(--theme-space-2, 0.5rem);
      border-bottom: 1px solid var(--si-sys-color-border-3);
    }
    .icon {
      color: var(--si-sys-color-text-accent);
    }
    .text {
      flex: 1;
      min-width: 0;
      overflow-wrap: anywhere;
    }
    h1 {
      margin: 0;
    }
    p {
      margin: 0;
      color: var(--si-sys-color-text-weak);
    }
    .actions {
      display: flex;
      flex-wrap: wrap;
      gap: var(--theme-space-2, 0.5rem);
    }
  `,
})
export class PageHeader {
  readonly heading = input.required<string>();
  readonly subtitle = input.required<string>();
  readonly icon = input.required<string>();
  readonly titleTestId = input.required<string>();
}
