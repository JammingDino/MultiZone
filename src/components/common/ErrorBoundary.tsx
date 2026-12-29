/**
 * A render error stops at the nearest boundary, not at the window (1.0.1).
 *
 * React unmounts the whole tree when a render throws and nothing catches it,
 * which is how one settings field left `undefined` by an old saved blob turned
 * into "the app crashed" — a blank window, no message, and no way back short of
 * a restart. A boundary around each screen keeps the failure the size it
 * actually is, and shows the error, because the first thing anyone needs is
 * what went wrong.
 */
import React from "react";
import { AlertTriangle } from "lucide-react";
import { Modal, ModalTitle } from "@/components/common/Modal";

type Props = {
  children: React.ReactNode;
  /** Named in the message, so "Chat settings" beats "something". Null: nobody asked for it, so nothing is said. */
  label?: string | null;
  /** It opens over the page: what closes it. The message is a dialog then too. */
  close?: () => void;
  /** Gets the children anew (a screen whose file didn't load), before "Try again" draws them. */
  retry?: () => void;
  /** Changing this remounts the children — a tab id, so leaving and coming
   * back is a real retry rather than the same broken render. */
  resetKey?: unknown;
};

type State = { error: Error | null };

export class ErrorBoundary extends React.Component<Props, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidUpdate(prev: Props) {
    if (this.state.error && prev.resetKey !== this.props.resetKey) this.setState({ error: null });
  }

  componentDidCatch(error: Error, info: React.ErrorInfo) {
    console.error(`render failed${this.props.label ? ` in ${this.props.label}` : ""}`, error, info);
  }

  render() {
    const { error } = this.state;
    if (!error) return this.props.children;
    const { label, close, retry } = this.props;
    if (label === null) return null;
    const missing = /module script|imported module|preload CSS/i.test(error.message);
    const said = (
      <div className="m-auto flex max-w-md flex-col items-center gap-3 p-6 text-center">
        <AlertTriangle size={20} className="text-amber-500" />
        <div className="text-sm font-medium">
          {label ? `${label} didn't open` : "Something here couldn't be shown"}
        </div>
        <p className="text-xs text-[var(--color-text-muted)]">
          {missing ? `Its files couldn't be loaded.${retry ? " The rest of MultiZone still works." : ""}` : "This is a bug in MultiZone, not something you did. Try again; if it keeps happening, report the details."}
        </p>
        <button
          // React keeps a screen file that couldn't be fetched, so without `retry` only loading the page again asks for it anew.
          onClick={() => { if (missing && !retry) location.reload(); else { if (missing) retry!(); this.setState({ error: null }); } }}
          className="mz-hit rounded border border-[var(--color-border)] px-3 py-1.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
        >
          Try again
        </button>
        <details className="w-full text-left">
          <summary className="cursor-pointer text-center text-2xs text-[var(--color-text-muted)]">Details</summary>
          <pre className="mt-1.5 max-h-40 w-full overflow-auto rounded border border-[var(--color-border)] bg-[var(--color-panel)] p-2 font-mono text-2xs text-[var(--color-text-muted)]">
            {error.message || String(error)}
          </pre>
        </details>
      </div>
    );
    return close ? <Modal size="dialog" className="w-[26rem]" onClose={close} header={<ModalTitle>{label}</ModalTitle>}>{said}</Modal> : said;
  }
}
