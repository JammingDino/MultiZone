import { openSource } from "@/lib/openSource";
import { Shaped } from "./Shaped";

import { Ordered } from "./WholeText";
/**
 * Family 5 — what ran, what it printed, and how it ended (0.13.0).
 *
 * The exit code is the thing a reader looks for first and it was previously
 * three lines into a JSON blob. stderr is tinted rather than merged, because
 * "it printed a warning and succeeded" and "it failed" are different outcomes
 * that read identically in a single stream. Output is tail-anchored: the end of
 * a long run is the part that matters.
 */

const MAX_LINES = 200;

export function TerminalVisual({
  name,
  args,
  result,
}: {
  name: string;
  args: any;
  result: Record<string, unknown>;
}) {
  const command =
    (typeof args?.command === "string" && args.command) ||
    (typeof args?.input === "string" && args.input) ||
    (typeof args?.code === "string" && args.code) ||
    "";
  const language = typeof args?.language === "string" ? args.language : null;
  const shell = typeof args?.shell === "string" && args.shell !== "auto" ? args.shell : null;
  const distro = typeof args?.distro === "string" ? args.distro : null;

  const stdout = str(result.stdout);
  const stderr = str(result.stderr);
  const exit = typeof result.exit_code === "number" ? result.exit_code : null;
  // The shell sandbox (docs/SANDBOX.md): "on", or "unavailable" when asked for on another OS.
  const sandbox = result.sandbox === "on" || result.sandbox === "unavailable" ? result.sandbox : null;
  // A sandboxed terminal_* or wsl_exec reports one stream as `output`.
  const out = stdout || (sandbox ? str(result.output) : "");
  const wrapped = Array.isArray(result.sandbox_tools) ? result.sandbox_tools.map(String).join(", ") : "";

  // Nothing terminal-shaped came back (terminal_list, for instance) — shape the
  // result rather than showing an empty console.
  if (!command && !out && !stderr && exit === null) {
    return <Shaped value={result} />;
  }

  return (
    <div className="overflow-hidden rounded border border-[var(--color-border)] bg-[var(--color-bg)]">
      <div className="flex items-center gap-2 border-b border-[var(--color-border)] px-2 py-1.5 text-2xs">
        <span className="text-[var(--color-text-muted)]">
          {language ?? shell ?? distro ?? name.replace(/_/g, " ")}
        </span>
        {sandbox && (
          <span
            data-testid="sandbox-badge"
            title={sandbox === "on"
              ? `Ran in the shell sandbox: it could write only inside the project, added folders, temp and tool caches.${wrapped ? ` Fenced in this run: ${wrapped}.` : ""}`
              : "The shell sandbox isn't available on this OS yet: this ran with your normal rights."}
            className={`ml-auto rounded px-1.5 py-0.5 text-2xs font-medium ${
              sandbox === "on" ? "bg-sky-500/10 text-sky-400" : "bg-amber-500/10 text-amber-500"
            }`}
          >
            {sandbox === "on" ? "sandboxed" : "not sandboxed: not available on this OS"}
          </span>
        )}
        {exit !== null && (
          <span
            className={`${sandbox ? "" : "ml-auto "} rounded px-1.5 py-0.5 text-2xs font-medium tabular-nums ${
              exit === 0
                ? "bg-emerald-500/10 text-emerald-400"
                : "bg-[var(--color-danger)]/10 text-[var(--color-danger-ink)]"
            }`}
          >
            exit {exit}
          </span>
        )}
      </div>
      <div className="max-h-[20rem] overflow-auto px-2 py-1.5 font-mono text-2xs leading-relaxed">
        {command && (
          <div className="flex gap-1.5">
            <span className="select-none text-[var(--color-accent)]">$</span>
            <pre className="whitespace-pre-wrap break-words text-[var(--color-text)]"><Ordered text={command} /></pre>
          </div>
        )}
        <Stream text={out} kept={str(result.stdout_file)} />
        <Stream text={stderr} kept={str(result.stderr_file)} tone="text-[var(--color-danger-ink)]" />
        {!out && !stderr && (
          <div className="text-[var(--color-text-muted)]">(no output)</div>
        )}
        {typeof result.sandbox_blocked === "string" && (
          <div className="mt-1 font-sans text-sky-400" data-testid="sandbox-blocked">
            {typeof result.sandbox_allow_place === "string" ? (
              `${typeof result.sandbox_blocked_path === "string" ? `Blocked by the sandbox: could not read ${result.sandbox_blocked_path}` : "This may be the sandbox"}. Commands can't read places with saved keys. To allow this one, add ${result.sandbox_allow_place} in Settings, Runs, Shell sandbox.`
            ) : (
              <>
                Blocked by the sandbox
                {typeof result.sandbox_blocked_path === "string" ? `: could not write to ${result.sandbox_blocked_path}` : ""}.
                {typeof result.sandbox_allow_folder === "string"
                  ? ` To allow it, add ${result.sandbox_allow_folder} to this zone (Zones, Behaviour, Folders sandboxed commands may write in), add it to this chat, or turn the sandbox off for this zone.`
                  : " To allow it, add the folder to this chat or turn the sandbox off for this zone."}
              </>
            )}
          </div>
        )}
      </div>
    </div>
  );
}

function Stream({ text, kept, tone }: { text: string; kept: string; tone?: string }) {
  if (!text) return null;
  const lines = text.replace(/\r\n/g, "\n").split("\n");
  const clipped = lines.length > MAX_LINES;
  const shown = clipped ? lines.slice(lines.length - MAX_LINES) : lines;
  return (
    <>
      {kept ? (
        <div className="font-sans text-2xs text-[var(--color-text-muted)]">
          Only the end is shown.{" "}
          <button onClick={() => openSource(kept)} title={kept} className="underline underline-offset-2 hover:text-[var(--color-text)] coarse:min-h-11">
            Open the whole output
          </button>
        </div>
      ) : clipped && (
        <div className="text-2xs text-[var(--color-text-muted)]">
          … first {lines.length - MAX_LINES} lines hidden — full output on the Output tab
        </div>
      )}
      <pre
        className={`whitespace-pre-wrap break-words ${tone ?? "text-[var(--color-text-muted)]"}`}
      >
        {stripAnsi(shown.join("\n"))}
      </pre>
    </>
  );
}

function str(v: unknown): string {
  return typeof v === "string" ? v : "";
}

/**
 * Escape sequences are noise here — rendering them as colour is a later item,
 * but showing them as `[0;32m` never was.
 */
// eslint-disable-next-line no-control-regex
const ANSI = /\[[0-9;?]*[ -/]*[@-~]/g;

function stripAnsi(s: string): string {
  return s.replace(ANSI, "");
}
