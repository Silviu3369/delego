// Self-test for the fixture recorder: runs it against a fake OpenAI-compatible server on
// 127.0.0.1 and checks the recordings. No network beyond loopback, no real key.
//
// Usage: node tools/fixture-recorder/selftest.mjs
import { createServer } from "node:http";
import { spawn } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const KEY = "selftest-secret-key-0123456789";
const OPAQUE = { google: { thought_signature: "opaque-state-must-come-back" } };

let secondStepBody = null;
let textRequests = 0; // the first valid "text" request gets a 503, to exercise retries

function sse(res, events) {
  res.writeHead(200, { "content-type": "text/event-stream" });
  for (const event of events) res.write(`data: ${JSON.stringify(event)}\n\n`);
  res.end("data: [DONE]\n\n");
}

function chunk(delta, finish = null) {
  return { id: "c1", object: "chat.completion.chunk", choices: [{ index: 0, delta, finish_reason: finish }] };
}

const server = createServer((req, res) => {
  let body = "";
  req.on("data", (c) => (body += c));
  req.on("end", () => {
    if (req.headers.authorization !== `Bearer ${KEY}`) {
      res.writeHead(401, { "content-type": "application/json" });
      return res.end(JSON.stringify({ error: { message: "API key not valid", code: 401 } }));
    }
    const request = JSON.parse(body);
    const isText = !request.stream && !request.tools && !request.response_format;
    if (isText && ++textRequests === 1) {
      res.writeHead(503, { "content-type": "application/json" });
      return res.end('[{"error":{"code":503,"message":"high demand","status":"UNAVAILABLE"}}]');
    }
    const hasToolResult = request.messages.some((m) => m.role === "tool");
    if (hasToolResult) secondStepBody = request;

    if (request.tools && !hasToolResult) {
      const call = { id: "call_1", type: "function", function: { name: "lookup_order", arguments: '{"order_id":"A-1001"}' } };
      if (request.stream) {
        return sse(res, [
          chunk({ role: "assistant", tool_calls: [{ index: 0, id: "call_1", type: "function", function: { name: "lookup_order", arguments: "" } }] }),
          chunk({ tool_calls: [{ index: 0, function: { arguments: '{"order_' } }] }),
          chunk({ tool_calls: [{ index: 0, function: { arguments: 'id":"B-2002"}' } }] }),
          chunk({}, "tool_calls"),
        ]);
      }
      res.writeHead(200, { "content-type": "application/json" });
      return res.end(JSON.stringify({
        id: "r1", object: "chat.completion",
        choices: [{ index: 0, finish_reason: "tool_calls", message: { role: "assistant", content: null, tool_calls: [call], extra_content: OPAQUE } }],
      }));
    }
    if (request.stream) {
      return sse(res, [chunk({ role: "assistant", content: "One, two," }), chunk({ content: " three." }), chunk({}, "stop")]);
    }
    const content = request.response_format ? '{"name":"Brussels","size":"large","landmarks":[],"location":{"country":"BE","region":"BCR"}}' : "pong";
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify({ id: "r2", object: "chat.completion", choices: [{ index: 0, finish_reason: "stop", message: { role: "assistant", content } }] }));
  });
});

await new Promise((r) => server.listen(0, "127.0.0.1", r));
const port = server.address().port;
const out = mkdtempSync(join(tmpdir(), "fixture-recorder-selftest-"));
let failures = 0;
const check = (ok, what) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}`);
  if (!ok) failures++;
};

// The recorder runs as an asynchronous child process: this process must keep serving requests.
const exitCode = await new Promise((resolve) => {
  const child = spawn(process.execPath, [
    join(HERE, "record.mjs"), "--protocol", "openai-chat", "--provider", "fake",
    "--base-url", `http://127.0.0.1:${port}/v1/`, "--model", "fake-model",
    "--key-env", "SELFTEST_KEY", "--out", out, "--attempts", "2", "--backoff-ms", "10",
  ], { env: { ...process.env, SELFTEST_KEY: KEY }, stdio: ["ignore", "pipe", "pipe"] });
  let output = "";
  child.stdout.on("data", (d) => (output += d));
  child.stderr.on("data", (d) => (output += d));
  child.on("close", (code) => {
    console.log(output.trim().split("\n").map((l) => "  recorder: " + l).join("\n"));
    resolve(code);
  });
});
server.close();

const base = join(out, "openai-chat", "fake");
const scenarios = JSON.parse(readFileSync(join(HERE, "scenarios.json"), "utf8"))["openai-chat"].map((s) => s.name);
check(exitCode === 0, "recorder exits with code 0");
check(JSON.stringify(readdirSync(base).sort()) === JSON.stringify([...scenarios].sort()), "one directory per scenario");

const allFiles = [];
const walk = (dir) => readdirSync(dir, { withFileTypes: true }).forEach((e) => (e.isDirectory() ? walk(join(dir, e.name)) : allFiles.push(join(dir, e.name))));
walk(base);
check(allFiles.every((f) => !readFileSync(f, "utf8").includes(KEY)), "the key appears in no file");
check(allFiles.every((f) => !/authorization/i.test(readFileSync(f, "utf8")) || f.endsWith("request-meta.json")), "no authorization header recorded");
check(allFiles.filter((f) => f.endsWith("request-meta.json")).every((f) => !JSON.parse(readFileSync(f, "utf8")).headers.authorization), "request metadata has no authorization");
check(readFileSync(join(base, "stream_text", "1-response.sse"), "utf8").includes("data: [DONE]"), "streamed text kept as raw SSE");
check(readFileSync(join(base, "stream_tool_call", "1-response.sse"), "utf8").includes('{\\"order_'), "tool-call argument fragments kept as received");
check(JSON.parse(readFileSync(join(base, "invalid_key", "1-response-meta.json"), "utf8")).status === 401, "invalid key recorded as HTTP 401");
check(JSON.parse(readFileSync(join(base, "structured_output", "1-request.json"), "utf8")).response_format?.type === "json_schema", "structured output request carries the schema");
const step2 = JSON.parse(readFileSync(join(base, "tool_round_trip", "2-request.json"), "utf8"));
const echoed = step2.messages.find((m) => m.role === "assistant");
check(JSON.stringify(echoed?.extra_content) === JSON.stringify(OPAQUE), "round trip sends the assistant message back verbatim (opaque state kept)");
check(step2.messages.at(-1).role === "tool" && step2.messages.at(-1).tool_call_id === "call_1", "round trip appends the tool result");
check(JSON.stringify(step2) === JSON.stringify(secondStepBody), "recorded step-2 request equals what the server received");
check(JSON.parse(readFileSync(join(base, "text", "meta.json"), "utf8")).model === "fake-model", "metadata names the model");
const firstTry = JSON.parse(readFileSync(join(base, "text", "1-attempt1-response-meta.json"), "utf8"));
const finalTry = JSON.parse(readFileSync(join(base, "text", "1-response-meta.json"), "utf8"));
check(firstTry.status === 503 && finalTry.status === 200 && finalTry.attempt === 2, "a 503 is retried and kept as its own fixture");

rmSync(out, { recursive: true, force: true });

// A server that echoes the key back: the recorder must refuse to write the response.
const leaky = createServer((req, res) => {
  req.resume();
  req.on("end", () => {
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify({ echoed: req.headers.authorization }));
  });
});
await new Promise((r) => leaky.listen(0, "127.0.0.1", r));
const leakOut = mkdtempSync(join(tmpdir(), "fixture-recorder-leak-"));
const leakCode = await new Promise((resolve) => {
  const child = spawn(process.execPath, [
    join(HERE, "record.mjs"), "--protocol", "openai-chat", "--provider", "fake", "--only", "text",
    "--base-url", `http://127.0.0.1:${leaky.address().port}/v1`, "--model", "fake-model",
    "--key-env", "SELFTEST_KEY", "--out", leakOut,
  ], { env: { ...process.env, SELFTEST_KEY: KEY }, stdio: "ignore" });
  child.on("close", resolve);
});
leaky.close();
const leakFiles = [];
const walkLeak = (dir) => readdirSync(dir, { withFileTypes: true }).forEach((e) => (e.isDirectory() ? walkLeak(join(dir, e.name)) : leakFiles.push(join(dir, e.name))));
walkLeak(leakOut);
check(leakCode !== 0, "a response that contains the key stops the recorder");
check(leakFiles.every((f) => !readFileSync(f, "utf8").includes(KEY)), "the leaked key was not written");
rmSync(leakOut, { recursive: true, force: true });

// A server that never answers: the per-attempt timeout must end the recording.
const silent = createServer(() => {});
await new Promise((r) => silent.listen(0, "127.0.0.1", r));
const silentOut = mkdtempSync(join(tmpdir(), "fixture-recorder-silent-"));
const started = Date.now();
const silentCode = await new Promise((resolve) => {
  const child = spawn(process.execPath, [
    join(HERE, "record.mjs"), "--protocol", "openai-chat", "--provider", "fake", "--only", "text",
    "--base-url", `http://127.0.0.1:${silent.address().port}/v1`, "--model", "fake-model",
    "--key-env", "SELFTEST_KEY", "--out", silentOut, "--timeout-ms", "300",
  ], { env: { ...process.env, SELFTEST_KEY: KEY }, stdio: "ignore" });
  child.on("close", resolve);
});
silent.closeAllConnections?.();
silent.close();
rmSync(silentOut, { recursive: true, force: true });
check(silentCode === 1 && Date.now() - started < 10000, "a server that never answers stops the scenario after the timeout");

console.log(failures === 0 ? "fixture-recorder self-test: all checks passed" : `${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
