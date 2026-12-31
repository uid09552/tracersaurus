import './generated/attribute-editor-view.styles';
import { createElement as h } from 'react';
import { Root, createRoot } from 'react-dom/client';
import AttributeEditor from '@cloudscape-design/components/attribute-editor';
import Autosuggest from '@cloudscape-design/components/autosuggest';
import Input from '@cloudscape-design/components/input';

export interface AttributeRow {
  key: string;
  value: string;
}

export interface RowErrors {
  key?: string;
  value?: string;
}

export interface AttributeEditorProps {
  rows: readonly AttributeRow[];
  errors: readonly RowErrors[];
  suggestions: readonly string[];
  /** The singular noun of what is edited, e.g. "tag". */
  noun: string;
  onChange: (index: number, field: 'key' | 'value', text: string) => void;
  onAdd: () => void;
  onRemove: (index: number) => void;
}

export interface AttributeEditorHandle {
  render(props: AttributeEditorProps): void;
  destroy(): void;
}

/** Mounts a Cloudscape attribute editor (key/value pairs) into `host`. */
export function mountAttributeEditor(host: HTMLElement): AttributeEditorHandle {
  const root: Root = createRoot(host);
  return {
    render: (p) =>
      root.render(
        h(AttributeEditor<AttributeRow>, {
          items: [...p.rows],
          addButtonText: `Add ${p.noun}`,
          removeButtonText: 'Remove',
          removeButtonAriaLabel: (item) => `Remove ${p.noun} ${item.key}`.trim(),
          empty: `No ${p.noun}s.`,
          onAddButtonClick: p.onAdd,
          onRemoveButtonClick: (e) => p.onRemove(e.detail.itemIndex),
          definition: [
            {
              label: 'Key',
              errorText: (_item, index) => p.errors[index]?.key,
              control: (item, index) =>
                h(
                  'div',
                  { 'data-testid': 'tag-key-input' },
                  p.suggestions.length > 0
                    ? h(Autosuggest, {
                        value: item.key,
                        options: p.suggestions.map((s) => ({ value: s })),
                        enteredTextLabel: (v: string) => `Use: ${v}`,
                        ariaLabel: `Key ${index + 1}`,
                        onChange: (e) => p.onChange(index, 'key', e.detail.value),
                      })
                    : h(Input, {
                        value: item.key,
                        ariaLabel: `Key ${index + 1}`,
                        onChange: (e) => p.onChange(index, 'key', e.detail.value),
                      }),
                ),
            },
            {
              label: 'Value',
              errorText: (_item, index) => p.errors[index]?.value,
              control: (item, index) =>
                h(
                  'div',
                  { 'data-testid': 'tag-value-input' },
                  h(Input, {
                    value: item.value,
                    ariaLabel: `Value ${index + 1}`,
                    onChange: (e) => p.onChange(index, 'value', e.detail.value),
                  }),
                ),
            },
          ],
        }),
      ),
    destroy: () => root.unmount(),
  };
}
