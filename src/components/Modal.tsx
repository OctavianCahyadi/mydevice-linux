import React, { useEffect } from "react";

interface ModalProps {
  title: string;
  /** Called on Escape or a click outside. Ignored while `busy`. */
  onClose: () => void;
  /** An action is running: the dialog cannot be dismissed. */
  busy?: boolean;
  wide?: boolean;
  children: React.ReactNode;
  /** Buttons, right-aligned. */
  footer: React.ReactNode;
}

/** Centered confirmation dialog used by the storage and package pages. */
export const Modal: React.FC<ModalProps> = ({ title, onClose, busy, wide, children, footer }) => {
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !busy) onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [busy, onClose]);

  return (
    <div
      onClick={() => !busy && onClose()}
      className="fixed inset-0 z-50 bg-black/55 backdrop-blur-xs flex items-center justify-center p-4"
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={title}
        onClick={(e) => e.stopPropagation()}
        className={`w-full ${
          wide ? "max-w-xl" : "max-w-md"
        } max-h-[88dvh] flex flex-col rounded-2xl bg-slate-900 border border-slate-700 shadow-2xl`}
      >
        <h3 className="px-5 pt-5 text-base font-bold text-slate-50">{title}</h3>
        <div className="px-5 py-3 overflow-y-auto text-xs text-slate-400 leading-relaxed">
          {children}
        </div>
        <div className="px-5 pb-5 pt-2 flex justify-end gap-2">{footer}</div>
      </div>
    </div>
  );
};

export const MODAL_CANCEL_BUTTON =
  "px-4 py-2 rounded-xl bg-slate-800 hover:bg-slate-700 disabled:opacity-50 text-xs font-medium text-slate-200 cursor-pointer";
export const MODAL_DANGER_BUTTON =
  "px-4 py-2 rounded-xl bg-rose-600 hover:bg-rose-500 disabled:opacity-50 disabled:cursor-not-allowed text-xs font-semibold text-white cursor-pointer";
export const MODAL_PRIMARY_BUTTON =
  "px-4 py-2 rounded-xl bg-blue-600 hover:bg-blue-500 disabled:opacity-50 disabled:cursor-not-allowed text-xs font-semibold text-white cursor-pointer";
