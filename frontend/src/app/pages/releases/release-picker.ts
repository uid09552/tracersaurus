import { Component, DestroyRef, inject, input, output, signal } from '@angular/core';
import type { ReleaseSummary } from '../../api/generated/types.gen';
import { RELEASES_API } from '../../api/releases-api';
import { AppInput } from '../../shared/fields';
import { Latest } from './latest';
import { asApiError } from './release-detail';

/** A search by service, project or version within the time range of the Releases tab. */
@Component({
  selector: 'app-release-picker',
  imports: [AppInput],
  template: `
    <app-input
      data-testid="release-search"
      label="Find a release"
      placeholder="Service, project or version"
      [value]="text()"
      (valueChange)="type($event.detail)"
    />
    <p role="status" class="weak">{{ note() }}</p>
    @if (matches().length > 0) {
      <ul aria-label="Matching releases">
        @for (r of matches(); track r.serviceVersionId) {
          <li>
            <button type="button" (click)="choose(r.serviceVersionId)">
              {{ r.serviceName }} {{ r.version }} ({{ r.projectName }})
            </button>
          </li>
        }
      </ul>
    }
  `,
  styles: `
    :host {
      display: block;
      position: relative;
      flex: 1 1 16rem;
      max-width: 26rem;
    }
    p {
      margin: 0;
    }
    ul {
      position: absolute;
      z-index: 3;
      width: 100%;
      max-height: 20rem;
      overflow: auto;
      margin: 0;
      padding: 4px;
      border: 1px solid var(--cs-input-border);
      border-radius: 8px;
      background: var(--cs-container);
      list-style: none;
    }
    button {
      width: 100%;
      padding: 6px 8px;
      border: 0;
      border-radius: 6px;
      background: none;
      color: inherit;
      font: inherit;
      text-align: start;
      overflow-wrap: anywhere;
      cursor: pointer;
    }
    button:hover {
      background: var(--cs-hover);
    }
  `,
})
export class ReleasePicker {
  readonly range = input.required<{ from: string; to: string }>();
  readonly picked = output<string>();

  private readonly api = inject(RELEASES_API);
  protected readonly text = signal('');
  protected readonly matches = signal<ReleaseSummary[]>([]);
  protected readonly note = signal('');
  private readonly latest = new Latest();
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor() {
    inject(DestroyRef).onDestroy(() => clearTimeout(this.timer));
  }

  protected type(text: string): void {
    this.text.set(text);
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.search(), 200);
  }

  private async search(): Promise<void> {
    const current = this.latest.take();
    const q = this.text().slice(0, 100);
    if (q.length < 2) {
      this.matches.set([]);
      this.note.set('');
      return;
    }
    try {
      const page = await this.api.list({ ...this.range(), q, sort: 'serviceName' });
      if (!current()) return;
      this.matches.set(page.items);
      const n = page.items.length;
      this.note.set(
        page.nextCursor
          ? `The first ${n} matches. Type more to narrow them.`
          : `${n} ${n === 1 ? 'match' : 'matches'}`,
      );
    } catch (e) {
      if (!current()) return;
      const error = asApiError(e);
      this.matches.set([]);
      this.note.set(
        error.status === 422
          ? 'Too many releases. Choose a shorter range on the Releases tab.'
          : `${error.title}. Trace ID: ${error.traceId ?? 'none'}`,
      );
    }
  }

  protected choose(id: string): void {
    clearTimeout(this.timer);
    this.latest.take();
    this.text.set('');
    this.matches.set([]);
    this.note.set('');
    this.picked.emit(id);
  }
}
