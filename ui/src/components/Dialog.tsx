import { useEffect, useId, useRef, type ReactNode } from 'react';
import { X } from 'lucide-react';

interface Props {
  open: boolean;
  onClose: () => void;
  title: string;
  /** Hide the heading from view (it is still read out). */
  bare?: boolean;
  className?: string;
  children: ReactNode;
}

/**
 * The browser's own modal dialog: it keeps the keyboard inside, closes on Esc, and gives the
 * keyboard back to where it was when it closes.
 */
export function Dialog({ open, onClose, title, bare = false, className = '', children }: Props) {
  const ref = useRef<HTMLDialogElement>(null);
  const heading = useId();

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    if (open && !dialog.open) {
      dialog.showModal();
      dialog.querySelector<HTMLElement>('[data-autofocus]')?.focus();
    } else if (!open && dialog.open) {
      dialog.close();
    }
  }, [open]);

  return (
    <dialog
      ref={ref}
      className={`dialog ${className}`}
      aria-labelledby={heading}
      onClose={onClose}
      onMouseDown={(event) => {
        if (event.target === ref.current) onClose(); // a click beside the dialog
      }}
    >
      {open && (
        <div className="dialog-body">
          <header className={bare ? 'sr-only' : 'dialog-head'}>
            <h2 id={heading}>{title}</h2>
            {!bare && (
              <button type="button" className="icon-btn" aria-label="Close" onClick={onClose}>
                <X size={18} />
              </button>
            )}
          </header>
          {children}
        </div>
      )}
    </dialog>
  );
}
