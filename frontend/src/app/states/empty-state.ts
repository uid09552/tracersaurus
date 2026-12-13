import { Component, input } from '@angular/core';
import { IxEmptyState } from '@siemens/ix-angular/standalone';

/** Nothing to show yet: says what is missing (DESIGN.md, Empty states). */
@Component({
  selector: 'app-empty-state',
  imports: [IxEmptyState],
  template: `<ix-empty-state [header]="headline()" data-testid="empty-state"></ix-empty-state>`,
})
export class EmptyState {
  readonly headline = input.required<string>();
}
