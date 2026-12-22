import type { ReactNode } from "react";

/**
 * One look for "nothing here yet" (polish round 1): a soft icon, a short title, a line saying how it fills,
 * and at most one action. The panes each had their own: an italic "empty", a grey sentence in a corner,
 * a dashed box.
 */
export function EmptyState({ icon, title, children, action, className = "" }: {
  icon?: ReactNode;
  title: string;
  children?: ReactNode;
  action?: ReactNode;
  className?: string;
}) {
  return (
    <div className={`flex flex-col items-center justify-center gap-1.5 px-6 py-8 text-center ${className}`}>
      {icon && (
        <span className="mb-1 flex h-9 w-9 items-center justify-center rounded-full bg-[var(--color-panel-hover)] text-[var(--color-text-muted)]">
          {icon}
        </span>
      )}
      <p className="text-[0.8125rem] font-medium text-[var(--color-text)]">{title}</p>
      {children && <p className="max-w-[20rem] text-[0.75rem] leading-relaxed text-[var(--color-text-muted)]">{children}</p>}
      {action && <div className="mt-2">{action}</div>}
    </div>
  );
}
