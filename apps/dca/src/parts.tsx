import { type AppContext, useApp } from "@app/context";
import { Icon, type IconName } from "@app/icons";
import type { App } from "@app/state";
import { type ReactNode, useEffect, useLayoutEffect, useRef } from "react";

export function Button({
  children,
  icon,
  kind = "plain",
  submit = false,
  ...rest
}: {
  children: ReactNode;
  icon?: IconName;
  kind?: "plain" | "primary" | "danger";
  submit?: boolean;
  disabled?: boolean;
  onClick?: () => void;
}) {
  return (
    <button type={submit ? "submit" : "button"} className={`button ${kind}`} {...rest}>
      {icon && <Icon name={icon} size={14} />}
      {children}
    </button>
  );
}

export function IconButton({
  icon,
  label,
  onClick,
}: {
  icon: IconName;
  label: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      className="button icon-button"
      aria-label={label}
      title={label}
      onClick={onClick}
    >
      <Icon name={icon} size={14} />
    </button>
  );
}

export function Switch({
  on,
  label,
  onChange,
  disabled = false,
  large = false,
}: {
  on: boolean;
  label: string;
  onChange: (on: boolean) => void;
  disabled?: boolean;
  large?: boolean;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={on}
      aria-label={label}
      disabled={disabled}
      className={large ? "switch large" : "switch"}
      onClick={() => onChange(!on)}
    />
  );
}

export type Tone = "good" | "warning" | "danger" | "quiet" | "accent";

export function Pill({
  children,
  tone,
  icon,
}: {
  children: ReactNode;
  tone: Tone;
  icon?: IconName;
}) {
  return (
    <span className={`pill ${tone}`}>
      {icon && <Icon name={icon} size={11} />}
      {children}
    </span>
  );
}

export function Segments<T extends string>({
  options,
  value,
  onChange,
  label,
  disabled = false,
}: {
  options: readonly (readonly [T, string])[];
  value: T | null;
  onChange: (value: T) => void;
  label: string;
  disabled?: boolean;
}) {
  return (
    <fieldset className="segments" aria-label={label} disabled={disabled}>
      {options.map(([key, text]) => (
        <button key={key} type="button" aria-pressed={key === value} onClick={() => onChange(key)}>
          {text}
        </button>
      ))}
    </fieldset>
  );
}

export function Chips<T extends string>({
  options,
  value,
  onChange,
}: {
  options: readonly T[];
  value: T;
  onChange: (value: T) => void;
}) {
  return (
    <div className="chips">
      {options.map((option) => (
        <button
          key={option}
          type="button"
          aria-pressed={option === value}
          onClick={() => onChange(option)}
        >
          {option}
        </button>
      ))}
    </div>
  );
}

export function Card({
  title,
  note,
  side,
  children,
}: {
  title?: string;
  note?: string;
  side?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className="card">
      {title && (
        <header>
          <h2>{title}</h2>
          {note && <span className="note">{note}</span>}
          <span className="grow" />
          {side}
        </header>
      )}
      {children}
    </section>
  );
}

/** One setting or fact: a title with its explanation, and what changes it at the end. */
export function Row({
  title,
  note,
  icon,
  children,
}: {
  title: ReactNode;
  note?: ReactNode;
  icon?: IconName;
  children?: ReactNode;
}) {
  return (
    <div className="row">
      {icon && <Icon name={icon} size={17} />}
      <div className="grow">
        <div className="title">{title}</div>
        {note && <div className="note">{note}</div>}
      </div>
      {children}
    </div>
  );
}

export function PageHead({
  title,
  note,
  children,
}: {
  title: string;
  note?: string;
  children?: ReactNode;
}) {
  return (
    <header className="page-head">
      <div className="grow">
        {note && <p className="note">{note}</p>}
        <h1>{title}</h1>
      </div>
      {children}
    </header>
  );
}

export function Notice({
  tone,
  children,
  action,
}: {
  tone: "warning" | "danger";
  children: ReactNode;
  action?: ReactNode;
}) {
  return (
    <div className={`notice ${tone}`} role="status">
      <span className="grow">{children}</span>
      {action}
    </div>
  );
}

/** A pop-up. Esc, the cross and a click beside it close it. */
export function Dialog({
  title,
  children,
  onClose,
  wide = false,
  bare = false,
}: {
  title: string;
  children: ReactNode;
  onClose: () => void;
  wide?: boolean;
  bare?: boolean;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  // Before a field in the dialog asks for the focus, which the dialog gives to its first button.
  useLayoutEffect(() => ref.current?.showModal(), []);
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: Esc closes a modal dialog by itself.
    <dialog
      ref={ref}
      className={wide ? "wide" : undefined}
      aria-label={title}
      onClose={onClose}
      onClick={(event) => event.target === ref.current && ref.current.close()}
    >
      <div className="dialog">
        {!bare && (
          <header>
            <h2 className="grow">{title}</h2>
            <IconButton icon="close" label="Close" onClick={() => ref.current?.close()} />
          </header>
        )}
        {children}
      </div>
    </dialog>
  );
}

export function Field({
  label,
  value,
  onChange,
  error,
  mono = false,
  secret = false,
  focus = false,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
  error?: string;
  mono?: boolean;
  secret?: boolean;
  focus?: boolean;
}) {
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (focus) input.current?.focus();
  }, [focus]);
  return (
    <label className="field">
      <span>{label}</span>
      <input
        ref={input}
        className={mono ? "mono" : undefined}
        type={secret ? "password" : "text"}
        autoComplete="off"
        spellCheck={false}
        value={value}
        onChange={(event) => onChange(event.target.value)}
      />
      {error && <span className="error">{error}</span>}
    </label>
  );
}

export function AppIcon({ app }: { app: App }) {
  if (app.icon) return <img className="app-icon" src={app.icon} alt="" />;
  return <span className="app-icon letter">{app.name.slice(0, 1).toUpperCase()}</span>;
}

/** An address with its copy button. */
export function Fact({ label, value }: { label: string; value: string }) {
  const { copy } = useApp() satisfies AppContext;
  return (
    <div className="fact">
      <span className="note">{label}</span>
      <div>
        <span className="mono grow">{value || "None"}</span>
        {value && (
          <IconButton icon="copy" label={`Copy ${label}`} onClick={() => copy(value, label)} />
        )}
      </div>
    </div>
  );
}
