import { useCallback, useState, type ReactNode } from "react";

interface Props {
  label: string;
  className?: string;
  /** Esc, or a click outside unless `sticky`. */
  onClose: () => void;
  sticky?: boolean;
  children: ReactNode;
}

/**
 * A dialog above everything else. The browser keeps the focus inside it and
 * gives it back to the element that had it afterwards.
 */
export function Modal({ label, className = "", onClose, sticky, children }: Props) {
  // `autoFocus` only works on children added once the dialog is shown.
  const [shown, setShown] = useState(false);
  const show = useCallback((dialog: HTMLDialogElement) => {
    dialog.showModal();
    setShown(true);
    return () => dialog.close();
  }, []);
  return (
    <dialog
      ref={show}
      className="modal-backdrop"
      aria-label={label}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      onMouseDown={(e) => !sticky && e.target === e.currentTarget && onClose()}
    >
      {shown && <div className={`modal ${className}`}>{children}</div>}
    </dialog>
  );
}
