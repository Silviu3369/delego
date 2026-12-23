# Fixtures

Recorded, real data used by tests. Do not edit these files by hand, except `w5/` and `w6/`.

- `providers/<protocol>/<provider>/<scenario>/`: raw request and response bytes from a model endpoint, written by `tools/fixture-recorder/record.mjs` (M0 T0.10). Each scenario has `meta.json` (date, endpoint, model, recorder version) and, per step, `<n>-request.json`, `<n>-request-meta.json`, `<n>-response.<json|sse>` and `<n>-response-meta.json`. Earlier attempts of a retried step are kept as `<n>-attempt<k>-…`. Authorisation headers are never recorded.
- `providers/openai-chat/gemini/error_overloaded_503/`: a real HTTP 503 kept as an error example.
- `providers/<protocol>/documentation/<scenario>/`: **not recorded**. For a family no endpoint has been recorded for yet, the examples of the official documentation in the same layout (no `<n>-request-meta.json`). `meta.json` has `"source": "documentation"`, the pages, and what was changed or added where a page shows only part of an exchange. A recording replaces them when an endpoint is available (M2 T2.5, T2.6: `anthropic-messages`, `openai-responses`).

- `w5/`: **not recorded**. W5's synthetic company and its ground truth, written by hand (M8 T8.3): documents, a knowledge schema and `truth.json`, which only tests read. `w5/README.md` says what each file holds and how an answer is computed; `cargo test -p delego-testkit --test w5_fixtures` checks it.
- `w6/`: **not recorded**. W5's documents changing in a repository, and what each sync must do (M9 T9.4). `w6/README.md`; `--test w6_fixtures` checks it.
- `w7/`: **not recorded**. W5's documents as PDF, Word and Excel files, made by the programs people use, and what a reading of each must give (M10 T10.4). `w7/README.md`; `--test w7_fixtures` checks it, and looks for keys inside these files, which the scan below cannot open.

`ci/scan-fixtures-for-secrets.sh` runs on this directory in CI. Facts learned from these recordings are listed in `docs/model-gateway.md` §2.1.
