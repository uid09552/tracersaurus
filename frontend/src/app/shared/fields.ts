import {
  CUSTOM_ELEMENTS_SCHEMA,
  Component,
  Directive,
  AfterContentChecked,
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
import type { FieldHandle, FieldProps, Option } from '../cloudscape/field-view';

/** Loads and mounts a Cloudscape form control. A token so tests can replace the React tree. */
export const MOUNT_FIELD = new InjectionToken<(host: HTMLElement) => Promise<FieldHandle>>(
  'MOUNT_FIELD',
  {
    providedIn: 'root',
    factory: () => async (host) => (await import('../cloudscape/field-view')).mountField(host),
  },
);

/** What the old iX controls emitted: the new value in `detail`. */
export interface Changed<T> {
  detail: T;
}

/** The part all fields share: a React root in a div, kept up to date by `props()`. */
@Directive()
abstract class FieldBase implements OnDestroy {
  private readonly mount = inject(MOUNT_FIELD);
  private readonly view = viewChild.required<ElementRef<HTMLElement>>('view');
  private readonly handle = signal<FieldHandle | null>(null);
  protected readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  private destroyed = false;

  protected abstract props(): FieldProps;

  constructor() {
    effect(() => {
      const handle = this.handle();
      if (!handle) return;
      const props = this.props();
      untracked(() => handle.render(props));
    });
    void Promise.resolve().then(async () => {
      const handle = await this.mount(this.view().nativeElement);
      if (this.destroyed) handle.destroy();
      else {
        // Render at once: the effect below runs only with the next change detection.
        handle.render(untracked(() => this.props()));
        this.handle.set(handle);
      }
    });
  }

  ngOnDestroy(): void {
    this.destroyed = true;
    this.handle()?.destroy();
  }
}

const TEMPLATE = `<div #view></div>`;
const STYLES = `:host { display: block; }`;

/** A text, number, password or date field. */
@Component({ selector: 'app-input', template: TEMPLATE, styles: STYLES })
export class AppInput extends FieldBase {
  readonly label = input('');
  readonly value = input('');
  readonly type = input('text');
  readonly placeholder = input('');
  readonly helperText = input('');
  readonly invalidText = input('');
  readonly invalid = input(false);
  readonly disabled = input(false);
  readonly ariaLabel = input('', { alias: 'aria-label' });
  /** For a date field: the last day that can be picked in the calendar. */
  readonly lastDate = input('');
  readonly valueChange = output<Changed<string>>();

  protected props(): FieldProps {
    return {
      kind: 'input',
      lastDate: this.lastDate() || undefined,
      label: this.label() || undefined,
      value: this.value(),
      type: this.type(),
      placeholder: this.placeholder() || undefined,
      helper: this.helperText() || undefined,
      invalid: this.invalid() || !!this.invalidText(),
      errorText: this.invalidText() || undefined,
      disabled: this.disabled(),
      ariaLabel: this.ariaLabel() || undefined,
      onChange: (v) => this.valueChange.emit({ detail: v }),
    };
  }
}

/** A multi-line text field. */
@Component({ selector: 'app-textarea', template: TEMPLATE, styles: STYLES })
export class AppTextarea extends FieldBase {
  readonly label = input('');
  readonly value = input('');
  readonly rows = input(5);
  readonly helperText = input('');
  readonly invalid = input(false);
  readonly disabled = input(false);
  readonly valueChange = output<Changed<string>>();

  protected props(): FieldProps {
    return {
      kind: 'textarea',
      label: this.label() || undefined,
      value: this.value(),
      rows: this.rows(),
      helper: this.helperText() || undefined,
      invalid: this.invalid(),
      disabled: this.disabled(),
      onChange: (v) => this.valueChange.emit({ detail: v }),
    };
  }
}

/** A check box with its label. */
@Component({
  selector: 'app-checkbox',
  template: TEMPLATE,
  styles: ':host { display: inline-block; }',
})
export class AppCheckbox extends FieldBase {
  readonly label = input('');
  readonly checked = input(false);
  readonly disabled = input(false);
  readonly checkedChange = output<Changed<boolean>>();

  protected props(): FieldProps {
    return {
      kind: 'checkbox',
      label: this.label(),
      checked: this.checked(),
      disabled: this.disabled(),
      onChange: (v) => this.checkedChange.emit({ detail: v }),
    };
  }
}

type ItemElement = HTMLElement & { label?: string; value?: string };

/**
 * A drop-down list. The choices are `<ix-select-item label value>` elements inside it (they
 * are only read, not shown); `mode="multiple"` allows several.
 */
@Component({
  selector: 'app-select',
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  template: `<div #view></div>
    <div #items class="items"><ng-content /></div>`,
  styles: `
    :host {
      display: block;
      min-width: 12rem;
    }
    .items {
      display: none;
    }
  `,
})
export class AppSelect extends FieldBase implements AfterContentChecked {
  readonly label = input('');
  readonly value = input<string | readonly string[]>('');
  readonly mode = input('single');
  readonly i18nPlaceholder = input('');
  readonly helperText = input('');
  readonly invalid = input(false);
  readonly disabled = input(false);
  readonly ariaLabel = input('', { alias: 'aria-label' });
  readonly valueChange = output<Changed<string | string[]>>();

  private readonly itemsRef = viewChild.required<ElementRef<HTMLElement>>('items');
  private readonly options = signal<readonly Option[]>([]);

  constructor() {
    super();
    // Old code and tests read and set the element's value.
    Object.defineProperty(this.host.nativeElement, 'value', {
      get: () => this.value(),
      configurable: true,
    });
    // The tests change the value the way the old element did: with a `valueChange` event.
    this.host.nativeElement.addEventListener('valueChange', (event) => {
      if (event instanceof CustomEvent) this.valueChange.emit({ detail: event.detail });
    });
  }

  ngAfterContentChecked(): void {
    // The items are read each round: their labels can be bound and change without a DOM event.
    const next = Array.from(
      this.itemsRef().nativeElement.querySelectorAll<ItemElement>('ix-select-item'),
    ).map((el) => ({
      value: el.value ?? el.getAttribute('value') ?? '',
      label: el.label ?? el.getAttribute('label') ?? '',
    }));
    const now = this.options();
    if (
      next.length !== now.length ||
      next.some((o, i) => o.value !== now[i].value || o.label !== now[i].label)
    ) {
      this.options.set(next);
    }
  }

  protected props(): FieldProps {
    const common = {
      label: this.label() || undefined,
      helper: this.helperText() || undefined,
      invalid: this.invalid(),
      disabled: this.disabled(),
      ariaLabel: this.ariaLabel() || undefined,
      placeholder: this.i18nPlaceholder() || undefined,
      options: this.options(),
    };
    const value = this.value();
    if (this.mode() === 'multiple') {
      return {
        kind: 'multiselect',
        ...common,
        value: Array.isArray(value) ? value : value ? [value as string] : [],
        onChange: (v) => this.valueChange.emit({ detail: v }),
      };
    }
    return {
      kind: 'select',
      ...common,
      value: Array.isArray(value) ? ((value[0] as string | undefined) ?? '') : (value as string),
      onChange: (v) => this.valueChange.emit({ detail: v }),
    };
  }
}
