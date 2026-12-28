import { CUSTOM_ELEMENTS_SCHEMA, Component, input, output } from '@angular/core';
import { AppInput, AppSelect } from '../../shared/fields';
import type { ReleaseDraft } from './release-form.logic';

type Choice = { id: string; name: string };

/**
 * The fields of a new release: service, version, the first stage with its date, and the release
 * train. The calendar's "Add release" and the releases page's "New release" use them.
 */
@Component({
  selector: 'app-release-fields',
  imports: [AppInput, AppSelect],
  schemas: [CUSTOM_ELEMENTS_SCHEMA],
  template: `
    <app-select
      data-testid="edit-service"
      label="Service"
      i18nPlaceholder="Choose a service"
      [value]="draft().serviceId"
      (valueChange)="pick('serviceId', $event.detail)"
    >
      @for (s of services(); track s.id) {
        <ix-select-item [label]="s.name" [value]="s.id" />
      }
    </app-select>
    @if (errors()['serviceId']; as message) {
      <p role="alert">{{ message }}</p>
    }
    <app-input
      data-testid="edit-version"
      label="Version (a new one is created)"
      [value]="draft().version"
      [invalid]="!!errors()['version']"
      (valueChange)="set('version', $event.detail)"
    />
    @if (errors()['version']; as message) {
      <p role="alert">{{ message }}</p>
    }
    <app-select
      data-testid="edit-stage"
      label="Stage"
      i18nPlaceholder="Choose a stage"
      [value]="draft().stageId"
      (valueChange)="pick('stageId', $event.detail)"
    >
      @for (s of stages(); track s.id) {
        <ix-select-item [label]="s.name" [value]="s.id" />
      }
    </app-select>
    @if (errors()['stageId']; as message) {
      <p role="alert">{{ message }}</p>
    }
    <app-select
      data-testid="edit-kind"
      label="State"
      [value]="draft().kind"
      (valueChange)="pick('kind', $event.detail)"
    >
      <ix-select-item label="Planned" value="planned" />
      <ix-select-item label="Released" value="released" />
    </app-select>
    @if (draft().kind === 'planned') {
      <app-input
        data-testid="edit-date"
        label="Planned date"
        type="date"
        [value]="draft().date"
        [invalid]="!!errors()['plannedDate']"
        (valueChange)="set('date', $event.detail)"
      />
      @if (errors()['plannedDate']; as message) {
        <p role="alert">{{ message }}</p>
      }
    } @else {
      <app-input
        data-testid="edit-actual"
        label="Release date (blank: now)"
        type="date"
        [value]="draft().actualAt"
        [invalid]="!!errors()['actualAt']"
        (valueChange)="set('actualAt', $event.detail)"
      />
      @if (errors()['actualAt']; as message) {
        <p role="alert">{{ message }}</p>
      }
    }
    <app-select
      data-testid="edit-train"
      label="Release train"
      [value]="draft().trainId || 'none'"
      (valueChange)="pickTrain($event.detail)"
    >
      <ix-select-item label="None" value="none" />
      @for (t of trains(); track t.id) {
        <ix-select-item [label]="t.name" [value]="t.id" />
      }
    </app-select>
  `,
  styles: `
    :host {
      display: grid;
      gap: 0.75rem;
    }
    p {
      margin: 0;
      color: var(--cs-err-text);
    }
  `,
})
export class ReleaseFields {
  readonly draft = input.required<ReleaseDraft>();
  readonly services = input.required<readonly Choice[]>();
  readonly stages = input.required<readonly Choice[]>();
  readonly trains = input.required<readonly Choice[]>();
  readonly errors = input.required<Record<string, string>>();
  readonly changed = output<{ field: keyof ReleaseDraft; value: string }>();

  protected set(field: keyof ReleaseDraft, value: string): void {
    this.changed.emit({ field, value });
  }

  protected pick(field: keyof ReleaseDraft, value: string | string[]): void {
    this.set(field, Array.isArray(value) ? (value[0] ?? '') : value);
  }

  protected pickTrain(value: string | string[]): void {
    const id = Array.isArray(value) ? (value[0] ?? '') : value;
    this.set('trainId', id === 'none' ? '' : id);
  }
}
