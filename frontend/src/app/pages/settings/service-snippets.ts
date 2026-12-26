import { CUSTOM_ELEMENTS_SCHEMA, Component, computed, input, signal } from '@angular/core';
import { Snippet, SnippetTarget, versionSnippets } from './snippets.logic';

/**
 * Ready-made curl commands for the versions of one service (REQ-SVC-007),
 * each folded under its title and copied with one click.
 */
@Component({
  selector: 'app-service-snippets',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  template: `
    <p class="hint">
      Set your key first: <code>export TRACERSAURUS_KEY=trsk_…</code>. Create one in
      <a href="/settings">Settings</a>; changes need the role <code>user</code>.
    </p>
    @for (s of snippets(); track s.id) {
      <details [attr.data-testid]="'snippet-' + s.id" [open]="s.id === 'register'">
        <summary>{{ s.title }}</summary>
        <pre tabindex="0">{{ s.command }}</pre>
        <ix-button variant="secondary" data-testid="copy-snippet" (click)="copy(s)">Copy</ix-button>
        @if (copied() === s.id) {
          <span role="status" data-testid="copied-snippet">Copied to the clipboard.</span>
        }
      </details>
    }
  `,
  styles: `
    .hint {
      color: var(--theme-color-soft-text);
    }
    details {
      padding-block: var(--theme-space-2, 0.5rem);
      border-bottom: 1px solid var(--theme-color-soft-bdr);
    }
    summary {
      cursor: pointer;
      font-weight: 600;
    }
    pre {
      white-space: pre-wrap;
      overflow-wrap: anywhere;
      font-size: 0.8125rem;
      padding: var(--theme-space-2, 0.5rem);
      border: 1px solid var(--theme-color-soft-bdr);
      border-radius: 0.5rem;
    }
  `,
})
export class ServiceSnippets {
  readonly service = input.required<SnippetTarget>();
  readonly stages = input.required<{ id: string; name: string }[]>();

  protected readonly snippets = computed(() =>
    versionSnippets(location.origin, this.service(), this.stages()),
  );
  protected readonly copied = signal('');

  protected async copy(snippet: Snippet): Promise<void> {
    try {
      await navigator.clipboard.writeText(snippet.command);
      this.copied.set(snippet.id);
    } catch {
      this.copied.set('');
    }
  }
}
