import { openBeside } from "@/lib/tabLayout";
import { useApp } from "@/store/app";

/** The file an answer names as its source, beside the answer: only shown, never launched. Its tab's menu has "Show in the file manager". */
export const openSource = (path: string) => useApp.getState().updateTabLayout((l) => openBeside(l, path));
