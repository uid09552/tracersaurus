import {
  Component,
  ElementRef,
  InjectionToken,
  OnDestroy,
  effect,
  inject,
  input,
  output,
  signal,
  untracked,
  viewChild,
} from '@angular/core';
import type {
  AttributeEditorHandle,
  AttributeRow,
  RowErrors,
} from '../cloudscape/attribute-editor-view';
import { checkTag } from '../pages/settings/settings.logic';

/** What the editor reports: the valid pairs, and whether every filled row is valid. */
export interface AttributesEdit {
  value: Record<string, string>;
  valid: boolean;
}

/** Loads and mounts the Cloudscape attribute editor. A token so tests can replace it. */
export const MOUNT_ATTRIBUTES = new InjectionToken<
  (host: HTMLElement) => Promise<AttributeEditorHandle>
>('MOUNT_ATTRIBUTES', {
  providedIn: 'root',
  factory: () => async (host) =>
    (await import('../cloudscape/attribute-editor-view')).mountAttributeEditor(host),
});

/** Checks the pairs of a list of rows; rows that are entirely empty are ignored. */
export function evaluate(rows: readonly AttributeRow[]): {
  edit: AttributesEdit;
  errors: RowErrors[];
} {
  const errors: RowErrors[] = rows.map(() => ({}));
  const value: Record<string, string> = {};
  let valid = true;
  rows.forEach((row, i) => {
    const key = row.key.trim();
    if (!key && !row.value) return;
    const others = Object.fromEntries(
      rows
        .filter((r, j) => j !== i && r.key.trim())
        .map((r) => [r.key.trim(), r.value] as [string, string]),
    );
    const message = checkTag(key, row.value, others);
    if (message) {
      valid = false;
      errors[i] = row.value.length > 256 ? { value: message } : { key: message };
    } else {
      value[key] = row.value;
    }
  });
  return { edit: { value, valid }, errors };
}

const canonical = (v: Record<string, string>): string =>
  JSON.stringify(Object.entries(v).sort(([a], [b]) => a.localeCompare(b)));

/**
 * Edits key/value pairs with the Cloudscape attribute editor: add and remove rows,
 * inline errors, key suggestions. It reports the valid pairs through `edited`.
 */
@Component({
  selector: 'app-attribute-editor',
  template: `<div #host data-testid="attribute-editor"></div>`,
  styles: `
    :host {
      display: block;
    }
  `,
})
export class AttributeEditorPanel implements OnDestroy {
  readonly value = input.required<Record<string, string>>();
  readonly suggestions = input<readonly string[]>([]);
  readonly noun = input('tag');
  readonly edited = output<AttributesEdit>();

  private readonly mount = inject(MOUNT_ATTRIBUTES);
  private readonly host = viewChild.required<ElementRef<HTMLElement>>('host');
  private readonly handle = signal<AttributeEditorHandle | null>(null);
  protected readonly rows = signal<AttributeRow[]>([]);

  constructor() {
    // A new value from outside (load, save, reset) replaces the rows; our own echo does not.
    effect(() => {
      const incoming = this.value();
      untracked(() => {
        const mine = evaluate(this.rows()).edit.value;
        if (canonical(mine) !== canonical(incoming)) {
          this.rows.set(
            Object.entries(incoming)
              .sort(([a], [b]) => a.localeCompare(b))
              .map(([key, value]) => ({ key, value })),
          );
        }
      });
    });
    effect(() => {
      const handle = this.handle();
      if (!handle) return;
      const rows = this.rows();
      const { errors } = evaluate(rows);
      handle.render({
        rows,
        errors,
        suggestions: this.suggestions(),
        noun: this.noun(),
        onChange: (index, field, text) => {
          this.set(this.rows().map((r, i) => (i === index ? { ...r, [field]: text } : r)));
        },
        onAdd: () => this.rows.update((now) => [...now, { key: '', value: '' }]),
        onRemove: (index) => this.set(this.rows().filter((_, i) => i !== index)),
      });
    });
    void this.start();
  }

  private set(rows: AttributeRow[]): void {
    this.rows.set(rows);
    this.edited.emit(evaluate(rows).edit);
  }

  private async start(): Promise<void> {
    await Promise.resolve();
    this.handle.set(await this.mount(this.host().nativeElement));
  }

  ngOnDestroy(): void {
    this.handle()?.destroy();
  }
}
