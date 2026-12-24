import { useRef, useState } from "react";
import { maker } from "./rebase.ts";

/** `maker` for a component: `form` is read as it stands at that moment, not as it was when Create was pressed. */
export function useMaker<F, T extends { id: string }>(form: () => F, write: (form: F, id?: string) => Promise<T>): () => Promise<T> {
  const [make] = useState(() => maker<F, T>());
  const latest = useRef(form);
  latest.current = form;
  return () => make(() => latest.current(), write);
}
