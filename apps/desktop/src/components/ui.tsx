import { motion } from "framer-motion";
import { ChevronRight } from "lucide-react";
import {
  ButtonHTMLAttributes,
  CSSProperties,
  KeyboardEvent,
  ReactNode,
  forwardRef,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";

export function cx(...parts: (string | false | null | undefined)[]) {
  return parts.filter(Boolean).join(" ");
}

export const spring = { type: "spring", stiffness: 520, damping: 40, mass: 0.8 } as const;
export const ease = { duration: 0.18, ease: [0.2, 0, 0, 1] } as const;

/* ── Buttons ─────────────────────────────────────────── */

type IconButtonProps = ButtonHTMLAttributes<HTMLButtonElement> & {
  label: string;
  tone?: "default" | "danger";
};

export const IconButton = forwardRef<HTMLButtonElement, IconButtonProps>(
  function IconButton({ label, tone = "default", className, children, ...rest }, ref) {
    return (
      <button
        ref={ref}
        type="button"
        aria-label={label}
        title={label}
        className={cx(
          "grid h-8 w-8 shrink-0 place-items-center rounded-control border-0 bg-transparent transition-colors hover:bg-fill active:bg-fill-2 disabled:pointer-events-none disabled:opacity-40",
          tone === "danger" ? "text-bad" : "text-fg-2 hover:text-fg",
          className
        )}
        {...rest}
      >
        {children}
      </button>
    );
  }
);

const BUTTON_SIZE = {
  sm: "h-7 px-2.5 text-small",
  md: "h-8 px-3 text-body",
  lg: "h-9 w-full px-3 text-body",
};

export function Button({
  variant = "secondary",
  size = "md",
  className,
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: "primary" | "secondary" | "plain";
  size?: keyof typeof BUTTON_SIZE;
}) {
  return (
    <button
      type="button"
      className={cx(
        "inline-flex shrink-0 items-center justify-center gap-1.5 rounded-control border-0 font-medium transition-[background-color,opacity] disabled:pointer-events-none disabled:opacity-40",
        BUTTON_SIZE[size],
        variant === "primary" && "bg-accent text-on-accent hover:opacity-90 active:opacity-80",
        variant === "secondary" && "bg-fill text-fg hover:bg-fill-2",
        variant === "plain" && "bg-transparent text-accent hover:bg-fill",
        className
      )}
      {...rest}
    />
  );
}

/* ── Switch ──────────────────────────────────────────── */

export function Switch({
  checked,
  disabled,
  onChange,
  label,
}: {
  checked: boolean;
  disabled?: boolean;
  onChange: (v: boolean) => void;
  label: string;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={cx(
        "relative h-5 w-[34px] shrink-0 rounded-full border-0 p-0.5 transition-colors duration-200 disabled:opacity-40",
        checked ? "bg-accent" : "bg-fill-2"
      )}
    >
      <motion.span
        className="block h-4 w-4 rounded-full bg-white shadow-[var(--shadow-thumb)]"
        initial={false}
        animate={{ x: checked ? 14 : 0 }}
        transition={spring}
      />
    </button>
  );
}

/* ── Segmented ───────────────────────────────────────── */

export interface SegmentOption<T extends string | number> {
  value: T;
  label: string;
  /** Longer name for tooltips and screen readers. */
  title?: string;
  icon?: ReactNode;
}

export function Segmented<T extends string | number>({
  options,
  value,
  onChange,
  label,
  size = "sm",
  disabled = false,
  className,
}: {
  options: SegmentOption<T>[];
  value: T | null;
  onChange: (v: T) => void;
  label: string;
  size?: "sm" | "lg";
  disabled?: boolean;
  className?: string;
}) {
  const id = useId();
  const current = options.findIndex((o) => o.value === value);

  // One tab stop; the arrow keys move the selection.
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    if (!step || disabled) return;
    e.preventDefault();
    const next = (Math.max(current, 0) + step + options.length) % options.length;
    onChange(options[next].value);
    (e.currentTarget.children[next] as HTMLElement).focus();
  };

  return (
    <div
      role="radiogroup"
      onKeyDown={onKeyDown}
      aria-label={label}
      aria-disabled={disabled}
      className={cx(
        "relative grid rounded-control bg-fill p-0.5",
        disabled && "opacity-40",
        className
      )}
      style={{ gridTemplateColumns: `repeat(${options.length}, minmax(0, 1fr))` }}
    >
      {options.map((opt, i) => {
        const selected = opt.value === value;
        return (
          <button
            key={String(opt.value)}
            type="button"
            role="radio"
            aria-checked={selected}
            aria-label={opt.title}
            title={opt.title}
            tabIndex={i === Math.max(current, 0) ? 0 : -1}
            disabled={disabled}
            onClick={() => onChange(opt.value)}
            className={cx(
              "relative z-0 flex min-w-0 items-center justify-center rounded-[calc(var(--r-control)-2px)] border-0 bg-transparent transition-colors duration-150",
              size === "lg"
                ? "h-[62px] flex-col gap-1 px-0 text-small font-medium"
                : "h-6 px-2 text-small font-medium",
              selected ? "text-fg" : "text-fg-2 hover:text-fg"
            )}
          >
            {selected && (
              <motion.span
                layoutId={`seg-${id}`}
                transition={spring}
                className="absolute inset-0 -z-10 rounded-[calc(var(--r-control)-2px)] bg-seg-thumb shadow-[var(--shadow-seg)]"
              />
            )}
            {opt.icon && <span className={selected ? "text-accent" : ""}>{opt.icon}</span>}
            <span className="max-w-full truncate">{opt.label}</span>
          </button>
        );
      })}
    </div>
  );
}

/* ── Slider ──────────────────────────────────────────── */

/** Commands sent while dragging: at most one per interval, always the last one. */
const SEND_EVERY_MS = 60;
/** How long the slider trusts the user over the backend after a change. */
const SETTLE_MS = 700;

export function Slider({
  value,
  min = 0,
  max = 100,
  step = 1,
  onChange,
  label,
  disabled,
  bipolar = false,
}: {
  value: number;
  min?: number;
  max?: number;
  step?: number;
  onChange: (v: number) => void;
  label: string;
  disabled?: boolean;
  /** Fill from the centre (for ±dB style values). */
  bipolar?: boolean;
}) {
  // The thumb follows the pointer, not the (slower) reply from the backend.
  const [draft, setDraft] = useState<number | null>(null);
  const settle = useRef(0);
  const pending = useRef<number | null>(null);
  const timer = useRef(0);
  const send = useRef(onChange);
  send.current = onChange;

  const flush = () => {
    timer.current = 0;
    if (pending.current === null) return;
    send.current(pending.current);
    pending.current = null;
    timer.current = window.setTimeout(flush, SEND_EVERY_MS);
  };
  const change = (v: number) => {
    setDraft(v);
    window.clearTimeout(settle.current);
    settle.current = window.setTimeout(() => setDraft(null), SETTLE_MS);
    pending.current = v;
    if (!timer.current) flush();
  };
  useEffect(
    () => () => {
      window.clearTimeout(settle.current);
      window.clearTimeout(timer.current);
      if (pending.current !== null) send.current(pending.current);
    },
    []
  );

  const shown = draft ?? value;
  const pct = ((shown - min) / (max - min)) * 100;
  const from = bipolar ? Math.min(50, pct) : 0;
  const to = bipolar ? Math.max(50, pct) : pct;
  const track = `linear-gradient(90deg, var(--c-fill-2) ${from}%, var(--c-fg) ${from}%, var(--c-fg) ${to}%, var(--c-fill-2) ${to}%)`;
  return (
    <input
      type="range"
      aria-label={label}
      className={cx("slider", bipolar && "slider-bipolar")}
      min={min}
      max={max}
      step={step}
      value={shown}
      disabled={disabled}
      onChange={(e) => change(Number(e.target.value))}
      style={{ ["--track" as string]: track } as CSSProperties}
    />
  );
}

/* ── Grouped lists ───────────────────────────────────── */

export function Group({ title, children }: { title?: string; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-1.5">
      {title && <h3 className="m-0 px-1 text-small font-medium text-fg-2">{title}</h3>}
      <div className="flex flex-col overflow-hidden rounded-group bg-raised [&>*+*]:border-t [&>*+*]:border-line">
        {children}
      </div>
    </section>
  );
}

export function Row({
  label,
  detail,
  children,
  onClick,
  chevron,
  disabled,
  badge,
}: {
  label: ReactNode;
  detail?: ReactNode;
  children?: ReactNode;
  onClick?: () => void;
  chevron?: boolean;
  disabled?: boolean;
  badge?: ReactNode;
}) {
  const inner = (
    <>
      <div className={cx("flex min-w-0 flex-1 flex-col gap-0.5 py-2.5", disabled && !onClick && "opacity-40")}>
        <span className="flex items-center gap-1.5 text-body text-fg">
          <span className="truncate">{label}</span>
          {badge}
        </span>
        {detail && <span className="text-small text-fg-2">{detail}</span>}
      </div>
      {children && <div className="flex shrink-0 items-center gap-1.5">{children}</div>}
      {chevron && <ChevronRight size={15} className="shrink-0 text-fg-3" aria-hidden />}
    </>
  );
  if (onClick) {
    return (
      <button
        type="button"
        onClick={onClick}
        disabled={disabled}
        className="flex min-h-10 w-full items-center gap-3 border-0 bg-transparent px-3 text-left transition-colors hover:bg-fill disabled:opacity-40"
      >
        {inner}
      </button>
    );
  }
  return (
    <div className="flex min-h-10 items-center gap-3 px-3">{inner}</div>
  );
}

export function Tag({ children }: { children: ReactNode }) {
  return (
    <span className="rounded-[4px] border border-edge px-1 text-small font-medium text-fg-2">
      {children}
    </span>
  );
}

export function Value({ children }: { children: ReactNode }) {
  return <span className="text-body text-fg-2">{children}</span>;
}
