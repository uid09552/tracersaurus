import './generated/field-view.styles';
import { ReactNode, createElement as h } from 'react';
import { Root, createRoot } from 'react-dom/client';
import Checkbox from '@cloudscape-design/components/checkbox';
import DatePicker from '@cloudscape-design/components/date-picker';
import FormField from '@cloudscape-design/components/form-field';
import Input from '@cloudscape-design/components/input';
import Multiselect from '@cloudscape-design/components/multiselect';
import Select from '@cloudscape-design/components/select';
import Textarea from '@cloudscape-design/components/textarea';

export interface Option {
  value: string;
  label: string;
}

interface Common {
  label?: string;
  helper?: string;
  /** Marks the field; the message is shown by the page next to it, or here with `errorText`. */
  invalid?: boolean;
  errorText?: string;
  disabled?: boolean;
  ariaLabel?: string;
}

export type FieldProps =
  | (Common & {
      kind: 'input';
      value: string;
      type: string;
      placeholder?: string;
      /** For a date field: the last day (YYYY-MM-DD) that can be picked. Typing is not limited. */
      lastDate?: string;
      onChange: (value: string) => void;
    })
  | (Common & {
      kind: 'textarea';
      value: string;
      rows: number;
      onChange: (value: string) => void;
    })
  | (Common & {
      kind: 'select';
      value: string;
      options: readonly Option[];
      placeholder?: string;
      onChange: (value: string) => void;
    })
  | (Common & {
      kind: 'multiselect';
      value: readonly string[];
      options: readonly Option[];
      placeholder?: string;
      onChange: (value: string[]) => void;
    })
  | (Common & {
      kind: 'checkbox';
      checked: boolean;
      onChange: (checked: boolean) => void;
    });

export interface FieldHandle {
  render(props: FieldProps): void;
  destroy(): void;
}

/** The calendar's days are local midnights. */
const localDay = (day: Date) =>
  [day.getFullYear(), day.getMonth() + 1, day.getDate()]
    .map((part) => String(part).padStart(2, '0'))
    .join('-');

function control(p: FieldProps): ReactNode {
  switch (p.kind) {
    case 'input':
      return p.type === 'date'
        ? h(DatePicker, {
            value: p.value,
            placeholder: p.placeholder ?? 'YYYY-MM-DD',
            disabled: p.disabled,
            invalid: p.invalid,
            ariaLabel: p.ariaLabel ?? p.label,
            isDateEnabled: p.lastDate ? (day) => localDay(day) <= p.lastDate! : undefined,
            openCalendarAriaLabel: (selected) =>
              `Choose date${p.label ? `, ${p.label}` : ''}${selected ? `, selected date is ${selected}` : ''}`,
            nextMonthAriaLabel: 'Next month',
            previousMonthAriaLabel: 'Previous month',
            todayAriaLabel: 'Today',
            // Dates are typed or picked as 2027/01/20 and kept as 2027-01-20.
            onChange: (e) => p.onChange(e.detail.value),
          })
        : h(Input, {
            value: p.value,
            type: p.type === 'password' || p.type === 'number' ? p.type : 'text',
            placeholder: p.placeholder,
            disabled: p.disabled,
            invalid: p.invalid,
            ariaLabel: p.ariaLabel ?? p.label,
            onChange: (e) => p.onChange(e.detail.value),
          });
    case 'textarea':
      return h(Textarea, {
        value: p.value,
        rows: p.rows,
        disabled: p.disabled,
        invalid: p.invalid,
        ariaLabel: p.ariaLabel ?? p.label,
        onChange: (e) => p.onChange(e.detail.value),
      });
    case 'select':
      return h(Select, {
        selectedOption: p.options.find((o) => o.value === p.value) ?? null,
        options: [...p.options],
        placeholder: p.placeholder,
        disabled: p.disabled,
        invalid: p.invalid,
        expandToViewport: true,
        ariaLabel: p.ariaLabel ?? p.label,
        onChange: (e) => p.onChange(e.detail.selectedOption.value ?? ''),
      });
    case 'multiselect':
      return h(Multiselect, {
        selectedOptions: p.options.filter((o) => p.value.includes(o.value)),
        options: [...p.options],
        placeholder: p.placeholder,
        disabled: p.disabled,
        invalid: p.invalid,
        expandToViewport: true,
        ariaLabel: p.ariaLabel ?? p.label,
        onChange: (e) =>
          p.onChange(e.detail.selectedOptions.map((o) => o.value).filter((v): v is string => !!v)),
      });
    case 'checkbox':
      return h(
        Checkbox,
        {
          checked: p.checked,
          disabled: p.disabled,
          onChange: (e) => p.onChange(e.detail.checked),
        },
        p.label,
      );
  }
}

/** Mounts one Cloudscape form control, with its label, into `host`. */
export function mountField(host: HTMLElement): FieldHandle {
  const root: Root = createRoot(host);
  return {
    render: (p) =>
      root.render(
        p.kind === 'checkbox'
          ? control(p)
          : h(
              FormField,
              { label: p.label, description: p.helper, errorText: p.errorText, stretch: true },
              control(p),
            ),
      ),
    destroy: () => root.unmount(),
  };
}
