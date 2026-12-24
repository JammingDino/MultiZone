/** A path cut in the middle, so its start and its file or folder name both stay in view. The whole path shows on
 *  hover (title) and, written out in full, while the row has keyboard focus (not on a click: the row would move under the pointer and lose it). */
export function MiddlePath({ path, className = "" }: { path: string; className?: string }) {
  const cut = Math.max(path.lastIndexOf("/", path.length - 2), path.lastIndexOf("\\", path.length - 2));
  const head = cut > 0 ? path.slice(0, cut) : path;
  const tail = cut > 0 ? path.slice(cut) : "";
  return (
    <span tabIndex={0} title={path} aria-label={path} className={`group min-w-0 rounded-sm font-mono focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-accent)] ${className}`}>
      <span className="flex min-w-0 group-focus-visible:hidden" aria-hidden>
        <span className="truncate">{head}</span>
        <span className="max-w-[60%] shrink-0 truncate">{tail}</span>
      </span>
      <span className="hidden break-all group-focus-visible:block" aria-hidden>{path}</span>
    </span>
  );
}
