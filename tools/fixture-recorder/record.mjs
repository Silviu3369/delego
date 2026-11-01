// Fixture recorder (M0 T0.10). Standalone: not part of the product build, not run in CI, no
// dependencies beyond Node.
//
// Records real model API exchanges, one protocol family at a time, so that the M1 scripted model
// double and the M2 decoders are built on real stream shapes (docs/model-gateway.md §12).
//
// The API key is read from the environment variable named by --key-env and is never written:
// authorisation headers are not recorded, and every file is checked for the key before it is
// written. Run it in your own terminal; the key never needs to appear anywhere else.
//
// Usage:
//   node tools/fixture-recorder/record.mjs --protocol openai-chat --provider <name> \
//        --base-url <url> --model <model-id> [--key-env <ENV_VAR>] [--only <scenario>] [--out <dir>]
//   node tools/fixture-recorder/record.mjs --list-models --base-url <url> [--key-env <ENV_VAR>]
//
// Writes fixtures/providers/<protocol>/<provider>/<scenario>/ (replacing an earlier recording).

import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const RECORDER_VERSION = 1;
const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = resolve(HERE, "..", "..");
const SUPPORTED = ["openai-chat"]; // anthropic-messages and openai-responses: add a builder below
const INVALID_KEY = "invalid-key-recorded-by-delego";

function fail(message) {
  console.error(`fixture-recorder: ${message}`);
  process.exit(2);
}

function parseArgs(argv) {
  const args = { out: join(REPO, "fixtures", "providers") };
  for (let i = 0; i < argv.length; i++) {
    const flag = argv[i];
    const value = () => {
      const v = argv[++i];
      if (v === undefined || v.startsWith("--")) fail(`${flag} needs a value`);
      return v;
    };
    switch (flag) {
      case "--protocol": args.protocol = value(); break;
      case "--provider": args.provider = value(); break;
      case "--base-url": args.baseUrl = value().replace(/\/+$/, ""); break;
      case "--model": args.model = value(); break;
      case "--key-env": args.keyEnv = value(); break;
      case "--only": args.only = value(); break;
      case "--out": args.out = resolve(value()); break;
      case "--list-models": args.listModels = true; break;
      default: fail(`unknown argument ${flag}`);
    }
  }
  return args;
}

/// The key, or null for endpoints without authentication (for example a local server).
function readKey(keyEnv) {
  if (!keyEnv) return null;
  const key = process.env[keyEnv];
  if (!key) fail(`environment variable ${keyEnv} is empty or not set`);
  return key;
}

/// Refuses to write anything that contains the key.
function writeChecked(path, content, key) {
  const text = typeof content === "string" ? content : Buffer.from(content).toString("utf8");
  if (key && text.includes(key)) fail(`refusing to write ${path}: it contains the API key`);
  writeFileSync(path, content);
}

function headersFor(key, accept) {
  const headers = { "content-type": "application/json", accept };
  if (key) headers.authorization = `Bearer ${key}`;
  return headers;
}

/// Records one request and its raw response under `<dir>/<step>-…`. Returns the response text.
async function exchange({ dir, step, url, body, key, stream }) {
  const sent = JSON.stringify(body);
  const accept = stream ? "text/event-stream" : "application/json";
  const response = await fetch(url, { method: "POST", headers: headersFor(key, accept), body: sent });
  const raw = Buffer.from(await response.arrayBuffer());
  const contentType = response.headers.get("content-type") ?? "";
  const extension = contentType.includes("event-stream") ? "sse" : contentType.includes("json") ? "json" : "txt";

  writeChecked(join(dir, `${step}-request.json`), sent + "\n", key);
  writeChecked(
    join(dir, `${step}-request-meta.json`),
    JSON.stringify({ method: "POST", path: new URL(url).pathname, headers: { "content-type": "application/json", accept }, note: "authorization header not recorded" }, null, 2) + "\n",
    key,
  );
  writeChecked(join(dir, `${step}-response.${extension}`), raw, key);
  writeChecked(
    join(dir, `${step}-response-meta.json`),
    JSON.stringify({ status: response.status, content_type: contentType, bytes: raw.length }, null, 2) + "\n",
    key,
  );
  return { status: response.status, text: raw.toString("utf8") };
}

// ---- openai-chat (Chat Completions) ----------------------------------------------------------

async function recordOpenAiChat(scenario, context) {
  const { dir, baseUrl, model, key } = context;
  const url = `${baseUrl}/chat/completions`;
  const body = { model, ...scenario.body, stream: scenario.stream };

  if (scenario.invalid_key) {
    const result = await exchange({ dir, step: "1", url, body, key: INVALID_KEY, stream: false });
    return `HTTP ${result.status}`;
  }
  if (!scenario.tool_result) {
    const result = await exchange({ dir, step: "1", url, body, key, stream: scenario.stream });
    return `HTTP ${result.status}`;
  }

  // Round trip: step 1 not streamed, so the assistant message can be sent back verbatim.
  const first = await exchange({ dir, step: "1", url, body: { ...body, stream: false }, key, stream: false });
  let message;
  try {
    message = JSON.parse(first.text).choices?.[0]?.message;
  } catch {
    message = undefined;
  }
  const call = message?.tool_calls?.[0];
  if (first.status !== 200 || !call) {
    return `HTTP ${first.status}; no tool call in step 1, step 2 skipped`;
  }
  const second = {
    ...body,
    messages: [
      ...body.messages,
      message, // exactly as received, including any opaque fields
      { role: "tool", tool_call_id: call.id, content: scenario.tool_result },
    ],
  };
  const result = await exchange({ dir, step: "2", url, body: second, key, stream: scenario.stream });
  return `HTTP ${first.status}, then HTTP ${result.status}`;
}

const RECORDERS = { "openai-chat": recordOpenAiChat };

// ---- main ------------------------------------------------------------------------------------

async function listModels(args) {
  if (!args.baseUrl) fail("--base-url is required");
  const key = readKey(args.keyEnv);
  const response = await fetch(`${args.baseUrl}/models`, { headers: headersFor(key, "application/json") });
  const text = await response.text();
  if (!response.ok) fail(`GET /models returned HTTP ${response.status}: ${text.slice(0, 300)}`);
  const ids = (JSON.parse(text).data ?? []).map((m) => m.id).sort();
  console.log(ids.join("\n"));
}

async function record(args) {
  for (const required of ["protocol", "provider", "baseUrl", "model"]) {
    if (!args[required]) fail(`--${required.replace(/[A-Z]/g, (c) => "-" + c.toLowerCase())} is required`);
  }
  if (!SUPPORTED.includes(args.protocol)) {
    fail(`protocol ${args.protocol} is not implemented yet (supported: ${SUPPORTED.join(", ")})`);
  }
  if (!/^[a-z0-9][a-z0-9-]*$/.test(args.provider)) fail("--provider must be lowercase letters, digits and -");
  const key = readKey(args.keyEnv);

  const all = JSON.parse(readFileSync(join(HERE, "scenarios.json"), "utf8"))[args.protocol];
  const scenarios = args.only ? all.filter((s) => s.name === args.only) : all;
  if (scenarios.length === 0) fail(`no scenario named ${args.only}`);

  let failures = 0;
  for (const scenario of scenarios) {
    const dir = join(args.out, args.protocol, args.provider, scenario.name);
    rmSync(dir, { recursive: true, force: true });
    mkdirSync(dir, { recursive: true });
    const meta = {
      recorder_version: RECORDER_VERSION,
      recorded_at: new Date().toISOString(),
      protocol: args.protocol,
      provider: args.provider,
      base_url: args.baseUrl,
      model: args.model,
      scenario: scenario.name,
      description: scenario.description,
      node: process.version,
    };
    writeChecked(join(dir, "meta.json"), JSON.stringify(meta, null, 2) + "\n", key);
    try {
      const outcome = await RECORDERS[args.protocol](scenario, { dir, baseUrl: args.baseUrl, model: args.model, key });
      console.log(`${scenario.name.padEnd(18)} ${outcome}`);
    } catch (error) {
      failures++;
      console.log(`${scenario.name.padEnd(18)} FAILED: ${error.message}`);
    }
  }
  if (failures > 0) process.exit(1);
}

const args = parseArgs(process.argv.slice(2));
await (args.listModels ? listModels(args) : record(args));
