import assert from "node:assert/strict";
import { createServer } from "node:http";
import { once } from "node:events";
import { test } from "node:test";

await test("Pi sends the optional bearer and keeps existing approvals and fail-open behavior", async () => {
  const requests = [];
  let status = 200;
  const receiver = createServer(async (request, response) => {
    let raw = "";
    for await (const chunk of request) raw += chunk;
    requests.push({ path: request.url, headers: request.headers, payload: JSON.parse(raw) });
    response.writeHead(status, { "Content-Type": "application/json" });
    response.end(JSON.stringify({ continue: false, reason: "Denied in CodeBar" }));
  });
  receiver.listen(0, "127.0.0.1");
  await once(receiver, "listening");
  const environment = ["CODEBAR_PI_HOOK_URL", "CODEBAR_HOOK_TOKEN", "CODEBAR_BLOCK_DANGEROUS"];
  const previous = environment.map((name) => process.env[name]);
  const context = { cwd: "/test", sessionManager: { getSessionId: () => "session-1" } };
  const callbacks = new Map();
  const pi = { on: (event, callback) => callbacks.set(event, callback) };
  try {
    process.env.CODEBAR_PI_HOOK_URL = `http://127.0.0.1:${receiver.address().port}/hook/pi`;
    process.env.CODEBAR_HOOK_TOKEN = "local-test-token";
    const withToken = await import("../../config/pi-codebar-extension.ts");
    withToken.default(pi);
    await callbacks.get("session_start")({}, context);
    assert.equal(requests[0].headers.authorization, "Bearer local-test-token");
    assert.equal(requests[0].headers["x-codebar-client"], "pi-agent");
    assert.equal(requests[0].payload.session_id, "session-1");
    assert.equal(requests[0].path, "/hook/pi");

    const ask = { toolName: "ask_user" };
    assert.deepEqual(await callbacks.get("tool_call")(ask, context), { block: true, reason: "Denied in CodeBar" });
    assert.equal(requests[1].payload.blocking, true);
    status = 503;
    assert.equal(await callbacks.get("tool_call")(ask, context), undefined);

    delete process.env.CODEBAR_HOOK_TOKEN;
    const withoutToken = await import("../../config/pi-codebar-extension.ts?no-token");
    withoutToken.default(pi);
    status = 200;
    await callbacks.get("session_start")({}, context);
    assert.equal(requests.at(-1).headers.authorization, undefined);
  } finally {
    for (const [index, name] of environment.entries()) {
      if (previous[index] === undefined) delete process.env[name];
      else process.env[name] = previous[index];
    }
    receiver.close();
    await once(receiver, "close");
  }
});
