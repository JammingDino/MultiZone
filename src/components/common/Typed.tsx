import { useState } from "react";

/**
 * A field that saves as you type, where what is saved comes back a moment later (every setting does) or tidied. It shows
 * what was typed until it is left: shown from the setting, letters typed before the answer were lost, and a space or a
 * new line at the end went as it was typed.
 */
export function useTyped(value: string, save: (text: string) => void) {
  const [typed, setTyped] = useState<string | null>(null);
  return {
    value: typed ?? value,
    onChange: (e: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) => { setTyped(e.target.value); save(e.target.value); },
    onBlur: () => setTyped(null),
  };
}

export function TypedInput({ value, onSave, ...rest }: { value: string; onSave: (text: string) => void } & Omit<React.ComponentProps<"input">, "value" | "onChange" | "onBlur">) {
  return <input {...rest} {...useTyped(value, onSave)} />;
}

/** One entry a line; blank lines are dropped on the way out. */
export function TypedLines({ value, onSave, ...rest }: { value: string[]; onSave: (lines: string[]) => void } & Omit<React.ComponentProps<"textarea">, "value" | "onChange" | "onBlur">) {
  return <textarea {...rest} {...useTyped(value.join("\n"), (text) => onSave(text.split("\n").map((s) => s.trim()).filter(Boolean)))} />;
}

/** A box saved when it is left. Until then it shows what is typed; otherwise the setting, which may change elsewhere. */
export function LeftInput({ value, onSave, ...rest }: { value: string; onSave: (text: string) => void } & Omit<React.ComponentProps<"input">, "value" | "onChange" | "onBlur">) {
  const [typed, setTyped] = useState<string | null>(null);
  return <input {...rest} value={typed ?? value} onChange={(e) => setTyped(e.target.value)} onBlur={() => {
    if (typed !== null && typed.trim() !== value) onSave(typed.trim());
    setTyped(null);
  }} />;
}
