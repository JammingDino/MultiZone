/** A link in a shared chat may open a web page or a mail, or jump within the page. Nothing else: no script, file, data or app link, and none to the host's own address by a bare path. */
export const safeUrl = (url: string): string | undefined => (/^(https?:\/\/|mailto:|#)/i.test(url) ? url : undefined);
