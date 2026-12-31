import './generated/modal-view.styles';
import { createElement as h } from 'react';
import { Root, createRoot } from 'react-dom/client';
import Modal from '@cloudscape-design/components/modal';

export interface ModalViewProps {
  visible: boolean;
  size: 'small' | 'medium' | 'large';
  onDismiss: () => void;
  /** Slots for the Angular elements of the header, the body and the footer. */
  onHeaderHost: (el: HTMLElement | null) => void;
  onBodyHost: (el: HTMLElement | null) => void;
  onFooterHost: (el: HTMLElement | null) => void;
}

export interface ModalHandle {
  render(props: ModalViewProps): void;
  destroy(): void;
}

/** Mounts a Cloudscape modal into `host` (the modal itself opens in a portal). */
export function mountModal(host: HTMLElement): ModalHandle {
  const root: Root = createRoot(host);
  return {
    render: (p) =>
      root.render(
        h(
          Modal,
          {
            visible: p.visible,
            size: p.size,
            onDismiss: p.onDismiss,
            closeAriaLabel: 'Close dialog',
            header: h('div', { ref: (el: HTMLDivElement | null) => p.onHeaderHost(el) }),
            footer: h('div', { ref: (el: HTMLDivElement | null) => p.onFooterHost(el) }),
          },
          h('div', { ref: (el: HTMLDivElement | null) => p.onBodyHost(el) }),
        ),
      ),
    destroy: () => root.unmount(),
  };
}
