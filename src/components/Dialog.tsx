import { useEffect, useRef } from 'react';

export interface DialogProps {
  open?: boolean;
  onClose: () => void;
  role?: 'dialog' | 'alertdialog';
  ariaLabel?: string;
  ariaLabelledBy?: string;
  overlayClassName?: string;
  panelClassName?: string;
  initialFocusRef?: React.RefObject<HTMLElement | null>;
  closeOnOverlayClick?: boolean;
  closeOnEscape?: boolean;
  children: React.ReactNode;
}

const openDialogStack: number[] = [];
let nextDialogId = 1;

const FOCUSABLE_SELECTOR = [
  'a[href]',
  'area[href]',
  'button:not([disabled])',
  'input:not([disabled]):not([type="hidden"])',
  'select:not([disabled])',
  'textarea:not([disabled])',
  'iframe',
  'object',
  'embed',
  'summary',
  'audio[controls]',
  'video[controls]',
  '[contenteditable]:not([contenteditable="false"])',
  '[tabindex]:not([tabindex="-1"])',
].join(',');

const DEFAULT_OVERLAY_CLASS =
  'fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4';
const DEFAULT_PANEL_CLASS =
  'bg-[var(--surface)] border border-[var(--border-strong)] rounded-[6px] max-w-md w-full p-5 shadow-md';

function isElementEnabled(el: HTMLElement): boolean {
  if (el.hasAttribute('disabled')) {
    return false;
  }
  if (typeof el.matches === 'function' && el.matches(':disabled')) {
    return false;
  }
  return true;
}

function isElementVisible(el: HTMLElement, boundary?: HTMLElement | null): boolean {
  if (el.closest('[hidden], [inert]')) {
    return false;
  }
  const style = window.getComputedStyle(el);
  if (style.visibility === 'hidden') {
    return false;
  }
  let cur: HTMLElement | null = el;
  while (cur) {
    if (window.getComputedStyle(cur).display === 'none') {
      return false;
    }
    if (cur === boundary) {
      break;
    }
    cur = cur.parentElement;
  }
  return true;
}

function getFocusableElements(container: HTMLElement): HTMLElement[] {
  const nodes = Array.from(container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR));
  return nodes.filter(
    (el) => el.tabIndex >= 0 && isElementEnabled(el) && isElementVisible(el, container)
  );
}

function removeFromStack(id: number) {
  const idx = openDialogStack.lastIndexOf(id);
  if (idx !== -1) {
    openDialogStack.splice(idx, 1);
  }
}

export default function Dialog({
  open = true,
  onClose,
  role = 'dialog',
  ariaLabel,
  ariaLabelledBy,
  overlayClassName,
  panelClassName,
  initialFocusRef,
  closeOnOverlayClick = true,
  closeOnEscape = true,
  children,
}: DialogProps) {
  const idRef = useRef<number | null>(null);
  if (idRef.current === null) {
    idRef.current = nextDialogId++;
  }
  const dialogId = idRef.current;

  const panelRef = useRef<HTMLDivElement>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const closeOnEscapeRef = useRef(closeOnEscape);
  closeOnEscapeRef.current = closeOnEscape;
  const initialFocusRefRef = useRef(initialFocusRef);
  initialFocusRefRef.current = initialFocusRef;

  useEffect(() => {
    if (!open) return;

    const previouslyFocused =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;

    removeFromStack(dialogId);
    openDialogStack.push(dialogId);

    const panel = panelRef.current;
    if (panel) {
      const initialTarget = initialFocusRefRef.current?.current ?? null;
      if (initialTarget && isElementEnabled(initialTarget) && isElementVisible(initialTarget, panel)) {
        initialTarget.focus();
      } else {
        const focusables = getFocusableElements(panel);
        if (focusables.length > 0) {
          focusables[0].focus();
        } else {
          panel.focus();
        }
      }
    }

    const isTopmost = () =>
      openDialogStack.length > 0 && openDialogStack[openDialogStack.length - 1] === dialogId;

    const onKeyDown = (e: KeyboardEvent) => {
      if (!isTopmost()) return;

      if (e.key === 'Escape') {
        if (e.defaultPrevented) return;
        e.preventDefault();
        e.stopPropagation();
        if (closeOnEscapeRef.current) {
          onCloseRef.current();
        }
        return;
      }

      if (e.key === 'Tab') {
        const currentPanel = panelRef.current;
        if (!currentPanel) return;

        const focusables = getFocusableElements(currentPanel);
        if (focusables.length === 0) {
          e.preventDefault();
          currentPanel.focus();
          return;
        }

        const first = focusables[0];
        const last = focusables[focusables.length - 1];
        const active = document.activeElement;

        if (e.shiftKey) {
          if (
            active === first ||
            active === currentPanel ||
            !currentPanel.contains(active) ||
            (active instanceof Node &&
              (first.compareDocumentPosition(active) & Node.DOCUMENT_POSITION_PRECEDING) !== 0)
          ) {
            e.preventDefault();
            last.focus();
          }
        } else if (
          active === last ||
          active === currentPanel ||
          !currentPanel.contains(active) ||
          (active instanceof Node &&
            (last.compareDocumentPosition(active) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0)
        ) {
          e.preventDefault();
          first.focus();
        }
      }
    };

    const onDmEscape = () => {
      if (!isTopmost()) return;
      if (closeOnEscapeRef.current) {
        onCloseRef.current();
      }
    };

    document.addEventListener('keydown', onKeyDown);
    window.addEventListener('dm:escape', onDmEscape);

    return () => {
      document.removeEventListener('keydown', onKeyDown);
      window.removeEventListener('dm:escape', onDmEscape);
      removeFromStack(dialogId);
      if (previouslyFocused && previouslyFocused.isConnected) {
        previouslyFocused.focus();
      }
    };
  }, [open, dialogId]);

  if (!open) {
    return null;
  }

  return (
    <div
      className={overlayClassName ?? DEFAULT_OVERLAY_CLASS}
      onClick={(e) => {
        if (closeOnOverlayClick && e.target === e.currentTarget) {
          onClose();
        }
      }}
    >
      <div
        ref={panelRef}
        role={role}
        aria-modal="true"
        aria-label={ariaLabel}
        aria-labelledby={ariaLabelledBy}
        tabIndex={-1}
        className={panelClassName ?? DEFAULT_PANEL_CLASS}
        onClick={(e) => e.stopPropagation()}
      >
        {children}
      </div>
    </div>
  );
}
