import { forwardRef, type ButtonHTMLAttributes, type InputHTMLAttributes, type ReactNode } from "react";

export const cx = (...c: (string | false | undefined | null)[]) => c.filter(Boolean).join(" ");

const press = "inline-flex h-8 items-center justify-center gap-2 rounded-lg px-3 font-medium whitespace-nowrap transition-[background-color,border-color,opacity,transform] duration-150 ease-out active:scale-[0.98] disabled:pointer-events-none disabled:opacity-45";
const looks = {
  primary: "bg-accent text-accent-ink hover:bg-accent-press",
  secondary: "border border-line bg-card hover:bg-raised",
  quiet: "text-ink-2 hover:bg-raised hover:text-ink",
};

export const Button = forwardRef<HTMLButtonElement, ButtonHTMLAttributes<HTMLButtonElement> & { look?: keyof typeof looks }>(
  ({ look = "secondary", className, type = "button", ...p }, ref) => (
    <button ref={ref} type={type} className={cx(press, looks[look], className)} {...p} />
  ),
);

const field = "w-full rounded-lg border border-line bg-card px-3 text-ink placeholder:text-ink-3 disabled:opacity-60";
export const Input = (p: InputHTMLAttributes<HTMLInputElement>) => <input {...p} className={cx(field, "h-9", p.className)} />;

export function Field({ label, hint, children }: { label: string; hint?: ReactNode; children: ReactNode }) {
  return (
    <label className="flex flex-col gap-1">
      <span className="font-medium">{label}</span>
      {children}
      {hint && <span className="text-[13px] text-ink-3">{hint}</span>}
    </label>
  );
}

export function Segmented<T extends string | number>({ label, value, options, onChange }: { label: string; value: T; options: [T, string][]; onChange: (v: T) => void }) {
  return (
    <div role="group" aria-label={label} className="inline-flex gap-1 rounded-[10px] border border-line bg-side p-1">
      {options.map(([v, text]) => (
        <button key={String(v)} type="button" aria-pressed={v === value} onClick={() => onChange(v)}
          className={cx("h-6 rounded-md px-2 text-[13px] transition-colors duration-150", v === value ? "bg-card text-ink shadow-[0_1px_2px_rgb(0_0_0/0.1)]" : "text-ink-2 hover:text-ink")}>
          {text}
        </button>
      ))}
    </div>
  );
}

export function Page({ title, meta, actions, children }: { title: string; meta?: ReactNode; actions?: ReactNode; children: ReactNode }) {
  return (
    <div className="flex h-full min-w-0 flex-col">
      <header className="flex h-14 flex-none items-center justify-between gap-4 border-b border-line px-6">
        <div className="flex min-w-0 items-baseline gap-3">
          <h1 className="text-lg font-medium">{title}</h1>
          {meta && <span className="truncate font-mono text-xs text-ink-3">{meta}</span>}
        </div>
        <div className="flex gap-2">{actions}</div>
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto">{children}</div>
    </div>
  );
}

export const Card = ({ children, className }: { children: ReactNode; className?: string }) => (
  <section className={cx("rounded-xl border border-line bg-card p-5", className)}>{children}</section>
);

export const Problem = ({ children }: { children: ReactNode }) =>
  children ? <p role="alert" className="text-[13px] text-bad">{children}</p> : null;

/** Signal level as 24 segments on a -48..0 dBFS scale; the top three warn of clipping. */
export function Meter({ level, muted }: { level: number; muted?: boolean }) {
  const N = 24;
  const db = 20 * Math.log10(Math.max(level, 1e-5));
  const lit = muted ? 0 : Math.round(Math.min(1, Math.max(0, (db + 48) / 48)) * N);
  return (
    <div className="flex h-2.5 flex-1 gap-[2px]" role="meter" aria-valuemin={-48} aria-valuemax={0} aria-valuenow={Math.round(db)} aria-label="Level">
      {Array.from({ length: N }, (_, i) => (
        <span key={i} className={cx("seg flex-1 rounded-[2px]", i >= lit ? "bg-raised" : i >= N - 3 ? "bg-warn" : "bg-ink-2")} />
      ))}
    </div>
  );
}
