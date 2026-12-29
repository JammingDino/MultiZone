// react-dom/server.browser.js requires two renderers and hands out what each has. Used by vite.config.ts.
type Ctx = { error(message: string): never };

const WAY = "Look at how node_modules/react-dom/server.browser.js loads its two renderers now, and change scripts/react-dom-server.ts to match.";

/** Leaves out the streaming one. A React that wrote that file another way fails the build, or the renderer would be back unseen. */
export function legacyServerOnly() {
  let found = false;
  return {
    transform(this: Ctx, code: string, id: string) {
      if (!id.endsWith("/react-dom/server.browser.js")) return undefined; // with a "?" it is Rollup's own stand-in for it
      found = true;
      const out = code.replace(/s = require\('\.\/cjs\/react-dom-server\.browser\.\w+\.js'\)/g, "s = {}");
      // One in the production branch and one in the other, and none left under any name.
      if (code.split("s = require(").length !== 3 || /react-dom-server\.browser\./.test(out)) this.error(`react-dom's streaming renderer could not be left out. ${WAY}`);
      return { code: out, map: null };
    },
    generateBundle(this: Ctx) {
      if (!found) this.error(`react-dom/server.browser.js was not in the build. ${WAY}`);
    },
  };
}
