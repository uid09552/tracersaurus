import { Component, inject } from '@angular/core';
import { ActivatedRoute } from '@angular/router';

/** A placeholder page: the heading comes from the route's `title`. */
@Component({
  selector: 'app-page',
  template: `
    <h1 class="ix-text-h1" data-testid="page-title">{{ title }}</h1>
    <p data-testid="page-placeholder">This page is not built yet.</p>
  `,
})
export class Page {
  protected readonly title = inject(ActivatedRoute).snapshot.title ?? '';
}
