# M2 review walkthrough: the model gateway, egress and inference as egress

For Silviu, as for M1. It explains in plain language, in the order things happen, how Delego talks to any model you choose, how it decides where a request may go, and why sending context to a model counts as sending data off the machine. Every rule links to the code that enforces it and to the tests that prove it. Line numbers are those of 6 November 2026; the names stay valid if they move.

Read it with the code open. What to read yourself: `crates/delego-models/src/adapters/mod.rs` (the interface), `crates/delego-models/src/egress/` (the one HTTP client), `crates/delego-models/src/gateway.rs`, and the inference part of `crates/delego-policy/src/lib.rs` (from `DataPolicy` on).

---

## 1. The words

- **Protocol family**: a way of talking to models over HTTP that several providers share. Delego speaks three: `openai-chat`, `anthropic-messages`, `openai-responses`. A provider is not a family: Gemini speaks `openai-chat`, a local server may speak two.
- **Adapter**: the code that writes Delego's request in one family's wire format and reads the answer back. One per family, nothing else knows wire formats.
- **Endpoint**: a provider's base URL, how it authenticates (`none`, `bearer`, `x-api-key`, with a credential *reference*, never a key) and, if you said so, its declared locality.
- **Locality**: where the machine that answers is: `LOCAL` (this computer: loopback), `LAN` (private network), `REMOTE` (the internet). It comes from the address actually connected to, never from a name.
- **Data class**: how sensitive the data in a run is: `PUBLIC`, `INTERNAL`, `CONFIDENTIAL`, `SECRET`.
- **Data policy**: per workspace, for each data class, the localities its data may go to.
- **Qualification**: tests run against one model to see what it can really do (tool calls, structured output); the result is the model's profile.
- **Pin**: what a run fixes when it is created (provider, model, family, adapter version, profile version, skill digest). The run uses exactly that, or waits.

---

## 2. One interface, three families: the adapters

[`ProtocolAdapter`](../../crates/delego-models/src/adapters/mod.rs#L199) has three jobs: build the HTTP request from Delego's own [`ModelRequest`](../../crates/delego-models/src/message.rs), decode the answer (whole or streamed) into Delego's own events, and map errors. [`FAMILIES`](../../crates/delego-models/src/adapters/mod.rs#L11) and [`adapter_for`](../../crates/delego-models/src/adapters/mod.rs#L19) are the only way in. Rules each adapter keeps:

- **Wire types never leave the adapter.** The rest of Delego sees `ModelRequest`, `StreamEvent`, `ModelError`. Vendor names appear only in `crates/delego-models` (ADR-027), checked by the architecture tests `q20_workspace_vendor_names_only_in_delego_models` and `q20_workspace_no_vendor_crates_in_graph` (`tests/architecture/tests/real_workspace.rs`).
- **Tool names are reversible.** Delego's tool ids have dots (`workspace.search`); providers want simpler names. [`ToolNames`](../../crates/delego-models/src/adapters/mod.rs#L60) maps them both ways, at most 64 characters, and a name the model invents that maps back to nothing is an error, never a guess.
- **Untrusted text is fenced.** Tool results and documents go into the request through [`render_data`](../../crates/delego-models/src/adapters/mod.rs#L124), labelled as data.
- **Provider state comes back unchanged.** Thinking blocks, signatures, encrypted reasoning: kept as opaque envelopes, sealed at rest (DPAPI) and sent back exactly, because some providers refuse a changed history.
- **Nothing is dropped silently.** An option a family does not support fails before anything is sent (`Unsupported`), a bad structured-output name is refused by all three alike, a stream that breaks off is `Incomplete`, never a short success.

Tests:
- Golden tests per family against recorded or documented exchanges: `crates/delego-models/tests/{openai_chat,anthropic_messages,openai_responses}_golden.rs`.
- The contract suite (gate Q13), the same scenarios against a fake server of every family through the real gateway over loopback HTTP: eight `q13_*` tests in `tests/contract/main.rs` (text, tool calls, a tool round trip with its provider state, structured output, every error class, failures before a response, cut streams, unsupported options).
- The W1 conversation (gate Q20, contract part): `q20_the_w1_conversation_is_carried_the_same_by_every_family`, in the same file: the skill's procedure and four tools, a search, a report written as JSON text (quotes, line breaks, non-ASCII) that comes back byte for byte, the final answer.
- The SSE parser and frame decoder are fuzzed (`fuzz/`, optional, needs a nightly toolchain).

---

## 3. Where a request may go: the egress client

There is one HTTP client in `delego-models`, [`HttpClient`](../../crates/delego-models/src/egress/client.rs#L252). The module header lists its rules; in plain words:

- **No proxy, ever** (`no_proxy()`, line 298). A proxy would carry a "local" request off the machine and every address check would apply to the proxy instead. Test: `q19_proxies_from_the_environment_are_never_used` (`crates/delego-models/tests/egress.rs`).
- **The address is checked when connecting, not when configuring.** The resolver ([`resolve`](../../crates/delego-models/src/egress/client.rs#L158)) applies the rules to every address a name resolves to, and the connection can only go to an address that passed. A name that pointed to loopback when you added the provider and to the internet later is refused. Test: `q19_dns_rebinding_between_configuration_and_connection_is_refused`.
- **Locality comes from the address.** [`classify`](../../crates/delego-models/src/egress/address.rs#L57) follows the table of security.md §9: loopback is LOCAL, private ranges are LAN, the rest REMOTE; link-local (including cloud metadata addresses such as 169.254.169.254), unspecified, multicast and broadcast are refused outright. IPv4 inside IPv6 counts as the IPv4 address.
- **HTTPS, or plain HTTP only to loopback** (a local server you started). A plain-HTTP client can reach nothing but loopback. [`egress_rules_for`](../../crates/delego-models/src/gateway.rs#L18) derives the rules from the URL and the declared locality.
- **Certificates are the platform's.** Windows decides which certificates are trusted (`rustls-platform-verifier`, so corporate TLS inspection works and nothing is bundled). Test: `a_certificate_the_platform_does_not_trust_is_refused_before_any_request` (`tls.rs`).
- **Redirects stay within the origin**, a few hops, each checked again; sizes and times are bounded (connect, first byte, idle, total). Tests: `redirects_stay_within_the_origin_and_are_bounded`, `sizes_and_times_are_bounded`, `literal_addresses_follow_the_same_rules`, `schemes_and_urls_are_checked`.
- **The address actually connected to is reported** with its locality, and recorded with every model call.

These socket tests, the contract suite, the qualification scenarios and the end-to-end W1 test run 20 times in a row in `ci/network-suite.sh` (M2 lesson 5).

---

## 4. Inference is egress: the data policy

Sending a run's context to a model is sending its data to whoever runs the model (security.md §3, rule 4). So before every model call:

1. The workspace's [`DataPolicy`](../../crates/delego-policy/src/lib.rs#L339) says, for the run's data class, which localities its data may go to. Defaults: public and internal data anywhere, confidential data on this machine only, secret data never; a workspace may change the rest, never secret. Tests: `the_default_policy_is_the_table_of_security_section_9`, `a_workspace_may_change_its_policy_but_secret_data_never_goes_to_a_model` (`crates/delego-policy/tests/inference.rs`).
2. [`decide_inference`](../../crates/delego-policy/src/lib.rs#L433), a pure function like `decide` in M1, intersects that with what the endpoint permits. Nothing in common: denied before anything is sent. Test: `a_call_may_connect_only_where_both_policy_and_provider_allow`.
3. A locality you declare for a provider only makes things stricter, both ways: the data goes only if the policy allows the declared place (a loopback tunnel declared REMOTE gets no confidential data), and the connection may not end up farther than declared (a provider declared LOCAL that resolves to a public address is refused). Test: `a_declared_locality_only_makes_things_stricter_both_ways`.
4. The engine records the decision before the model operation exists, as `model.egress_allowed` or `model.egress_refused` in the run's events ([`engine.rs`](../../crates/delego-runtime/src/engine.rs#L867)); a refused call fails the run with `model_egress_refused`.

Through `ctl` with real processes (gate Q19, `apps/engine/tests/providers.rs`): `q19_a_confidential_run_never_reaches_a_remote_provider` (the fake provider receives nothing) and `q19_a_provider_declared_local_that_is_not_is_treated_as_remote`.

---

## 5. Which model, and only that one: qualification and pinning

- [`qualify`](../../crates/delego-models/src/qualification.rs#L573) runs seven scenarios, each with a check written in code, never judged by a model. A capability is NATIVE only at the full number of runs; a smaller run is a smoke run, labelled, and satisfies nothing. Provider trouble (overload, timeouts) is retried and never counted against the model. Tests: `tests/conformance/` (a perfect model qualifies; prose instead of a tool call, invented or injected tools fail).
- A run that needs `tool_calling` (the `evidence-report` skill does) is refused on a model whose profile does not say NATIVE ([`satisfies`](../../crates/delego-models/src/qualification.rs#L602)), with the reason and the command to qualify it. Gate Q18: `q18_an_unqualified_or_failing_model_is_refused_and_a_qualified_one_accepted`.
- The pin is checked before every model call ([`check_pin`](../../apps/engine/src/worker.rs#L172)): a disabled provider or model, or another adapter or profile version, makes the run wait with `PROVIDER_UNAVAILABLE`; it never switches to another model. A model that answers under another identity drops to UNTESTED.

---

## 6. W1 on top of it

W1, the evidence report, is the workload M2 must run on two families. The pieces, each with its own walkthrough-sized section in `architecture.md`:

- **Documents** (`ctl document add`): stored by content, versioned only when they change, with a data class, indexed for search (§13.4).
- **Retrieval**: the run's scope (workspace, data class, never secret, latest versions) is part of the search query itself, and checked again when the text is read (`crates/delego-retrieval`).
- **Built-in tools** (§8.3): `workspace.search`, `source.read`, `inbox.read` (a file you add, untrusted), `artifact.write` (R2). The dispatcher hands them the run's workspace, data class and taint; arguments cannot widen them.
- **The skill** `delego/evidence-report` (§12): pinned by digest; its procedure is in every model call; its tools are the run's envelope; its limits cap the budgets; a manifest can require capabilities only, never a provider or a model (gate Q20, `q20_a_manifest_that_requires_a_provider_or_model_is_rejected`).
- **Acceptance by code**: one content-addressed report whose every citation names a passage that exists and that the run read, a context manifest for every model call, no tool above R2 and none outside the skill, the event chain intact. Gate Q20, end to end: `q20_w1_runs_end_to_end_through_ctl_on_every_protocol_family` (`apps/engine/tests/w1.rs`), on the fake server of every family. The skill's eight eval cases (three positive, five negative) run as real runs against a scripted model (`apps/engine/tests/skill_evals.rs`).

---

## 7. What is not done, and why

- **The live runs.** One live qualification report per provider W1 uses, and W1 on two real endpoints of different families. Gemini (`openai-chat`), the only key stored, has answered 503 "Overloaded" since 2 November; the second family's endpoint is your choice (a local server you start, or another provider's key).
- **Usage in streams** stays off for Gemini (the live check with it timed out); **compaction** of a long history is not built.

---

Closed on 6 November, after this walkthrough was first written: an authentication error now makes the run wait (`PROVIDER_UNAVAILABLE`) instead of failing it; the data policy can be shown and changed through `ctl data-policy`; and when a tool refuses a call, the model gets the tool's reason, not only that it failed. `ctl provider models` lists the models a provider offers.

Closed on 13 November: W1 live on the second family, `gemini-3.5-flash` on `openai-chat`, after a qualification on Gemini's free quota spread over five days (the progress is kept between sessions). The check by code now accepts a model call retried after a provider error, which records a context manifest for each attempt; it still requires a manifest naming every call.

## 8. Checking it yourself

```text
cargo test -p delego-models --test contract          # Q13 and the W1 conversation (Q20), every family
cargo test -p delego-models --test egress            # the egress rules, Q19 (sockets on loopback)
cargo test -p delego-policy --test inference         # the data policy
cargo test -p delego-engine --features dev-approvals,dev-fakes --test providers   # Q18, Q19 through ctl
cargo test -p delego-engine --features dev-approvals,dev-fakes --test w1          # Q20: W1 end to end
bash ci/network-suite.sh 20                          # all socket tests, 20 times in a row
```
