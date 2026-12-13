import { Component, input } from '@angular/core';

/** A failed load. Shows the `traceId` from the problem response so the request can be found in the logs. */
@Component({
  selector: 'app-error-state',
  template: `
    <section role="alert" data-testid="error-state">
      <h1 class="ix-text-h1">Something went wrong</h1>
      <p data-testid="error-title">{{ title() }}</p>
      @if (traceId(); as id) {
        <p data-testid="error-trace-id">
          Trace ID: <code>{{ id }}</code>
        </p>
      }
    </section>
  `,
})
export class ErrorState {
  readonly title = input.required<string>();
  readonly traceId = input<string>();
}
