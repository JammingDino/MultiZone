import test from "node:test";
import assert from "node:assert/strict";
import { explainUpdate } from "../src/lib/updateErrors.ts";

const at = (path) => `https://api.github.com/repos/a/b/releases/${path}`;

test("an update that failed says why, whatever numbers are in its address", () => {
  assert.match(explainUpdate(`error sending request for url (${at("assets/240312345")})`, true), /^Couldn't reach GitHub/);
  assert.match(explainUpdate(`error sending request for url (${at("latest.json")})`), /^Couldn't reach GitHub/);
  assert.match(explainUpdate("Download request failed with status: 403 Forbidden", true), /^GitHub refused/);
  assert.match(explainUpdate("Download request failed with status: 404 Not Found", true), /changed after it came out/);
  assert.match(explainUpdate(new Error("Could not fetch a valid release JSON from the remote")), /^No update was found/);
  assert.match(explainUpdate("The signature verification failed", true), /isn't signed by MultiZone/);
});
