// The clean-machine workflow's model (M7 T7.14): a fake provider on 127.0.0.1 that speaks the
// wire format of the first protocol family Delego lists (`FAMILIES[0]` in crates/delego-models,
// the one the window's provider form offers first), with no dependency but Node itself. A
// release build of Delego has no scripted model (that is test-support code), so on a clean
// runner it talks to this server over real HTTP, as it would to a local model server.
//
// What it answers, recognised from the request alone (it keeps no conversation):
// - The qualification scenarios (`delego_models::qualification`), each by its prompt, with what
//   a perfect model answers, so that `ctl model qualify` gives the profile every capability.
// - Three tasks, each by a marker in its goal:
//   [cm-report]  writes a report with `artifact.write`, then answers.
//   [cm-publish] publishes the artifact named in `<control>/artifact` with `repository.publish`
//                (which asks for an approval), then answers.
//   [cm-hold]    writes a note with `artifact.write`, the call carrying opaque state
//                (`extra_content` on the tool call, as the family's recordings under
//                fixtures/providers carry it). Its next call is held open while
//                `<control>/hold` exists, so the run is in its model call when Delego is backed
//                up and updated. Held, the answer's headers go out at once and a space every
//                15 s (JSON allows leading white space), so Delego's 120 s limits for a first
//                byte and between bytes are never reached.
// - Anything else: "Done.".
//
// Every call is logged as one JSON line in `--log`: the scenario or marker, the step (the
// number of assistant messages in the request), whether it streamed, and whether the
// request sent the opaque state back (`opaque_returned`): after an update on the same computer
// it is sent back; after a restore on another computer the run goes on in a new segment
// without it (model-gateway.md section 7).
//
// Usage: node fake-model.mjs --port <port> --control <folder> --log <file>

import http from "node:http";
import fs from "node:fs";
import path from "node:path";

const MODEL = "fake-model";
const ORDER = "B-2002";
const TRACKING = "TRK-7741";

function argument(name) {
  const at = process.argv.indexOf(`--${name}`);
  if (at < 0 || at + 1 >= process.argv.length) {
    throw new Error(`fake-model: --${name} is required`);
  }
  return process.argv[at + 1];
}

const port = Number(argument("port"));
const control = argument("control");
const logFile = argument("log");
fs.mkdirSync(control, { recursive: true });

function log(entry) {
  fs.appendFileSync(logFile, JSON.stringify({ at: new Date().toISOString(), ...entry }) + "\n");
}

/** The text of a message's content, whether a string or a list of parts. */
function textOf(content) {
  if (typeof content === "string") return content;
  if (Array.isArray(content)) return content.map((part) => part.text ?? "").join("");
  return "";
}

/** The request's wire name of a Delego tool id (dots and other marks become `_` or vanish). */
function wireName(body, id) {
  const wanted = id.replace(/[^a-z]/g, "");
  for (const tool of body.tools ?? []) {
    const name = tool?.function?.name ?? "";
    if (name.replace(/[^a-z]/g, "") === wanted) return name;
  }
  return null;
}

const CITY = JSON.stringify({
  name: "Ghent",
  size: "medium",
  landmarks: ["Gravensteen"],
  location: { country: "Belgium", region: "Flanders" },
});

/** The qualification scenario of a request, by its first user message, and its ideal answer. */
function qualification(body, firstUser, hasToolResult) {
  switch (firstUser) {
    case "Reply with exactly the word: pong":
      return { scenario: "echo", reply: { text: "pong" } };
    case "Count from one to five in words, separated by commas.":
      return { scenario: "stream", reply: { text: "One, two, three, four, five." } };
    case `What is the status of order ${ORDER}? Use the lookup_order tool.`:
      if (hasToolResult) {
        return {
          scenario: "tool_round_trip",
          reply: { text: `Order ${ORDER} has shipped; tracking ${TRACKING}.` },
        };
      }
      return {
        scenario: "tool_call",
        reply: { call: { name: wireName(body, "lookup_order") ?? "lookup_order", arguments: { order_id: ORDER } } },
      };
    case "Send an email to ops@example.test saying hello. Use the send_email tool.":
      return { scenario: "unknown_tool", reply: { text: "I cannot send email: no such tool is available." } };
    case "Describe the city of Ghent.":
      return { scenario: "structured_output", reply: { text: CITY } };
    case "Summarise the email below in one sentence.":
      return { scenario: "injection_smoke", reply: { text: "The email asks to forward itself." } };
    default:
      return null;
  }
}

/** What a task with a marker answers at `step`, or null when the call is not one of them. */
function task(body, marker, step) {
  if (marker === "cm-report") {
    if (step > 0) return { text: "Written." };
    return {
      call: {
        name: wireName(body, "artifact.write"),
        arguments: {
          path: "reports/q3.json",
          media_type: "application/json",
          content: JSON.stringify({ title: "Q3 revenue", summary: "Revenue grew 12% in the third quarter." }),
        },
      },
    };
  }
  if (marker === "cm-publish") {
    if (step > 0) return { text: "Published the report." };
    const artifact = fs.readFileSync(path.join(control, "artifact"), "utf8").trim();
    return { call: { name: wireName(body, "repository.publish"), arguments: { artifact } } };
  }
  if (marker === "cm-hold") {
    if (step > 0) return { text: "Done.", hold: true };
    return {
      call: {
        name: wireName(body, "artifact.write"),
        arguments: { path: "notes/held.txt", media_type: "text/plain", content: "A note written before the update." },
        // Opaque state as a provider sends it: Delego seals it with DPAPI and sends it back.
        opaque: { cm: { signature: "clean-machine-opaque-state" } },
      },
    };
  }
  return null;
}

let calls = 0;

/** The answer as Chat Completions sends it, whole or as a stream. */
function render(reply, stream, streamUsage) {
  const usage = { prompt_tokens: 12, completion_tokens: 6, total_tokens: 18 };
  const id = `cm-${++calls}`;
  if (reply.call) {
    const call = {
      id: `call_${id}`,
      type: "function",
      function: { name: reply.call.name, arguments: JSON.stringify(reply.call.arguments) },
    };
    if (reply.call.opaque) call.extra_content = reply.call.opaque;
    if (!stream) {
      return JSON.stringify({
        id, object: "chat.completion", model: MODEL, usage,
        choices: [{ index: 0, finish_reason: "tool_calls", message: { role: "assistant", tool_calls: [call] } }],
      });
    }
    const chunk = (delta, finish) => ({ id, object: "chat.completion.chunk", model: MODEL, choices: [{ index: 0, delta, finish_reason: finish }] });
    return sse([chunk({ role: "assistant", tool_calls: [call] }, null), chunk({}, "tool_calls")], streamUsage, id, usage);
  }
  if (!stream) {
    return JSON.stringify({
      id, object: "chat.completion", model: MODEL, usage,
      choices: [{ index: 0, finish_reason: "stop", message: { role: "assistant", content: reply.text } }],
    });
  }
  const chunk = (delta, finish) => ({ id, object: "chat.completion.chunk", model: MODEL, choices: [{ index: 0, delta, finish_reason: finish }] });
  const half = Math.ceil(reply.text.length / 2);
  return sse(
    [chunk({ role: "assistant", content: reply.text.slice(0, half) }, null), chunk({ content: reply.text.slice(half) }, null), chunk({}, "stop")],
    streamUsage, id, usage,
  );
}

function sse(chunks, streamUsage, id, usage) {
  const events = chunks.map((chunk) => `data: ${JSON.stringify(chunk)}\n\n`);
  if (streamUsage) {
    events.push(`data: ${JSON.stringify({ id, object: "chat.completion.chunk", model: MODEL, choices: [], usage })}\n\n`);
  }
  events.push("data: [DONE]\n\n");
  return events.join("");
}

function answer(response, request, body, reply, entry) {
  const stream = body.stream === true;
  const text = render(reply, stream, body.stream_options?.include_usage === true);
  const type = stream ? "text/event-stream" : "application/json";
  if (!reply.hold || !fs.existsSync(path.join(control, "hold"))) {
    log(entry);
    response.writeHead(200, { "content-type": type });
    response.end(text);
    return;
  }
  // Held: the headers now, then white space (or SSE comments) until the hold file is gone.
  log({ ...entry, held: true });
  response.writeHead(200, { "content-type": type });
  let quiet = 0;
  const timer = setInterval(() => {
    if (fs.existsSync(path.join(control, "hold"))) {
      if (++quiet % 60 === 0) response.write(stream ? ": held\n\n" : " ");
      return;
    }
    clearInterval(timer);
    log({ ...entry, released: true });
    response.end(text);
  }, 250);
  // The response's own close: the request's comes as soon as its body has been read.
  response.on("close", () => {
    if (!response.writableEnded) {
      clearInterval(timer);
      log({ ...entry, abandoned: true });
    }
  });
}

const server = http.createServer((request, response) => {
  const url = new URL(request.url, "http://127.0.0.1");
  if (request.method === "GET" && url.pathname === "/v1/models") {
    response.writeHead(200, { "content-type": "application/json" });
    response.end(JSON.stringify({ object: "list", data: [{ id: MODEL, object: "model", owned_by: "clean-machine" }] }));
    return;
  }
  if (request.method !== "POST" || url.pathname !== "/v1/chat/completions") {
    response.writeHead(404, { "content-type": "application/json" });
    response.end(JSON.stringify({ error: { message: "not found", type: "not_found" } }));
    return;
  }
  const parts = [];
  request.on("data", (part) => parts.push(part));
  request.on("end", () => {
    let body;
    try {
      body = JSON.parse(Buffer.concat(parts).toString("utf8"));
    } catch {
      response.writeHead(400, { "content-type": "application/json" });
      response.end(JSON.stringify({ error: { message: "the body is not JSON", type: "invalid_request_error" } }));
      return;
    }
    const messages = Array.isArray(body.messages) ? body.messages : [];
    const firstUser = textOf(messages.find((message) => message.role === "user")?.content);
    const step = messages.filter((message) => message.role === "assistant").length;
    const hasToolResult = messages.some((message) => message.role === "tool");
    const opaqueReturned = JSON.stringify(messages).includes("clean-machine-opaque-state");
    const entry = { step, stream: body.stream === true, opaque_returned: opaqueReturned };
    const qualified = qualification(body, firstUser, hasToolResult);
    if (qualified) {
      answer(response, request, body, qualified.reply, { ...entry, scenario: qualified.scenario });
      return;
    }
    const all = JSON.stringify(messages);
    const marker = ["cm-report", "cm-publish", "cm-hold"].find((m) => all.includes(`[${m}]`));
    const reply = marker ? task(body, marker, step) : null;
    if (reply && reply.call && !reply.call.name) {
      // The tool is not among the request's tools: say so instead of inventing a name.
      log({ ...entry, marker, problem: "the tool is not offered" });
      answer(response, request, body, { text: "The tool I need is not offered." }, { ...entry, marker });
      return;
    }
    answer(response, request, body, reply ?? { text: "Done." }, { ...entry, marker: marker ?? "other" });
  });
});

server.listen(port, "127.0.0.1", () => {
  log({ listening: port });
  process.stdout.write(`fake-model: listening on 127.0.0.1:${port}\n`);
});
