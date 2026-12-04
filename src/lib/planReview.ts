// Plan review wording and comparisons shared by the strip above the composer,
// the Plan panel and the transcript card (4 Dec evening review, BU).

/** The one approve label (BU 2): the strip and the panel used to say three
 *  different things for the same action. */
export function approveLabel(edited: boolean): string {
  return edited ? "Approve my version" : "Approve";
}
