import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import {
  AppWindow, File, FileArchive, FileAudio, FileImage, FileText, FileVideo, Magnet, X, type LucideIcon,
} from "lucide-react";

export function Modal({ title, onClose, children, footer, width = 560, className = "" }: {
  title: ReactNode; onClose: () => void; children: ReactNode; footer?: ReactNode; width?: number; className?: string;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    const first = ref.current?.querySelector<HTMLElement>("[data-autofocus]")
      ?? ref.current?.querySelector<HTMLElement>("input:not([type=checkbox]):not([disabled]), textarea, select, button.primary");
    first?.focus();
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        // A menu or nested prompt handles its own Escape.
        if (ref.current && !ref.current.contains(document.activeElement) && document.activeElement !== document.body) return;
        event.stopPropagation(); closeRef.current();
      }
      if (event.key === "Tab" && ref.current) {
        const nodes = [...ref.current.querySelectorAll<HTMLElement>("button, input, select, textarea, [tabindex]:not([tabindex='-1'])")]
          .filter((node) => !node.hasAttribute("disabled") && node.offsetParent !== null);
        if (!nodes.length) return;
        const firstNode = nodes[0], last = nodes[nodes.length - 1];
        if (event.shiftKey && document.activeElement === firstNode) { event.preventDefault(); last.focus(); }
        else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); firstNode.focus(); }
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => { window.removeEventListener("keydown", onKey, true); previous?.focus?.(); };
  }, []);
  return (
    <div className="scrim" onMouseDown={(event) => { if (event.target === event.currentTarget) closeRef.current(); }}>
      <div ref={ref} className={`modal ${className}`} style={{ width }} role="dialog" aria-modal="true" aria-label={typeof title === "string" ? title : undefined}>
        <header className="modal-head">
          <h2>{title}</h2>
          <button className="icon-button" onClick={onClose} aria-label="Close"><X size={16} /></button>
        </header>
        <div className="modal-body">{children}</div>
        {footer && <footer className="modal-foot">{footer}</footer>}
      </div>
    </div>
  );
}

export function Field({ label, hint, children, wide }: { label: ReactNode; hint?: ReactNode; children: ReactNode; wide?: boolean }) {
  return (
    <label className={`field${wide ? " wide" : ""}`}>
      <span className="field-label">{label}</span>
      {children}
      {hint && <span className="field-hint">{hint}</span>}
    </label>
  );
}

export function Toggle({ checked, onChange, label, hint, disabled }: {
  checked: boolean; onChange: (value: boolean) => void; label: ReactNode; hint?: ReactNode; disabled?: boolean;
}) {
  const id = useId();
  return (
    <div className={`toggle-row${disabled ? " disabled" : ""}`}>
      <label htmlFor={id} className="toggle-text">
        <span>{label}</span>
        {hint && <small>{hint}</small>}
      </label>
      <button id={id} type="button" role="switch" aria-checked={checked} disabled={disabled}
        className={`switch${checked ? " on" : ""}`} onClick={() => onChange(!checked)}>
        <span />
      </button>
    </div>
  );
}

export function Segmented<T extends string>({ value, options, onChange, label }: {
  value: T; options: { value: T; label: ReactNode }[]; onChange: (value: T) => void; label: string;
}) {
  return (
    <div className="segmented" role="radiogroup" aria-label={label}>
      {options.map((option) => (
        <button key={option.value} type="button" role="radio" aria-checked={value === option.value}
          className={value === option.value ? "on" : ""} onClick={() => onChange(option.value)}>
          {option.label}
        </button>
      ))}
    </div>
  );
}

export function Current({ value, state }: { value: number; state: "flow" | "still" | "done" | "fail" | "hold" }) {
  const width = Math.max(0, Math.min(100, value));
  return (
    <div className={`current ${state}${state === "flow" && width <= 0 ? " unknown" : ""}`} role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(width)}>
      <div className="current-fill" style={{ width: `${width}%` }} />
    </div>
  );
}

const CATEGORY_ICONS: Record<string, LucideIcon> = {
  Compressed: FileArchive, Videos: FileVideo, Music: FileAudio, Images: FileImage, Documents: FileText, Programs: AppWindow,
};

export function FileIcon({ category, torrent, size = 16 }: { category: string; torrent?: boolean; size?: number }) {
  const Icon = torrent ? Magnet : CATEGORY_ICONS[category] ?? File;
  return <span className={`file-icon cat-${(torrent ? "torrent" : category || "other").toLowerCase()}`}><Icon size={size} strokeWidth={1.75} /></span>;
}

export function Prompt({ title, label, initial = "", placeholder, confirm, onSubmit, onClose, type = "text", hint }: {
  title: string; label: string; initial?: string; placeholder?: string; confirm: string; type?: string; hint?: ReactNode;
  onSubmit: (value: string) => Promise<void> | void; onClose: () => void;
}) {
  const [value, setValue] = useState(initial);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const submit = async () => {
    setBusy(true); setError("");
    try { await onSubmit(value.trim()); onClose(); } catch (err) { setError(String(err)); } finally { setBusy(false); }
  };
  return (
    <Modal title={title} onClose={onClose} width={460} footer={<>
      <button onClick={onClose}>Cancel</button>
      <button className="primary" disabled={busy} onClick={submit}>{confirm}</button>
    </>}>
      <form onSubmit={(event) => { event.preventDefault(); void submit(); }}>
        <Field label={label} hint={hint}>
          <input type={type} value={value} placeholder={placeholder} onChange={(event) => setValue(event.target.value)} />
        </Field>
        {error && <p className="form-error">{error}</p>}
      </form>
    </Modal>
  );
}

export function Empty({ icon, title, children }: { icon: ReactNode; title: string; children?: ReactNode }) {
  return (
    <div className="empty">
      <div className="empty-mark">{icon}</div>
      <h3>{title}</h3>
      {children}
    </div>
  );
}
