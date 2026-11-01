# Fixtures

Recorded, real data used by tests. Do not edit these files by hand.

- `providers/<protocol>/<provider>/<scenario>/`: raw request and response bytes from a model endpoint, written by `tools/fixture-recorder/record.mjs` (M0 T0.10). Each scenario has `meta.json` (date, endpoint, model, recorder version) and, per step, `<n>-request.json`, `<n>-request-meta.json`, `<n>-response.<json|sse>` and `<n>-response-meta.json`. Earlier attempts of a retried step are kept as `<n>-attempt<k>-…`. Authorisation headers are never recorded.
- `providers/openai-chat/gemini/error_overloaded_503/`: a real HTTP 503 kept as an error example.

`ci/scan-fixtures-for-secrets.sh` runs on this directory in CI. Facts learned from these recordings are listed in `docs/model-gateway.md` §2.1.
