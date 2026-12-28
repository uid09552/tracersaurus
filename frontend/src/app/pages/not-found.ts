import { Component } from '@angular/core';
import { RouterLink } from '@angular/router';
import { IxEmptyState } from '@siemens/ix-angular/standalone';

/** An address the app does not know (REQ-NAV-007). The address is kept. */
@Component({
  selector: 'app-not-found',
  imports: [IxEmptyState, RouterLink],
  template: `
    <div data-testid="not-found">
      <h1 class="ix-text-h1" data-testid="page-title">Page not found</h1>
      <ix-empty-state header="There is no page at this address"></ix-empty-state>
      <p>Check the address, or go to the <a routerLink="/">dashboard</a>.</p>
    </div>
  `,
})
export class NotFound {}
