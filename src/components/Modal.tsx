import { useEffect, useId, useRef, type ReactNode } from "react";
import { X } from "lucide-react";

// 대화상자의 초점을 유지하고 Escape로 닫는 동작을 제공한다. 열자마자 쓸 칸에는 data-autofocus를 붙인다.
export function Modal({
  title,
  subtitle,
  onClose,
  children,
  wide,
  className="",
}: {
  title: string;
  subtitle?: string;
  onClose: () => void;
  children: ReactNode;
  wide?: boolean;
  className?:string;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useId();
  useEffect(() => {
    const previous = document.activeElement as HTMLElement;
    const node = dialog.current;
    node?.showModal();
    // 브라우저는 창을 열 때 첫 단추(닫기)에 초점을 둔다. React의 autoFocus는 창이 보이기 전에 끝나 소용이 없다.
    node?.querySelector<HTMLElement>("[data-autofocus]")?.focus();
    return () => {
      // 닫히는 사이 사용자가 다른 곳(예: F3 검색창)으로 초점을 옮겼다면 되돌리지 않는다.
      const current = document.activeElement;
      if (!current || current === document.body || node?.contains(current)) previous?.focus();
    };
  }, []);
  return (
    <dialog
      ref={dialog}
      aria-labelledby={heading}
      className={`modal ${wide ? "wide" : ""} ${className}`}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <header className="modal-header">
        <div>
          <h2 id={heading}>{title}</h2>
          {subtitle && <p>{subtitle}</p>}
        </div>
        <button className="icon-button" aria-label="닫기" onClick={onClose}>
          <X size={19} />
        </button>
      </header>
      {children}
    </dialog>
  );
}
