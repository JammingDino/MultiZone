import test from "node:test";
import assert from "node:assert/strict";
import { holdBack, mayAsk, mayLoad, mayReachWeb, pageMayReachWeb, setPictureRules, showOnce, webSite } from "../src/lib/webPictures.ts";

test("what counts as the web", () => {
  for (const url of ["https://evil.example/p.png?q=secret", "HTTP://Evil.example/", "//evil.example/p.png", "\\\\evil.example\\p.png", "http://192.168.1.9/x", "http://localhost.evil.example/", "http://127.0.0.1.evil.example/", "http://user@evil.example/", "https:evil.example/p.png"])
    assert.ok(webSite(url), url);
  for (const url of ["data:image/png;base64,AA", "blob:abc", "asset://localhost/a.png", "http://asset.localhost/a.png", "http://localhost:8080/a.png", "http://127.0.0.1/a", "http://[::1]/a", "chart.png", "/api/files/a.png", "#x"])
    assert.equal(webSite(url), null, url);
});

test("show loads everything, ask waits for a press or a kept site, never loads nothing of the web", () => {
  const url = "https://a.example/p.png";
  setPictureRules("show", []);
  assert.ok(mayLoad(url));
  setPictureRules("ask", []);
  assert.ok(!mayLoad(url) && mayLoad("data:image/png;base64,AA"));
  showOnce(url);
  assert.ok(mayLoad(url) && !mayLoad(url + "?2"), "one address, not the site");
  setPictureRules("ask", ["b.example"]);
  assert.ok(mayLoad("https://b.example/x.png") && !mayLoad("https://sub.b.example/x.png"));
  setPictureRules("never", ["b.example"]);
  assert.ok(!mayLoad(url) && !mayLoad("https://b.example/x.png"));
});

test("a diagram that could fetch is held, however the address is written", () => {
  for (const s of [
    'flowchart TD\n A["<img src=\'https://e.example/x\'>"]',
    'flowchart TD\n A@{ img: "//e.example/x.png" }',
    "flowchart TD\n style A fill:url(x)",
    'flowchart TD\n A["<img src=\'https#58;e.example\'>"]',
    'flowchart TD\n A["<img src=\'&#x2f;&#x2f;e.example\'>"]',
    '%%{init: {"themeCSS": "a{b:\\u0075rl(x)}"}}%%\nflowchart TD',
    'flowchart TD\n A["<img src=\'ht\ntps:e.example\'>"]',
    'flowchart TD\n click A "x" "y"<img src="https://e.example">',
    'flowchart TD\n A["<img src=\'ht&Tab;tps:e.example/x\'>"]',
    'flowchart TD\n A["<img src=\'ht#NewLine;tps:e.example/x\'>"]',
  ]) assert.ok(mayReachWeb(s), s);
  for (const s of ["flowchart TD\n A-->B", 'flowchart TD\n A-->B\n click A "https://docs.example" "Docs" _blank', "sequenceDiagram\n A->>B: GET /users"])
    assert.ok(!mayReachWeb(s), s);
});

test("a page that runs anything is held, a plain one is not", () => {
  for (const s of ["<script>1</script>", `<img src=x onerror="location='ht'+'tps:'+'/'+'/e.example'">`, `<body onload="eval(atob('x'))">`, "<img/onerror = x>", '<a href="javascript:x">', "<p>https://e.example</p>"])
    assert.ok(pageMayReachWeb(s), s);
  assert.ok(!pageMayReachWeb('<h1>Report</h1><p style="color:red">Based on 12 readings</p><img src="chart.png">'));
});

test("a picture a guest put on a shared board waits for a press, whatever the setting", () => {
  const url = "https://guest.example/p.png", local = "http://127.0.0.1:9/x";
  setPictureRules("show", []);
  assert.ok(mayLoad(url) && !mayAsk(url), "anyone else's shows");
  holdBack(url);
  holdBack(local);
  assert.ok(!mayLoad(url) && !mayLoad(local) && mayAsk(url) && mayAsk(local));
  setPictureRules("never", []);
  showOnce(local);
  assert.ok(!mayLoad(url) && !mayAsk(url) && !mayLoad(local));
  setPictureRules("show", []);
  showOnce(url);
  assert.ok(mayLoad(url) && !mayAsk(url));
});
