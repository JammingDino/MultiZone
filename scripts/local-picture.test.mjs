import test from "node:test";
import assert from "node:assert/strict";
import { localPicture } from "../src/lib/localPicture.ts";

test("a picture named by its path on this computer is a file, a web address is not", () => {
  assert.equal(localPicture("/a/my%20plot.png"), "/a/my plot.png");
  assert.equal(localPicture("file:///a/b.JPG"), "/a/b.JPG");
  assert.equal(localPicture("file:///C:/a/b.png"), "C:/a/b.png");
  assert.equal(localPicture("C:%5Ca%5Cb.png"), "C:\\a\\b.png");
  for (const no of ["https://x.example/a.png", "//x.example/a.png", "data:image/png;base64,AA==", "chart.png", "/a/run.html", "file://host/a.png", "/%5Chost%5Cs%5Ca.png", "%5C%5Chost%5Cs%5Ca.png"]) assert.equal(localPicture(no), null, no);
});
