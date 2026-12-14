# Anchored edits (hashline), an opt-in edit mode

*14 Dec 2026, w3. **Verdict: drop (don't merge).** On the local Qwen it made edits fail more often (69% against 91% succeeded) and cost 4 of 18 tasks. Idea 1 of [the tool-description research](../research/tool-descriptions-harnesses.md), after oh-my-pi's "hashline" edits. Built behind a per-zone setting, off by default; lands after 0.23.8 only if the benchmark below says so.*

## Design

**What the model sees.** With the zone's `toolConfig` `{"file_system": {"anchored_edits": true}}`:

- `read` returns each line tagged `LINE:HASH|text`, for example `12:a3|    return x`. The hash is two hex digits of the line's content (FNV-1a, trailing whitespace ignored, so CRLF and a stray space don't change it). The tag replaces the `cat -n` numbers; `read`'s description says the tag is not part of the file.
- `edit` takes blocks that cite tags instead of retyping the old text (in this mode its schema offers only tags: offered beside `old_text`, the model read the tags and kept quoting text in a smoke run, so a coexisting schema tests nothing; the executor still takes `old_text` if sent): `{start: "12:a3", end?: "15:9f", op?: "replace" | "insert_after" | "delete", new_text}`. `insert_after` with `start: "0:"` adds at the top. Several blocks go in `edits[]` and may name their own `path`, as today.
- Every block in one call refers to the file as the model read it, so blocks are applied bottom-up and the model never shifts line numbers between them. Overlapping blocks are refused.
- **Stale anchor:** if the line at `LINE` no longer hashes to `HASH`, nothing is written and the error carries the fresh tagged lines around it (3 each side), so the retry needs no re-read. A bare line number (`12` or `"12"`) is refused with its correct tag; an out-of-range line says how long the file is.
- **The result** is the diff that landed, as today, plus `tags` (the changed lines with their new tags, two lines of context) and `line_shift` (how far the lines below moved), so the next edit can go straight on.
- Lenient where models slip: a whole tagged line copied as the anchor (`"12:a3|    return x"`) works, and tags copied into `new_text` are stripped when every line has one.

**How it coexists.** One `edit` tool, not a second one. In anchored mode its schema swaps `old_text`/`replace_all` for `start`/`end`/`op` (top level and per block); a call that sends `old_text` anyway still works, and one call must use one kind (mixing is refused). Anchored blocks are recognised by their `start` key wherever `edit` arguments are resolved, so the approval preview, the review queue (staged edits), checkpoints and changed-files credit all work unchanged: they go through `edit_groups` and `resolve_edit_args`. The existing stale-read guard still runs first: a file another agent changed since this chat read it is rebased when the edits are far apart (the tags are checked against the current file) or refused with the fresh tags. With the mode off, nothing changes: `read` keeps `cat -n` numbers (`readLineNumbers`, on) and `edit` is string-replace.

**Tool budget.** Off: 0 bytes. On: `edit`'s description is replaced by one of the same length, three properties are added at the top level and in `edits[].items` (+750 bytes) and `old_text`/`replace_all` go (-280); `read`'s note is 30 bytes longer than the line-number one. About +0.5 KB, 120 tokens, per request. A tag (`12:a3|`) is about as long as `cat -n`'s number (`    12\t`), so reads stay the same size.

**Undo and checkpoints.** Unchanged: a checkpoint captures the files `edit_groups` names before the call, and an anchored call names its files the same way.

**Not done.** `grep` results are not tagged (the model reads before an edit anyway); no relocation of a stale tag to the line's new place (two hex digits are too few to search on); no zone-editor switch (the setting is the zone's `toolConfig`, settable over the API like `line_numbers`).

## Benchmark (round `1214w3`, 14-15 Dec)

Local model `mlx-community--Qwen4-35B-A3B-oQ4e-mtp` (oMLX), one request at a time: cells ran one after another, the arm order alternating per pair. Fresh profile `w3e` on this branch's debug build (127.0.0.1, secrets in the db, fake Tailscale, extraction and auto titles off, scratch default folder). Bench zone as in earlier rounds (`bench-cc/zone-prompt.txt`, 14 tool groups, temperature 0.3, app default steps). **A = `mz`**: today's default (`cat -n` reads, string-replace `edit`). **B = `mzanc`**: `anchored_edits` on. Six SWE-bench Verified tasks from the earlier local rounds, picked as the edit-heavy ones (gold patches of 21-130 lines, several hunks or files): django-15629, -14007, -13449, -11885, -14631, -13128; 3 reps each, 36 cells. Graded the SWE-bench way. Edit success is from each cell's transcript (an `edit` result with `ok: true`); tokens are the app's own count (`GET /api/usage` before and after each cell).

| | A: string edits | B: anchored |
|---|---|---|
| Solved | **18/18** | 14/18 |
| `edit` calls that landed | **51/56 (91%)** | 86/124 (69%) |
| Tag refusals (wrong or stale tag) | - | 35 |
| `edit` calls per cell, median [range] | 3 [0-7] | 7 [0-21] |
| Failed edits per cell | 0 [0-2] | 2 [0-7] |
| Wall time per cell, median [range] | 152 s [102-772] | 234 s [105-1728] |
| Wall, the 14 pairs both solved, median | 167 s | 216 s |
| Steps per cell | 30 [18-200] | 48 [21-200] |
| Input tokens per cell | 823k [352k-12.6M] | 1.86M [462k-15.7M] |
| Output tokens per cell | 6k [3k-25k] | 10k [4k-123k] |
| Total time | 62 min | 110 min |

B was slower in 12 of 18 pairs.

- **The tags are what fails.** The model copies a line's hash wrong, or pairs a line number with the hash of a line next to it (`537:a8` where `a8` is line 515's tag). Each such call is refused with the fresh tags and costs a round trip; one django-14007 cell spent 21 edit calls to land 14 and still failed. String-replace edits, by contrast, failed 5 times in 18 cells.
- **The four B misses:** django-14007 rep 2 (edit churn above); django-13449 reps 2 and 3 and django-13128 rep 2 ran to the 200-step backstop without one edit (grep/read loops, and 187 `execute_code` calls fetching the upstream file). Those loops are the model's known failure mode (see HARNESS_COMPARISON.md, 11-12 Dec) and A did not hit them this round, so they are partly noise: 18/18 against 14/18 alone is p about 0.1. The edit success gap (51/56 against 86/124) and the extra steps are not noise.
- **Tokens:** the reads are the same size (a tag is as long as `cat -n`'s number), so the extra input is the extra steps, not the format.
- oh-my-pi's gains were for models that fail to quote text exactly. This model already lands 91% of string edits, so there was little to win and the hash copying is a new way to fail.

**Recommendation: drop.** Not default on for local models, and not worth shipping as opt-in either: no model we use was helped. The branch `work/w3-edits` keeps the code (tests pass) for a retest if a model that fails string edits turns up.

**Not checked:** Sonnet or other models; non-Django tasks; tagging `grep` results; relocating a wrong tag (a longer hash, say 3-4 hex digits, would make copy errors detectable and a moved line findable, untested). Rows `ROUND=1214w3` in `bench-cc/swe/results.jsonl`; `python3 -I w3metrics.py 1214w3` prints the table; per-cell tokens in `swe/tmp/w3-usage.jsonl`; runner `swe/ab-w3.sh`.
