import { ChevronRight } from "lucide-react";

/** The arrow on anything that folds: points right when closed, turns down as it opens. */
export function Disclosure({ open, size = 13, className = "" }: { open: boolean; size?: number; className?: string }) {
  return <ChevronRight size={size} className={`shrink-0 transition-transform ${open ? "rotate-90" : ""} ${className}`} />;
}
