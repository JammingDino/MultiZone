/** The file a picture in an answer names by its path on this computer (`/a/b.png`, `C:\\a\\b.png`, `file:///a/b.png`), else
 *  null. Only picture files, so the link it becomes opens nothing else; `//host/x.png` is a web address, and `/\host\x.png` another computer to Windows. */
export function localPicture(src: string): string | null {
  let path = src;
  try {
    path = decodeURIComponent(src);
  } catch {
    // a bare % in a file's name
  }
  path = path.replace(/^file:\/\/(localhost)?/i, "").replace(/^\/(?=[a-z]:[\\/])/i, "");
  return /^(\/(?![\\/])|[a-z]:[\\/]).*\.(png|jpe?g|gif|webp|avif|bmp|svg)$/i.test(path) ? path : null;
}
